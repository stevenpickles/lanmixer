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

/// A capture stream that faults shortly after start, like a WASAPI
/// loopback whose device was invalidated: `is_faulted` turns true and
/// `stop` returns the device error.
struct FaultingCapture {
    started: Option<Instant>,
}

impl lanmixer_audio::DeviceInfo for FaultingCapture {
    fn name(&self) -> &str {
        "faulting"
    }
    fn id(&self) -> &str {
        "faulting"
    }
    fn is_default(&self) -> bool {
        false
    }
}

impl lanmixer_audio::AudioCapture for FaultingCapture {
    fn format(&self) -> lanmixer_audio::StreamFormat {
        lanmixer_audio::StreamFormat {
            sample_rate: FS,
            channels: CH,
        }
    }
    fn period_frames(&self) -> u32 {
        480
    }
    fn start(
        &mut self,
        callback: lanmixer_audio::CaptureCallback,
    ) -> Result<(), lanmixer_audio::AudioError> {
        drop(callback);
        self.started = Some(Instant::now());
        Ok(())
    }
    fn stop(&mut self) -> Result<(), lanmixer_audio::AudioError> {
        if self.is_faulted() {
            Err(lanmixer_audio::AudioError::Os {
                call: "IAudioCaptureClient::GetNextPacketSize",
                code: 0x8889_0004_u32 as i32,
                message: "AUDCLNT_E_DEVICE_INVALIDATED".to_owned(),
            })
        } else {
            Ok(())
        }
    }
    fn is_faulted(&self) -> bool {
        self.started
            .is_some_and(|t| t.elapsed() > Duration::from_millis(200))
    }
}

#[test]
fn a_capture_fault_stops_the_client_with_exit_1_naming_the_device_key() {
    let stop = AtomicBool::new(false);
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let params = ClientParams {
        bind_ip: Ipv4Addr::LOCALHOST,
        server: SocketAddrV4::new(Ipv4Addr::LOCALHOST, port),
        name: "fault".to_owned(),
        packet_duration_ms: 1,
        reconnect_backoff_ms: 100,
        dscp_ef: false,
        client_uuid: None,
    };
    let mut err = Vec::new();
    let t = Instant::now();
    let code = super::run_client(
        params,
        Box::new(FaultingCapture { started: None }),
        &stop,
        &mut err,
    );
    let err = String::from_utf8(err).unwrap();
    assert_eq!(code, 1, "{err}");
    assert!(
        err.starts_with("error: client.capture_device: capture failed: "),
        "{err}"
    );
    assert!(err.contains("AUDCLNT_E_DEVICE_INVALIDATED"), "{err}");
    assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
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
