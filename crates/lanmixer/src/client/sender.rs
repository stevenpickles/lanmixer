//! Sender: drains the capture ring, packetizes and sends UDP datagrams
//! (SPEC §4.B.4, §4.B.6, §6.5).
//!
//! [`SenderCore`] is the sans-I/O part: it pulls frames from a
//! [`CaptureConsumer`], applies the [`Packetizer`] and the §4.B.4 sequence
//! and timeline rules, and hands each encoded datagram to a
//! [`DatagramSink`]. [`spawn_sender`] runs it on a thread, one per session
//! (Gate 1 decision 2), woken by the capture callback.
//!
//! Sender rules implemented here:
//!
//! * `seq` starts at [`StreamParams::first_seq`] (0 for a session's first
//!   sender; after a capture re-init, the previous sender's last `seq` + 1,
//!   so `seq` is continuous across epochs, §4.B.4) and increments per
//!   datagram, wrapping; the EOS marker's 3 copies share one `seq`.
//! * Every datagram carries [`StreamParams::stream_epoch`] (0 from the
//!   hello; the session thread increments it with each `format_update`,
//!   §4.B.5). One sender serves one epoch.
//! * A sender's first timeline starts at `frame_index` 0 and stays
//!   contiguous (`prev.frame_index + prev.frame_count`).
//! * A capture-ring overrun of `L` frames (a [`Gap`](super::capture::Gap))
//!   skips `frame_index` ahead by `L` if `L ≤ round(fs_in × 0.050)`;
//!   otherwise the next datagram carries `RESET_STREAM` and starts a new
//!   timeline at `frame_index` 0. A gap before the session's first
//!   datagram is ignored: the first datagram starts a timeline anyway.
//! * A clean stop ([`SenderMode::FinishEos`]) sends the remaining frames
//!   with `END_OF_STREAM` on the last datagram. If nothing remains, it sends
//!   the EOS marker (one zero frame, `END_OF_STREAM`, continuing the
//!   timeline) 3 times with the same `seq`, as in §4.B.4 case 3. A session
//!   that never sent a datagram sends nothing.
//! * A lost capture ([`SenderMode::CaptureLost`], story fc1f21) ends the
//!   timeline as §4.B.4 case 3: the remaining frames with `END_OF_STREAM`
//!   on the last datagram, then **always** the EOS marker (3 copies). A
//!   sender that never sent a datagram sends nothing.
//! * A send error (for example `WSAECONNRESET` on Windows after an ICMP
//!   port-unreachable on localhost) is counted in
//!   [`ClientStats::send_errors`] and otherwise ignored: the datagram
//!   still consumed its `seq` and frames.
//!
//! The sender thread is an audio thread (SPEC §5.1): after its buffers are
//! allocated at start, the loop does not allocate, lock or log. Its one
//! blocking call besides `send_to` is a bounded `park_timeout`, the safety
//! net §6.5 allows; the capture callback's `unpark` is the real wake.
//!
//! Before the loop the thread elevates itself with
//! [`thread_priority::elevate_current_thread`] (Windows: MMCSS "Pro Audio";
//! other OSes: unsupported until stories 907c1a and 7fcbfa) and holds the
//! guard until it ends. It does not log the outcome: it hands it to the
//! session thread, which [`spawn_sender`] returns it to
//! ([`SenderThread::priority`]). A failure is not fatal.

use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use lanmixer_audio::thread_priority::{self, Priority};
use lanmixer_protocol::packet::{
    FLAG_END_OF_STREAM, FLAG_RESET_STREAM, Header, MAX_DATAGRAM_LEN, Packetizer, encode,
};

use super::ClientStats;
use super::capture::CaptureConsumer;

/// Safety-net park timeout of the sender loop. The capture callback's
/// unpark is the real wake (§6.5); this only bounds a missed wake.
pub const SAFETY_PARK: Duration = Duration::from_millis(20);

/// How long [`spawn_sender`] waits for the thread's priority outcome. The
/// thread reports before its loop, so this bound only matters if it never
/// starts.
pub const PRIORITY_REPORT_WAIT: Duration = Duration::from_secs(2);

/// Number of EOS marker copies (SPEC §4.B.4 case 3).
const EOS_MARKER_COPIES: usize = 3;

/// Destination of encoded datagrams.
pub trait DatagramSink {
    /// Sends one datagram.
    ///
    /// # Errors
    ///
    /// The send error; the caller counts it and carries on.
    fn send(&mut self, datagram: &[u8]) -> io::Result<()>;
}

/// A UDP socket plus the server's audio endpoint.
pub struct UdpSink {
    /// Socket bound to `bind_ip:0`.
    pub socket: UdpSocket,
    /// `<server control IP>:udp_port`.
    pub dest: SocketAddr,
}

impl DatagramSink for UdpSink {
    fn send(&mut self, datagram: &[u8]) -> io::Result<()> {
        self.socket.send_to(datagram, self.dest).map(|_| ())
    }
}

/// Per-session stream identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamParams {
    /// `server_welcome.client_id`.
    pub client_id: u16,
    /// `server_welcome.session_id` (nonzero).
    pub session_id: u32,
    /// Stream rate `fs_in`.
    pub sample_rate: u32,
    /// 1 or 2.
    pub channels: u8,
    /// Packetizer for this format and `packet_duration_ms`.
    pub packetizer: Packetizer,
    /// `stream_epoch` of every datagram (§4.B.5).
    pub stream_epoch: u8,
    /// `seq` of the first datagram: 0 for a session's first sender, the
    /// previous sender's next `seq` after a capture re-init (§4.B.4).
    pub first_seq: u32,
}

/// Sans-I/O sender state for one session. See the [module docs](self).
pub struct SenderCore {
    params: StreamParams,
    stats: Arc<ClientStats>,
    seq: u32,
    next_frame_index: u32,
    /// A datagram was sent in this session (a timeline is running).
    started: bool,
    /// The next datagram starts a new timeline with `RESET_STREAM`.
    pending_reset: bool,
    /// `round(fs_in × 0.050)`: the largest gap that is skipped over.
    skip_max: u64,
    scratch: Vec<f32>,
    out: [u8; MAX_DATAGRAM_LEN],
}

impl SenderCore {
    /// Creates the core with a scratch buffer of `scratch_samples` samples
    /// (use [`CaptureConsumer::capacity_samples`]). Allocates only here.
    pub fn new(params: StreamParams, scratch_samples: usize, stats: Arc<ClientStats>) -> Self {
        let skip_max = (u64::from(params.sample_rate) * 50 + 500) / 1000;
        Self {
            params,
            stats,
            seq: params.first_seq,
            next_frame_index: 0,
            started: false,
            pending_reset: false,
            skip_max,
            scratch: vec![0.0; scratch_samples.max(usize::from(params.channels.max(1)))],
            out: [0; MAX_DATAGRAM_LEN],
        }
    }

    /// `seq` of the next datagram.
    pub fn next_seq(&self) -> u32 {
        self.seq
    }

    /// Discards stale ring content at session start (Gate 1 decision 2).
    pub fn discard_stale(&mut self, ring: &mut CaptureConsumer) -> u64 {
        ring.discard_stale(&mut self.scratch)
    }

    /// Drains every available frame from `ring` as one block, applies the
    /// gaps recorded in it, and sends the datagrams. With `eos`, the last
    /// datagram carries `END_OF_STREAM` (or the EOS marker is sent if no
    /// frames remain). Returns true if it sent the EOS marker. Does not
    /// allocate.
    pub fn pump(
        &mut self,
        ring: &mut CaptureConsumer,
        sink: &mut dyn DatagramSink,
        eos: bool,
    ) -> bool {
        let ch = usize::from(self.params.channels.max(1));
        let start = ring.position();
        let n = ring.pop_frames(&mut self.scratch);
        let end = start.wrapping_add(n as u64);
        let mut cursor = 0usize;
        while let Some(gap) = ring.take_gap_before(end) {
            let at = usize::try_from(gap.pos.saturating_sub(start))
                .unwrap_or(n)
                .min(n);
            if at > cursor {
                self.send_block(cursor * ch, at * ch, false, sink);
                cursor = at;
            }
            self.apply_gap(gap.len);
        }
        if n > cursor {
            self.send_block(cursor * ch, n * ch, eos, sink);
        } else if eos && self.started {
            self.send_eos_marker(sink);
            return true;
        }
        false
    }

    /// The capture-lost ending (§4.B.4 case 3): the remaining frames with
    /// `END_OF_STREAM` on the last datagram, then the EOS marker (3
    /// copies). Nothing if this sender never sent a datagram. Does not
    /// allocate.
    pub fn end_capture_lost(&mut self, ring: &mut CaptureConsumer, sink: &mut dyn DatagramSink) {
        if !self.pump(ring, sink, true) && self.started {
            self.send_eos_marker(sink);
        }
    }

    fn apply_gap(&mut self, len: u64) {
        if !self.started || len == 0 {
            return;
        }
        if len <= self.skip_max {
            // len <= 9600 (192 kHz), so it fits in u32.
            let skip = u32::try_from(len).unwrap_or(u32::MAX);
            self.next_frame_index = self.next_frame_index.wrapping_add(skip);
            self.stats.gaps_skipped.fetch_add(1, Ordering::Relaxed);
        } else {
            self.pending_reset = true;
            self.stats.stream_resets.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Packetizes and sends scratch samples `[from, to)`.
    fn send_block(
        &mut self,
        from: usize,
        to: usize,
        eos_on_last: bool,
        sink: &mut dyn DatagramSink,
    ) {
        let ch = usize::from(self.params.channels.max(1));
        let frames = to.saturating_sub(from) / ch;
        let mut sizes = self.params.packetizer.split(frames).peekable();
        let mut offset = from;
        while let Some(count) = sizes.next() {
            let last = sizes.peek().is_none();
            let len = usize::from(count) * ch;
            let mut flags = 0;
            if last && eos_on_last {
                flags |= FLAG_END_OF_STREAM;
            }
            let header = self.next_header(flags, count);
            let Some(samples) = self.scratch.get(offset..offset + len) else {
                return;
            };
            send_one(&mut self.out, &header, samples, sink, &self.stats);
            offset += len;
            self.advance(count);
        }
    }

    /// Sends the EOS marker: one zero frame, 3 identical copies.
    fn send_eos_marker(&mut self, sink: &mut dyn DatagramSink) {
        let zeros = [0.0f32; 2];
        let ch = usize::from(self.params.channels.clamp(1, 2));
        let header = self.next_header(FLAG_END_OF_STREAM, 1);
        if let Some(samples) = zeros.get(..ch) {
            for _ in 0..EOS_MARKER_COPIES {
                send_one(&mut self.out, &header, samples, sink, &self.stats);
            }
        }
        self.advance(1);
    }

    fn next_header(&mut self, mut flags: u8, frame_count: u16) -> Header {
        if self.pending_reset {
            flags |= FLAG_RESET_STREAM;
            self.next_frame_index = 0;
            self.pending_reset = false;
        }
        Header {
            flags,
            client_id: self.params.client_id,
            channels: self.params.channels,
            session_id: self.params.session_id,
            seq: self.seq,
            frame_index: self.next_frame_index,
            frame_count,
            stream_epoch: self.params.stream_epoch,
        }
    }

    fn advance(&mut self, frame_count: u16) {
        self.seq = self.seq.wrapping_add(1);
        self.next_frame_index = self.next_frame_index.wrapping_add(u32::from(frame_count));
        self.started = true;
    }
}

fn send_one(
    out: &mut [u8; MAX_DATAGRAM_LEN],
    header: &Header,
    samples: &[f32],
    sink: &mut dyn DatagramSink,
    stats: &ClientStats,
) {
    // The packetizer keeps every datagram within 1400 bytes and the header
    // fields are valid by construction, so encoding cannot fail; a failure
    // is counted as a send error rather than a panic.
    let sent = encode(header, samples, out)
        .ok()
        .and_then(|len| out.get(..len))
        .map(|d| sink.send(d));
    match sent {
        Some(Ok(())) => {
            stats.datagrams_sent.fetch_add(1, Ordering::Relaxed);
        }
        _ => {
            stats.send_errors.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// What the sender thread should do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SenderMode {
    /// Keep sending.
    Run = 0,
    /// Stop now without `END_OF_STREAM` (the session already ended).
    Abort = 1,
    /// Send what remains with `END_OF_STREAM`, then stop (clean stop).
    FinishEos = 2,
    /// The capture was lost: [`SenderCore::end_capture_lost`], then stop.
    CaptureLost = 3,
}

/// A running sender thread.
pub struct SenderThread {
    mode: Arc<AtomicU8>,
    handle: JoinHandle<(CaptureConsumer, u32)>,
    priority: Option<Priority>,
}

impl SenderThread {
    /// The thread's priority outcome, or `None` if it did not report
    /// within [`PRIORITY_REPORT_WAIT`].
    pub fn priority(&self) -> Option<Priority> {
        self.priority
    }

    /// The thread handle, for the capture callback's wake registration.
    pub fn thread(&self) -> &thread::Thread {
        self.handle.thread()
    }

    /// Tells the thread to stop in `mode`, wakes it and joins it, returning
    /// the ring consumer and the `seq` the next datagram of the session
    /// would carry. A panic on the sender thread is re-raised.
    pub fn finish(self, mode: SenderMode) -> (CaptureConsumer, u32) {
        self.mode.store(mode as u8, Ordering::Release);
        self.handle.thread().unpark();
        match self.handle.join() {
            Ok(ring) => ring,
            Err(p) => std::panic::resume_unwind(p),
        }
    }
}

/// Starts the sender thread for one session. It first elevates itself and
/// reports the outcome (returned in [`SenderThread::priority`] before this
/// function returns), discards stale ring content, then sends until told
/// to finish. Between pumps it parks for at most `safety_park`
/// ([`SAFETY_PARK`] in the runtime); the capture callback's unpark is the
/// real wake.
///
/// # Errors
///
/// The thread could not be spawned; `ring` is lost with it, which the
/// caller treats as fatal.
pub fn spawn_sender(
    params: StreamParams,
    ring: CaptureConsumer,
    sink: Box<dyn DatagramSink + Send>,
    stats: Arc<ClientStats>,
    safety_park: Duration,
) -> io::Result<SenderThread> {
    spawn_sender_with_hook(params, ring, sink, stats, safety_park, None)
}

/// A test's sync point: called on the sender thread just before each
/// `park_timeout`. `None` in production (one branch per park).
pub(crate) type BeforePark = Box<dyn FnMut() + Send>;

/// [`spawn_sender`] with an optional [`BeforePark`] hook.
///
/// # Errors
///
/// As [`spawn_sender`].
pub(crate) fn spawn_sender_with_hook(
    params: StreamParams,
    mut ring: CaptureConsumer,
    mut sink: Box<dyn DatagramSink + Send>,
    stats: Arc<ClientStats>,
    safety_park: Duration,
    mut before_park: Option<BeforePark>,
) -> io::Result<SenderThread> {
    let mode = Arc::new(AtomicU8::new(SenderMode::Run as u8));
    let thread_mode = Arc::clone(&mode);
    let mut core = SenderCore::new(params, ring.capacity_samples(), stats);
    let (priority_tx, priority_rx) = std::sync::mpsc::sync_channel(1);
    let handle = thread::Builder::new()
        .name("lanmixer-sender".to_owned())
        .spawn(move || {
            let (_priority, outcome) = thread_priority::elevate_current_thread();
            let _ = priority_tx.send(outcome);
            drop(priority_tx);
            core.discard_stale(&mut ring);
            loop {
                let m = thread_mode.load(Ordering::Acquire);
                if m == SenderMode::Abort as u8 {
                    break;
                }
                if m == SenderMode::FinishEos as u8 {
                    core.pump(&mut ring, sink.as_mut(), true);
                    break;
                }
                if m == SenderMode::CaptureLost as u8 {
                    core.end_capture_lost(&mut ring, sink.as_mut());
                    break;
                }
                core.pump(&mut ring, sink.as_mut(), false);
                if let Some(hook) = before_park.as_mut() {
                    hook();
                }
                thread::park_timeout(safety_park);
            }
            (ring, core.next_seq())
        })?;
    let priority = priority_rx.recv_timeout(PRIORITY_REPORT_WAIT).ok();
    Ok(SenderThread {
        mode,
        handle,
        priority,
    })
}
