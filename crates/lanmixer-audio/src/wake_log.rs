//! The WASAPI render wake log (story c59652, SPEC §6.1 "Wake log"): an
//! opt-in diagnostic that records every wake of the render loop to a text
//! file.
//!
//! The server turns it on with the environment variable
//! `LANMIXER_WAKE_LOG=<file path>`: it calls [`WakeLog::create`] once at
//! start (which truncates the file) and passes the log to
//! `WasapiPlayback::begin_open_with_log` (Windows) at every open.
//!
//! Real-time split (SPEC §5.1):
//!
//! * On the render thread, per wake: one extra `monotonic_ns()` and one
//!   wait-free push of a record into a fixed-capacity SPSC ring. A full
//!   ring drops the record and counts it in an atomic. Nothing else: no
//!   allocation, lock, system call or formatting.
//! * The ring (8192 records) is allocated at open, on the thread that
//!   begins the open, before `IAudioClient::Start`.
//! * A writer thread, `lanmixer-wake-log`, owned by the stream, drains the
//!   ring every 100 ms, formats and writes the lines, and flushes at least
//!   every 0.5 s. It is joined at stop after a last drain. It holds nothing
//!   the render thread waits on.
//!
//! File format, one stream open after another (appended):
//!
//! ```text
//! # open unix_ns=<wall clock> monotonic_ns=<same instant> device="<name>" fs=<Hz> period_frames=<n> buffer_frames=<n>
//! <t_wake_ns>,<t_done_ns>,<padding>,<frames>,<timed_out 0|1>
//! # dropped total=<n>
//! ```
//!
//! The `# dropped` line is written whenever the writer sees the drop count
//! of this stream grow. Everything here is portable; only the stream that
//! feeds it is Windows-only.

use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::monotonic_ns;

/// Records the ring holds (about 85 s of wakes at a 10 ms period).
pub(crate) const WAKE_RING_CAPACITY: usize = 8192;

/// How often the writer drains the ring.
pub(crate) const DRAIN_INTERVAL: Duration = Duration::from_millis(100);

/// The writer flushes the file at least this often (a killed server loses
/// at most about this much).
pub(crate) const FLUSH_INTERVAL: Duration = Duration::from_millis(500);

/// Name of the writer thread.
const THREAD_NAME: &str = "lanmixer-wake-log";

/// The wake log target: a file created (truncated) by [`WakeLog::create`].
/// Each stream opened with it appends its own `# open` header and records.
///
/// The path comes from the environment of the user who starts the server
/// and is written with that user's rights; nothing received from the
/// network reaches the log (PLAN §6 item 15).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WakeLog {
    path: PathBuf,
}

impl WakeLog {
    /// Creates `path`, or truncates it when it exists.
    ///
    /// # Errors
    ///
    /// The I/O error when the file cannot be created.
    pub fn create(path: impl Into<PathBuf>) -> io::Result<Self> {
        let path = path.into();
        File::create(&path)?;
        Ok(Self { path })
    }

    /// The file written.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// One wake of the render loop that returned without a device error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WakeRecord {
    /// `monotonic_ns()` right after the wait (the block's
    /// `BlockInfo::timestamp_ns`).
    pub t_wake_ns: u64,
    /// `monotonic_ns()` after the write was released, or after the padding
    /// read when no frame was written.
    pub t_done_ns: u64,
    /// `GetCurrentPadding` at the wake, frames.
    pub padding: u32,
    /// Frames written.
    pub frames: u32,
    /// The bounded wait timed out.
    pub timed_out: bool,
}

/// The render thread's end of the ring.
pub(crate) struct WakeTracer {
    producer: rtrb::Producer<WakeRecord>,
    dropped: Arc<AtomicU64>,
}

impl WakeTracer {
    /// Wait-free: pushes `rec`, or counts it as dropped when the ring is
    /// full. No allocation, lock or system call.
    #[inline]
    pub(crate) fn push(&mut self, rec: WakeRecord) {
        if self.producer.push(rec).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// The writer's end of the ring.
pub(crate) struct WakeDrain {
    consumer: rtrb::Consumer<WakeRecord>,
    dropped: Arc<AtomicU64>,
}

#[cfg(test)]
impl WakeDrain {
    /// The next record, for tests.
    pub(crate) fn pop(&mut self) -> Option<WakeRecord> {
        self.consumer.pop().ok()
    }

    /// The drop count, for tests.
    pub(crate) fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

/// A ring of `capacity` records. Allocates; call it off the audio thread.
pub(crate) fn wake_ring(capacity: usize) -> (WakeTracer, WakeDrain) {
    let (producer, consumer) = rtrb::RingBuffer::new(capacity);
    let dropped = Arc::new(AtomicU64::new(0));
    (
        WakeTracer {
            producer,
            dropped: Arc::clone(&dropped),
        },
        WakeDrain { consumer, dropped },
    )
}

/// What the `# open` header says about the stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WakeHeader {
    /// The endpoint's friendly name.
    pub device: String,
    /// The stream rate, Hz.
    pub fs: u32,
    /// The initialized period, frames.
    pub period_frames: u32,
    /// The device buffer, frames.
    pub buffer_frames: u32,
}

/// The writer thread of one stream. [`WakeWriter::finish`] (or drop) stops
/// it after a last drain and joins it.
pub(crate) struct WakeWriter {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<io::Result<()>>>,
}

impl WakeWriter {
    /// Opens `log` for appending and spawns the writer, which first writes
    /// the `# open` header.
    ///
    /// # Errors
    ///
    /// The file cannot be opened or the thread cannot be spawned.
    pub(crate) fn spawn(log: &WakeLog, header: WakeHeader, drain: WakeDrain) -> io::Result<Self> {
        let file = OpenOptions::new()
            .append(true)
            .create(true)
            .open(&log.path)?;
        let (stop_tx, stop_rx) = channel::<()>();
        let thread = std::thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(move || {
                let mut out = BufWriter::new(file);
                write_header(&mut out, &header)?;
                out.flush()?;
                let mut drain = drain;
                let mut seen_dropped = 0u64;
                let mut last_flush = Instant::now();
                loop {
                    // Ok (never sent) or Disconnected: the owner stops us.
                    let stopping = !matches!(
                        stop_rx.recv_timeout(DRAIN_INTERVAL),
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                    );
                    drain_into(&mut out, &mut drain, &mut seen_dropped)?;
                    if stopping {
                        out.flush()?;
                        return Ok(());
                    }
                    if last_flush.elapsed() >= FLUSH_INTERVAL {
                        out.flush()?;
                        last_flush = Instant::now();
                    }
                }
            })?;
        Ok(Self {
            stop: Some(stop_tx),
            thread: Some(thread),
        })
    }

    /// Stops the writer after a last drain and joins it. Call it after the
    /// render thread has ended, so the drain sees every record.
    ///
    /// # Errors
    ///
    /// The first write error of the writer (it stopped writing there).
    pub(crate) fn finish(mut self) -> io::Result<()> {
        self.stop_and_join()
    }

    fn stop_and_join(&mut self) -> io::Result<()> {
        self.stop = None;
        match self.thread.take() {
            Some(t) => t
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("the wake log writer panicked"))),
            None => Ok(()),
        }
    }
}

impl Drop for WakeWriter {
    fn drop(&mut self) {
        let _ = self.stop_and_join();
    }
}

/// Writes the `# open` header with the current wall clock and
/// `monotonic_ns()` read together.
fn write_header(out: &mut impl Write, h: &WakeHeader) -> io::Result<()> {
    let mono = monotonic_ns();
    let unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
    writeln!(
        out,
        "# open unix_ns={unix} monotonic_ns={mono} device={:?} fs={} period_frames={} buffer_frames={}",
        h.device, h.fs, h.period_frames, h.buffer_frames
    )
}

/// Writes every record in the ring, then a `# dropped` line when the drop
/// count grew since `seen`.
fn drain_into(out: &mut impl Write, drain: &mut WakeDrain, seen: &mut u64) -> io::Result<()> {
    while let Ok(r) = drain.consumer.pop() {
        writeln!(
            out,
            "{},{},{},{},{}",
            r.t_wake_ns,
            r.t_done_ns,
            r.padding,
            r.frames,
            u8::from(r.timed_out)
        )?;
    }
    let dropped = drain.dropped.load(Ordering::Relaxed);
    if dropped > *seen {
        *seen = dropped;
        writeln!(out, "# dropped total={dropped}")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(i: u64) -> WakeRecord {
        WakeRecord {
            t_wake_ns: 1_000 * i,
            t_done_ns: 1_000 * i + 50,
            padding: u32::try_from(i).unwrap(),
            frames: 480,
            timed_out: i % 2 == 1,
        }
    }

    fn line(i: u64) -> String {
        format!("{},{},{},480,{}", 1_000 * i, 1_000 * i + 50, i, i % 2)
    }

    fn temp_log(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("lanmixer-audio-tests");
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(format!("{name}-{}.log", std::process::id()))
    }

    /// Records appear in order after the `# open` header, a `# dropped`
    /// line follows when the counter grew, and the file is complete when
    /// `finish` returns. A second stream appends its own header.
    #[test]
    fn wake_log_writer_writes_header_records_and_drops_in_order() {
        let path = temp_log("wake-log-writer");
        std::fs::write(&path, "stale content\n").unwrap();
        let log = WakeLog::create(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "", "truncated");
        let header = WakeHeader {
            device: "Speakers (Test \"A\")".to_owned(),
            fs: 48_000,
            period_frames: 480,
            buffer_frames: 1056,
        };

        // A ring of 4: records 0 to 3 fit, 4 and 5 are dropped before the
        // writer starts; after it has drained, 6 and 7 go through.
        let (mut tracer, drain) = wake_ring(4);
        for i in 0..6 {
            tracer.push(rec(i));
        }
        assert_eq!(tracer.dropped.load(Ordering::Relaxed), 2);
        let w = WakeWriter::spawn(&log, header.clone(), drain).unwrap();
        let t = Instant::now();
        while tracer.producer.slots() < 4 {
            assert!(t.elapsed() < Duration::from_secs(5), "writer did not drain");
            std::thread::sleep(Duration::from_millis(5));
        }
        tracer.push(rec(6));
        tracer.push(rec(7));
        drop(tracer);
        w.finish().unwrap();

        // A reopen: a second stream appends.
        let (mut tracer, drain) = wake_ring(4);
        tracer.push(rec(8));
        let w = WakeWriter::spawn(&log, header, drain).unwrap();
        drop(tracer);
        w.finish().unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        let open = |l: &str| {
            assert!(l.starts_with("# open unix_ns="), "{l}");
            assert!(
                l.ends_with(
                    " device=\"Speakers (Test \\\"A\\\")\" fs=48000 period_frames=480 buffer_frames=1056"
                ),
                "{l}"
            );
            let unix: u64 = field(l, "unix_ns=");
            assert!(unix > 1_600_000_000_000_000_000, "{l}");
            let _mono: u64 = field(l, "monotonic_ns=");
        };
        assert_eq!(lines.len(), 1 + 4 + 1 + 2 + 1 + 1, "{text}");
        open(lines[0]);
        for i in 0..4 {
            assert_eq!(lines[1 + i], line(i as u64));
        }
        assert_eq!(lines[5], "# dropped total=2");
        assert_eq!(lines[6], line(6));
        assert_eq!(lines[7], line(7));
        open(lines[8]);
        assert_eq!(lines[9], line(8));
        let _ = std::fs::remove_file(&path);
    }

    fn field(l: &str, key: &str) -> u64 {
        let rest = &l[l.find(key).unwrap() + key.len()..];
        rest.split(' ').next().unwrap().parse().unwrap()
    }

    #[test]
    fn wake_log_create_fails_for_a_missing_directory() {
        let path = temp_log("no-such-dir").join("x").join("wake.log");
        assert!(WakeLog::create(&path).is_err());
        assert!(!path.exists());
    }
}
