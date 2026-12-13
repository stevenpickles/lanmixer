//! Mock device core: block schedule, sample generation, virtual-clock
//! scheduler and wall-clock driver thread.
//!
//! Locking (test harness only; the callbacks themselves never lock): the
//! clock's device list is locked only while scanning for the next event, and
//! each device's state is locked while its callback runs. `stop` locks the
//! same state, which is how it waits for an in-flight callback. Lock order
//! is always device list, then device state. Real backends must not copy
//! this per-callback lock (see the crate docs, "Real-time contract").
//!
//! Because `start`, `stop` and `set_tap` take that lock (and the wall-clock
//! `stop` joins the driver thread), calling one of them from inside the same
//! stream's callback would wait for itself forever. A thread-local records
//! which device is firing on the current thread, and those methods panic
//! instead of hanging.

use std::cell::Cell;
use std::f64::consts::TAU;
use std::fmt;
use std::mem;
use std::panic::{self, AssertUnwindSafe};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::rng::SplitMix64;
use super::wav::{FinalizeTimes, WavWriter};
use crate::thread_priority::Priority;
use crate::{AudioError, BlockInfo, CaptureCallback, PlaybackCallback, monotonic_ns};

/// The longest `Stream::start` waits for an elevated driver thread to
/// store its outcome.
const PRIORITY_REPORT_WAIT: Duration = Duration::from_secs(2);

/// Longest single sleep of the wall-clock driver; bounds `stop` latency.
const WALL_SLEEP_SLICE: Duration = Duration::from_millis(2);

/// The longest delay of one kind seen by a wall-clock driver thread, and
/// when it ended (story `8e80f2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WorstDelay {
    /// The delay; zero if none was recorded.
    pub duration: Duration,
    /// [`monotonic_ns`] at its end; 0 if none was recorded.
    pub at_ns: u64,
}

/// What a wall-clock playback driver thread measured of its own blocks
/// (story `8e80f2`), each the worst since the stream was created or the
/// record was last reset. The three
/// kinds split the time between two blocks by who spent it:
///
/// * `wake`: how much later than asked one of the driver's sleeps returned
///   (each sleep is at most 2 ms). This is the host's scheduling: the
///   thread was runnable, or should have been, and did not run.
/// * `callback`: how long one render callback ran. This is the code under
///   test (the server's render path), not the host.
/// * `output`: how long writing one block to the WAV file took (or the
///   output tap ran), including a stall injected by
///   `inject_wav_sink_stall` (WAV sink only). For the WAV sink
///   this is the host's file I/O.
///
/// Not recorded in any kind: the wait for the device lock before a block
/// fires, the time from the due check to the block's timestamp, and the
/// driver's own bookkeeping between a block's end and the next due check. On a
/// running wall-clock stream the lock is uncontended (`stop` joins the
/// driver first, `Device::delays` reads atomics, and a tap swap never
/// applies to a WAV sink), so these windows are microseconds; a host stall
/// that falls in one is in no kind, and so is no evidence for a test.
///
/// On the virtual clock nothing is recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DriverDelays {
    /// Worst sleep overshoot.
    pub wake: WorstDelay,
    /// Longest callback.
    pub callback: WorstDelay,
    /// Longest output write (or tap).
    pub output: WorstDelay,
}

/// The last block a wall-clock playback driver fired before it ended
/// (story `11a734`), from the clock reads the driver makes for its
/// [`DriverDelays`] anyway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastBlock {
    /// [`monotonic_ns`] at the block's start: its timestamp.
    pub start_ns: u64,
    /// How long its render callback ran.
    pub callback: Duration,
    /// How long its output write (or tap) took, an injected stall included.
    pub write: Duration,
    /// [`monotonic_ns`] at its end (after the write).
    pub end_ns: u64,
}

/// What one `stop` of a wall-clock stream spent, step by step (story
/// `11a734`): the driver thread's join, then the device lock, then, for a
/// WAV sink, the file's finalize. All times are [`monotonic_ns`] or
/// durations of it, read on the stopping thread, except `driver_exit` and
/// `last_block`, which the driver thread stored.
///
/// It tells apart why a join took long: the driver was inside a block when
/// the stop was asked (`last_block` ended after `requested_ns`; its
/// `callback` and `write` say which part), the driver was between blocks
/// and did not run (no block ended after the request, and `driver_exit` is
/// long), or the driver ended on time and the join returned late (`join`
/// minus `driver_exit`). The finalize is split into `flush` and `close`
/// (the file is not synced, story `be2d1b`).
///
/// Written once, by the `stop` that joined the driver and finalized; a
/// later `stop` (the drop) leaves it. On the virtual clock nothing is
/// recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopDelays {
    /// [`monotonic_ns`] at the stop request, just before the driver was
    /// told to stop.
    pub requested_ns: u64,
    /// From the request to the return of the driver thread's join (zero
    /// time spent waiting if the stream never started a driver).
    pub join: Duration,
    /// From the request to the driver thread's last statement; zero if the
    /// driver ended before the request or never ran.
    pub driver_exit: Duration,
    /// The last block the driver fired; `None` if it fired none.
    pub last_block: Option<LastBlock>,
    /// From the join's return to the start of the finalize: the device
    /// lock, the phase swap and the drop of the callback.
    pub lock: Duration,
    /// The finalize's buffer flush and size patch writes; zero without a
    /// WAV output.
    pub flush: Duration,
    /// The finalize's close of the file; zero without a WAV output.
    pub close: Duration,
    /// The driver's [`DriverDelays`], read after the join.
    pub driver: DriverDelays,
}

/// `at_ns` relative to `origin_ns`, signed.
struct Relative {
    at_ns: u64,
    origin_ns: u64,
}

impl fmt::Display for Relative {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.at_ns >= self.origin_ns {
            write!(
                f,
                "+{:?}",
                Duration::from_nanos(self.at_ns - self.origin_ns)
            )
        } else {
            write!(
                f,
                "-{:?}",
                Duration::from_nanos(self.origin_ns - self.at_ns)
            )
        }
    }
}

impl fmt::Display for StopDelays {
    /// One line naming every part; times of day are relative to the
    /// request.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rel = |at_ns| Relative {
            at_ns,
            origin_ns: self.requested_ns,
        };
        write!(
            f,
            "driver join {:?} (driver exit {:?}, join after exit {:?}); ",
            self.join,
            self.driver_exit,
            self.join.saturating_sub(self.driver_exit)
        )?;
        match self.last_block {
            Some(b) => write!(
                f,
                "last block start {}, callback {:?}, write {:?}, end {}; ",
                rel(b.start_ns),
                b.callback,
                b.write,
                rel(b.end_ns)
            )?,
            None => write!(f, "last block none; ")?,
        }
        write!(
            f,
            "lock {:?}; flush {:?}; close {:?}; driver worst",
            self.lock, self.flush, self.close
        )?;
        for (name, d) in [
            ("wake", self.driver.wake),
            ("callback", self.driver.callback),
            ("output", self.driver.output),
        ] {
            if d.duration.is_zero() {
                write!(f, " {name} 0s")?;
            } else {
                write!(f, " {name} {:?} ending {}", d.duration, rel(d.at_ns))?;
            }
        }
        Ok(())
    }
}

/// One [`WorstDelay`] as atomics: written by the driver thread only.
#[derive(Default)]
struct WorstCell {
    ns: AtomicU64,
    at_ns: AtomicU64,
}

impl WorstCell {
    /// Records `ns` ending at `at_ns` if it is the longest so far. Single
    /// writer: the driver thread.
    fn record(&self, ns: u64, at_ns: u64) {
        if ns > self.ns.load(Ordering::Relaxed) {
            self.at_ns.store(at_ns, Ordering::Relaxed);
            self.ns.store(ns, Ordering::Release);
        }
    }

    /// Forgets the worst delay. A `record` racing it may keep its value,
    /// which is then the longest since the reset anyway.
    fn reset(&self) {
        self.ns.store(0, Ordering::Release);
        self.at_ns.store(0, Ordering::Relaxed);
    }

    /// A read racing a `record` may pair the new duration with the old
    /// time; the duration is never torn.
    fn get(&self) -> WorstDelay {
        let ns = self.ns.load(Ordering::Acquire);
        WorstDelay {
            duration: Duration::from_nanos(ns),
            at_ns: self.at_ns.load(Ordering::Relaxed),
        }
    }
}

/// The driver thread's delay record and the pending injected stall.
#[derive(Default)]
struct DelayCells {
    wake: WorstCell,
    callback: WorstCell,
    output: WorstCell,
    /// Stall, in ns, to add to the next playback block's output write.
    inject_ns: AtomicU64,
    /// The last playback block's start, callback end and end (story
    /// `11a734`); `block_end_ns` 0: no block fired. Driver thread only.
    block_start_ns: AtomicU64,
    block_called_ns: AtomicU64,
    block_end_ns: AtomicU64,
    /// [`monotonic_ns`] at the driver thread's normal return; 0 before.
    exit_ns: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

thread_local! {
    /// Address of the [`Device`] whose callback (or output tap) is running on
    /// this thread; 0 when none is.
    static FIRING: Cell<usize> = const { Cell::new(0) };
}

/// Marks a device as firing on this thread; restores the previous marker on
/// drop, including when the callback panics.
struct FiringGuard {
    previous: usize,
}

impl FiringGuard {
    fn enter(device: &Device) -> Self {
        Self {
            previous: FIRING.replace(ptr::from_ref(device).addr()),
        }
    }
}

impl Drop for FiringGuard {
    fn drop(&mut self) {
        FIRING.set(self.previous);
    }
}

/// Deterministic virtual time base and event scheduler for mock devices.
///
/// Time is a `u64` count of nanoseconds starting at 0. It only moves when
/// [`run_until`](Self::run_until) or [`run_for`](Self::run_for) is called.
/// Cloning yields another handle to the **same** timeline, so a test can
/// keep one handle while the runtime under test holds devices created from
/// another.
///
/// # Scheduling
///
/// Every started mock device on this clock has a next block event. `run_until`
/// fires all events with time ≤ the target, one at a time, in order of
/// `(time, kind, creation order)`: events at the same nanosecond fire
/// capture devices before playback devices (so a block captured at `t` is
/// visible to a render at `t`), then devices in the order they were created
/// on this clock. Before each callback the clock's time is set to the
/// event's time, so [`now_ns`](Self::now_ns) inside a callback equals the
/// callback's [`BlockInfo::timestamp_ns`].
///
/// Callbacks run on the thread that calls `run_until`, one at a time. A
/// device started from inside a callback is scheduled from the current
/// time; a device stopped from inside another device's callback fires no
/// further events.
#[derive(Clone)]
pub struct VirtualClock {
    shared: Arc<ClockShared>,
}

struct ClockShared {
    now_ns: AtomicU64,
    stepping: AtomicBool,
    next_id: AtomicU64,
    devices: Mutex<Vec<Weak<Device>>>,
}

impl fmt::Debug for VirtualClock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VirtualClock")
            .field("now_ns", &self.now_ns())
            .finish_non_exhaustive()
    }
}

impl Default for VirtualClock {
    fn default() -> Self {
        Self::new()
    }
}

/// Resets the re-entrancy flag, also when a callback panics.
struct SteppingGuard<'a>(&'a AtomicBool);

impl Drop for SteppingGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl VirtualClock {
    /// Creates a clock at time 0 with no devices.
    pub fn new() -> Self {
        Self {
            shared: Arc::new(ClockShared {
                now_ns: AtomicU64::new(0),
                stepping: AtomicBool::new(false),
                next_id: AtomicU64::new(0),
                devices: Mutex::new(Vec::new()),
            }),
        }
    }

    /// Current virtual time in nanoseconds. Lock-free; may be called from
    /// inside callbacks.
    pub fn now_ns(&self) -> u64 {
        self.shared.now_ns.load(Ordering::Acquire)
    }

    /// Fires every pending block event with time ≤ `t_ns` in schedule order
    /// (see the type docs), then sets the time to `t_ns`. Returns the number
    /// of callbacks fired.
    ///
    /// Events due exactly at the current time fire too: a playback stream
    /// started at `now` has its first block due at `now`, so
    /// `run_until(now)` fires it. No event is ever due before the current
    /// time, so if `t_ns` is earlier than the current time nothing fires, and
    /// the time does not move backwards.
    ///
    /// Does not allocate in steady state (asserted by the crate's tests).
    ///
    /// # Panics
    ///
    /// If called re-entrantly from inside a mock callback, or concurrently
    /// from two threads on the same timeline. A panic in a callback
    /// propagates out of this call.
    pub fn run_until(&self, t_ns: u64) -> u64 {
        assert!(
            !self.shared.stepping.swap(true, Ordering::AcqRel),
            "VirtualClock::run_until called re-entrantly or concurrently"
        );
        let _guard = SteppingGuard(&self.shared.stepping);
        let mut fired = 0;
        while let Some((due, device)) = self.next_event(t_ns) {
            self.shared.now_ns.fetch_max(due, Ordering::AcqRel);
            if device.fire_virtual(due) {
                fired += 1;
            }
        }
        self.shared.now_ns.fetch_max(t_ns, Ordering::AcqRel);
        fired
    }

    /// Runs for `duration_ns` from the current time: `run_until(now + d)`.
    ///
    /// # Panics
    ///
    /// As [`run_until`](Self::run_until).
    pub fn run_for(&self, duration_ns: u64) -> u64 {
        self.run_until(self.now_ns().saturating_add(duration_ns))
    }

    /// Earliest event with time ≤ `limit`, by `(time, rank, id)`.
    fn next_event(&self, limit: u64) -> Option<(u64, Arc<Device>)> {
        let devices = lock(&self.shared.devices);
        let mut best: Option<((u64, u8, u64), Arc<Device>)> = None;
        for weak in devices.iter() {
            let Some(device) = weak.upgrade() else {
                continue;
            };
            let Some(due) = device.next_due() else {
                continue;
            };
            if due > limit {
                continue;
            }
            let key = (due, device.rank, device.id);
            if best.as_ref().is_none_or(|(k, _)| key < *k) {
                best = Some((key, device));
            }
        }
        best.map(|((due, _, _), device)| (due, device))
    }

    fn register(&self, device: &Arc<Device>) {
        let mut devices = lock(&self.shared.devices);
        devices.retain(|w| w.strong_count() > 0);
        devices.push(Arc::downgrade(device));
    }

    fn next_id(&self) -> u64 {
        self.shared.next_id.fetch_add(1, Ordering::Relaxed)
    }
}

/// Fixed timing of one mock device.
#[derive(Debug, Clone, Copy)]
pub(super) struct Timing {
    pub(super) channels: u16,
    /// Shortest block, in frames. Equal to `max_frames` for fixed blocks.
    pub(super) min_frames: u32,
    /// Longest block, in frames; the buffer holds this many frames.
    pub(super) max_frames: u32,
    /// Wall (or virtual) nanoseconds per device frame:
    /// `1e9 / (sample_rate · (1 + drift_ppm · 1e-6))`.
    pub(super) ns_per_frame: f64,
    pub(super) jitter_ns: u64,
}

impl Timing {
    /// Timing with every block `block_frames` long.
    pub(super) fn new(
        sample_rate: u32,
        channels: u16,
        block_frames: u32,
        drift_ppm: f64,
        jitter_ns: u64,
    ) -> Self {
        Self {
            channels,
            min_frames: block_frames,
            max_frames: block_frames,
            ns_per_frame: 1e9 / (f64::from(sample_rate) * (1.0 + drift_ppm * 1e-6)),
            jitter_ns,
        }
    }

    /// Makes block lengths a seeded uniform draw from
    /// `min_frames..=max_frames` (validated by the caller: `1 ≤ min ≤ max`).
    pub(super) fn with_variable_blocks(self, min_frames: u32, max_frames: u32) -> Self {
        Self {
            min_frames,
            max_frames,
            ..self
        }
    }

    /// Length of the next block. Draws from `rng` only for variable blocks,
    /// so fixed-block streams keep their jitter sequence.
    fn next_len(&self, rng: &mut SplitMix64) -> u32 {
        if self.min_frames == self.max_frames {
            return self.min_frames;
        }
        let span = u64::from(self.max_frames - self.min_frames);
        // The draw is <= span, so the sum is <= max_frames and fits in u32.
        self.min_frames + rng.next_at_most(span) as u32
    }
}

/// Seeded sine generator. Sample `n` is computed from `n` alone, never by
/// accumulating phase, so long runs do not drift numerically.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sine {
    pub(super) amplitude: f64,
    pub(super) cycles_per_frame: f64,
    pub(super) phase0: f64,
}

impl Sine {
    fn fill(&self, buf: &mut [f32], channels: usize, first_frame: u64) {
        for (frame, n) in buf.chunks_exact_mut(channels).zip(first_frame..) {
            let cycles = n as f64 * self.cycles_per_frame + self.phase0;
            let v = self.amplitude * (TAU * cycles.fract()).sin();
            frame.fill(v as f32);
        }
    }
}

/// What a device does with sample data besides calling the user callback.
pub(super) enum Kind {
    /// Capture: generate a sine into the block before the callback.
    Capture(Sine),
    /// Playback: optionally hand the rendered block on after the callback.
    Playback(Output),
}

pub(super) enum Output {
    Discard,
    Tap(CaptureCallback),
    Wav(WavWriter),
}

pub(super) enum Callback {
    Capture(CaptureCallback),
    Playback(PlaybackCallback),
}

/// Block schedule of a running device. A block's ideal time is computed
/// from its integer device-frame position (never accumulated):
/// `t0 + round(f · ns_per_frame)`, where `f` is the frame just after the
/// block for capture (the block is complete) and the block's first frame for
/// playback (the device needs it now). With fixed blocks of `B` frames this
/// is `(k + 1) · B` and `k · B` for block `k`. Jitter delays delivery by
/// `0..=jitter_ns`, clamped so delivery times never decrease.
///
/// Per block, the length is drawn first (variable blocks only), then the
/// jitter.
struct Schedule {
    t0: u64,
    /// True for capture: the ideal time is at the block's end.
    at_end: bool,
    /// Device frame index of the current block's first frame.
    frame: u64,
    /// Current block length in frames.
    len: u32,
    due: u64,
}

impl Schedule {
    fn ideal(&self, timing: &Timing) -> u64 {
        let frames = if self.at_end {
            self.frame + u64::from(self.len)
        } else {
            self.frame
        };
        // f64 -> u64 `as` saturates; the product stays far below 2^63.
        self.t0
            .saturating_add((frames as f64 * timing.ns_per_frame).round() as u64)
    }

    fn new(t0: u64, at_end: bool, timing: &Timing, rng: &mut SplitMix64) -> Self {
        let mut s = Self {
            t0,
            at_end,
            frame: 0,
            len: timing.next_len(rng),
            due: 0,
        };
        s.due = s.ideal(timing) + rng.next_at_most(timing.jitter_ns);
        s
    }

    fn advance(&mut self, timing: &Timing, rng: &mut SplitMix64) {
        self.frame += u64::from(self.len);
        self.len = timing.next_len(rng);
        let jittered = self.ideal(timing) + rng.next_at_most(timing.jitter_ns);
        self.due = jittered.max(self.due);
    }
}

enum Phase {
    Idle,
    Running {
        schedule: Schedule,
        callback: Callback,
    },
    Stopped,
}

struct State {
    kind: Kind,
    phase: Phase,
    /// One block of the longest possible length, allocated at construction.
    buffer: Vec<f32>,
    /// Seeded source for block lengths (variable blocks) and jitter.
    rng: SplitMix64,
}

pub(super) struct Device {
    id: u64,
    /// 0 for capture, 1 for playback: the tie-break between kinds.
    rank: u8,
    timing: Timing,
    state: Mutex<State>,
    stop_requested: AtomicBool,
    /// The outcome of the driver thread's elevation ([`Priority::to_bits`]),
    /// 0 for none. Stored by the wall-clock driver thread before its loop,
    /// and only with `elevate` (story a567ca).
    priority: AtomicU64,
    /// Written by the wall-clock driver thread only.
    delays: DelayCells,
    /// The stop record (wall clock only), shared with the WAV sink registry
    /// so that it outlives the device.
    stop_record: Arc<OnceLock<StopDelays>>,
}

impl Device {
    /// The wall-clock driver's delay record (all zero on the virtual clock).
    pub(super) fn delays(&self) -> DriverDelays {
        DriverDelays {
            wake: self.delays.wake.get(),
            callback: self.delays.callback.get(),
            output: self.delays.output.get(),
        }
    }

    /// The record of this device's stop (wall clock only), once stopped.
    pub(super) fn stop_delays(&self) -> Option<StopDelays> {
        self.stop_record.get().copied()
    }

    /// The cell holding the stop record, to keep it past the device.
    pub(super) fn stop_record(&self) -> Arc<OnceLock<StopDelays>> {
        Arc::clone(&self.stop_record)
    }

    /// The last playback block the driver fired. Read after the driver
    /// thread's join, which orders the driver's relaxed stores before it.
    fn last_block(&self) -> Option<LastBlock> {
        let d = &self.delays;
        let end_ns = d.block_end_ns.load(Ordering::Relaxed);
        if end_ns == 0 {
            return None;
        }
        let start_ns = d.block_start_ns.load(Ordering::Relaxed);
        let called_ns = d.block_called_ns.load(Ordering::Relaxed);
        Some(LastBlock {
            start_ns,
            callback: Duration::from_nanos(called_ns.saturating_sub(start_ns)),
            write: Duration::from_nanos(end_ns.saturating_sub(called_ns)),
            end_ns,
        })
    }

    /// Clears the delay record, so that it covers only what follows (for
    /// example, not the creation of the WAV file).
    pub(super) fn reset_delays(&self) {
        self.delays.wake.reset();
        self.delays.callback.reset();
        self.delays.output.reset();
    }

    /// Test fault injection (story `8e80f2`): the next playback block that
    /// the wall-clock driver fires blocks its thread for `stall` after its
    /// output write, as a blocked file write would, and counts it in the
    /// `output` delay. Ignored on the virtual clock and by capture devices.
    /// Test only: nothing in the shipped code calls it, and without a call
    /// the driver never stalls (one relaxed atomic load per block).
    pub(super) fn inject_output_stall(&self, stall: Duration) {
        let ns = u64::try_from(stall.as_nanos()).unwrap_or(u64::MAX);
        self.delays.inject_ns.store(ns, Ordering::Release);
    }

    /// Latches a write error in the WAV writer, if any, so the stop's
    /// finalize fails (story 2c1a06). Test only.
    #[cfg(test)]
    pub(super) fn latch_wav_error(&self) -> bool {
        match &mut lock(&self.state).kind {
            Kind::Playback(Output::Wav(w)) => {
                w.latch_error(std::io::Error::other("injected finalize error"));
                true
            }
            _ => false,
        }
    }

    fn next_due(&self) -> Option<u64> {
        match &lock(&self.state).phase {
            Phase::Running { schedule, .. } => Some(schedule.due),
            _ => None,
        }
    }

    /// Fires the scheduled block if it is still due at `due` (the device may
    /// have been stopped since the scan).
    fn fire_virtual(&self, due: u64) -> bool {
        let mut state = lock(&self.state);
        match &state.phase {
            Phase::Running { schedule, .. } if schedule.due == due => {}
            _ => return false,
        }
        // NaN, so a render callback that leaves samples unwritten fails
        // tests instead of passing silently on a zeroed buffer.
        self.fire(&mut state, due, f32::NAN, false)
    }

    /// Generates or consumes one block, runs the callback (and the output
    /// tap or WAV write after it), and advances the schedule. A playback
    /// block is filled with `playback_prefill` before the callback. With
    /// `wall`, the callback and the output write are timed into the delay
    /// record (from `timestamp_ns`, read just before), and an injected stall
    /// is applied.
    fn fire(
        &self,
        state: &mut State,
        timestamp_ns: u64,
        playback_prefill: f32,
        wall: bool,
    ) -> bool {
        let State {
            kind,
            phase,
            buffer,
            rng,
        } = state;
        let Phase::Running { schedule, callback } = phase else {
            return false;
        };
        let info = BlockInfo::new(timestamp_ns);
        let channels = usize::from(self.timing.channels);
        let samples = schedule.len as usize * channels;
        let _firing = FiringGuard::enter(self);
        match (kind, callback, buffer.get_mut(..samples)) {
            (Kind::Capture(sine), Callback::Capture(cb), Some(block)) => {
                sine.fill(block, channels, schedule.frame);
                cb(block, &info);
            }
            (Kind::Playback(output), Callback::Playback(cb), Some(block)) => {
                block.fill(playback_prefill);
                cb(block, &info);
                let called = if wall { monotonic_ns() } else { 0 };
                // After the callback returns: file I/O never runs inside it.
                match output {
                    Output::Discard => {}
                    Output::Tap(tap) => tap(block, &info),
                    Output::Wav(w) => w.write_block(block),
                }
                if wall {
                    // A load first: no read-modify-write in a normal run.
                    if self.delays.inject_ns.load(Ordering::Relaxed) != 0 {
                        let stall = self.delays.inject_ns.swap(0, Ordering::AcqRel);
                        thread::sleep(Duration::from_nanos(stall));
                    }
                    let written = monotonic_ns();
                    let d = &self.delays;
                    d.callback
                        .record(called.saturating_sub(timestamp_ns), called);
                    d.output.record(written.saturating_sub(called), written);
                    // The last block, for the stop record (story 11a734):
                    // stores of the three reads above, no new clock read.
                    d.block_start_ns.store(timestamp_ns, Ordering::Relaxed);
                    d.block_called_ns.store(called, Ordering::Relaxed);
                    d.block_end_ns.store(written, Ordering::Relaxed);
                }
            }
            // Unreachable: the public types pair each callback with its
            // device kind, and the buffer holds the longest block. Still
            // advance, so the scheduler cannot stall.
            _ => {}
        }
        schedule.advance(&self.timing, rng);
        true
    }
}

/// How a stream's events are driven.
enum Driver {
    Virtual(VirtualClock),
    Wall(Option<JoinHandle<()>>),
}

/// Shared implementation of the public mock stream types.
pub(super) struct Stream {
    device: Arc<Device>,
    driver: Driver,
    /// Wall clock only: the driver thread elevates itself (story 36c322).
    elevate: bool,
}

impl Stream {
    /// Creates a stopped stream. `clock` selects the virtual driver; `None`
    /// selects the wall-clock driver.
    pub(super) fn new(
        clock: Option<&VirtualClock>,
        timing: Timing,
        kind: Kind,
        rng: SplitMix64,
    ) -> Self {
        let rank = match kind {
            Kind::Capture(_) => 0,
            Kind::Playback(_) => 1,
        };
        let len = usize::from(timing.channels) * timing.max_frames as usize;
        let make = |id| {
            Arc::new(Device {
                id,
                rank,
                timing,
                state: Mutex::new(State {
                    kind,
                    phase: Phase::Idle,
                    buffer: vec![0.0; len],
                    rng,
                }),
                stop_requested: AtomicBool::new(false),
                priority: AtomicU64::new(0),
                delays: DelayCells::default(),
                stop_record: Arc::new(OnceLock::new()),
            })
        };
        match clock {
            Some(clock) => {
                let device = make(clock.next_id());
                clock.register(&device);
                Self {
                    device,
                    driver: Driver::Virtual(clock.clone()),
                    elevate: false,
                }
            }
            None => Self {
                device: make(0),
                driver: Driver::Wall(None),
                elevate: false,
            },
        }
    }

    /// The outcome of the driver thread's elevation; `None` without
    /// `elevate`, with the virtual driver, before `start`, and until the
    /// thread reports. `start` waits at most [`PRIORITY_REPORT_WAIT`] for
    /// that and succeeds either way, so a slow thread's outcome can
    /// appear after `start` has returned.
    pub(super) fn priority(&self) -> Option<Priority> {
        Priority::from_bits(self.device.priority.load(Ordering::Acquire))
    }

    /// With `true`, a wall-clock driver thread raises its own priority
    /// ([`crate::thread_priority::elevate_current_thread`]) before its loop
    /// and keeps it until the thread ends; a failure is not fatal. The
    /// virtual driver has no thread and ignores it.
    pub(super) fn set_elevate(&mut self, elevate: bool) {
        self.elevate = elevate;
    }

    /// Panics if the current thread is running this stream's own callback
    /// (or output tap), where taking the device lock or joining the driver
    /// thread would hang.
    fn assert_not_in_own_callback(&self, method: &str) {
        assert!(
            FIRING.get() != Arc::as_ptr(&self.device).addr(),
            "mock audio stream: {method}() called from inside the stream's own callback; \
             the contract forbids this (it would wait for itself)"
        );
    }

    pub(super) fn start(&mut self, callback: Callback) -> Result<(), AudioError> {
        self.assert_not_in_own_callback("start");
        let mut state = lock(&self.device.state);
        match state.phase {
            Phase::Idle => {}
            Phase::Running { .. } => return Err(AudioError::AlreadyStarted),
            Phase::Stopped => return Err(AudioError::Stopped),
        }
        let t0 = match &self.driver {
            Driver::Virtual(clock) => clock.now_ns(),
            Driver::Wall(_) => monotonic_ns(),
        };
        let at_end = self.device.rank == 0;
        let schedule = Schedule::new(t0, at_end, &self.device.timing, &mut state.rng);
        state.phase = Phase::Running { schedule, callback };
        drop(state);

        if let Driver::Wall(thread) = &mut self.driver {
            let device = Arc::clone(&self.device);
            let elevate = self.elevate;
            let (reported_tx, reported_rx) = std::sync::mpsc::sync_channel::<()>(1);
            match thread::Builder::new()
                .name("lanmixer-mock-audio".into())
                .spawn(move || {
                    // Before the loop (the call may allocate); the guard
                    // reverts the elevation when this thread ends. This
                    // thread does not log: the outcome is stored for
                    // `Stream::priority`, and `start` waits for it.
                    let _priority = elevate.then(|| {
                        let (guard, outcome) = crate::thread_priority::elevate_current_thread();
                        device.priority.store(outcome.to_bits(), Ordering::Release);
                        let _ = reported_tx.send(());
                        guard
                    });
                    wall_thread(&device);
                }) {
                Ok(handle) => {
                    *thread = Some(handle);
                    if elevate {
                        // After the state lock is released. A timeout leaves
                        // the outcome at 0 and `start` still succeeds.
                        let _ = reported_rx.recv_timeout(PRIORITY_REPORT_WAIT);
                    }
                }
                Err(e) => {
                    let old = mem::replace(&mut lock(&self.device.state).phase, Phase::Idle);
                    drop(old);
                    return Err(AudioError::Io(e));
                }
            }
        }
        Ok(())
    }

    pub(super) fn stop(&mut self) -> Result<(), AudioError> {
        self.assert_not_in_own_callback("stop");
        // The stop record's clock reads (story 11a734) are on this thread
        // and only on the wall clock; they change no wait and no order.
        let wall = matches!(self.driver, Driver::Wall(_));
        let mut requested_ns = 0;
        let mut joined_ns = 0;
        if let Driver::Wall(thread) = &mut self.driver {
            requested_ns = monotonic_ns();
            self.device.stop_requested.store(true, Ordering::Release);
            if let Some(handle) = thread.take() {
                // The driver thread aborts the process on a callback panic,
                // so a join error cannot carry one; ignore it.
                let _ = handle.join();
            }
            joined_ns = monotonic_ns();
        }
        // For the virtual driver, taking the lock waits for an in-flight
        // callback on the stepping thread.
        let mut state = lock(&self.device.state);
        let old_phase = mem::replace(&mut state.phase, Phase::Stopped);
        // Only the stop that ends the stream records; a second one (the
        // drop) leaves the record.
        let first = !matches!(old_phase, Phase::Stopped);
        let wav = match &mut state.kind {
            Kind::Playback(output) => match mem::replace(output, Output::Discard) {
                Output::Wav(w) => Some(w),
                other => {
                    *output = other;
                    None
                }
            },
            Kind::Capture(_) => None,
        };
        drop(state);
        // Drop the callback outside the lock.
        drop(old_phase);
        let finalize_ns = if wall { monotonic_ns() } else { 0 };
        let (result, times) = match wav {
            Some(w) => {
                let (result, times) = w.finalize_timed();
                (result.map_err(AudioError::Io), times)
            }
            None => (Ok(()), FinalizeTimes::default()),
        };
        if wall && first {
            let device = &self.device;
            let exit_ns = device.delays.exit_ns.load(Ordering::Acquire);
            let record = StopDelays {
                requested_ns,
                join: Duration::from_nanos(joined_ns.saturating_sub(requested_ns)),
                driver_exit: Duration::from_nanos(exit_ns.saturating_sub(requested_ns)),
                last_block: device.last_block(),
                lock: Duration::from_nanos(finalize_ns.saturating_sub(joined_ns)),
                flush: times.flush,
                close: times.close,
                driver: device.delays(),
            };
            let _ = device.stop_record.set(record);
        }
        result
    }

    /// The device, for the delay record and fault injection.
    pub(super) fn device(&self) -> &Arc<Device> {
        &self.device
    }

    pub(super) fn set_tap(&self, tap: CaptureCallback) {
        self.assert_not_in_own_callback("set_output_tap");
        let mut state = lock(&self.device.state);
        let old = match &mut state.kind {
            Kind::Playback(output @ (Output::Discard | Output::Tap(_))) => {
                Some(mem::replace(output, Output::Tap(tap)))
            }
            _ => None,
        };
        drop(state);
        drop(old);
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Wall-clock driver: sleeps until each block's deadline (from the same
/// drift-scaled schedule as the virtual driver, so lateness never
/// accumulates; a late wake-up delivers the overdue blocks back to back),
/// then fires the block with the actual wake time as its timestamp. Each
/// sleep's overshoot goes into the delay record (`wake`).
fn wall_thread(device: &Arc<Device>) {
    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        loop {
            if device.stop_requested.load(Ordering::Acquire) {
                return;
            }
            let Some(due) = device.next_due() else {
                return;
            };
            loop {
                if device.stop_requested.load(Ordering::Acquire) {
                    return;
                }
                let now = monotonic_ns();
                if now >= due {
                    break;
                }
                let nap = Duration::from_nanos(due - now).min(WALL_SLEEP_SLICE);
                thread::sleep(nap);
                let woke = monotonic_ns();
                let asked = u64::try_from(nap.as_nanos()).unwrap_or(u64::MAX);
                let over = woke.saturating_sub(now).saturating_sub(asked);
                device.delays.wake.record(over, woke);
            }
            // Not recorded (see `DriverDelays`): the wait for this lock, and
            // any preemption between the due check above and the timestamp
            // below, are in none of `wake`, `callback` and `output`. Nothing
            // else holds the lock for long on a running stream, so each is
            // microseconds.
            let mut state = lock(&device.state);
            // Zero, not NaN: this driver backs the runtime's `wav` output
            // backend, where an under-filled block should be silence.
            device.fire(&mut state, monotonic_ns(), 0.0, true);
        }
    }));
    if result.is_err() {
        // SPEC §5.1: a panic in an audio callback aborts the process. The
        // panic hook has already printed the message.
        std::process::abort();
    }
    // The last statement on a normal return: the driver's exit time for
    // the stop record (story 11a734), its one clock read outside a block.
    device
        .delays
        .exit_ns
        .store(monotonic_ns(), Ordering::Release);
}
