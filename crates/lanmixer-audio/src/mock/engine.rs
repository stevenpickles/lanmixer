//! Mock device core: block schedule, sample generation, virtual-clock
//! scheduler and wall-clock driver thread.
//!
//! Locking (test harness only; the callbacks themselves never lock): the
//! clock's device list is locked only while scanning for the next event, and
//! each device's state is locked while its callback runs. `stop` locks the
//! same state, which is how it waits for an in-flight callback. Lock order
//! is always device list, then device state.

use std::f64::consts::TAU;
use std::fmt;
use std::mem;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::rng::SplitMix64;
use super::wav::WavWriter;
use crate::{AudioError, BlockInfo, CaptureCallback, PlaybackCallback, monotonic_ns};

/// Longest single sleep of the wall-clock driver; bounds `stop` latency.
const WALL_SLEEP_SLICE: Duration = Duration::from_millis(2);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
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
    /// of callbacks fired. If `t_ns` is not after the current time, nothing
    /// fires and the time does not move backwards.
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
    pub(super) block_frames: u32,
    /// Wall (or virtual) nanoseconds per device frame:
    /// `1e9 / (sample_rate · (1 + drift_ppm · 1e-6))`.
    pub(super) ns_per_frame: f64,
    pub(super) jitter_ns: u64,
}

impl Timing {
    pub(super) fn new(
        sample_rate: u32,
        channels: u16,
        block_frames: u32,
        drift_ppm: f64,
        jitter_ns: u64,
    ) -> Self {
        Self {
            channels,
            block_frames,
            ns_per_frame: 1e9 / (f64::from(sample_rate) * (1.0 + drift_ppm * 1e-6)),
            jitter_ns,
        }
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

/// Block schedule of a running device. Block `k`'s ideal time is computed
/// from `k` (never accumulated): `t0 + round((k + offset) · B · ns_per_frame)`
/// with `offset` 1 for capture (the block is complete) and 0 for playback
/// (the device needs it now). Jitter delays delivery by `0..=jitter_ns`,
/// clamped so delivery times never decrease.
struct Schedule {
    t0: u64,
    offset: u64,
    k: u64,
    due: u64,
}

impl Schedule {
    fn ideal(&self, timing: &Timing, k: u64) -> u64 {
        let frames = (k + self.offset) * u64::from(timing.block_frames);
        // f64 -> u64 `as` saturates; the product stays far below 2^63.
        self.t0
            .saturating_add((frames as f64 * timing.ns_per_frame).round() as u64)
    }

    fn new(t0: u64, offset: u64, timing: &Timing, rng: &mut SplitMix64) -> Self {
        let mut s = Self {
            t0,
            offset,
            k: 0,
            due: 0,
        };
        s.due = s.ideal(timing, 0) + rng.next_at_most(timing.jitter_ns);
        s
    }

    fn advance(&mut self, timing: &Timing, rng: &mut SplitMix64) {
        self.k += 1;
        let jittered = self.ideal(timing, self.k) + rng.next_at_most(timing.jitter_ns);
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
    /// One block, allocated at construction.
    buffer: Vec<f32>,
    /// Jitter source.
    rng: SplitMix64,
}

pub(super) struct Device {
    id: u64,
    /// 0 for capture, 1 for playback: the tie-break between kinds.
    rank: u8,
    timing: Timing,
    state: Mutex<State>,
    stop_requested: AtomicBool,
}

impl Device {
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
        self.fire(&mut state, due)
    }

    /// Generates or consumes one block, runs the callback (and the output
    /// tap or WAV write after it), and advances the schedule.
    fn fire(&self, state: &mut State, timestamp_ns: u64) -> bool {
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
        match (kind, callback) {
            (Kind::Capture(sine), Callback::Capture(cb)) => {
                let first = schedule.k * u64::from(self.timing.block_frames);
                sine.fill(buffer, channels, first);
                cb(buffer, &info);
            }
            (Kind::Playback(output), Callback::Playback(cb)) => {
                buffer.fill(0.0);
                cb(buffer, &info);
                // After the callback returns: file I/O never runs inside it.
                match output {
                    Output::Discard => {}
                    Output::Tap(tap) => tap(buffer, &info),
                    Output::Wav(w) => w.write_block(buffer),
                }
            }
            // Unreachable: the public types pair each callback with its
            // device kind. Still advance, so the scheduler cannot stall.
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
        let len = usize::from(timing.channels) * timing.block_frames as usize;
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
            })
        };
        match clock {
            Some(clock) => {
                let device = make(clock.next_id());
                clock.register(&device);
                Self {
                    device,
                    driver: Driver::Virtual(clock.clone()),
                }
            }
            None => Self {
                device: make(0),
                driver: Driver::Wall(None),
            },
        }
    }

    pub(super) fn start(&mut self, callback: Callback) -> Result<(), AudioError> {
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
        let offset = u64::from(self.device.rank == 0);
        let schedule = Schedule::new(t0, offset, &self.device.timing, &mut state.rng);
        state.phase = Phase::Running { schedule, callback };
        drop(state);

        if let Driver::Wall(thread) = &mut self.driver {
            let device = Arc::clone(&self.device);
            match thread::Builder::new()
                .name("lanmixer-mock-audio".into())
                .spawn(move || wall_thread(&device))
            {
                Ok(handle) => *thread = Some(handle),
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
        if let Driver::Wall(thread) = &mut self.driver {
            self.device.stop_requested.store(true, Ordering::Release);
            if let Some(handle) = thread.take() {
                // The driver thread aborts the process on a callback panic,
                // so a join error cannot carry one; ignore it.
                let _ = handle.join();
            }
        }
        // For the virtual driver, taking the lock waits for an in-flight
        // callback on the stepping thread.
        let mut state = lock(&self.device.state);
        let old_phase = mem::replace(&mut state.phase, Phase::Stopped);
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
        match wav {
            Some(w) => w.finalize().map_err(AudioError::Io),
            None => Ok(()),
        }
    }

    pub(super) fn set_tap(&self, tap: CaptureCallback) {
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
/// then fires the block with the actual wake time as its timestamp.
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
                thread::sleep(Duration::from_nanos(due - now).min(WALL_SLEEP_SLICE));
            }
            let mut state = lock(&device.state);
            device.fire(&mut state, monotonic_ns());
        }
    }));
    if result.is_err() {
        // SPEC §5.1: a panic in an audio callback aborts the process. The
        // panic hook has already printed the message.
        std::process::abort();
    }
}
