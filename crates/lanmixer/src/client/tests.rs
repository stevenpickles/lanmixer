//! Client runtime tests: capture ring, sender core, backoff, and the
//! control session against an in-test fake server built on
//! `lanmixer-protocol` (no server runtime).

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use lanmixer_audio::mock::{MockCapture, MockCaptureParams, Pacing};
use lanmixer_protocol::control::{
    ClientHello, ControlMessage, FrameDecoder, Goodbye, GoodbyeReason, Ping, Pong, ServerWelcome,
    encode_frame,
};
use lanmixer_protocol::packet::{
    FLAG_END_OF_STREAM, FLAG_RESET_STREAM, Header, Packetizer, RECV_BUF_LEN, decode,
    payload_samples,
};
use lanmixer_testkit::no_alloc::assert_no_alloc;
use socket2::{Domain, Protocol, SockAddr, Socket, Type};

use super::capture::{CaptureConsumer, CaptureProducer, Gap, capture_ring};
use super::sender::{DatagramSink, SenderCore, StreamParams};
use super::session::{AttemptEnd, BACKOFF_CAP_MS, Backoff};
use super::{Client, ClientParams, ClientStats};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

const FS: u32 = 48_000;
const CH: u16 = 2;
/// 100 ms at 48 kHz.
const RING_FRAMES: usize = 4800;

fn ring() -> (CaptureProducer, CaptureConsumer, Arc<ClientStats>) {
    let stats = Arc::new(ClientStats::default());
    let (p, c, _wake) = capture_ring(FS, CH, Arc::clone(&stats));
    (p, c, stats)
}

/// Interleaved stereo block whose sample values encode the global frame
/// number `first..first + frames` (left = n, right = -n).
fn block(first: usize, frames: usize) -> Vec<f32> {
    (first..first + frames)
        .flat_map(|n| [n as f32, -(n as f32)])
        .collect()
}

#[derive(Default)]
struct VecSink {
    datagrams: Vec<Vec<u8>>,
}

impl DatagramSink for VecSink {
    fn send(&mut self, d: &[u8]) -> io::Result<()> {
        self.datagrams.push(d.to_vec());
        Ok(())
    }
}

fn params() -> StreamParams {
    StreamParams {
        client_id: 3,
        session_id: 0x1A2B_3C4D,
        sample_rate: FS,
        channels: 2,
        packetizer: Packetizer::new(FS, 2, 1).expect("packetizer"),
        stream_epoch: 0,
        first_seq: 0,
    }
}

fn core(stats: &Arc<ClientStats>) -> SenderCore {
    SenderCore::new(params(), RING_FRAMES * usize::from(CH), Arc::clone(stats))
}

fn headers(sink: &VecSink) -> Vec<Header> {
    sink.datagrams
        .iter()
        .map(|d| decode(d).expect("valid datagram").0)
        .collect()
}

fn first_sample(d: &[u8]) -> f32 {
    let (_, payload) = decode(d).expect("valid datagram");
    payload_samples(payload).next().expect("sample")
}

/// Asserts seq increments by one and frame_index is contiguous across
/// `hs`, starting at `seq0` / `fi0`.
fn assert_contiguous(hs: &[Header], seq0: u32, fi0: u32) {
    let mut seq = seq0;
    let mut fi = fi0;
    for h in hs {
        assert_eq!(h.seq, seq, "seq");
        assert_eq!(h.frame_index, fi, "frame_index");
        seq = seq.wrapping_add(1);
        fi = fi.wrapping_add(u32::from(h.frame_count));
    }
}

// ---------------------------------------------------------------------------
// Capture ring and callback
// ---------------------------------------------------------------------------

#[test]
fn capture_callback_does_not_allocate() {
    let stats = Arc::new(ClientStats::default());
    let (mut producer, mut consumer, mut wake) = capture_ring(FS, CH, Arc::clone(&stats));
    // Wake targets of named threads (like the real `lanmixer-sender`) that
    // have been joined: each `Thread` is then the only reference, so
    // dropping it frees memory (an unnamed joined thread's handle frees
    // nothing in current std, which would hide the bug). The swap below
    // must retire the old one to the outbox instead.
    let dead_thread = || {
        let h = thread::Builder::new()
            .name("lanmixer-sender".to_owned())
            .spawn(|| ())
            .expect("spawn");
        let t = h.thread().clone();
        h.join().expect("join");
        t
    };
    assert!(wake.register(dead_thread()));
    let b480 = block(0, 480);
    let big = block(0, RING_FRAMES);
    let info = lanmixer_audio::BlockInfo::new(0);
    let mut callback: lanmixer_audio::CaptureCallback =
        Box::new(move |s: &[f32], _: &lanmixer_audio::BlockInfo| producer.push_block(s));
    // Normal pushes, including the first wake adoption.
    assert_no_alloc(|| {
        callback(&b480, &info);
        callback(&b480, &info);
    });
    // Overrun: the ring fills and frames are dropped.
    assert_no_alloc(|| callback(&big, &info));
    // Registration happens off the audio thread; the callback swaps the
    // wake target and retires the old handle without freeing it.
    assert!(wake.register(dead_thread()));
    let mut scratch = vec![0.0f32; RING_FRAMES * 2];
    assert_eq!(consumer.pop_frames(&mut scratch), RING_FRAMES);
    // Gap publication and the wake swap.
    assert_no_alloc(|| callback(&b480, &info));
    let s = stats.snapshot();
    assert_eq!(s.captured_frames, 480 * 3 + RING_FRAMES as u64);
    assert_eq!(s.dropped_frames, 960);
    assert_eq!(
        consumer.take_gap_before(u64::MAX),
        Some(Gap {
            pos: RING_FRAMES as u64,
            len: 960
        })
    );
    drop(callback);
    // The retired handle is dropped here, on the registering thread.
    assert!(wake.register(thread::current()));
}

#[test]
fn capture_callback_unparks_the_registered_sender() {
    let (mut producer, mut consumer, mut wake) =
        capture_ring(FS, CH, Arc::new(ClientStats::default()));
    let waiter = thread::spawn(move || {
        let t0 = Instant::now();
        let mut scratch = vec![0.0f32; 960];
        while t0.elapsed() < Duration::from_secs(10) {
            if consumer.pop_frames(&mut scratch) > 0 {
                return t0.elapsed();
            }
            thread::park_timeout(Duration::from_secs(10));
        }
        t0.elapsed()
    });
    assert!(wake.register(waiter.thread().clone()));
    thread::sleep(Duration::from_millis(100));
    producer.push_block(&block(0, 480));
    let woke_after = waiter.join().expect("waiter");
    assert!(
        woke_after < Duration::from_secs(5),
        "sender was not woken by the callback: {woke_after:?}"
    );
}

#[test]
fn overrun_records_the_exact_gap_position() {
    let (mut p, mut c, stats) = ring();
    p.push_block(&block(0, 4000));
    p.push_block(&block(4000, 1000)); // 800 fit, 200 lost
    p.push_block(&block(5000, 100)); // all lost (ring full)
    assert_eq!(stats.snapshot().dropped_frames, 300);
    let mut scratch = vec![0.0f32; RING_FRAMES * 2];
    assert_eq!(c.pop_frames(&mut scratch), RING_FRAMES);
    // The gap is published only when the next frame is written.
    assert_eq!(c.take_gap_before(u64::MAX), None);
    p.push_block(&block(5100, 10));
    assert_eq!(
        c.take_gap_before(u64::MAX),
        Some(Gap {
            pos: RING_FRAMES as u64,
            len: 300
        })
    );
    assert_eq!(c.pop_frames(&mut scratch), 10);
    assert_eq!(scratch[0], 5100.0);
}

#[test]
fn full_gap_ring_never_writes_past_an_unpublished_gap() {
    let (mut p, mut c, stats) = ring();
    let mut scratch = vec![0.0f32; RING_FRAMES * 2];
    let mut one = [0.0f32; 2];
    p.push_block(&block(0, RING_FRAMES));
    let mut next = RING_FRAMES;
    for _ in 0..100 {
        // Free exactly one frame, then offer two: one written, one lost.
        let _ = c.pop_frames(&mut one);
        p.push_block(&block(next, 2));
        next += 2;
    }
    let dropped = stats.snapshot().dropped_frames;
    assert!(dropped >= 100);
    // Drain everything and account for every captured frame.
    let mut frames = 0u64;
    loop {
        let n = c.pop_frames(&mut scratch);
        if n == 0 {
            break;
        }
        frames += n as u64;
    }
    let mut gaps = Vec::new();
    while let Some(g) = c.take_gap_before(u64::MAX) {
        gaps.push(g);
    }
    assert_eq!(gaps.len(), 64, "gap ring holds 64 gaps");
    // Every published gap sits at or before the frames written so far.
    assert!(gaps.iter().all(|g| g.pos <= c.position()));
    let published: u64 = gaps.iter().map(|g| g.len).sum();
    // Frames popped by the loop (100) + drained + still pending in the
    // producer's unpublished gap = all captured.
    assert_eq!(
        stats.snapshot().captured_frames,
        100 + frames + dropped,
        "captured = read + dropped"
    );
    assert!(published < dropped, "the last gap stays pending");
    // The pending gap is published with the next write once there is room.
    p.push_block(&block(next, 1));
    let last = c.take_gap_before(u64::MAX).expect("pending gap published");
    assert_eq!(published + last.len, dropped);
    assert_eq!(last.pos, c.position());
}

// ---------------------------------------------------------------------------
// Sender core
// ---------------------------------------------------------------------------

#[test]
fn seq_starts_at_zero_and_frame_index_is_contiguous() {
    let (mut p, mut c, stats) = ring();
    let mut core = core(&stats);
    let mut sink = VecSink::default();
    for k in 0..5 {
        p.push_block(&block(k * 480, 480));
        core.pump(&mut c, &mut sink, false);
    }
    let hs = headers(&sink);
    assert_eq!(
        hs.len(),
        50,
        "10 datagrams of 48 frames per 480-frame block"
    );
    assert_contiguous(&hs, 0, 0);
    for (i, h) in hs.iter().enumerate() {
        assert_eq!(h.frame_count, 48);
        assert_eq!(h.flags, 0);
        assert_eq!(h.client_id, 3);
        assert_eq!(h.session_id, 0x1A2B_3C4D);
        assert_eq!(h.channels, 2);
        assert_eq!(h.stream_epoch, 0);
        assert_eq!(first_sample(&sink.datagrams[i]), (i * 48) as f32);
    }
    assert_eq!(stats.snapshot().datagrams_sent, 50);
}

#[test]
fn uneven_block_follows_the_packetizer_split() {
    let (mut p, mut c, stats) = ring();
    let mut core = core(&stats);
    let mut sink = VecSink::default();
    p.push_block(&block(0, 1024));
    core.pump(&mut c, &mut sink, false);
    let sizes: Vec<u16> = headers(&sink).iter().map(|h| h.frame_count).collect();
    assert_eq!(sizes.len(), 22);
    assert!(sizes[..12].iter().all(|&s| s == 47));
    assert!(sizes[12..].iter().all(|&s| s == 46));
    assert_contiguous(&headers(&sink), 0, 0);
}

/// Sends one block, then overruns the ring by `lost` frames, then sends
/// one more block. Returns the datagrams of the last pump.
fn overrun(lost: usize) -> (Vec<Header>, Vec<Vec<u8>>, Arc<ClientStats>) {
    let (mut p, mut c, stats) = ring();
    let mut core = core(&stats);
    let mut sink = VecSink::default();
    p.push_block(&block(0, 480));
    core.pump(&mut c, &mut sink, false);
    p.push_block(&block(480, RING_FRAMES));
    p.push_block(&block(480 + RING_FRAMES, lost));
    core.pump(&mut c, &mut sink, false);
    p.push_block(&block(480 + RING_FRAMES + lost, 480));
    let before = sink.datagrams.len();
    core.pump(&mut c, &mut sink, false);
    let tail: Vec<Vec<u8>> = sink.datagrams.split_off(before);
    let all = headers(&sink);
    assert_contiguous(&all, 0, 0);
    let hs = tail.iter().map(|d| decode(d).expect("valid").0).collect();
    (hs, tail, stats)
}

#[test]
fn overrun_up_to_50_ms_skips_frame_index() {
    for lost in [1usize, 100, 2400] {
        let (hs, tail, stats) = overrun(lost);
        assert_eq!(hs[0].flags, 0, "no RESET_STREAM for {lost}");
        assert_eq!(hs[0].seq, 110);
        assert_eq!(hs[0].frame_index as usize, 480 + RING_FRAMES + lost);
        assert_eq!(first_sample(&tail[0]), (480 + RING_FRAMES + lost) as f32);
        assert_contiguous(&hs, 110, hs[0].frame_index);
        let s = stats.snapshot();
        assert_eq!((s.gaps_skipped, s.stream_resets), (1, 0));
        assert_eq!(s.dropped_frames, lost as u64);
    }
}

#[test]
fn overrun_over_50_ms_resets_the_stream() {
    for lost in [2401usize, 9000] {
        let (hs, _tail, stats) = overrun(lost);
        assert_eq!(hs[0].flags, FLAG_RESET_STREAM, "RESET_STREAM for {lost}");
        assert_eq!(hs[0].seq, 110, "seq stays continuous");
        assert_eq!(hs[0].frame_index, 0, "new timeline starts at 0");
        assert!(hs[1..].iter().all(|h| h.flags == 0));
        assert_contiguous(&hs, 110, 0);
        let s = stats.snapshot();
        assert_eq!((s.gaps_skipped, s.stream_resets), (0, 1));
    }
}

#[test]
fn gap_inside_one_drained_block_splits_it() {
    let (mut p, mut c, stats) = ring();
    let mut core = core(&stats);
    let mut sink = VecSink::default();
    p.push_block(&block(0, 480));
    core.pump(&mut c, &mut sink, false);
    // Fill the ring, lose 10 frames, free some room, write 96 more: the
    // next drain holds 4800 frames, a gap, then 96 frames.
    p.push_block(&block(480, RING_FRAMES));
    p.push_block(&block(480 + RING_FRAMES, 10));
    let mut tmp = vec![0.0f32; 96 * 2];
    let _ = c.pop_frames(&mut tmp);
    // Those 96 popped frames were never sent; account for them as lost
    // by sending only what remains: this test checks the split position.
    p.push_block(&block(480 + RING_FRAMES + 10, 96));
    let before = sink.datagrams.len();
    core.pump(&mut c, &mut sink, false);
    let hs: Vec<Header> = headers(&sink).split_off(before);
    // 4704 frames before the gap = 98 datagrams of 48, then 2 of 48.
    assert_eq!(hs.len(), 100);
    assert_eq!(hs[97].frame_index, 480 + 4704 - 48);
    assert_eq!(hs[98].frame_index, 480 + 4704 + 10);
    assert_eq!(
        first_sample(&sink.datagrams[before + 98]),
        (480 + RING_FRAMES + 10) as f32
    );
    assert_eq!(stats.snapshot().gaps_skipped, 1);
}

#[test]
fn gap_before_the_first_datagram_is_ignored() {
    let (mut p, mut c, stats) = ring();
    let mut core = core(&stats);
    let mut sink = VecSink::default();
    p.push_block(&block(0, RING_FRAMES));
    p.push_block(&block(RING_FRAMES, 9000));
    let mut tmp = vec![0.0f32; RING_FRAMES * 2];
    let _ = c.pop_frames(&mut tmp);
    p.push_block(&block(20_000, 480));
    core.pump(&mut c, &mut sink, false);
    let hs = headers(&sink);
    assert_eq!(hs[0].flags, 0);
    assert_contiguous(&hs, 0, 0);
    let s = stats.snapshot();
    assert_eq!((s.gaps_skipped, s.stream_resets), (0, 0));
}

#[test]
fn clean_stop_sets_eos_on_the_last_datagram() {
    let (mut p, mut c, stats) = ring();
    let mut core = core(&stats);
    let mut sink = VecSink::default();
    p.push_block(&block(0, 480));
    core.pump(&mut c, &mut sink, false);
    p.push_block(&block(480, 200));
    core.pump(&mut c, &mut sink, true);
    let hs = headers(&sink);
    assert_contiguous(&hs, 0, 0);
    let (last, rest) = hs.split_last().expect("datagrams");
    assert_eq!(last.flags, FLAG_END_OF_STREAM);
    assert!(rest.iter().all(|h| h.flags == 0));
    assert_eq!(
        hs.iter().map(|h| usize::from(h.frame_count)).sum::<usize>(),
        680
    );
}

#[test]
fn clean_stop_with_empty_ring_sends_the_eos_marker_three_times() {
    let (mut p, mut c, stats) = ring();
    let mut core = core(&stats);
    let mut sink = VecSink::default();
    p.push_block(&block(0, 480));
    core.pump(&mut c, &mut sink, false);
    core.pump(&mut c, &mut sink, true);
    assert_eq!(sink.datagrams.len(), 13);
    let markers = &sink.datagrams[10..];
    assert!(markers.iter().all(|m| m == &markers[0]), "identical bytes");
    let (h, payload) = decode(&markers[0]).expect("marker");
    assert_eq!(h.flags, FLAG_END_OF_STREAM);
    assert_eq!(h.seq, 10);
    assert_eq!(h.frame_index, 480);
    assert_eq!(h.frame_count, 1);
    assert!(payload_samples(payload).all(|s| s == 0.0));
    assert_eq!(core.next_seq(), 11);
}

#[test]
fn clean_stop_before_any_datagram_sends_nothing() {
    let (_p, mut c, stats) = ring();
    let mut core = core(&stats);
    let mut sink = VecSink::default();
    core.pump(&mut c, &mut sink, true);
    assert!(sink.datagrams.is_empty());
}

#[test]
fn session_start_discards_stale_ring_content() {
    let (mut p, mut c, stats) = ring();
    let mut core = core(&stats);
    let mut sink = VecSink::default();
    p.push_block(&block(0, RING_FRAMES));
    p.push_block(&block(RING_FRAMES, 500)); // lost; gap pending
    assert_eq!(core.discard_stale(&mut c), RING_FRAMES as u64);
    p.push_block(&block(7000, 480)); // publishes the stale gap
    core.pump(&mut c, &mut sink, false);
    let hs = headers(&sink);
    assert_contiguous(&hs, 0, 0);
    assert!(hs.iter().all(|h| h.flags == 0));
    assert_eq!(first_sample(&sink.datagrams[0]), 7000.0);
}

#[test]
fn send_errors_are_counted_and_never_fatal() {
    struct Flaky(usize, usize);
    impl DatagramSink for Flaky {
        fn send(&mut self, _d: &[u8]) -> io::Result<()> {
            self.0 += 1;
            if self.0.is_multiple_of(2) {
                // What Windows reports after an ICMP port unreachable.
                Err(io::Error::from(io::ErrorKind::ConnectionReset))
            } else {
                self.1 += 1;
                Ok(())
            }
        }
    }
    let (mut p, mut c, stats) = ring();
    let mut core = core(&stats);
    let mut sink = Flaky(0, 0);
    for k in 0..3 {
        p.push_block(&block(k * 480, 480));
        core.pump(&mut c, &mut sink, false);
    }
    let s = stats.snapshot();
    assert_eq!(sink.0, 30, "every datagram was attempted");
    assert_eq!((s.datagrams_sent, s.send_errors), (15, 15));
    assert_eq!(core.next_seq(), 30, "failed datagrams still consume seq");
}

#[test]
fn sender_pump_does_not_allocate() {
    struct Discard(usize);
    impl DatagramSink for Discard {
        fn send(&mut self, d: &[u8]) -> io::Result<()> {
            self.0 += d.len();
            Ok(())
        }
    }
    let (mut p, mut c, stats) = ring();
    let mut core = core(&stats);
    let mut sink = Discard(0);
    p.push_block(&block(0, 480));
    assert_no_alloc(|| core.pump(&mut c, &mut sink, false));
    // With a skip-gap and a reset-gap in the drained block.
    p.push_block(&block(0, RING_FRAMES));
    p.push_block(&block(0, 100));
    p.push_block(&block(0, 1));
    assert_no_alloc(|| core.pump(&mut c, &mut sink, false));
    p.push_block(&block(0, RING_FRAMES));
    p.push_block(&block(0, 3000));
    assert_no_alloc(|| core.pump(&mut c, &mut sink, false));
    p.push_block(&block(0, 480));
    assert_no_alloc(|| core.pump(&mut c, &mut sink, false));
    assert_no_alloc(|| core.pump(&mut c, &mut sink, true));
    assert!(sink.0 > 0);
    let s = stats.snapshot();
    assert_eq!((s.gaps_skipped, s.stream_resets), (1, 1));

    // Story fc1f21: a sender at a nonzero epoch and starting seq, and the
    // capture-lost ending.
    let mut core = SenderCore::new(
        StreamParams {
            stream_epoch: 7,
            first_seq: 0xFFFF_FFF0,
            ..params()
        },
        RING_FRAMES * usize::from(CH),
        Arc::clone(&stats),
    );
    p.push_block(&block(0, 480));
    assert_no_alloc(|| core.pump(&mut c, &mut sink, false));
    p.push_block(&block(0, 480));
    assert_no_alloc(|| core.end_capture_lost(&mut c, &mut sink));
    assert_eq!(core.next_seq(), 0xFFFF_FFF0_u32.wrapping_add(21));
}

// ---------------------------------------------------------------------------
// Backoff
// ---------------------------------------------------------------------------

fn ms(b: &mut Backoff, end: AttemptEnd) -> u64 {
    b.after(end).as_millis() as u64
}

#[test]
fn backoff_doubles_caps_and_resets_on_welcome() {
    let mut b = Backoff::new(500);
    let fails: Vec<u64> = (0..7).map(|_| ms(&mut b, AttemptEnd::Failed)).collect();
    assert_eq!(fails, [500, 1000, 2000, 4000, 5000, 5000, 5000]);
    assert_eq!(ms(&mut b, AttemptEnd::SessionEnded), 500);
    assert_eq!(ms(&mut b, AttemptEnd::Failed), 500);
    assert_eq!(ms(&mut b, AttemptEnd::Failed), 1000);
    let mut b = Backoff::new(100);
    let fails: Vec<u64> = (0..7).map(|_| ms(&mut b, AttemptEnd::Failed)).collect();
    assert_eq!(fails, [100, 200, 400, 800, 1600, 3200, 5000]);
    let mut b = Backoff::new(5000);
    assert_eq!(ms(&mut b, AttemptEnd::Failed), 5000);
    assert_eq!(ms(&mut b, AttemptEnd::Failed), 5000);
}

#[test]
fn backoff_after_version_mismatch_waits_at_the_cap() {
    let mut b = Backoff::new(100);
    assert_eq!(
        ms(&mut b, AttemptEnd::VersionMismatch),
        u64::from(BACKOFF_CAP_MS)
    );
    assert_eq!(ms(&mut b, AttemptEnd::VersionMismatch), 5000);
    assert_eq!(ms(&mut b, AttemptEnd::Failed), 5000);
    assert_eq!(ms(&mut b, AttemptEnd::SessionEnded), 100);
}

// ---------------------------------------------------------------------------
// Fake server
// ---------------------------------------------------------------------------

const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;

/// Session ids of this test binary's fake servers: `SID_BASE + n`, with a
/// distinct `n` per server.
const SID_BASE: u32 = 0xABCD_0000;
static NEXT_SERVER: AtomicU32 = AtomicU32::new(1);

/// A UDP port no test socket can be given: it is below the ephemeral range
/// of every CI OS, so the OS never assigns it to a `bind` to port 0 (which
/// is how every socket in these tests is bound).
const CLOSED_UDP_PORT: u16 = 1;

/// TCP listener plus a UDP socket read continuously by a collector thread
/// (about 1000 datagrams/s would overflow an unread socket buffer).
///
/// * Reads block **without** a socket timeout. On Windows a receive whose
///   `SO_RCVTIMEO` expires while data arrives can fail with
///   `WSA_IO_PENDING` (997) and lose that data, on TCP and UDP alike.
/// * Every server issues its own `session_id`, and the collector drops
///   datagrams that carry another server's id, so a reused port cannot
///   deliver one test's datagrams to another. Anything else is kept
///   (including malformed datagrams and unknown ids).
struct FakeServer {
    listener: TcpListener,
    udp_port: u16,
    session_id: u32,
    datagrams: Arc<Mutex<Vec<Vec<u8>>>>,
    done: Arc<AtomicBool>,
    collector: Option<thread::JoinHandle<()>>,
}

fn is_foreign(datagram: &[u8], session_id: u32) -> bool {
    decode(datagram)
        .is_ok_and(|(h, _)| h.session_id & 0xFFFF_0000 == SID_BASE && h.session_id != session_id)
}

impl FakeServer {
    fn new() -> Self {
        let listener = TcpListener::bind((LOCAL, 0)).expect("tcp bind");
        let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).expect("udp");
        let _ = s.set_recv_buffer_size(4 << 20);
        s.bind(&SockAddr::from(SocketAddrV4::new(LOCAL, 0)))
            .expect("udp bind");
        let udp: UdpSocket = s.into();
        let udp_port = udp.local_addr().expect("udp addr").port();
        let session_id = SID_BASE + NEXT_SERVER.fetch_add(1, Ordering::Relaxed);
        let datagrams = Arc::new(Mutex::new(Vec::new()));
        let done = Arc::new(AtomicBool::new(false));
        let (sink, stop) = (Arc::clone(&datagrams), Arc::clone(&done));
        let collector = thread::spawn(move || {
            let mut buf = [0u8; RECV_BUF_LEN];
            loop {
                let r = udp.recv(&mut buf);
                // `Drop` wakes the blocking receive with an empty datagram.
                if stop.load(Ordering::Acquire) {
                    return;
                }
                if let Ok(n) = r
                    && !is_foreign(&buf[..n], session_id)
                {
                    sink.lock().expect("lock").push(buf[..n].to_vec());
                }
            }
        });
        Self {
            listener,
            udp_port,
            session_id,
            datagrams,
            done,
            collector: Some(collector),
        }
    }

    fn addr(&self) -> SocketAddrV4 {
        match self.listener.local_addr().expect("addr") {
            std::net::SocketAddr::V4(a) => a,
            std::net::SocketAddr::V6(_) => unreachable!(),
        }
    }

    fn udp_port(&self) -> u16 {
        self.udp_port
    }

    /// Accepts the next connection within `timeout`.
    fn accept(&self, timeout: Duration) -> Option<FakeConn> {
        self.listener.set_nonblocking(true).expect("nonblocking");
        let t0 = Instant::now();
        while t0.elapsed() < timeout {
            match self.listener.accept() {
                Ok((s, _)) => {
                    s.set_nonblocking(false).expect("blocking");
                    return Some(FakeConn::new(s, self.session_id));
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(e) => panic!("accept: {e}"),
            }
        }
        None
    }

    /// Number of datagrams received so far.
    fn udp_count(&self) -> usize {
        self.datagrams.lock().expect("lock").len()
    }

    /// Every datagram received so far.
    fn udp_datagrams(&self) -> Vec<Vec<u8>> {
        self.datagrams.lock().expect("lock").clone()
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        let woken = UdpSocket::bind((LOCAL, 0))
            .and_then(|s| s.send_to(&[], (LOCAL, self.udp_port)))
            .is_ok();
        if let Some(h) = self.collector.take()
            && woken
        {
            let _ = h.join();
        }
    }
}

#[derive(Debug)]
enum Got {
    Msg(ControlMessage),
    Timeout,
    Eof,
    /// A read error, kept apart from a clean EOF so failures name it.
    Err(io::Error),
}

/// Server side of one control connection. A reader thread does blocking
/// reads (no socket timeout, see [`FakeServer`]) and forwards the bytes.
struct FakeConn {
    stream: TcpStream,
    session_id: u32,
    bytes: Receiver<io::Result<Vec<u8>>>,
    reader: Option<thread::JoinHandle<()>>,
    decoder: FrameDecoder,
    buf: Vec<u8>,
}

impl FakeConn {
    fn new(stream: TcpStream, session_id: u32) -> Self {
        let mut read_half = stream.try_clone().expect("clone");
        let (tx, bytes) = channel();
        let reader = thread::spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                let r = read_half.read(&mut buf).map(|n| buf[..n].to_vec());
                // An empty chunk is EOF; stop after it or after an error.
                let last = r.as_ref().map_or(true, Vec::is_empty);
                if tx.send(r).is_err() || last {
                    return;
                }
            }
        });
        Self {
            stream,
            session_id,
            bytes,
            reader: Some(reader),
            decoder: FrameDecoder::new(),
            buf: Vec::new(),
        }
    }

    fn recv(&mut self, timeout: Duration) -> Got {
        let deadline = Instant::now() + timeout;
        loop {
            let mut input = self.buf.as_slice();
            let r = self.decoder.decode(&mut input).expect("client frame valid");
            let used = self.buf.len() - input.len();
            self.buf.drain(..used);
            if let Some(m) = r {
                return Got::Msg(m);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            match self.bytes.recv_timeout(left) {
                Ok(Ok(b)) if b.is_empty() => return Got::Eof,
                Ok(Ok(b)) => self.buf = b,
                Ok(Err(e)) => return Got::Err(e),
                Err(RecvTimeoutError::Timeout) => return Got::Timeout,
                Err(RecvTimeoutError::Disconnected) => return Got::Eof,
            }
        }
    }

    fn msg(&mut self, timeout: Duration) -> ControlMessage {
        match self.recv(timeout) {
            Got::Msg(m) => m,
            other => panic!("expected a message, got {other:?}"),
        }
    }

    fn hello(&mut self) -> ClientHello {
        match self.msg(Duration::from_secs(3)) {
            ControlMessage::ClientHello(h) => h,
            other => panic!("expected client_hello, got {other:?}"),
        }
    }

    fn send(&mut self, m: &ControlMessage) {
        let f = encode_frame(m).expect("encode");
        self.stream.write_all(&f).expect("write");
    }

    fn send_raw_payload(&mut self, payload: &[u8]) {
        let len = u32::try_from(payload.len()).expect("len").to_be_bytes();
        self.stream.write_all(&len).expect("write");
        self.stream.write_all(payload).expect("write");
    }

    fn welcome(&mut self, udp_port: u16, heartbeat_ms: u32) {
        self.send(&ControlMessage::ServerWelcome(ServerWelcome {
            protocol_version: 1,
            client_id: 3,
            session_id: self.session_id,
            udp_port,
            server_sample_rate: 48_000,
            heartbeat_interval_ms: heartbeat_ms,
        }));
    }

    fn goodbye(&mut self, reason: GoodbyeReason) {
        self.send(&ControlMessage::Goodbye(Goodbye {
            reason,
            session_id: None,
            message: None,
        }));
    }

    /// Answers pings with pongs for `dur`; returns the pings and whatever
    /// non-ping message ended the wait early.
    fn serve_pings(&mut self, dur: Duration) -> (Vec<Ping>, Option<ControlMessage>) {
        self.serve_n_pings(usize::MAX, dur)
    }

    /// As [`Self::serve_pings`], but also stops after `n` pings.
    fn serve_n_pings(&mut self, n: usize, dur: Duration) -> (Vec<Ping>, Option<ControlMessage>) {
        let t0 = Instant::now();
        let mut seqs = Vec::new();
        while t0.elapsed() < dur && seqs.len() < n {
            match self.recv(Duration::from_millis(10)) {
                Got::Msg(ControlMessage::Ping(p)) => {
                    self.send(&ControlMessage::Pong(Pong {
                        seq: p.seq,
                        client_monotonic_us: p.client_monotonic_us,
                    }));
                    seqs.push(p);
                }
                Got::Msg(other) => return (seqs, Some(other)),
                Got::Timeout => {}
                closed @ (Got::Eof | Got::Err(_)) => {
                    eprintln!("fake server: connection ended: {closed:?}");
                    break;
                }
            }
        }
        (seqs, None)
    }
}

impl Drop for FakeConn {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
        if let Some(h) = self.reader.take() {
            let _ = h.join();
        }
    }
}

fn mock_capture() -> Box<MockCapture> {
    Box::new(
        MockCapture::new(&MockCaptureParams::default(), &Pacing::WallClock).expect("mock capture"),
    )
}

fn start_client(server: &FakeServer, backoff_ms: u32) -> Client {
    let params = ClientParams {
        bind_ip: LOCAL,
        server: server.addr(),
        name: "win-c".to_owned(),
        packet_duration_ms: 1,
        reconnect_backoff_ms: backoff_ms,
        dscp_ef: false,
        client_uuid: None,
    };
    Client::start(params, mock_capture()).expect("client start")
}

/// Asserts the mean ping spacing is 95 % to 130 % of `interval_ms`, from
/// the pings' own client timestamps (client clock, so delays on the test
/// side do not matter).
///
/// Only the mean is checked: the client pings on a fixed-rate schedule, so
/// a ping that is late by a loop tick or two (2 ms each, more on a loaded
/// host) shortens the next gap by as much. Single gaps are therefore not
/// robust; they are printed.
fn assert_mean_cadence(pings: &[Ping], interval_ms: u64) {
    let us: Vec<u64> = pings.iter().map(|p| p.client_monotonic_us).collect();
    assert!(us.len() >= 2, "need two pings");
    let mean = (us[us.len() - 1] - us[0]) / (us.len() as u64 - 1);
    let gaps: Vec<u64> = us.windows(2).map(|w| w[1] - w[0]).collect();
    eprintln!("ping spacing: mean {mean} us, gaps {gaps:?} (interval {interval_ms} ms)");
    assert!(
        (interval_ms * 950..=interval_ms * 1300).contains(&mean),
        "mean ping spacing {mean} us, interval {interval_ms} ms: {us:?}"
    );
}

fn seqs(pings: &[Ping]) -> Vec<u32> {
    pings.iter().map(|p| p.seq).collect()
}

fn expect_goodbye(m: Option<ControlMessage>) -> Goodbye {
    match m {
        Some(ControlMessage::Goodbye(g)) => g,
        other => panic!("expected goodbye, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Session against the fake server
// ---------------------------------------------------------------------------

#[test]
fn session_hello_welcome_ping_stream_and_clean_stop() {
    let server = FakeServer::new();
    let client = start_client(&server, 100);
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let hello = conn.hello();
    assert_eq!(hello.protocol_version, 1);
    assert_eq!(hello.client_uuid, client.client_uuid());
    assert_eq!(hello.client_name, "win-c");
    assert_eq!(hello.sample_rate, 48_000);
    assert_eq!(hello.channels, 2);
    assert_eq!(hello.sample_format, "f32le");
    assert_eq!(hello.packet_duration_ms, 1);
    assert_eq!(hello.capture_block_frames, 480, "mock block_frames");
    let uuid = hello.client_uuid.as_bytes();
    assert_eq!((uuid.len(), uuid[14]), (36, b'4'));

    // Nothing, neither TCP nor UDP, before the welcome.
    assert!(matches!(
        conn.recv(Duration::from_millis(300)),
        Got::Timeout
    ));
    assert!(server.udp_datagrams().is_empty());

    // 500 ms interval: the 1.5 s loss window is out of reach of scheduling
    // stalls.
    conn.welcome(server.udp_port(), 500);
    let (pings, other) = conn.serve_n_pings(5, Duration::from_secs(10));
    assert!(other.is_none(), "{other:?}");
    assert_eq!(seqs(&pings), [0, 1, 2, 3, 4], "seq increments from 0");
    // The first ping goes out at the welcome, then one every 500 ms.
    assert_mean_cadence(&pings, 500);

    // Clean stop: the session thread finishes the sender (EOS), then sends
    // goodbye shutdown; the stop blocks until we close after the goodbye.
    // `Client` is not `Send` (capture streams need not be), so the server
    // side runs on a helper thread while this thread stops the client.
    let server_side = thread::spawn(move || {
        let (_, end) = conn.serve_pings(Duration::from_secs(3));
        end // dropping `conn` here ends the client's goodbye linger
    });
    let stats = client.stats();
    client.stop().expect("stop");
    let bye = expect_goodbye(server_side.join().expect("server side"));
    assert_eq!(bye.reason, GoodbyeReason::Shutdown);
    assert_eq!(bye.session_id, Some(server.session_id));
    // The sender was joined (EOS sent) before the goodbye went out.
    thread::sleep(Duration::from_millis(100));
    let datagrams = server.udp_datagrams();
    assert!(stats.sessions == 1 && stats.pongs >= 3, "{stats:?}");

    assert!(datagrams.len() > 20, "{} datagrams", datagrams.len());
    let hs: Vec<Header> = datagrams
        .iter()
        .map(|d| decode(d).expect("valid").0)
        .collect();
    assert!(
        hs.iter()
            .all(|h| h.session_id == server.session_id && h.client_id == 3)
    );
    // Strip a trailing EOS marker run (3 identical copies), if any.
    let mut body = hs.as_slice();
    if body.len() >= 3 && body[body.len() - 1] == body[body.len() - 3] {
        body = &body[..body.len() - 2];
    }
    assert_contiguous(body, 0, 0);
    let (last, rest) = body.split_last().expect("datagrams");
    assert_eq!(last.flags, FLAG_END_OF_STREAM, "EOS on the last datagram");
    assert!(rest.iter().all(|h| h.flags == 0));
}

#[test]
fn heartbeat_loss_disconnects_and_reconnects_with_the_same_uuid() {
    let server = FakeServer::new();
    let client = start_client(&server, 100);
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let uuid = conn.hello().client_uuid;
    // Taken before the welcome, so a stall here cannot shorten `after`.
    let t0 = Instant::now();
    conn.welcome(server.udp_port(), 100);
    // Never answer pings. The overall deadline bounds a client that never
    // times out.
    let deadline = t0 + Duration::from_secs(5);
    let mut pings = Vec::new();
    let bye = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "no goodbye timeout: {:?}", seqs(&pings));
        match conn.msg(left) {
            ControlMessage::Ping(p) => pings.push(p),
            ControlMessage::Goodbye(g) => break g,
            other => panic!("unexpected {other:?}"),
        }
    };
    let after = t0.elapsed();
    assert_eq!(bye.reason, GoodbyeReason::Timeout);
    assert_eq!(bye.session_id, Some(server.session_id));
    // Pings go out at 0, 100 and 200 ms; at 300 ms the loss check runs
    // before the next ping would, so at most 3 pings precede the goodbye.
    assert!(
        (1..=3).contains(&pings.len()),
        "pings before goodbye timeout: {:?}",
        seqs(&pings)
    );
    assert!(
        after >= Duration::from_millis(290),
        "3 x 100 ms without pong, took {after:?}"
    );
    drop(conn);
    // Backoff was reset by the welcome: reconnect after about 100 ms.
    let t1 = Instant::now();
    let mut conn = server.accept(Duration::from_secs(3)).expect("reconnect");
    assert!(
        t1.elapsed() < Duration::from_millis(1500),
        "{:?}",
        t1.elapsed()
    );
    assert_eq!(conn.hello().client_uuid, uuid, "same per-process UUID");
    drop(conn);
    let s = client.stats();
    assert_eq!(s.sessions, 1);
    assert!(s.connect_attempts >= 2);
    client.stop().expect("stop");
}

#[test]
fn welcome_timeout_is_2_s() {
    let server = FakeServer::new();
    // Taken before the client starts, so the lower bound cannot be
    // shortened by a stall of this thread.
    let t0 = Instant::now();
    let client = start_client(&server, 100);
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let _ = conn.hello();
    // Before the welcome the client sends nothing, not even a goodbye: it
    // just closes.
    match conn.recv(Duration::from_secs(10)) {
        Got::Eof => {}
        other => panic!("expected a silent close, got {other:?}"),
    }
    let after = t0.elapsed();
    assert!(
        after >= Duration::from_millis(1990) && after < Duration::from_millis(4500),
        "{after:?}"
    );
    drop(conn);
    assert_eq!(client.stats().sessions, 0);
    client.stop().expect("stop");
}

#[test]
fn backoff_doubles_between_refused_attempts_and_resets_on_welcome() {
    let server = FakeServer::new();
    let client = start_client(&server, 100);
    // Each wait is measured from just before the server ends the attempt to
    // the next accept. That can only overestimate the client's wait, so
    // the lower bounds hold under load.
    let mut ended = Instant::now();
    let mut waits = Vec::new();
    let mut next = |ended: Instant| {
        let mut c = server.accept(Duration::from_secs(10)).expect("attempt");
        waits.push(ended.elapsed().as_millis());
        let _ = c.hello();
        c
    };
    // Five refusals: server_full right after the hello.
    for _ in 0..5 {
        let mut c = next(ended);
        ended = Instant::now();
        c.goodbye(GoodbyeReason::ServerFull);
    }
    // Sixth: welcome, then end the session at once.
    let mut c = next(ended);
    c.welcome(server.udp_port(), 10_000);
    let _ = c.msg(Duration::from_secs(5)); // first ping
    ended = Instant::now();
    c.goodbye(GoodbyeReason::Replaced);
    let mut c = next(ended);
    ended = Instant::now();
    c.goodbye(GoodbyeReason::ServerFull);
    drop(next(ended));

    // waits[0] is the first connect, then 100..1600 after the refusals.
    for (w, e) in waits[1..=5].iter().zip([100u128, 200, 400, 800, 1600]) {
        assert!(*w >= e, "waits {waits:?}");
    }
    // Reset by the welcome: 100 ms after the session and after the first
    // failure. Without the reset these would be at least 3200 ms.
    for w in &waits[6..=7] {
        assert!((100..3000).contains(w), "waits {waits:?}");
    }
    // Stop during a backoff wait is prompt.
    let t0 = Instant::now();
    client.stop().expect("stop");
    assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
}

#[test]
fn version_mismatch_in_welcome_gets_goodbye_and_cap_backoff() {
    let server = FakeServer::new();
    let client = start_client(&server, 100);
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let _ = conn.hello();
    conn.send_raw_payload(br#"{"type":"server_welcome","protocol_version":2}"#);
    let bye = match conn.msg(Duration::from_secs(2)) {
        ControlMessage::Goodbye(g) => g,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(bye.reason, GoodbyeReason::VersionMismatch);
    drop(conn);
    // The next attempt waits the 5000 ms cap, not 100 ms.
    assert!(server.accept(Duration::from_millis(1500)).is_none());
    client.stop().expect("stop");
}

#[test]
fn bad_version_in_a_hello_from_the_server_is_an_ordinary_failure() {
    // Only a `server_welcome` version error is a mismatch (SPEC §4.A.2);
    // any other first frame is a protocol_error (§4.A.5 client step 2).
    let server = FakeServer::new();
    let client = start_client(&server, 100);
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let _ = conn.hello();
    conn.send_raw_payload(br#"{"type":"client_hello","protocol_version":2}"#);
    let bye = match conn.msg(Duration::from_secs(2)) {
        ControlMessage::Goodbye(g) => g,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(bye.reason, GoodbyeReason::ProtocolError);
    drop(conn);
    // A failed attempt: the next one follows the 100 ms backoff, not the
    // 5000 ms version-mismatch cap.
    assert!(server.accept(Duration::from_millis(1500)).is_some());
    client.stop().expect("stop");
}

#[test]
fn udp_send_errors_never_end_the_session() {
    let server = FakeServer::new();
    // A port with no listener that no other test can be given. (Windows
    // may or may not report the ICMP unreachable as a send error; counting
    // is checked in `send_errors_are_counted_and_never_fatal`.)
    let client = start_client(&server, 100);
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let _ = conn.hello();
    conn.welcome(CLOSED_UDP_PORT, 500);
    let (pings, other) = conn.serve_n_pings(3, Duration::from_secs(10));
    assert!(other.is_none(), "session ended: {other:?}");
    assert_eq!(pings.len(), 3, "{:?}", seqs(&pings));
    let s = client.stats();
    assert!(s.datagrams_sent + s.send_errors > 20, "{s:?}");
    assert_eq!(s.sessions, 1);
    let server_side = thread::spawn(move || conn.serve_pings(Duration::from_secs(3)).1);
    client.stop().expect("stop");
    let end = server_side.join().expect("server side");
    assert_eq!(expect_goodbye(end).reason, GoodbyeReason::Shutdown);
}

#[test]
fn bad_version_in_session_is_a_protocol_error() {
    // Only the awaited welcome's version is a mismatch (SPEC §4.A.2); in a
    // session either versioned message is a protocol_error, as on the
    // server.
    for payload in [
        &br#"{"type":"server_welcome","protocol_version":2}"#[..],
        &br#"{"type":"client_hello","protocol_version":2}"#[..],
    ] {
        let server = FakeServer::new();
        let client = start_client(&server, 100);
        let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
        let _ = conn.hello();
        conn.welcome(server.udp_port(), 1000);
        let (pings, other) = conn.serve_n_pings(1, Duration::from_secs(5));
        assert!(other.is_none() && pings.len() == 1, "session not up");
        conn.send_raw_payload(payload);
        let (_, end) = conn.serve_pings(Duration::from_secs(2));
        let bye = expect_goodbye(end);
        assert_eq!(bye.reason, GoodbyeReason::ProtocolError);
        drop(conn);
        client.stop().expect("stop");
    }
}

#[test]
fn server_goodbye_in_session_triggers_reconnect() {
    let server = FakeServer::new();
    let client = start_client(&server, 100);
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let _ = conn.hello();
    conn.welcome(server.udp_port(), 1000);
    let _ = conn.serve_pings(Duration::from_millis(200));
    conn.goodbye(GoodbyeReason::Replaced);
    // The client closes without a goodbye of its own.
    let t0 = Instant::now();
    loop {
        match conn.recv(Duration::from_millis(50)) {
            Got::Eof => break,
            Got::Msg(ControlMessage::Ping(_)) | Got::Timeout => {}
            // Closing with unread pongs may surface as a reset.
            Got::Err(e) if e.kind() == io::ErrorKind::ConnectionReset => break,
            other => panic!("unexpected {other:?}"),
        }
        assert!(t0.elapsed() < Duration::from_secs(2), "no close");
    }
    drop(conn);
    let mut conn = server.accept(Duration::from_secs(3)).expect("reconnect");
    let _ = conn.hello();
    drop(conn);
    client.stop().expect("stop");
}

#[test]
fn sender_is_woken_by_capture_not_by_its_safety_timeout() {
    let server = FakeServer::new();
    let params = ClientParams {
        bind_ip: LOCAL,
        server: server.addr(),
        name: "win-c".to_owned(),
        packet_duration_ms: 1,
        reconnect_backoff_ms: 100,
        dscp_ef: false,
        client_uuid: None,
    };
    // A 60 s safety park: audio flows only if the capture callback unparks
    // the sender. 1000 datagrams are 1 s of audio, 10 times what one drain
    // of the 100 ms ring can yield, so one lucky pump cannot reach it.
    let client = Client::start_with_park(params, mock_capture(), Duration::from_secs(60))
        .expect("client start");
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let _ = conn.hello();
    // 10 s heartbeat: a starved ping thread cannot end the session, so a
    // failure here means the sender was not woken.
    conn.welcome(server.udp_port(), 10_000);
    let server_side = thread::spawn(move || conn.serve_pings(Duration::from_secs(30)).1);
    // Wait for the count instead of sampling a fixed window, which a
    // starved thread under load can miss entirely.
    let deadline = Instant::now() + Duration::from_secs(20);
    while server.udp_count() < 1000 {
        assert!(
            Instant::now() < deadline,
            "{} datagrams in 20 s (sender not woken by capture?): {:?}",
            server.udp_count(),
            client.stats()
        );
        thread::sleep(Duration::from_millis(20));
    }
    client.stop().expect("stop");
    let end = server_side.join().expect("server side");
    assert_eq!(expect_goodbye(end).reason, GoodbyeReason::Shutdown);
}

#[test]
fn welcome_with_udp_port_0_is_a_protocol_error() {
    let server = FakeServer::new();
    let client = start_client(&server, 100);
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let _ = conn.hello();
    conn.welcome(0, 100);
    let bye = match conn.msg(Duration::from_secs(2)) {
        ControlMessage::Goodbye(g) => g,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(bye.reason, GoodbyeReason::ProtocolError);
    assert_eq!(bye.session_id, None);
    drop(conn);
    assert_eq!(client.stats().sessions, 0);
    assert!(server.udp_datagrams().is_empty());
    client.stop().expect("stop");
}

// ---------------------------------------------------------------------------
// CLI role: capture backend selection and capture faults (story 534d97)
// ---------------------------------------------------------------------------

#[test]
fn capture_mode_selects_the_backend_per_os() {
    use super::{Backend, capture_backend};
    use crate::config::CaptureMode;
    assert_eq!(capture_backend(CaptureMode::Mock), Backend::Mock);
    if cfg!(windows) {
        assert_eq!(capture_backend(CaptureMode::Loopback), Backend::Loopback);
        assert_eq!(capture_backend(CaptureMode::Auto), Backend::Loopback);
    } else {
        assert_eq!(
            capture_backend(CaptureMode::Loopback),
            Backend::Missing("loopback")
        );
        assert_eq!(capture_backend(CaptureMode::Auto), Backend::Missing("auto"));
    }
    assert_eq!(
        capture_backend(CaptureMode::ProcessTap),
        Backend::Missing("process_tap")
    );
    assert_eq!(
        capture_backend(CaptureMode::PipewireSink),
        Backend::Missing("pipewire_sink")
    );
}

/// Story 1655a2 R3: the sender's priority outcome reaches the stats in
/// every session, not only the first.
#[test]
fn sender_priority_is_reported() {
    use lanmixer_audio::thread_priority::Priority;

    fn check(p: Option<Priority>) {
        let p = p.expect("the sender reported its priority");
        if cfg!(windows) {
            // CI runners may have no MMCSS service (Gate 1 decision D3).
            assert!(
                matches!(p, Priority::Elevated | Priority::Failed(_)),
                "{p:?}"
            );
        } else {
            assert_eq!(p, Priority::Unsupported);
        }
    }

    fn wait_reported(client: &Client, sessions: u64) -> Option<Priority> {
        let t = Instant::now();
        loop {
            let s = client.stats();
            if s.sessions >= sessions && s.sender_priority.is_some() {
                return s.sender_priority;
            }
            assert!(t.elapsed() < Duration::from_secs(3), "no report: {s:?}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    let server = FakeServer::new();
    let client = start_client(&server, 100);
    assert_eq!(client.stats().sender_priority, None);
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let _ = conn.hello();
    conn.welcome(server.udp_port(), 1000);
    check(wait_reported(&client, 1));
    conn.goodbye(GoodbyeReason::Replaced);
    drop(conn);

    let mut conn = server.accept(Duration::from_secs(3)).expect("reconnect");
    let _ = conn.hello();
    // Clear the first session's report: the second must write its own.
    client.stats.sender_priority.store(0, Ordering::Relaxed);
    conn.welcome(server.udp_port(), 1000);
    check(wait_reported(&client, 2));
    assert_eq!(client.stats().sessions, 2);
    drop(conn);
    client.stop().expect("stop");
}

/// Story a567ca: `start_capture` copies the mock capture driver's priority
/// outcome into the stats; a capture without `elevate` leaves none.
#[test]
fn capture_priority_is_reported() {
    use lanmixer_audio::thread_priority::Priority;

    use super::supervisor::start_capture;

    fn started(elevate: bool) -> Option<Priority> {
        let stats = Arc::new(ClientStats::default());
        assert_eq!(stats.snapshot().capture_priority, None);
        let mut capture = MockCapture::new(
            &MockCaptureParams {
                elevate,
                ..MockCaptureParams::default()
            },
            &Pacing::WallClock,
        )
        .expect("mock capture");
        let _link = start_capture(&mut capture, 2, &stats).expect("start");
        let seen = stats.snapshot().capture_priority;
        capture.stop().expect("stop");
        seen
    }

    let p = started(true).expect("the driver reported its priority");
    if cfg!(windows) {
        // CI runners may have no MMCSS service (1655a2 Gate 1 decision D3).
        assert!(
            matches!(p, Priority::Elevated | Priority::Failed(_)),
            "{p:?}"
        );
    } else {
        assert_eq!(p, Priority::Unsupported);
    }
    assert_eq!(started(false), None);
}

// ---------------------------------------------------------------------------
// Capture re-init and format_update (story fc1f21)
// ---------------------------------------------------------------------------

use std::collections::VecDeque;
use std::sync::atomic::AtomicUsize;

use lanmixer_audio::{AudioCapture, AudioError, CaptureCallback, DeviceInfo};
use lanmixer_protocol::control::FormatUpdate;

use super::supervisor::{CaptureOpener, RetryTiming};

/// One step of a [`Script`]: what the next opener call returns.
#[derive(Clone, Copy)]
enum Step {
    /// A capture at this rate, channel count and block size.
    Open(u32, u16, u32),
    /// `AudioError::UnsupportedFormat`.
    Unsupported,
    /// `AudioError::DeviceNotFound`.
    NotFound,
    /// `AudioError::Os` (a device that is not back yet).
    OsError,
    /// A capture whose `start` fails.
    StartFails,
    /// A capture that never reports a fault but whose `stop` fails (a
    /// fault that raced a requested stop).
    StopFails,
    /// A 48 kHz stereo capture (480-frame blocks) on the endpoint with this
    /// ID (story 95f520).
    OpenOn(&'static str),
    /// `AudioError::Os` after 150 ms (a slow failing open).
    SlowOsError,
}

/// A scripted opener: the steps in order (the last one repeats), the time
/// of every call, and a fault counter: capture `i` (the i-th one opened,
/// from 0) is faulted once `faults > i`.
struct Script {
    steps: Mutex<VecDeque<Step>>,
    calls: Mutex<Vec<Instant>>,
    opened: AtomicUsize,
    faults: Arc<AtomicUsize>,
}

impl Script {
    fn new(steps: &[Step]) -> Arc<Self> {
        Arc::new(Self {
            steps: Mutex::new(steps.iter().copied().collect()),
            calls: Mutex::new(Vec::new()),
            opened: AtomicUsize::new(0),
            faults: Arc::new(AtomicUsize::new(0)),
        })
    }

    fn opener(self: &Arc<Self>) -> CaptureOpener {
        let me = Arc::clone(self);
        Arc::new(move || me.open())
    }

    fn open(&self) -> Result<Box<dyn AudioCapture>, AudioError> {
        self.calls.lock().expect("lock").push(Instant::now());
        let step = {
            let mut steps = self.steps.lock().expect("lock");
            if steps.len() > 1 {
                steps.pop_front().expect("step")
            } else {
                *steps.front().expect("a step")
            }
        };
        let mut id = "script";
        let (rate, ch, block, fail_start, fail_stop) = match step {
            Step::Open(r, c, b) => (r, c, b, false, false),
            Step::StartFails => (FS, CH, 480, true, false),
            Step::StopFails => (FS, CH, 480, false, true),
            Step::OpenOn(on) => {
                id = on;
                (FS, CH, 480, false, false)
            }
            Step::SlowOsError => {
                thread::sleep(Duration::from_millis(150));
                return Err(AudioError::Os {
                    call: "IMMDevice::Activate",
                    code: 0x8889_0004_u32 as i32,
                    message: "AUDCLNT_E_DEVICE_INVALIDATED (slow)".to_owned(),
                });
            }
            Step::Unsupported => {
                return Err(AudioError::UnsupportedFormat(
                    "mix format: 16-bit PCM, 48000 Hz, 2 channels".to_owned(),
                ));
            }
            Step::NotFound => {
                return Err(AudioError::DeviceNotFound(
                    "no render endpoint matches \"Nope\"".to_owned(),
                ));
            }
            Step::OsError => {
                return Err(AudioError::Os {
                    call: "IMMDevice::Activate",
                    code: 0x8889_0004_u32 as i32,
                    message: "AUDCLNT_E_DEVICE_INVALIDATED".to_owned(),
                });
            }
        };
        let inner = MockCapture::new(
            &MockCaptureParams {
                sample_rate: rate,
                channels: ch,
                block_frames: block,
                ..MockCaptureParams::default()
            },
            &Pacing::WallClock,
        )?;
        let index = self.opened.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(ScriptCapture {
            inner,
            id,
            index,
            faults: Arc::clone(&self.faults),
            fail_start,
            fail_stop,
        }))
    }

    /// Faults the current capture.
    fn fault(&self) -> Instant {
        self.faults.fetch_add(1, Ordering::Relaxed);
        Instant::now()
    }

    fn calls(&self) -> Vec<Instant> {
        self.calls.lock().expect("lock").clone()
    }
}

/// A wall-clock mock capture that faults on its [`Script`]'s command, like
/// a WASAPI loopback whose device was invalidated.
struct ScriptCapture {
    inner: MockCapture,
    /// The endpoint ID ([`DeviceInfo::id`]), also its name.
    id: &'static str,
    index: usize,
    faults: Arc<AtomicUsize>,
    fail_start: bool,
    fail_stop: bool,
}

impl DeviceInfo for ScriptCapture {
    fn name(&self) -> &str {
        self.id
    }
    fn id(&self) -> &str {
        self.id
    }
    fn is_default(&self) -> bool {
        false
    }
}

impl AudioCapture for ScriptCapture {
    fn format(&self) -> lanmixer_audio::StreamFormat {
        self.inner.format()
    }
    fn period_frames(&self) -> u32 {
        self.inner.period_frames()
    }
    fn start(&mut self, callback: CaptureCallback) -> Result<(), AudioError> {
        if self.fail_start {
            drop(callback);
            return Err(AudioError::Os {
                call: "IAudioClient::Start",
                code: 0x8889_0004_u32 as i32,
                message: "AUDCLNT_E_DEVICE_INVALIDATED".to_owned(),
            });
        }
        self.inner.start(callback)
    }
    fn stop(&mut self) -> Result<(), AudioError> {
        self.inner.stop()?;
        if self.is_faulted() || self.fail_stop {
            return Err(AudioError::Os {
                call: "IAudioCaptureClient::GetNextPacketSize",
                code: 0x8889_0004_u32 as i32,
                message: "AUDCLNT_E_DEVICE_INVALIDATED".to_owned(),
            });
        }
        Ok(())
    }
    fn is_faulted(&self) -> bool {
        self.faults.load(Ordering::Relaxed) > self.index
    }
}

/// A fast schedule for tests that do not measure it: poll 10 ms, retries
/// after 100 ms and 300 ms.
const FAST: RetryTiming = RetryTiming {
    poll: Duration::from_millis(10),
    first_retry: Duration::from_millis(100),
    retry: Duration::from_millis(300),
};

fn client_params(server: &FakeServer, backoff_ms: u32) -> ClientParams {
    ClientParams {
        bind_ip: LOCAL,
        server: server.addr(),
        name: "win-c".to_owned(),
        packet_duration_ms: 1,
        reconnect_backoff_ms: backoff_ms,
        dscp_ef: false,
        client_uuid: None,
    }
}

fn start_supervised(server: &FakeServer, script: &Arc<Script>, timing: RetryTiming) -> Client {
    Client::start_supervised_with(
        client_params(server, 100),
        script.opener(),
        timing,
        super::sender::SAFETY_PARK,
    )
    .expect("client start")
}

impl FakeConn {
    /// Answers pings for `dur`; returns the pings and every other message
    /// in order, with the UDP datagram count when it was read.
    fn serve_collect(
        &mut self,
        dur: Duration,
        server: &FakeServer,
    ) -> (Vec<Ping>, Vec<(ControlMessage, usize)>) {
        let t0 = Instant::now();
        let (mut pings, mut other) = (Vec::new(), Vec::new());
        while t0.elapsed() < dur {
            match self.recv(Duration::from_millis(10)) {
                Got::Msg(ControlMessage::Ping(p)) => {
                    self.send(&ControlMessage::Pong(Pong {
                        seq: p.seq,
                        client_monotonic_us: p.client_monotonic_us,
                    }));
                    pings.push(p);
                }
                Got::Msg(m) => other.push((m, server.udp_count())),
                Got::Timeout => {}
                closed @ (Got::Eof | Got::Err(_)) => {
                    panic!("fake server: connection ended: {closed:?}");
                }
            }
        }
        (pings, other)
    }
}

/// Waits until `f` holds (polling every 5 ms) or panics after `limit`.
fn wait_until(limit: Duration, what: &str, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < limit, "{what}: not within {limit:?}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn decoded(server: &FakeServer) -> Vec<(Header, Vec<u8>)> {
    server
        .udp_datagrams()
        .into_iter()
        .map(|d| (decode(&d).expect("valid").0, d))
        .collect()
}

/// Checks the capture-lost ending at the end of `old` (one epoch's
/// datagrams, in order): seq and frame_index contiguous throughout (the
/// marker's 3 copies share one seq), the last 3 are byte-identical
/// one-frame zero markers with `END_OF_STREAM`, and every datagram before
/// them has no flag except, if frames remained in the ring, the one right
/// before the marker, which carries `END_OF_STREAM`. Returns the marker's
/// seq.
fn assert_capture_lost_ending(old: &[(Header, Vec<u8>)]) -> u32 {
    assert!(old.len() > 13, "{} old-epoch datagrams", old.len());
    let (body, markers) = old.split_at(old.len() - 3);
    assert!(
        markers.iter().all(|(_, d)| *d == markers[0].1),
        "3 byte-identical marker copies"
    );
    let (m, payload) = decode(&markers[0].1).expect("marker");
    assert_eq!((m.flags, m.frame_count), (FLAG_END_OF_STREAM, 1));
    assert!(payload_samples(payload).all(|s| s == 0.0));
    let hs: Vec<Header> = body.iter().map(|(h, _)| *h).collect();
    assert_contiguous(&hs, hs[0].seq, hs[0].frame_index);
    let last = hs.last().expect("frames before the marker");
    assert_eq!(m.seq, last.seq.wrapping_add(1), "marker seq");
    assert_eq!(
        m.frame_index,
        last.frame_index.wrapping_add(u32::from(last.frame_count)),
        "the marker continues the timeline"
    );
    let (eos_on_last, rest) = (last.flags, &hs[..hs.len() - 1]);
    assert!(eos_on_last == 0 || eos_on_last == FLAG_END_OF_STREAM);
    assert!(rest.iter().all(|h| h.flags == 0), "no other flag");
    eprintln!(
        "capture-lost ending: {} datagrams, frames with END_OF_STREAM before the marker: {}",
        old.len(),
        eos_on_last == FLAG_END_OF_STREAM
    );
    m.seq
}

/// A fault while streaming: the timeline ends with the capture-lost
/// ending, the session stays up (pings, no goodbye) while the capture
/// cannot be re-opened.
#[test]
fn capture_fault_ends_the_timeline_and_keeps_the_session() {
    let server = FakeServer::new();
    let script = Script::new(&[Step::Open(FS, CH, 480), Step::OsError]);
    let client = start_supervised(&server, &script, FAST);
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let _ = conn.hello();
    conn.welcome(server.udp_port(), 200);
    let (_, other) = conn.serve_collect(Duration::from_millis(400), &server);
    assert!(other.is_empty(), "{other:?}");
    script.fault();
    // 1.2 s: 6 heartbeat intervals after the fault.
    let (pings, other) = conn.serve_collect(Duration::from_millis(1200), &server);
    assert!(other.is_empty(), "no goodbye, no format_update: {other:?}");
    assert!(pings.len() >= 5, "pings keep arriving: {}", pings.len());
    let all = decoded(&server);
    assert!(all.iter().all(|(h, _)| h.stream_epoch == 0));
    assert_capture_lost_ending(&all);
    let s = client.stats();
    eprintln!("{s:?}");
    assert_eq!(s.sessions, 1);
    assert_eq!((s.capture_faults, s.capture_reopens), (1, 0));
    assert!(s.capture_open_failures >= 2, "{s:?}");
    assert_eq!(s.format_updates, 0);
    let server_side = thread::spawn(move || conn.serve_pings(Duration::from_secs(3)).1);
    client.stop().expect("stop");
    assert_eq!(
        expect_goodbye(server_side.join().expect("server side")).reason,
        GoodbyeReason::Shutdown
    );
    // No datagram after the marker: the stop sent no second ending.
    assert_eq!(decoded(&server).len(), all.len());
}

/// Runs a re-init from 48 kHz stereo to `to` and checks the §4.B.5 order;
/// returns the new-epoch datagrams and the client's counters.
fn reinit_to(
    to: Step,
) -> (
    FormatUpdate,
    Vec<(Header, Vec<u8>)>,
    ClientStatsSnapshotAlias,
) {
    let server = FakeServer::new();
    let script = Script::new(&[Step::Open(FS, CH, 480), to]);
    let client = start_supervised(&server, &script, FAST);
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let hello = conn.hello();
    assert_eq!((hello.sample_rate, hello.channels), (FS, 2));
    conn.welcome(server.udp_port(), 200);
    let (_, other) = conn.serve_collect(Duration::from_millis(400), &server);
    assert!(other.is_empty(), "{other:?}");
    script.fault();
    let (_, other) = conn.serve_collect(Duration::from_millis(800), &server);
    let updates: Vec<&FormatUpdate> = other
        .iter()
        .map(|(m, _)| match m {
            ControlMessage::FormatUpdate(f) => f,
            m => panic!("unexpected {m:?}"),
        })
        .collect();
    assert_eq!(updates.len(), 1, "exactly one format_update");
    let update = updates[0].clone();
    assert_eq!(update.session_id, server.session_id);
    assert_eq!(update.stream_epoch, 1);
    let all = decoded(&server);
    let first_new = all
        .iter()
        .position(|(h, _)| h.stream_epoch == 1)
        .expect("new-epoch datagrams");
    let (old, new) = all.split_at(first_new);
    assert!(old.iter().all(|(h, _)| h.stream_epoch == 0));
    assert!(
        new.iter().all(|(h, _)| h.stream_epoch == 1),
        "no old-epoch datagram after the first new-epoch one"
    );
    let marker_seq = assert_capture_lost_ending(old);
    let hs: Vec<Header> = new.iter().map(|(h, _)| *h).collect();
    assert_eq!(hs[0].frame_index, 0, "a new timeline at 0");
    assert_contiguous(&hs, marker_seq.wrapping_add(1), 0);
    assert!(hs.iter().all(|h| h.flags == 0 && h.client_id == 3));
    assert!(new.len() > 100, "{} new-epoch datagrams", new.len());
    let s = client.stats();
    let server_side = thread::spawn(move || conn.serve_pings(Duration::from_secs(3)).1);
    client.stop().expect("stop");
    let _ = server_side.join();
    assert_eq!(s.sessions, 1);
    (update, new.to_vec(), s)
}

type ClientStatsSnapshotAlias = super::ClientStatsSnapshot;

#[test]
fn reinit_sends_format_update_then_new_epoch_datagrams() {
    let (update, new, s) = reinit_to(Step::Open(44_100, 2, 441));
    assert_eq!((update.sample_rate, update.channels), (44_100, 2));
    assert!(new.iter().all(|(h, _)| h.channels == 2));
    // 44.1 kHz at 1 ms: 441-frame blocks split 41 + 10 x 40.
    assert!(new.iter().all(|(h, _)| (40..=44).contains(&h.frame_count)));
    eprintln!("{s:?}");
    assert_eq!(
        (
            s.capture_faults,
            s.capture_reopens,
            s.capture_open_failures,
            s.format_updates
        ),
        (1, 1, 0, 1)
    );
}

#[test]
fn reinit_with_the_same_format_still_sends_format_update() {
    let (update, new, s) = reinit_to(Step::Open(FS, CH, 480));
    assert_eq!((update.sample_rate, update.channels), (FS, 2));
    assert!(
        new.iter()
            .all(|(h, _)| h.channels == 2 && h.frame_count == 48)
    );
    assert_eq!((s.capture_reopens, s.format_updates), (1, 1));
}

#[test]
fn reinit_to_mono_changes_channels() {
    let (update, new, s) = reinit_to(Step::Open(FS, 1, 480));
    assert_eq!((update.sample_rate, update.channels), (FS, 1));
    for (h, d) in &new {
        assert_eq!(h.channels, 1);
        assert_eq!(d.len(), 24 + usize::from(h.frame_count) * 4, "mono payload");
    }
    assert_eq!((s.capture_reopens, s.format_updates), (1, 1));
}

/// 256 re-inits on the sender core: the epoch wraps to 0 and seq stays
/// continuous across every epoch (sans I/O).
#[test]
fn sender_core_epoch_wraps_255_to_0() {
    let (mut p, mut c, stats) = ring();
    let mut sink = VecSink::default();
    let mut epoch = 0u8;
    let mut seq = 0u32;
    for k in 0..=256u32 {
        let mut core = SenderCore::new(
            StreamParams {
                stream_epoch: epoch,
                first_seq: seq,
                ..params()
            },
            RING_FRAMES * usize::from(CH),
            Arc::clone(&stats),
        );
        let from = sink.datagrams.len();
        p.push_block(&block(0, 96));
        core.pump(&mut c, &mut sink, false);
        core.end_capture_lost(&mut c, &mut sink);
        let hs = headers(&VecSink {
            datagrams: sink.datagrams[from..].to_vec(),
        });
        // 2 frame datagrams + the marker's 3 copies.
        assert_eq!(hs.len(), 5, "epoch {epoch}");
        assert!(hs.iter().all(|h| h.stream_epoch == epoch));
        assert_eq!(hs[0].frame_index, 0);
        assert_eq!(hs[0].seq, seq, "seq continues across epochs");
        assert_eq!(hs[2].seq, hs[4].seq, "marker copies share a seq");
        seq = core.next_seq();
        assert_eq!(seq, hs[0].seq.wrapping_add(3));
        if k < 256 {
            epoch = epoch.wrapping_add(1);
        }
    }
    assert_eq!(epoch, 0, "256 re-inits end at epoch 0");
    assert_eq!(seq, 257 * 3);
}

#[test]
fn reinit_while_disconnected_changes_the_next_hello() {
    let server = FakeServer::new();
    let script = Script::new(&[Step::Open(FS, CH, 480), Step::Open(44_100, 1, 441)]);
    let client = Client::start_supervised_with(
        client_params(&server, 1500),
        script.opener(),
        FAST,
        super::sender::SAFETY_PARK,
    )
    .expect("client start");
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let _ = conn.hello();
    conn.welcome(server.udp_port(), 200);
    let _ = conn.serve_collect(Duration::from_millis(300), &server);
    conn.goodbye(GoodbyeReason::Replaced);
    drop(conn);
    // The client waits 1.5 s before reconnecting; re-init meanwhile.
    thread::sleep(Duration::from_millis(100));
    script.fault();
    wait_until(Duration::from_secs(1), "re-init", || {
        client.stats().capture_reopens == 1
    });
    let before = server.udp_count();
    let mut conn = server.accept(Duration::from_secs(3)).expect("reconnect");
    let hello = conn.hello();
    assert_eq!(
        (
            hello.sample_rate,
            hello.channels,
            hello.capture_block_frames
        ),
        (44_100, 1, 441)
    );
    conn.welcome(server.udp_port(), 200);
    let (_, other) = conn.serve_collect(Duration::from_millis(500), &server);
    assert!(other.is_empty(), "no format_update: {other:?}");
    let new: Vec<Header> = decoded(&server)[before..].iter().map(|(h, _)| *h).collect();
    assert!(new.len() > 100, "{}", new.len());
    assert!(new.iter().all(|h| h.stream_epoch == 0 && h.channels == 1));
    assert_contiguous(&new, 0, 0);
    let s = client.stats();
    assert_eq!((s.sessions, s.capture_reopens, s.format_updates), (2, 1, 0));
    let server_side = thread::spawn(move || conn.serve_pings(Duration::from_secs(3)).1);
    client.stop().expect("stop");
    let _ = server_side.join();
}

#[test]
fn reinit_before_the_welcome_is_announced_after_it() {
    let server = FakeServer::new();
    let script = Script::new(&[Step::Open(FS, CH, 480), Step::Open(44_100, 2, 441)]);
    let client = start_supervised(&server, &script, FAST);
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let hello = conn.hello();
    assert_eq!(hello.sample_rate, FS);
    script.fault();
    wait_until(Duration::from_secs(1), "re-init", || {
        client.stats().capture_reopens == 1
    });
    // Nothing while waiting for the welcome (§4.A.5).
    assert!(matches!(
        conn.recv(Duration::from_millis(200)),
        Got::Timeout
    ));
    assert_eq!(server.udp_count(), 0);
    conn.welcome(server.udp_port(), 200);
    match conn.msg(Duration::from_secs(2)) {
        ControlMessage::FormatUpdate(f) => {
            assert_eq!(
                (f.session_id, f.stream_epoch, f.sample_rate, f.channels),
                (server.session_id, 1, 44_100, 2)
            );
        }
        m => panic!("expected format_update first, got {m:?}"),
    }
    let (_, other) = conn.serve_collect(Duration::from_millis(500), &server);
    assert!(other.is_empty(), "{other:?}");
    let hs: Vec<Header> = decoded(&server).iter().map(|(h, _)| *h).collect();
    assert!(hs.len() > 100);
    assert!(hs.iter().all(|h| h.stream_epoch == 1));
    assert_contiguous(&hs, 0, 0);
    let s = client.stats();
    assert_eq!((s.sessions, s.format_updates), (1, 1));
    let server_side = thread::spawn(move || conn.serve_pings(Duration::from_secs(3)).1);
    client.stop().expect("stop");
    let _ = server_side.join();
}

/// The real schedule: attempts at once, 1 s after the first failure, then
/// every 5 s. Three failures, so the 4th call (11 s) opens.
#[test]
fn failed_reopens_follow_the_retry_schedule() {
    let server = FakeServer::new();
    let script = Script::new(&[
        Step::Open(FS, CH, 480),
        Step::OsError,
        Step::OsError,
        Step::OsError,
        Step::Open(FS, CH, 480),
    ]);
    let client = start_supervised(&server, &script, RetryTiming::default());
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let _ = conn.hello();
    conn.welcome(server.udp_port(), 500);
    let _ = conn.serve_collect(Duration::from_millis(300), &server);
    let t_fault = script.fault();
    let srv = &server;
    let (pings, other) = thread::scope(|sc| {
        sc.spawn(move || conn.serve_collect(Duration::from_millis(11_800), srv))
            .join()
            .expect("server side")
    });
    let calls = script.calls();
    let offsets: Vec<f64> = calls[1..]
        .iter()
        .map(|c| c.saturating_duration_since(t_fault).as_secs_f64())
        .collect();
    eprintln!("re-init attempts at {offsets:?} s after the fault");
    assert_eq!(offsets.len(), 4, "{offsets:?}");
    for (got, want) in offsets.iter().zip([0.0, 1.0, 6.0, 11.0]) {
        assert!((got - want).abs() <= 0.3, "{offsets:?}");
    }
    assert!(
        pings.len() >= 22,
        "the session stayed up: {} pings",
        pings.len()
    );
    assert_eq!(other.len(), 1, "{other:?}");
    assert!(matches!(
        &other[0].0,
        ControlMessage::FormatUpdate(f) if f.stream_epoch == 1
    ));
    assert!(decoded(&server).iter().any(|(h, _)| h.stream_epoch == 1));
    let s = client.stats();
    assert_eq!(
        (
            s.sessions,
            s.capture_faults,
            s.capture_open_failures,
            s.capture_reopens,
            s.format_updates
        ),
        (1, 1, 3, 1, 1)
    );
    drop(client);
}

/// Runs [`super::run_client`] on a helper thread.
fn run_client_thread(
    params: ClientParams,
    opener: CaptureOpener,
    stop: Arc<AtomicBool>,
    timing: RetryTiming,
) -> thread::JoinHandle<(u8, String)> {
    thread::spawn(move || {
        let mut err = Vec::new();
        let code = super::run_client(
            params,
            &opener,
            super::supervisor::CAPTURE_KEY,
            &stop,
            &mut err,
            timing,
            None,
        );
        (code, String::from_utf8(err).expect("utf-8"))
    })
}

#[test]
fn unsupported_format_at_startup_retries_without_connecting() {
    let server = FakeServer::new();
    let script = Script::new(&[
        Step::Unsupported,
        Step::Unsupported,
        Step::Open(FS, CH, 480),
    ]);
    let stop = Arc::new(AtomicBool::new(false));
    let timing = RetryTiming {
        retry: Duration::from_millis(400),
        ..FAST
    };
    let role = run_client_thread(
        client_params(&server, 100),
        script.opener(),
        Arc::clone(&stop),
        timing,
    );
    let mut conn = server.accept(Duration::from_secs(5)).expect("connect");
    let connected = Instant::now();
    let calls = script.calls();
    assert_eq!(calls.len(), 3, "no connect before the third call");
    assert!(calls[2] <= connected);
    let gaps: Vec<f64> = calls
        .windows(2)
        .map(|w| (w[1] - w[0]).as_secs_f64())
        .collect();
    eprintln!("startup attempts {gaps:?} s apart");
    assert!(gaps.iter().all(|g| (0.38..0.7).contains(g)), "{gaps:?}");
    let _ = conn.hello();
    conn.welcome(server.udp_port(), 200);
    let _ = conn.serve_collect(Duration::from_millis(300), &server);
    assert!(server.udp_count() > 100);
    stop.store(true, Ordering::Release);
    let end = conn.serve_pings(Duration::from_secs(3)).1;
    assert_eq!(expect_goodbye(end).reason, GoodbyeReason::Shutdown);
    drop(conn);
    assert_eq!(role.join().expect("role"), (0, String::new()));

    // A stop request during the 5 s wait returns 0 within 1 s.
    let script = Script::new(&[Step::Unsupported]);
    let stop = Arc::new(AtomicBool::new(false));
    let role = run_client_thread(
        client_params(&server, 100),
        script.opener(),
        Arc::clone(&stop),
        RetryTiming::default(),
    );
    thread::sleep(Duration::from_millis(300));
    let t = Instant::now();
    stop.store(true, Ordering::Release);
    let (code, err) = role.join().expect("role");
    assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(script.calls().len(), 1);
    assert!(server.accept(Duration::from_millis(100)).is_none());
}

#[test]
fn other_open_errors_at_startup_exit_1_naming_the_device_key() {
    let server = FakeServer::new();
    let script = Script::new(&[Step::NotFound]);
    let role = run_client_thread(
        client_params(&server, 100),
        script.opener(),
        Arc::new(AtomicBool::new(false)),
        FAST,
    );
    let (code, err) = role.join().expect("role");
    assert_eq!(code, 1, "{err}");
    assert!(
        err.starts_with("error: client.capture_device: no render endpoint"),
        "{err}"
    );
    assert_eq!(script.calls().len(), 1, "not retried");
    assert!(server.accept(Duration::from_millis(100)).is_none());
}

#[test]
fn start_failure_names_the_device_key() {
    let server = FakeServer::new();
    let script = Script::new(&[Step::StartFails]);
    let role = run_client_thread(
        client_params(&server, 100),
        script.opener(),
        Arc::new(AtomicBool::new(false)),
        FAST,
    );
    let (code, err) = role.join().expect("role");
    assert_eq!(code, 1, "{err}");
    assert!(
        err.starts_with("error: client.capture_device: capture failed to start: "),
        "{err}"
    );
    assert!(err.contains("IAudioClient::Start"), "{err}");
    assert!(server.accept(Duration::from_millis(100)).is_none());
}

/// A start failure during a re-init is a failed attempt, retried.
#[test]
fn start_failure_during_a_reinit_is_retried() {
    let server = FakeServer::new();
    let script = Script::new(&[
        Step::Open(FS, CH, 480),
        Step::StartFails,
        Step::Open(FS, 1, 480),
    ]);
    let client = start_supervised(&server, &script, FAST);
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let _ = conn.hello();
    conn.welcome(server.udp_port(), 200);
    let _ = conn.serve_collect(Duration::from_millis(200), &server);
    script.fault();
    let (_, other) = conn.serve_collect(Duration::from_millis(600), &server);
    assert!(
        matches!(
            &other[..],
            [(ControlMessage::FormatUpdate(f), _)] if f.channels == 1 && f.stream_epoch == 1
        ),
        "{other:?}"
    );
    let s = client.stats();
    assert_eq!((s.capture_open_failures, s.capture_reopens), (1, 1));
    let server_side = thread::spawn(move || conn.serve_pings(Duration::from_secs(3)).1);
    client.stop().expect("stop");
    let _ = server_side.join();
}

/// Answers pings and collects every other message until `done` holds
/// (checked every 5 ms) or `limit` passes.
fn serve_until(
    conn: &mut FakeConn,
    limit: Duration,
    what: &str,
    mut done: impl FnMut(&[ControlMessage]) -> bool,
) -> Vec<ControlMessage> {
    let t0 = Instant::now();
    let mut other = Vec::new();
    while !done(&other) {
        assert!(t0.elapsed() < limit, "{what}: not within {limit:?}");
        match conn.recv(Duration::from_millis(5)) {
            Got::Msg(ControlMessage::Ping(p)) => conn.send(&ControlMessage::Pong(Pong {
                seq: p.seq,
                client_monotonic_us: p.client_monotonic_us,
            })),
            Got::Msg(m) => other.push(m),
            Got::Timeout => {}
            closed @ (Got::Eof | Got::Err(_)) => panic!("{what}: connection ended: {closed:?}"),
        }
    }
    other
}

/// The session's own epoch counter, driven through 256 real re-inits:
/// the `format_update`s carry 1, 2, ..., 255, 0, the datagram epochs
/// follow, and `seq` stays continuous across all of them.
#[test]
fn session_epoch_wraps_255_to_0_over_256_reinits() {
    let t0 = Instant::now();
    let server = FakeServer::new();
    // 1 ms blocks so a datagram follows a re-open quickly.
    let script = Script::new(&[Step::Open(FS, CH, 48)]);
    let timing = RetryTiming {
        poll: Duration::from_millis(3),
        first_retry: Duration::from_millis(100),
        retry: Duration::from_millis(100),
    };
    let client = start_supervised(&server, &script, timing);
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let _ = conn.hello();
    conn.welcome(server.udp_port(), 200);
    let last_epoch = || {
        server
            .datagrams
            .lock()
            .expect("lock")
            .last()
            .map(|d| decode(d).expect("valid").0.stream_epoch)
    };
    let mut updates: Vec<FormatUpdate> = Vec::new();
    for k in 0..=256usize {
        let want = (k % 256) as u8;
        // A datagram of epoch k has arrived (k format_updates before it).
        let limit = Duration::from_secs(5);
        let got = serve_until(&mut conn, limit, &format!("epoch {k}"), |other| {
            updates.len() + other.len() >= k && last_epoch() == Some(want)
        });
        for m in got {
            match m {
                ControlMessage::FormatUpdate(f) => updates.push(f),
                m => panic!("unexpected {m:?}"),
            }
        }
        assert_eq!(updates.len(), k, "format_updates before epoch {k}");
        if k < 256 {
            script.fault();
            // The next format_update arrives before any datagram of k+1.
            let next = serve_until(&mut conn, limit, "format_update", |other| !other.is_empty());
            for m in next {
                match m {
                    ControlMessage::FormatUpdate(f) => updates.push(f),
                    m => panic!("unexpected {m:?}"),
                }
            }
        }
    }
    let epochs: Vec<u8> = updates.iter().map(|f| f.stream_epoch).collect();
    let expect: Vec<u8> = (1..=256u32).map(|e| (e % 256) as u8).collect();
    assert_eq!(epochs, expect, "format_update epochs 1..=255 then 0");
    assert!(updates.iter().all(|f| f.session_id == server.session_id));
    let s = client.stats();
    let server_side = thread::spawn(move || conn.serve_pings(Duration::from_secs(3)).1);
    client.stop().expect("stop");
    let _ = server_side.join();
    let all = decoded(&server);
    // Runs of equal epoch, in arrival order: 257 of them, never going back.
    let mut runs: Vec<&[(Header, Vec<u8>)]> = Vec::new();
    let mut from = 0;
    for i in 1..=all.len() {
        if i == all.len() || all[i].0.stream_epoch != all[from].0.stream_epoch {
            runs.push(&all[from..i]);
            from = i;
        }
    }
    let run_epochs: Vec<u8> = runs.iter().map(|r| r[0].0.stream_epoch).collect();
    let expect: Vec<u8> = (0..=256u32).map(|e| (e % 256) as u8).collect();
    assert_eq!(run_epochs, expect, "257 runs: 0, 1, ..., 255, 0");
    // seq: +1 per distinct datagram over the whole session (the marker's
    // copies share one); every run starts at frame_index 0.
    let mut prev: Option<u32> = None;
    for run in &runs {
        assert_eq!(run[0].0.frame_index, 0, "a run starts at frame_index 0");
        for (h, _) in run.iter() {
            match prev {
                None => assert_eq!(h.seq, 0, "the first seq"),
                Some(p) if h.seq == p => {
                    assert_eq!(
                        h.flags, FLAG_END_OF_STREAM,
                        "only marker copies repeat a seq"
                    );
                }
                Some(p) => assert_eq!(h.seq, p + 1, "seq +1"),
            }
            prev = Some(h.seq);
        }
    }
    eprintln!("{s:?}; {} datagrams; took {:?}", all.len(), t0.elapsed());
    assert_eq!(
        (
            s.sessions,
            s.capture_faults,
            s.capture_reopens,
            s.format_updates
        ),
        (1, 256, 256, 256)
    );
    assert!(t0.elapsed() < Duration::from_secs(30), "{:?}", t0.elapsed());
}

/// The welcome comes while the capture is away (a fault after the hello,
/// re-opens failing): the session sends pings only, then announces the
/// re-opened capture with one `format_update` at epoch 1.
#[test]
fn welcomed_while_the_capture_is_away_sends_pings_only_then_format_update() {
    let server = FakeServer::new();
    let script = Script::new(&[
        Step::Open(FS, CH, 480),
        Step::OsError,
        Step::Open(44_100, 2, 441),
    ]);
    // The failed re-open at once, the next one 900 ms later.
    let timing = RetryTiming {
        first_retry: Duration::from_millis(900),
        ..FAST
    };
    let client = start_supervised(&server, &script, timing);
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let _ = conn.hello();
    script.fault();
    wait_until(Duration::from_secs(3), "the failed re-open", || {
        let s = client.stats();
        s.capture_faults == 1 && s.capture_open_failures == 1
    });
    conn.welcome(server.udp_port(), 200);
    let welcomed = Instant::now();
    let (pings, other) = conn.serve_collect(Duration::from_millis(400), &server);
    assert!(other.is_empty(), "pings only, no format_update: {other:?}");
    assert!(!pings.is_empty(), "pings are answered");
    assert_eq!(
        server.udp_count(),
        0,
        "no datagram while the capture is away"
    );
    assert!(
        script.calls()[2..].is_empty(),
        "the re-open is still to come at {:?}",
        welcomed.elapsed()
    );
    let (_, other) = conn.serve_collect(Duration::from_millis(1200), &server);
    assert!(
        matches!(
            &other[..],
            [(ControlMessage::FormatUpdate(f), 0)]
                if f.session_id == server.session_id
                    && f.stream_epoch == 1
                    && (f.sample_rate, f.channels) == (44_100, 2)
        ),
        "exactly one format_update, before any datagram: {other:?}"
    );
    let hs: Vec<Header> = decoded(&server).iter().map(|(h, _)| *h).collect();
    assert!(hs.len() > 100, "{} datagrams", hs.len());
    assert!(hs.iter().all(|h| h.stream_epoch == 1));
    assert_contiguous(&hs, 0, 0);
    let s = client.stats();
    assert_eq!((s.sessions, s.format_updates), (1, 1));
    let server_side = thread::spawn(move || conn.serve_pings(Duration::from_secs(3)).1);
    client.stop().expect("stop");
    let _ = server_side.join();
}

/// A capture error at a requested stop (a fault that raced the request)
/// is not an error: the supervised client's stop is `Ok`, and the role
/// exits 0 with nothing on stderr.
#[test]
fn a_stop_racing_a_fault_exits_0() {
    let server = FakeServer::new();
    let script = Script::new(&[Step::StopFails]);
    // Library: `Client::stop` on a supervised client.
    let client = start_supervised(&server, &script, FAST);
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let _ = conn.hello();
    conn.welcome(server.udp_port(), 200);
    let _ = conn.serve_collect(Duration::from_millis(200), &server);
    assert!(server.udp_count() > 50, "a live session");
    let server_side = thread::spawn(move || conn.serve_pings(Duration::from_secs(3)).1);
    client
        .stop()
        .expect("a stop racing a fault is not an error");
    let _ = server_side.join();
    // Role: `run_client` returns (0, "").
    let stop = Arc::new(AtomicBool::new(false));
    let role = run_client_thread(
        client_params(&server, 100),
        script.opener(),
        Arc::clone(&stop),
        FAST,
    );
    let mut conn = server.accept(Duration::from_secs(5)).expect("connect");
    let _ = conn.hello();
    conn.welcome(server.udp_port(), 200);
    let _ = conn.serve_collect(Duration::from_millis(200), &server);
    stop.store(true, Ordering::Release);
    let end = conn.serve_pings(Duration::from_secs(3)).1;
    assert_eq!(expect_goodbye(end).reason, GoodbyeReason::Shutdown);
    drop(conn);
    assert_eq!(role.join().expect("role"), (0, String::new()));
}

/// The capture-lost ending on the sender thread with frames left in the
/// ring (deterministic: the sender is never woken by the capture, its
/// safety park is 60 s). In the localhost tests above the sender has
/// usually drained the ring before the fault is seen, so they get the
/// marker alone.
#[test]
fn capture_lost_sends_the_remaining_frames_with_eos_then_the_marker() {
    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<Vec<u8>>>>);
    impl DatagramSink for Shared {
        fn send(&mut self, d: &[u8]) -> io::Result<()> {
            self.0.lock().expect("lock").push(d.to_vec());
            Ok(())
        }
    }
    let (mut p, c, stats) = ring();
    let sink = Shared::default();
    // The sender signals just before it parks: it has then discarded
    // (nothing) and made its first, empty pump.
    let (parked_tx, parked_rx) = std::sync::mpsc::channel();
    let sender = super::sender::spawn_sender_with_hook(
        StreamParams {
            stream_epoch: 4,
            first_seq: 100,
            ..params()
        },
        c,
        Box::new(sink.clone()),
        Arc::clone(&stats),
        Duration::from_secs(60),
        Some(Box::new(move || {
            let _ = parked_tx.send(());
        })),
    )
    .expect("spawn");
    parked_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("the sender parks");
    p.push_block(&block(0, 480));
    let (_, next_seq) = sender.finish(super::sender::SenderMode::CaptureLost);
    let datagrams = sink.0.lock().expect("lock").clone();
    assert_eq!(datagrams.len(), 13);
    let hs: Vec<Header> = datagrams.iter().map(|d| decode(d).expect("ok").0).collect();
    assert!(hs.iter().all(|h| h.stream_epoch == 4));
    assert_contiguous(&hs[..11], 100, 0);
    assert!(hs[..9].iter().all(|h| h.flags == 0));
    assert_eq!(hs[9].flags, FLAG_END_OF_STREAM, "EOS on the last frames");
    assert_eq!((hs[10].frame_count, hs[10].flags), (1, FLAG_END_OF_STREAM));
    assert!(datagrams[10..].iter().all(|d| *d == datagrams[10]));
    assert_eq!(next_seq, 111);
}

// ---------------------------------------------------------------------------
// Following the default endpoint and device notifications (story 95f520)
// ---------------------------------------------------------------------------

use lanmixer_audio::device_watch::DeviceSignal;

use super::supervisor::{
    CaptureEvent, CaptureWatch, DefaultFollow, Wait, attempt_wait, spawn_supervisor,
};
use crate::reopen_log::{NOTIFY_REOPEN_GAP, ReopenTrigger};

/// A signal whose default render endpoint is `default` (as
/// `DeviceWatch::start` leaves it).
fn signal_on(default: Option<&str>) -> Arc<DeviceSignal> {
    let signal = Arc::new(DeviceSignal::new());
    signal.notify(default.map(str::to_owned));
    signal
}

fn some(id: &str) -> Option<String> {
    Some(id.to_owned())
}

/// A supervised client with a watch on `signal`, connected and welcomed,
/// streaming for 400 ms.
fn start_watched(
    server: &FakeServer,
    script: &Arc<Script>,
    timing: RetryTiming,
    signal: &Arc<DeviceSignal>,
    follow_default: bool,
) -> (Client, FakeConn) {
    let client = Client::start_supervised_full(
        client_params(server, 100),
        script.opener(),
        Some(CaptureWatch {
            signal: Arc::clone(signal),
            follow_default,
        }),
        timing,
        super::sender::SAFETY_PARK,
    )
    .expect("client start");
    let mut conn = server.accept(Duration::from_secs(3)).expect("connect");
    let _ = conn.hello();
    conn.welcome(server.udp_port(), 200);
    let (_, other) = conn.serve_collect(Duration::from_millis(400), server);
    assert!(other.is_empty(), "{other:?}");
    (client, conn)
}

/// Stops `client` while `conn` answers; expects `goodbye shutdown`.
fn stop_watched(client: Client, mut conn: FakeConn) {
    let server_side = thread::spawn(move || conn.serve_pings(Duration::from_secs(3)).1);
    client.stop().expect("stop");
    assert_eq!(
        expect_goodbye(server_side.join().expect("server side")).reason,
        GoodbyeReason::Shutdown
    );
}

/// The `format_update`s among `other`; panics on any other message.
fn format_updates(other: &[(ControlMessage, usize)]) -> Vec<FormatUpdate> {
    other
        .iter()
        .map(|(m, _)| match m {
            ControlMessage::FormatUpdate(f) => f.clone(),
            m => panic!("unexpected {m:?}"),
        })
        .collect()
}

/// The capture counters of a snapshot.
fn capture_counters(s: &ClientStatsSnapshotAlias) -> (u64, u64, u64, u64, u64) {
    (
        s.capture_faults,
        s.capture_reopens,
        s.capture_open_failures,
        s.capture_default_follows,
        s.format_updates,
    )
}

/// The guard alone: no default or the same ID keeps the capture; a new
/// default is left for once while opens miss it; a later one is followed.
#[test]
fn default_follow_guard() {
    let mut f = DefaultFollow::default();
    assert!(!f.leave(None, "A"));
    assert!(!f.leave(Some("A"), "A"));
    assert!(f.leave(Some("B"), "A"), "a new default is followed");
    assert!(
        !f.leave(Some("B"), "A"),
        "not left again for the same default"
    );
    assert!(!f.leave(None, "A"));
    assert!(
        !f.leave(Some("B"), "A"),
        "no default between does not clear it"
    );
    assert!(f.leave(Some("C"), "A"), "a later default is followed");
    assert!(!f.leave(Some("C"), "C"), "landed: the guard clears");
    assert!(f.leave(Some("B"), "C"), "so B is followed again");
}

/// R3: a default change re-inits the capture on the same session: the
/// capture-lost ending, `format_update` at epoch 1, new-epoch datagrams.
#[test]
fn default_change_reinits_the_capture_and_sends_format_update() {
    let server = FakeServer::new();
    let signal = signal_on(Some("A"));
    let script = Script::new(&[Step::OpenOn("A"), Step::OpenOn("B")]);
    let (client, mut conn) = start_watched(&server, &script, RetryTiming::default(), &signal, true);
    assert_eq!(script.calls().len(), 1, "the default equals the capture");
    let t = Instant::now();
    signal.notify(some("B"));
    let got = serve_until(
        &mut conn,
        Duration::from_millis(500),
        "format_update",
        |o| !o.is_empty(),
    );
    let within = t.elapsed();
    eprintln!("format_update {within:?} after the default change");
    let (_, rest) = conn.serve_collect(Duration::from_millis(300), &server);
    assert!(rest.is_empty(), "{rest:?}");
    let updates: Vec<FormatUpdate> = got
        .into_iter()
        .map(|m| match m {
            ControlMessage::FormatUpdate(f) => f,
            m => panic!("unexpected {m:?}"),
        })
        .collect();
    assert_eq!(updates.len(), 1);
    assert_eq!(
        (updates[0].session_id, updates[0].stream_epoch),
        (server.session_id, 1)
    );
    let all = decoded(&server);
    let first_new = all
        .iter()
        .position(|(h, _)| h.stream_epoch == 1)
        .expect("new-epoch datagrams");
    let (old, new) = all.split_at(first_new);
    let marker_seq = assert_capture_lost_ending(old);
    let hs: Vec<Header> = new.iter().map(|(h, _)| *h).collect();
    assert!(hs.iter().all(|h| h.stream_epoch == 1), "nothing old after");
    assert_contiguous(&hs, marker_seq.wrapping_add(1), 0);
    assert!(hs.len() > 100, "{} new-epoch datagrams", hs.len());
    let s = client.stats();
    eprintln!("{s:?}");
    assert_eq!((s.connect_attempts, s.sessions), (1, 1));
    assert_eq!(capture_counters(&s), (0, 1, 0, 1, 1));
    assert_eq!(s.last_capture_reopen_trigger, Some(ReopenTrigger::Default));
    assert_eq!(script.calls().len(), 2);
    stop_watched(client, conn);
}

/// R4: a named device ignores a default change.
#[test]
fn named_device_ignores_a_default_change() {
    let server = FakeServer::new();
    let signal = signal_on(Some("A"));
    let script = Script::new(&[Step::OpenOn("A"), Step::OpenOn("B")]);
    let (client, mut conn) =
        start_watched(&server, &script, RetryTiming::default(), &signal, false);
    let before = client.stats();
    signal.notify(some("B"));
    let (_, other) = conn.serve_collect(Duration::from_millis(300), &server);
    assert!(other.is_empty(), "no format_update: {other:?}");
    let all = decoded(&server);
    assert!(
        all.iter().all(|(h, _)| h.stream_epoch == 0 && h.flags == 0),
        "no EOS"
    );
    assert_eq!(script.calls().len(), 1, "the opener ran once");
    let s = client.stats();
    assert_eq!(capture_counters(&s), capture_counters(&before));
    assert_eq!(capture_counters(&s), (0, 0, 0, 0, 0));
    stop_watched(client, conn);
}

/// R3: the same default, or none, keeps the capture.
#[test]
fn an_equal_or_missing_default_keeps_the_capture() {
    let server = FakeServer::new();
    let signal = signal_on(Some("A"));
    let script = Script::new(&[Step::OpenOn("A"), Step::OpenOn("B")]);
    let (client, mut conn) = start_watched(&server, &script, RetryTiming::default(), &signal, true);
    signal.notify(some("A"));
    let (_, other) = conn.serve_collect(Duration::from_millis(300), &server);
    assert!(other.is_empty(), "{other:?}");
    signal.notify(None);
    let (_, other) = conn.serve_collect(Duration::from_millis(300), &server);
    assert!(other.is_empty(), "{other:?}");
    assert_eq!(signal.default_changes(), 2, "None was a default change");
    let all = decoded(&server);
    assert!(all.iter().all(|(h, _)| h.stream_epoch == 0 && h.flags == 0));
    assert_eq!(script.calls().len(), 1);
    assert_eq!(capture_counters(&client.stats()), (0, 0, 0, 0, 0));
    stop_watched(client, conn);
}

/// R3: a reopen of "default" that lands on another endpoint is not left
/// again for the same default; a later default is followed.
#[test]
fn a_reopen_that_misses_the_default_is_not_left_again() {
    let server = FakeServer::new();
    let signal = signal_on(Some("A"));
    // Every open lands on "A".
    let script = Script::new(&[Step::OpenOn("A")]);
    let (client, mut conn) = start_watched(&server, &script, RetryTiming::default(), &signal, true);
    signal.notify(some("B"));
    let (_, other) = conn.serve_collect(Duration::from_millis(500), &server);
    assert_eq!(format_updates(&other).len(), 1, "one re-init: {other:?}");
    assert_eq!(script.calls().len(), 2);
    signal.notify(some("C"));
    let (_, other) = conn.serve_collect(Duration::from_millis(500), &server);
    let updates = format_updates(&other);
    assert_eq!(updates.len(), 1, "C is followed once: {other:?}");
    assert_eq!(updates[0].stream_epoch, 2);
    assert_eq!(script.calls().len(), 3);
    let s = client.stats();
    assert_eq!(capture_counters(&s), (0, 2, 0, 2, 2));
    stop_watched(client, conn);
}

/// R3: a default change while the capture is away is checked after the
/// reopen: one that lands on the new default is kept (one re-init in
/// all); one that lands on the old endpoint is left once for it. In that
/// case the second re-init follows the first within a poll, so the session
/// may see both before it announces either (fc1f21: one `format_update`
/// per capture generation it finds, 1 or 2 here); the capture counters
/// show the two re-inits.
#[test]
fn a_default_change_while_the_capture_is_away_is_checked_after_the_reopen() {
    for (lands_on, follows) in [("B", 0u64), ("A", 1)] {
        let server = FakeServer::new();
        let signal = signal_on(Some("A"));
        let script = Script::new(&[Step::OpenOn("A"), Step::OsError, Step::OpenOn(lands_on)]);
        let timing = RetryTiming {
            first_retry: Duration::from_millis(300),
            ..FAST
        };
        let (client, mut conn) = start_watched(&server, &script, timing, &signal, true);
        script.fault();
        wait_until(Duration::from_secs(2), "the failed reopen", || {
            client.stats().capture_open_failures == 1
        });
        signal.notify(some("B"));
        let (_, other) = conn.serve_collect(Duration::from_millis(800), &server);
        let updates = format_updates(&other);
        let s = client.stats();
        eprintln!(
            "lands on {lands_on}: {} format_updates; {s:?}",
            updates.len()
        );
        if follows == 0 {
            assert_eq!(updates.len(), 1, "{other:?}");
        } else {
            assert!((1..=2).contains(&updates.len()), "{other:?}");
        }
        assert_eq!(
            (
                s.capture_faults,
                s.capture_reopens,
                s.capture_open_failures,
                s.capture_default_follows
            ),
            (1, 1 + follows, 1, follows),
            "lands on {lands_on}"
        );
        // Nothing more: the reopen on "A" is not left again for "B".
        assert_eq!(script.calls().len(), 3 + follows as usize);
        assert!(decoded(&server).last().is_some_and(|(h, _)| h.flags == 0));
        stop_watched(client, conn);
    }
}

/// R3: a fault and a default change seen in one poll: the fault path runs
/// alone; the reopen lands on the new default and is kept.
#[test]
fn a_fault_and_a_default_change_together_reinit_once() {
    let server = FakeServer::new();
    let signal = signal_on(Some("A"));
    let script = Script::new(&[Step::OpenOn("A"), Step::OpenOn("B")]);
    let (client, mut conn) = start_watched(&server, &script, FAST, &signal, true);
    // The fault first: whichever poll sees the change sees the fault too.
    script.fault();
    signal.notify(some("B"));
    let (_, other) = conn.serve_collect(Duration::from_millis(600), &server);
    assert_eq!(format_updates(&other).len(), 1, "{other:?}");
    let all = decoded(&server);
    let first_new = all
        .iter()
        .position(|(h, _)| h.stream_epoch == 1)
        .expect("new epoch");
    assert_capture_lost_ending(&all[..first_new]);
    let s = client.stats();
    assert_eq!(capture_counters(&s), (1, 1, 0, 0, 1));
    assert_eq!(s.last_capture_reopen_trigger, Some(ReopenTrigger::Poll));
    stop_watched(client, conn);
}

/// A capture thread alone (no session), for the wait tests.
struct Bare {
    sup: Option<super::supervisor::Supervisor>,
    stats: Arc<super::ClientStats>,
    events: std::sync::mpsc::Receiver<CaptureEvent>,
}

impl Bare {
    fn start(script: &Arc<Script>, timing: RetryTiming, watch: Option<CaptureWatch>) -> Self {
        let stats = Arc::new(super::ClientStats::default());
        let (tx, events) = std::sync::mpsc::channel();
        let (sup, _link) =
            spawn_supervisor(script.opener(), 1, Arc::clone(&stats), tx, timing, watch)
                .unwrap_or_else(|e| panic!("first open: {e}"));
        Self {
            sup: Some(sup),
            stats,
            events,
        }
    }

    fn stats(&self) -> ClientStatsSnapshotAlias {
        self.stats.snapshot()
    }

    /// `(lost, ready)` events so far.
    fn count_events(&self) -> (usize, usize) {
        let (mut lost, mut ready) = (0, 0);
        for e in self.events.try_iter() {
            match e {
                CaptureEvent::Lost => lost += 1,
                CaptureEvent::Ready(_) => ready += 1,
            }
        }
        (lost, ready)
    }

    fn stop(mut self) -> Duration {
        let t = Instant::now();
        self.sup.take().expect("running").stop();
        t.elapsed()
    }
}

/// 30 s retries: only a notification (or a stop) can end the wait.
const SLOW: RetryTiming = RetryTiming {
    poll: Duration::from_millis(50),
    first_retry: Duration::from_secs(30),
    retry: Duration::from_secs(30),
};

fn watch(signal: &Arc<DeviceSignal>, follow_default: bool) -> Option<CaptureWatch> {
    Some(CaptureWatch {
        signal: Arc::clone(signal),
        follow_default,
    })
}

/// How much shorter than [`NOTIFY_REOPEN_GAP`] a gap between two recorded
/// calls may be. The supervisor spaces attempts from the instant it reads
/// before the opener call, and `Script::open` records later on the same
/// thread; a preemption in between shortens the recorded gap. The exact
/// gap is pinned by `a_notification_attempt_waits_the_whole_gap`. A
/// preemption longer than 20 ms between the two reads can still fail the
/// threaded tests; that is accepted (story 67c576).
const CALL_RECORD_SLACK: Duration = Duration::from_millis(20);

/// The decision of the wait between attempts, without a clock: a
/// notification begins an attempt only once the whole gap has passed
/// since the previous one began.
#[test]
fn a_notification_attempt_waits_the_whole_gap() {
    let t0 = Instant::now();
    let next = t0 + Duration::from_secs(30);
    let poll = Some(Duration::from_millis(50));
    let ms = Duration::from_millis;
    let gap = NOTIFY_REOPEN_GAP;
    let us1 = Duration::from_micros(1);
    let decide = |now: Instant, notified: bool, poll: Option<Duration>| {
        attempt_wait(now, next, t0, notified, poll)
    };
    assert_eq!(decide(t0 + gap - us1, true, poll), Wait::Park(us1));
    assert_eq!(
        decide(t0 + gap, true, poll),
        Wait::Begin(ReopenTrigger::Notification)
    );
    assert_eq!(decide(t0 + ms(10), true, poll), Wait::Park(ms(50)));
    assert_eq!(decide(t0 + ms(10_000), false, poll), Wait::Park(ms(50)));
    for notified in [true, false] {
        assert_eq!(
            decide(next, notified, poll),
            Wait::Begin(ReopenTrigger::Poll)
        );
        let now = t0 + ms(10_000);
        assert_eq!(decide(now, notified, None), Wait::Park(next - now));
    }
}

/// R5: an event ends a 30 s retry wait once the gap has passed, for
/// `"default"` and for a named device.
#[test]
fn a_notification_ends_the_retry_wait() {
    for follow_default in [true, false] {
        let signal = signal_on(Some("A"));
        let script = Script::new(&[Step::OpenOn("A"), Step::OsError, Step::OpenOn("A")]);
        let bare = Bare::start(&script, SLOW, watch(&signal, follow_default));
        script.fault();
        wait_until(Duration::from_secs(2), "the failed reopen", || {
            bare.stats().capture_open_failures == 1
        });
        // The same default: an event, not a default change.
        signal.notify(some("A"));
        wait_until(Duration::from_secs(2), "the reopen", || {
            bare.stats().capture_reopens == 1
        });
        let calls = script.calls();
        assert_eq!(calls.len(), 3);
        let after = calls[2] - calls[1];
        eprintln!(
            "follow_default={follow_default}: next attempt {after:?} after the failed one began"
        );
        assert!(
            (NOTIFY_REOPEN_GAP - CALL_RECORD_SLACK..=Duration::from_millis(400)).contains(&after),
            "{after:?}"
        );
        let s = bare.stats();
        assert_eq!(
            s.last_capture_reopen_trigger,
            Some(ReopenTrigger::Notification)
        );
        assert_eq!(capture_counters(&s), (1, 1, 1, 0, 0));
        assert_eq!(bare.count_events(), (1, 1));
        bare.stop();
    }
}

/// R5: a burst of events begins at most one attempt per gap, and an event
/// during a slow failing attempt begins one attempt after it.
#[test]
fn notifications_begin_at_most_one_attempt_per_gap() {
    let signal = signal_on(Some("A"));
    let script = Script::new(&[Step::OpenOn("A"), Step::OsError]);
    let bare = Bare::start(&script, SLOW, watch(&signal, true));
    script.fault();
    wait_until(Duration::from_secs(2), "the failed reopen", || {
        bare.stats().capture_open_failures == 1
    });
    let t = Instant::now();
    for _ in 0..10 {
        signal.notify(some("A"));
        thread::sleep(Duration::from_millis(5));
    }
    thread::sleep((t + Duration::from_millis(400)).saturating_duration_since(Instant::now()));
    let calls = script.calls();
    // Relative to the failed attempt before the burst, so no gap is hidden
    // by saturating at the burst's begin.
    let offsets: Vec<Duration> = calls[1..].iter().map(|c| *c - calls[1]).collect();
    eprintln!("attempts at {offsets:?} after the first retry's call");
    let burst = calls[2..].iter().filter(|c| **c >= t).count();
    assert!((1..=4).contains(&burst), "{burst} attempts: {offsets:?}");
    for w in calls[1..].windows(2) {
        assert!(
            w[1] - w[0] >= NOTIFY_REOPEN_GAP - CALL_RECORD_SLACK,
            "{offsets:?}"
        );
    }
    bare.stop();

    // A slow (150 ms) failing open with an event during it.
    let signal = signal_on(Some("A"));
    let script = Script::new(&[
        Step::OpenOn("A"),
        Step::OsError,
        Step::SlowOsError,
        Step::OsError,
    ]);
    let bare = Bare::start(&script, SLOW, watch(&signal, true));
    script.fault();
    wait_until(Duration::from_secs(2), "the failed reopen", || {
        bare.stats().capture_open_failures == 1
    });
    signal.notify(some("A"));
    wait_until(Duration::from_secs(2), "the slow attempt", || {
        script.calls().len() == 3
    });
    thread::sleep(Duration::from_millis(50));
    signal.notify(some("A"));
    thread::sleep(Duration::from_millis(500));
    let calls = script.calls();
    assert_eq!(calls.len(), 4, "one attempt after the slow one");
    let after = calls[3] - calls[2];
    eprintln!("after the slow attempt: {after:?}");
    assert!(
        (Duration::from_millis(150)..Duration::from_millis(300)).contains(&after),
        "{after:?}"
    );
    bare.stop();
}

/// R5, R7: without a watch the 30 s wait is not ended by anything but a
/// stop; with a watch a stop still ends it within 200 ms.
#[test]
fn no_watch_keeps_the_fc1f21_schedule() {
    for with_watch in [false, true] {
        let signal = signal_on(Some("A"));
        let script = Script::new(&[Step::OpenOn("A"), Step::OsError]);
        let w = if with_watch {
            watch(&signal, true)
        } else {
            None
        };
        let bare = Bare::start(&script, SLOW, w);
        script.fault();
        wait_until(Duration::from_secs(2), "the failed reopen", || {
            bare.stats().capture_open_failures == 1
        });
        signal.notify(some("B"));
        thread::sleep(Duration::from_millis(300));
        let want = if with_watch { 3 } else { 2 };
        assert_eq!(script.calls().len(), want, "with_watch={with_watch}");
        let took = bare.stop();
        eprintln!("with_watch={with_watch}: stop in {took:?}");
        assert!(took < Duration::from_millis(200), "{took:?}");
    }
}

/// R6: the `trigger` of the `capture reopened` line.
#[test]
fn capture_reopened_names_its_trigger() {
    let signal = signal_on(Some("A"));
    let script = Script::new(&[
        Step::OpenOn("A"),
        Step::OpenOn("A"),
        Step::OpenOn("B"),
        Step::OsError,
        Step::OpenOn("B"),
    ]);
    let timing = RetryTiming {
        poll: Duration::from_millis(10),
        ..SLOW
    };
    let bare = Bare::start(&script, timing, watch(&signal, true));
    // A fault: the at-once attempt is `poll`.
    script.fault();
    wait_until(Duration::from_secs(2), "reopen 1", || {
        bare.stats().capture_reopens == 1
    });
    assert_eq!(
        bare.stats().last_capture_reopen_trigger,
        Some(ReopenTrigger::Poll)
    );
    // A default change: `default`.
    signal.notify(some("B"));
    wait_until(Duration::from_secs(2), "reopen 2", || {
        bare.stats().capture_reopens == 2
    });
    assert_eq!(
        bare.stats().last_capture_reopen_trigger,
        Some(ReopenTrigger::Default)
    );
    // A fault, a failed attempt, then a notification: `notification`.
    script.fault();
    script.fault();
    wait_until(Duration::from_secs(2), "the failed reopen", || {
        bare.stats().capture_open_failures == 1
    });
    signal.notify(some("B"));
    wait_until(Duration::from_secs(2), "reopen 3", || {
        bare.stats().capture_reopens == 3
    });
    assert_eq!(
        bare.stats().last_capture_reopen_trigger,
        Some(ReopenTrigger::Notification)
    );
    let s = bare.stats();
    assert_eq!(capture_counters(&s), (2, 3, 1, 1, 0));
    assert_eq!(bare.count_events(), (3, 3));
    bare.stop();
}
