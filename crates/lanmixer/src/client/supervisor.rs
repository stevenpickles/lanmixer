//! Capture supervision: open, fault detection and re-init (SPEC §6.2,
//! §4.C; story fc1f21).
//!
//! [`spawn_supervisor`] starts the capture thread (`lanmixer-capture`). A
//! capture is opened, started, stopped and dropped on this one thread
//! (captures need not be `Send`), through a [`CaptureOpener`]: on Windows
//! `WasapiCapture::open(client.capture_device)`, for the mock the
//! `MockCapture` constructor. The thread:
//!
//! 1. Opens the first capture ([`open_capture`]), allocates its capture
//!    ring and starts it, and reports the [`CaptureLink`] (or the error) to
//!    [`spawn_supervisor`], which returns it. A failed first open ends the
//!    thread; the caller decides whether to retry (SPEC §4.C: only an
//!    unsupported format is retried at startup).
//! 2. Polls [`AudioCapture::is_faulted`] every [`RetryTiming::poll`]
//!    (50 ms). On a fault it stops the capture, logs the stop error at
//!    WARN with the `client.capture_device` key path, counts
//!    [`ClientStats::capture_faults`], and sends [`CaptureEvent::Lost`]
//!    to the session thread, *after* the stop, so the sender's final drain
//!    sees every frame the capture delivered. The session thread ends the
//!    sender's timeline (§4.B.4 case 3) and keeps the control session.
//! 3. Re-opens: the first attempt at once, the second
//!    [`RetryTiming::first_retry`] (1 s) after the first failure, then
//!    every [`RetryTiming::retry`] (5 s). Every error is retried, and so
//!    is a format that cannot be packetized or has more than 2 channels
//!    after the backend's downmix. A failed attempt counts
//!    [`ClientStats::capture_open_failures`] and is logged at WARN when its
//!    text differs from the previous attempt's, else at most once per 60 s
//!    with the attempts since the last line (the server's 06af49 rule).
//! 4. On success it allocates a new capture ring for the new format (here,
//!    never in the callback), starts the capture into it, logs
//!    `capture reopened` at INFO (`fs_in`, channels,
//!    `capture_block_frames`, failed attempts, time away), counts
//!    [`ClientStats::capture_reopens`] and sends [`CaptureEvent::Ready`].
//!    The session thread rebuilds its `client_hello` from it and, with a
//!    live session, sends `format_update` (§4.B.5).
//!
//! A stop request ends every wait at once. An open that hangs is not
//! interrupted: a stop during it waits for the open's own timeout (about
//! 20 s at most on Windows). A capture error at the stop (a fault that
//! raced the request, say) is logged at WARN with the same key as a fault
//! and is not returned and not counted in `capture_faults`:
//! [`Supervisor::stop`] returns `()`, so a requested stop never fails.
//!
//! The old ring's producer is dropped here, with the stopped capture's
//! callback; its consumer is dropped on the session thread. Nothing is
//! freed on an audio thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use lanmixer_audio::{AudioCapture, AudioError};
use lanmixer_protocol::packet::Packetizer;
use tracing::{info, warn};

use super::ClientStats;
use super::capture::{CaptureConsumer, WakeRegistrar, capture_ring};
use crate::reopen_log::ReopenLog;

/// Opens a capture stream (not started). Called on the capture thread
/// only; the stream it returns never leaves that thread.
pub type CaptureOpener = Arc<dyn Fn() -> Result<Box<dyn AudioCapture>, AudioError> + Send + Sync>;

/// The key path capture errors are logged with.
pub const CAPTURE_KEY: &str = "client.capture_device";

/// The re-init schedule. [`RetryTiming::default`] is the SPEC's (§4.C,
/// Appendix B.1); tests shorten it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryTiming {
    /// The fault poll period (at most 50 ms, story fc1f21 R1).
    pub poll: Duration,
    /// Delay before the second attempt, after the first failure.
    pub first_retry: Duration,
    /// Delay between later attempts, and the startup retry for an
    /// unsupported format.
    pub retry: Duration,
}

impl Default for RetryTiming {
    fn default() -> Self {
        Self {
            poll: Duration::from_millis(50),
            first_retry: Duration::from_secs(1),
            retry: Duration::from_secs(5),
        }
    }
}

/// The format of a running capture, as the stream carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkFormat {
    /// `fs_in`.
    pub sample_rate: u32,
    /// 1 or 2.
    pub channels: u8,
    /// [`AudioCapture::period_frames`]: `client_hello.capture_block_frames`.
    pub period_frames: u32,
}

/// The session thread's end of a running capture: its ring consumer, the
/// wake registrar of its callback, and its format.
pub struct CaptureLink {
    /// Sender end of the capture ring.
    pub ring: CaptureConsumer,
    /// Wake mailbox of the capture callback.
    pub wake: WakeRegistrar,
    /// The capture's format.
    pub format: LinkFormat,
}

/// What the capture thread tells the session thread.
pub enum CaptureEvent {
    /// The capture faulted and was stopped; no frame follows on its ring.
    Lost,
    /// A new capture runs (after a [`Lost`](Self::Lost)).
    Ready(CaptureLink),
}

/// Why opening a capture failed.
#[derive(Debug)]
pub enum OpenError {
    /// The opener failed.
    Open(AudioError),
    /// The format cannot be streamed (SPEC §4.C).
    Format(String),
    /// `AudioCapture::start` failed.
    Start(AudioError),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Open(e) => write!(f, "{e}"),
            Self::Format(m) => write!(f, "unsupported capture format: {m}"),
            Self::Start(e) => write!(f, "capture failed to start: {e}"),
        }
    }
}

/// Checks that `capture`'s format can be streamed with
/// `packet_duration_ms` (§4.C: a listed rate, 1 or 2 channels); returns
/// the channel count.
///
/// # Errors
///
/// The reason, stating the format.
pub fn check_format(capture: &dyn AudioCapture, packet_duration_ms: u8) -> Result<u8, String> {
    let format = capture.format();
    let channels = u8::try_from(format.channels)
        .ok()
        .filter(|c| (1..=2).contains(c))
        .ok_or_else(|| format!("{} Hz, {} channels", format.sample_rate, format.channels))?;
    Packetizer::new(format.sample_rate, channels, packet_duration_ms).map_err(|e| {
        format!(
            "{} Hz, {} channels, {} ms packets: {e}",
            format.sample_rate, channels, packet_duration_ms
        )
    })?;
    Ok(channels)
}

/// Checks `capture`'s format, allocates its capture ring and starts it.
/// On error the capture is dropped (stopped).
///
/// # Errors
///
/// [`OpenError::Format`] or [`OpenError::Start`].
pub fn start_capture(
    capture: &mut dyn AudioCapture,
    packet_duration_ms: u8,
    stats: &Arc<ClientStats>,
) -> Result<CaptureLink, OpenError> {
    let channels = check_format(capture, packet_duration_ms).map_err(OpenError::Format)?;
    let format = capture.format();
    let (mut producer, ring, wake) =
        capture_ring(format.sample_rate, format.channels, Arc::clone(stats));
    capture
        .start(Box::new(move |samples, _info| producer.push_block(samples)))
        .map_err(OpenError::Start)?;
    Ok(CaptureLink {
        ring,
        wake,
        format: LinkFormat {
            sample_rate: format.sample_rate,
            channels,
            period_frames: capture.period_frames(),
        },
    })
}

/// Opens a capture with `opener` and starts it ([`start_capture`]).
///
/// # Errors
///
/// [`OpenError`].
pub fn open_capture(
    opener: &CaptureOpener,
    packet_duration_ms: u8,
    stats: &Arc<ClientStats>,
) -> Result<(Box<dyn AudioCapture>, CaptureLink), OpenError> {
    let mut capture = opener().map_err(OpenError::Open)?;
    let link = start_capture(capture.as_mut(), packet_duration_ms, stats)?;
    Ok((capture, link))
}

/// The running capture thread.
pub struct Supervisor {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

impl Supervisor {
    /// Stops the capture thread: it stops its capture (if one runs) and
    /// exits. A capture error at this stop (for example a fault that raced
    /// the request) is logged at WARN by the thread and is not returned. A
    /// panic on the thread is re-raised.
    pub fn stop(self) {
        self.stop.store(true, Ordering::Release);
        self.handle.thread().unpark();
        if let Err(p) = self.handle.join() {
            std::panic::resume_unwind(p);
        }
    }
}

/// Spawns the capture thread, which opens and starts the first capture
/// and reports it before this function returns; then it supervises it
/// (module docs) and sends [`CaptureEvent`]s on `events`.
///
/// # Errors
///
/// The first open's error (the thread has ended), or a spawn error as
/// [`OpenError::Open`] with [`AudioError::Io`].
pub fn spawn_supervisor(
    opener: CaptureOpener,
    packet_duration_ms: u8,
    stats: Arc<ClientStats>,
    events: Sender<CaptureEvent>,
    timing: RetryTiming,
) -> Result<(Supervisor, CaptureLink), OpenError> {
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let (first_tx, first_rx) = mpsc::sync_channel(1);
    let handle = thread::Builder::new()
        .name("lanmixer-capture".to_owned())
        .spawn(move || {
            let capture = match open_capture(&opener, packet_duration_ms, &stats) {
                Ok((capture, link)) => {
                    let _ = first_tx.send(Ok(link));
                    capture
                }
                Err(e) => {
                    let _ = first_tx.send(Err(e));
                    return;
                }
            };
            drop(first_tx);
            let sup = Supervise {
                opener,
                packet_duration_ms,
                stats,
                events,
                stop: thread_stop,
                timing,
            };
            sup.run(capture)
        })
        .map_err(|e| OpenError::Open(AudioError::Io(e)))?;
    let first = first_rx
        .recv()
        .unwrap_or_else(|_| Err(OpenError::Open(AudioError::Stopped)));
    match first {
        Ok(link) => Ok((Supervisor { stop, handle }, link)),
        Err(e) => {
            let _ = handle.join();
            Err(e)
        }
    }
}

/// The capture thread's state after the first open.
struct Supervise {
    opener: CaptureOpener,
    packet_duration_ms: u8,
    stats: Arc<ClientStats>,
    events: Sender<CaptureEvent>,
    stop: Arc<AtomicBool>,
    timing: RetryTiming,
}

impl Supervise {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    /// Parks until `deadline` or a stop request; true if stopped.
    fn wait_until(&self, deadline: Instant) -> bool {
        loop {
            if self.stopped() {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            thread::park_timeout(deadline - now);
        }
    }

    fn run(self, mut capture: Box<dyn AudioCapture>) {
        loop {
            while !capture.is_faulted() {
                if self.stopped() {
                    if let Err(e) = capture.stop() {
                        warn!(key = CAPTURE_KEY, error = %e, "capture stop failed at shutdown");
                    }
                    return;
                }
                thread::park_timeout(self.timing.poll);
            }
            let error = match capture.stop() {
                Ok(()) => "the stream reported a fault".to_owned(),
                Err(e) => e.to_string(),
            };
            drop(capture);
            self.stats.capture_faults.fetch_add(1, Ordering::Relaxed);
            warn!(key = CAPTURE_KEY, %error, "capture faulted; re-initializing");
            let _ = self.events.send(CaptureEvent::Lost);
            match self.reopen() {
                Some(c) => capture = c,
                None => return,
            }
        }
    }

    /// The retry loop; `None` on a stop request.
    fn reopen(&self) -> Option<Box<dyn AudioCapture>> {
        let lost_at = Instant::now();
        let mut log = ReopenLog::new(lost_at);
        let mut next = lost_at;
        let mut failures = 0u32;
        loop {
            if self.wait_until(next) {
                return None;
            }
            match open_capture(&self.opener, self.packet_duration_ms, &self.stats) {
                Ok((capture, link)) => {
                    let (failed, away) = log.reopened(Instant::now());
                    self.stats.capture_reopens.fetch_add(1, Ordering::Relaxed);
                    info!(
                        key = CAPTURE_KEY,
                        fs_in = link.format.sample_rate,
                        channels = link.format.channels,
                        capture_block_frames = link.format.period_frames,
                        failed_attempts = failed,
                        away_ms = u64::try_from(away.as_millis()).unwrap_or(u64::MAX),
                        "capture reopened"
                    );
                    let _ = self.events.send(CaptureEvent::Ready(link));
                    return Some(capture);
                }
                Err(e) => {
                    failures += 1;
                    self.stats
                        .capture_open_failures
                        .fetch_add(1, Ordering::Relaxed);
                    let message = e.to_string();
                    let failed_at = Instant::now();
                    if let Some(attempts) = log.failed(&message, failed_at) {
                        warn!(
                            key = CAPTURE_KEY,
                            %message,
                            attempts,
                            "capture reopen failed (a repeat is logged at most once per 60 s)"
                        );
                    }
                    let delay = if failures == 1 {
                        self.timing.first_retry
                    } else {
                        self.timing.retry
                    };
                    next = failed_at + delay;
                }
            }
        }
    }
}
