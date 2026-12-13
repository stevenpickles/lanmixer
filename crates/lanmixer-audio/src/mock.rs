//! Mock audio backend for tests, with no OS dependencies (SPEC §3.6).
//!
//! * [`MockCapture`]: an [`AudioCapture`] that delivers a seeded sine wave in
//!   blocks of `block_frames` (or seeded variable lengths, see
//!   [`BlockSizes`]), with configurable drift and callback jitter.
//! * [`MockPlayback`]: an [`AudioPlayback`] that pulls blocks at its own
//!   (drifting, jittered) pace, in fixed or variable blocks, with an optional [output
//!   tap](MockPlayback::set_output_tap) for tests.
//! * [`WavSink`]: the `output_backend = "wav"` test sink. It pulls 2-channel
//!   blocks and writes them to a 32-bit float WAV file.
//!
//! Each is driven by a [`Pacing`]:
//!
//! * [`Pacing::Virtual`]: events fire only when a test advances the shared
//!   [`VirtualClock`]. Runs are deterministic: the same parameters, seed and
//!   sequence of clock calls give bit-identical samples and timestamps on a
//!   given platform. (The sine uses `f64::sin` from the platform's math
//!   library, so samples are not promised to match across operating
//!   systems; timestamps and jitter are pure integer and IEEE arithmetic and
//!   do.)
//! * [`Pacing::WallClock`]: each started stream runs its own driver thread
//!   that sleeps until each block's deadline. Timestamps are actual wake
//!   times from [`crate::monotonic_ns`]. This is what the runtime's
//!   `capture_mode = "mock"` and `output_backend = "wav"` use. A capture
//!   with [`MockCaptureParams::elevate`] runs its driver thread at the
//!   elevated priority of a real capture thread
//!   ([`crate::thread_priority`]); the client's mock capture sets it.
//!   [`MockCapture::driver_priority`] reads the outcome, which `start`
//!   waits for (at most 2 s) and the client logs as `capture_priority=`.
//!
//! # Timing model
//!
//! A device with rate `fs`, block size `B` and drift `d` ppm runs on a clock
//! that produces `fs · (1 + d·10⁻⁶)` frames per second of (virtual or wall)
//! time; positive drift means the device clock is fast. Block `k` (from 0)
//! of a stream started at `t0` has the ideal time
//!
//! ```text
//! capture:  t0 + round((k + 1) · B · 1e9 / (fs · (1 + d·1e-6)))   ns  (block complete)
//! playback: t0 + round( k      · B · 1e9 / (fs · (1 + d·1e-6)))   ns  (block needed)
//! ```
//!
//! computed from `k` on every block, never accumulated, so rounding never
//! builds up. With [`BlockSizes::Variable`], the integer frame position
//! takes the place of `k · B`: a capture block covering frames `[n, n + L)`
//! is due at `t0 + round((n + L) · 1e9 / …)` and a playback block starting
//! at frame `n` at `t0 + round(n · 1e9 / …)`. Each block's length `L` is
//! drawn from the seed before its jitter.
//!
//! With `jitter_ns = J > 0`, each block's delivery is delayed by
//! a seeded uniform `0..=J` ns and clamped to be no earlier than the previous
//! delivery, so timestamps stay non-decreasing and within `[ideal,
//! ideal + J]`. Jitter moves delivery timestamps only: frame counts and
//! sample values do not change.
//!
//! The capture sine is `level · sin(2π · (n · f / fs + φ₀))` for device frame
//! `n`, identical on every channel; `φ₀ ∈ [0, 1)` cycles is drawn from the
//! seed. Like block times, each sample is computed from `n`.
//!
//! # Real-time behavior
//!
//! Steady-state stepping does not allocate: buffers are allocated when a
//! device is created. The mock does take an internal (uncontended) lock
//! around each callback so that `stop` can wait for an in-flight callback.
//! That lock is a test-harness exception, not a pattern for real backends
//! (see the crate docs); the callback itself must still follow the crate's
//! real-time contract. The playback output tap and WAV writes run after the
//! render callback returns, on the same thread, never inside it. The
//! wall-clock driver reads [`crate::monotonic_ns`] around each sleep, render
//! callback and output write to keep its [`DriverDelays`] (three clock reads
//! and a few relaxed atomics per block; story `8e80f2`), and stores the last
//! block's three times and, when it ends, one more clock read for the
//! [`StopDelays`] of its `stop` (story `11a734`).
//!
//! Calling `start`, `stop` or [`MockPlayback::set_output_tap`] on a stream
//! from inside that stream's own callback or output tap panics with a
//! message instead of hanging. On the virtual clock the panic propagates
//! out of [`VirtualClock::run_until`]; on the wall-clock driver it aborts
//! the process, like any callback panic.
//!
//! Cross-stream calls are not guarded: on the wall-clock driver, two
//! streams whose callbacks stop each other can deadlock (each `stop` joins
//! the other's driver thread while that thread waits on the first), so
//! stop streams from a non-callback thread.

mod engine;
mod rng;
mod wav;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::Duration;

pub use engine::{DriverDelays, LastBlock, StopDelays, VirtualClock, WorstDelay};
pub use rng::SplitMix64;

use engine::{Callback, Device, Kind, Output, Sine, Stream, Timing};
use wav::WavWriter;

use crate::{
    AudioCapture, AudioError, AudioPlayback, CaptureCallback, DeviceInfo, PlaybackCallback,
    StreamFormat, thread_priority::Priority,
};

/// Supported sample rates (SPEC §4.C).
pub const SAMPLE_RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];
/// Smallest allowed `block_frames` (SPEC §3.3).
pub const MIN_BLOCK_FRAMES: u32 = 16;
/// Largest allowed `block_frames` (SPEC §3.3); also limited to 40 ms.
pub const MAX_BLOCK_FRAMES: u32 = 4096;
/// Largest allowed block duration in milliseconds (SPEC §3.3).
pub const MAX_BLOCK_MS: u32 = 40;
/// Largest allowed `jitter_ns`: 40 ms. Not a SPEC key; chosen to match the
/// block-duration limit.
pub const MAX_JITTER_NS: u64 = 40_000_000;
/// Largest allowed [`BlockSizes::Variable`] `max_frames`: four times
/// [`MAX_BLOCK_FRAMES`]. Deliberately above the §3.3 block limits, so tests
/// can deliver over-long blocks.
pub const MAX_VARIABLE_BLOCK_FRAMES: u32 = 4 * MAX_BLOCK_FRAMES;

/// How long each delivered block is. Test-only; not a SPEC key.
///
/// The trait contract lets a backend deliver (capture) or request
/// (playback) blocks whose length differs from
/// [`period_frames`](AudioCapture::period_frames) and from block to block,
/// with no upper bound (WASAPI loopback packets, PipeWire quantum changes).
/// `Variable` exercises that: runtimes under test must handle short blocks
/// and over-long blocks (process them in sub-blocks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlockSizes {
    /// Every block is exactly `block_frames` long.
    #[default]
    Fixed,
    /// Each block's length is a seeded uniform draw from
    /// `min_frames..=max_frames`, independent of `block_frames` (which stays
    /// the nominal [`period_frames`](AudioCapture::period_frames)).
    /// `1 ≤ min_frames ≤ max_frames ≤` [`MAX_VARIABLE_BLOCK_FRAMES`]; neither
    /// bound is limited to 40 ms.
    Variable {
        /// Shortest block, in frames.
        min_frames: u32,
        /// Longest block, in frames.
        max_frames: u32,
    },
}

impl BlockSizes {
    fn validate(self) -> Result<(), AudioError> {
        match self {
            Self::Fixed => Ok(()),
            Self::Variable {
                min_frames,
                max_frames,
            } => {
                if min_frames == 0
                    || min_frames > max_frames
                    || max_frames > MAX_VARIABLE_BLOCK_FRAMES
                {
                    Err(invalid(
                        "block_sizes",
                        format!(
                            "Variable {{ min_frames: {min_frames}, max_frames: {max_frames} }} \
                             needs 1 <= min_frames <= max_frames <= {MAX_VARIABLE_BLOCK_FRAMES}"
                        ),
                    ))
                } else {
                    Ok(())
                }
            }
        }
    }

    /// Applies the variable-length option to `timing`.
    fn apply(self, timing: Timing) -> Timing {
        match self {
            Self::Fixed => timing,
            Self::Variable {
                min_frames,
                max_frames,
            } => timing.with_variable_blocks(min_frames, max_frames),
        }
    }
}

/// Which time base drives a mock stream.
#[derive(Debug, Clone)]
pub enum Pacing {
    /// Deterministic: events fire when the test advances this clock.
    Virtual(VirtualClock),
    /// Real time: each started stream runs a driver thread paced by the
    /// wall clock scaled by its drift.
    WallClock,
}

impl Pacing {
    fn clock(&self) -> Option<&VirtualClock> {
        match self {
            Self::Virtual(clock) => Some(clock),
            Self::WallClock => None,
        }
    }
}

/// Parameters of a [`MockCapture`]. Ranges follow SPEC §3.3
/// (`client.mock.*`); `jitter_ns`, `block_sizes` and `seed` are test-only.
///
/// `Default` gives the SPEC defaults: 48 kHz stereo, 997 Hz at −20 dBFS,
/// fixed 480-frame blocks, no drift, no jitter, seed 0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MockCaptureParams {
    /// Stream rate; one of [`SAMPLE_RATES`].
    pub sample_rate: u32,
    /// 1 or 2.
    pub channels: u16,
    /// Tone frequency, 1.0–20000.0 Hz.
    pub frequency_hz: f64,
    /// Tone peak level, −120.0–0.0 dBFS.
    pub level_dbfs: f64,
    /// Device clock error, −1000.0–+1000.0 ppm (positive: fast).
    pub drift_ppm: f64,
    /// Frames per block, 16–4096 and at most 40 ms at `sample_rate`. The
    /// nominal [`period_frames`](AudioCapture::period_frames); also the
    /// length of every block unless `block_sizes` is variable.
    pub block_frames: u32,
    /// Fixed or seeded variable block lengths.
    pub block_sizes: BlockSizes,
    /// Maximum extra delivery delay per block, 0–[`MAX_JITTER_NS`].
    pub jitter_ns: u64,
    /// Seed for the sine's start phase, the variable block lengths and the
    /// jitter sequence.
    pub seed: u64,
    /// With [`Pacing::WallClock`]: the driver thread runs at the elevated
    /// priority of a real capture thread (SPEC §5.1, story 36c322), so a
    /// mock client stands in for a real one on a busy host. A failure to
    /// elevate is not fatal. [`Pacing::Virtual`] ignores it. Default `false`.
    pub elevate: bool,
}

impl Default for MockCaptureParams {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            channels: 2,
            frequency_hz: 997.0,
            level_dbfs: -20.0,
            drift_ppm: 0.0,
            block_frames: 480,
            block_sizes: BlockSizes::Fixed,
            jitter_ns: 0,
            seed: 0,
            elevate: false,
        }
    }
}

impl MockCaptureParams {
    /// Checks every parameter against its range.
    ///
    /// # Errors
    ///
    /// [`AudioError::InvalidParameter`] naming the first bad parameter.
    pub fn validate(&self) -> Result<(), AudioError> {
        check_rate(self.sample_rate)?;
        if !(1..=2).contains(&self.channels) {
            return Err(invalid(
                "channels",
                format!("{} is not 1 or 2", self.channels),
            ));
        }
        check_f64("frequency_hz", self.frequency_hz, 1.0, 20_000.0)?;
        check_f64("level_dbfs", self.level_dbfs, -120.0, 0.0)?;
        check_f64("drift_ppm", self.drift_ppm, -1000.0, 1000.0)?;
        check_block_frames(self.block_frames, self.sample_rate)?;
        self.block_sizes.validate()?;
        check_jitter(self.jitter_ns)
    }
}

/// Parameters of a [`MockPlayback`].
///
/// `Default`: 48 kHz stereo, fixed 480-frame blocks, no drift, no jitter,
/// seed 0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MockPlaybackParams {
    /// Device rate; one of [`SAMPLE_RATES`].
    pub sample_rate: u32,
    /// 1–32, like a device mix format (SPEC §4.C).
    pub channels: u16,
    /// Device clock error, −1000.0–+1000.0 ppm (positive: fast).
    pub drift_ppm: f64,
    /// Frames per block, 16–4096 and at most 40 ms at `sample_rate`. The
    /// nominal [`period_frames`](AudioPlayback::period_frames); also the
    /// length of every block unless `block_sizes` is variable.
    pub block_frames: u32,
    /// Fixed or seeded variable block lengths.
    pub block_sizes: BlockSizes,
    /// Maximum extra delivery delay per block, 0–[`MAX_JITTER_NS`].
    pub jitter_ns: u64,
    /// Seed for the variable block lengths and the jitter sequence.
    pub seed: u64,
}

impl Default for MockPlaybackParams {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            channels: 2,
            drift_ppm: 0.0,
            block_frames: 480,
            block_sizes: BlockSizes::Fixed,
            jitter_ns: 0,
            seed: 0,
        }
    }
}

impl MockPlaybackParams {
    /// Checks every parameter against its range.
    ///
    /// # Errors
    ///
    /// [`AudioError::InvalidParameter`] naming the first bad parameter.
    pub fn validate(&self) -> Result<(), AudioError> {
        check_rate(self.sample_rate)?;
        if !(1..=32).contains(&self.channels) {
            return Err(invalid(
                "channels",
                format!("{} is outside 1..=32", self.channels),
            ));
        }
        check_f64("drift_ppm", self.drift_ppm, -1000.0, 1000.0)?;
        check_block_frames(self.block_frames, self.sample_rate)?;
        self.block_sizes.validate()?;
        check_jitter(self.jitter_ns)
    }
}

/// Parameters of a [`WavSink`] (SPEC §3.3 `server.wav.*`). The sink is
/// always 2-channel, with no drift and no jitter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WavSinkParams {
    /// File to create (truncated if it exists).
    pub path: PathBuf,
    /// Output rate; one of [`SAMPLE_RATES`].
    pub sample_rate: u32,
    /// Render block size, 16–4096 and at most 40 ms at `sample_rate`.
    pub block_frames: u32,
}

impl WavSinkParams {
    /// Checks every parameter against its range.
    ///
    /// # Errors
    ///
    /// [`AudioError::InvalidParameter`] naming the first bad parameter.
    pub fn validate(&self) -> Result<(), AudioError> {
        if self.path.as_os_str().is_empty() {
            return Err(invalid("path", "must not be empty".to_owned()));
        }
        check_rate(self.sample_rate)?;
        check_block_frames(self.block_frames, self.sample_rate)
    }
}

fn invalid(name: &'static str, message: String) -> AudioError {
    AudioError::InvalidParameter { name, message }
}

fn check_rate(rate: u32) -> Result<(), AudioError> {
    if SAMPLE_RATES.contains(&rate) {
        Ok(())
    } else {
        Err(invalid(
            "sample_rate",
            format!("{rate} is not one of {SAMPLE_RATES:?}"),
        ))
    }
}

fn check_f64(name: &'static str, value: f64, lo: f64, hi: f64) -> Result<(), AudioError> {
    // `contains` is false for NaN.
    if (lo..=hi).contains(&value) {
        Ok(())
    } else {
        Err(invalid(name, format!("{value} is outside {lo}..={hi}")))
    }
}

/// `block_frames` in 16–4096 and `block_frames / sample_rate ≤ 40 ms`.
fn check_block_frames(block_frames: u32, sample_rate: u32) -> Result<(), AudioError> {
    let max_by_time = u64::from(sample_rate) * u64::from(MAX_BLOCK_MS) / 1000;
    let max = u64::from(MAX_BLOCK_FRAMES).min(max_by_time);
    if block_frames < MIN_BLOCK_FRAMES || u64::from(block_frames) > max {
        return Err(invalid(
            "block_frames",
            format!(
                "{block_frames} is outside {MIN_BLOCK_FRAMES}..={max} \
                 (16-4096 and at most {MAX_BLOCK_MS} ms at {sample_rate} Hz)"
            ),
        ));
    }
    Ok(())
}

fn check_jitter(jitter_ns: u64) -> Result<(), AudioError> {
    if jitter_ns > MAX_JITTER_NS {
        return Err(invalid(
            "jitter_ns",
            format!("{jitter_ns} is outside 0..={MAX_JITTER_NS}"),
        ));
    }
    Ok(())
}

/// Mock capture stream: a seeded sine in fixed-size or variable blocks.
///
/// With [`BlockSizes::Fixed`] every block has exactly `block_frames`
/// frames, so [`period_frames`](AudioCapture::period_frames) equals the
/// slice length; with [`BlockSizes::Variable`] it does not. See the
/// [module docs](self) for the timing model.
pub struct MockCapture {
    stream: Stream,
    format: StreamFormat,
    block_frames: u32,
}

impl MockCapture {
    /// Creates a stopped mock capture stream.
    ///
    /// # Errors
    ///
    /// [`AudioError::InvalidParameter`] if `params` is out of range.
    pub fn new(params: &MockCaptureParams, pacing: &Pacing) -> Result<Self, AudioError> {
        params.validate()?;
        let mut rng = SplitMix64::new(params.seed);
        let sine = Sine {
            amplitude: 10f64.powf(params.level_dbfs / 20.0),
            cycles_per_frame: params.frequency_hz / f64::from(params.sample_rate),
            phase0: rng.next_f64(),
        };
        let timing = params.block_sizes.apply(Timing::new(
            params.sample_rate,
            params.channels,
            params.block_frames,
            params.drift_ppm,
            params.jitter_ns,
        ));
        let mut stream = Stream::new(pacing.clock(), timing, Kind::Capture(sine), rng);
        stream.set_elevate(params.elevate);
        Ok(Self {
            stream,
            format: StreamFormat {
                sample_rate: params.sample_rate,
                channels: params.channels,
            },
            block_frames: params.block_frames,
        })
    }

    /// The outcome of the driver thread's elevation (story a567ca): the
    /// same as [`AudioCapture::driver_priority`]. `None` before
    /// [`start`](AudioCapture::start), without
    /// [`MockCaptureParams::elevate`], with virtual pacing, and until the
    /// driver thread reports. `start` waits at most 2 s for that report
    /// and succeeds either way, so a slow thread's outcome can appear
    /// after `start` has returned.
    #[must_use]
    pub fn driver_priority(&self) -> Option<Priority> {
        self.stream.priority()
    }
}

impl DeviceInfo for MockCapture {
    fn name(&self) -> &str {
        "lanmixer mock capture"
    }
    fn id(&self) -> &str {
        "mock:capture"
    }
    fn is_default(&self) -> bool {
        true
    }
}

impl AudioCapture for MockCapture {
    fn format(&self) -> StreamFormat {
        self.format
    }
    fn period_frames(&self) -> u32 {
        self.block_frames
    }
    fn start(&mut self, callback: CaptureCallback) -> Result<(), AudioError> {
        self.stream.start(Callback::Capture(callback))
    }
    fn stop(&mut self) -> Result<(), AudioError> {
        self.stream.stop()
    }
    fn driver_priority(&self) -> Option<Priority> {
        MockCapture::driver_priority(self)
    }
}

/// Mock playback stream: pulls fixed-size or variable blocks at its own
/// pace.
///
/// The contents of the block passed to the render callback are unspecified
/// by the trait. The mock pre-fills it with **NaN** on the virtual clock, so
/// a render callback that leaves samples unwritten shows up in the
/// [output tap](Self::set_output_tap) and fails tests, and with zeros on
/// the wall-clock driver (silence for a runtime that under-fills). Rendered
/// audio is discarded unless an output tap is set.
pub struct MockPlayback {
    stream: Stream,
    format: StreamFormat,
    block_frames: u32,
}

impl MockPlayback {
    /// Creates a stopped mock playback stream.
    ///
    /// # Errors
    ///
    /// [`AudioError::InvalidParameter`] if `params` is out of range.
    pub fn new(params: &MockPlaybackParams, pacing: &Pacing) -> Result<Self, AudioError> {
        params.validate()?;
        let timing = params.block_sizes.apply(Timing::new(
            params.sample_rate,
            params.channels,
            params.block_frames,
            params.drift_ppm,
            params.jitter_ns,
        ));
        Ok(Self {
            stream: Stream::new(
                pacing.clock(),
                timing,
                Kind::Playback(Output::Discard),
                SplitMix64::new(params.seed),
            ),
            format: StreamFormat {
                sample_rate: params.sample_rate,
                channels: params.channels,
            },
            block_frames: params.block_frames,
        })
    }

    /// Sets (or replaces) a tap that receives every rendered block, on the
    /// driver thread, right after the render callback returns and with the
    /// same [`BlockInfo`](crate::BlockInfo). Use it to observe what a
    /// runtime renders. The tap follows the same real-time rules as a
    /// callback when it runs on the wall-clock driver; on the virtual clock
    /// it may do anything a test needs. It is dropped with the stream (not
    /// on `stop`).
    pub fn set_output_tap(&mut self, tap: CaptureCallback) {
        self.stream.set_tap(tap);
    }
}

impl DeviceInfo for MockPlayback {
    fn name(&self) -> &str {
        "lanmixer mock playback"
    }
    fn id(&self) -> &str {
        "mock:playback"
    }
    fn is_default(&self) -> bool {
        true
    }
}

impl AudioPlayback for MockPlayback {
    fn format(&self) -> StreamFormat {
        self.format
    }
    fn period_frames(&self) -> u32 {
        self.block_frames
    }
    fn start(&mut self, callback: PlaybackCallback) -> Result<(), AudioError> {
        self.stream.start(Callback::Playback(callback))
    }
    fn stop(&mut self) -> Result<(), AudioError> {
        self.stream.stop()
    }
}

/// WAV file render sink (SPEC §3.6, `output_backend = "wav"`).
///
/// Pulls 2-channel blocks of `block_frames` every `block_frames /
/// sample_rate` seconds and appends them to a 32-bit float WAV file.
///
/// * [`open`](Self::open) creates the file and writes the header with
///   placeholder (zero) sizes.
/// * Each block is written after the render callback returns, on the driver
///   thread, through a 64 KiB buffer, never inside the callback.
/// * [`stop`](AudioPlayback::stop) (and `Drop`, ignoring errors) flushes and
///   finalizes the RIFF, `fact` and `data` sizes. A file left by a crash may
///   have unfinalized sizes. Write errors are latched and reported by
///   `stop`, which still patches the sizes (best effort) to cover the
///   complete frames on disk.
/// * On the virtual clock the render buffer is pre-filled with NaN, so a
///   callback that under-fills a block writes NaN samples to the file (the
///   wall-clock driver pre-fills with zeros, i.e. silence).
/// * The data chunk is capped at the WAV 4 GiB limit (about 3 h at 48 kHz);
///   later blocks are dropped and `stop` reports it.
///
/// # Driver delays and fault injection (story `8e80f2`)
///
/// On the wall clock the driver thread times its own blocks
/// ([`DriverDelays`]: the worst sleep overshoot, render callback and file
/// write). An in-process test that cannot reach the sink (a server opens
/// it) finds it by its path: [`wav_sink_delays`] reads that record,
/// [`reset_wav_sink_delays`] clears it, and
/// [`inject_wav_sink_stall`] blocks the driver thread once after a file
/// write, as a blocked write would. Neither changes the audio or the block
/// timing of a run that does not inject.
///
/// `stop` on the wall clock also records how long each of its steps took
/// ([`StopDelays`], story `11a734`): the driver thread's join, the time
/// the driver ended and the last block it fired, the device lock, and the
/// finalize's flush and close. [`stop_delays`](Self::stop_delays)
/// reads it, and [`wav_sink_stop_delays`] reads it by path, also after the
/// sink was dropped (a server drops the stream when it stops it). The
/// record costs the driver thread three relaxed stores per block, of clock
/// values it reads anyway, and one clock read when it ends; it changes no
/// audio, block timing, wait or order of `stop`.
pub struct WavSink {
    stream: Stream,
    format: StreamFormat,
    block_frames: u32,
    id: String,
}

/// How many stop records of dropped wall-clock WAV sinks
/// [`wav_sink_stop_delays`] keeps, at distinct paths; the oldest goes
/// first. A new sink at a path replaces the record kept for that path.
pub const WAV_SINK_STOP_RECORDS: usize = 64;

/// One wall-clock WAV sink in the registry.
struct SinkEntry {
    path: PathBuf,
    device: Weak<Device>,
    /// The device's stop record, kept after the device is dropped.
    stop: Arc<OnceLock<StopDelays>>,
}

/// The wall-clock WAV sinks by path, in the order they were opened, for
/// [`wav_sink_delays`], [`inject_wav_sink_stall`] and
/// [`wav_sink_stop_delays`]. When a sink registers, the entries of dropped
/// sinks at its path are removed, and so are the oldest entries of dropped
/// sinks beyond [`WAV_SINK_STOP_RECORDS`].
static WAV_SINKS: Mutex<Vec<SinkEntry>> = Mutex::new(Vec::new());

fn wav_sinks() -> std::sync::MutexGuard<'static, Vec<SinkEntry>> {
    WAV_SINKS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Adds a wall-clock sink at `path` to the registry (see [`WAV_SINKS`]).
fn register_wav_sink(path: &Path, device: &Arc<Device>) {
    let mut sinks = wav_sinks();
    sinks.retain(|e| e.path != path || e.device.strong_count() > 0);
    let dropped = sinks
        .iter()
        .filter(|e| e.device.strong_count() == 0)
        .count();
    let mut excess = dropped.saturating_sub(WAV_SINK_STOP_RECORDS);
    sinks.retain(|e| {
        if excess > 0 && e.device.strong_count() == 0 {
            excess -= 1;
            false
        } else {
            true
        }
    });
    sinks.push(SinkEntry {
        path: path.to_path_buf(),
        device: Arc::downgrade(device),
        stop: device.stop_record(),
    });
}

/// The live wall-clock WAV sink most recently opened at `path`.
fn wav_sink_at(path: &Path) -> Option<Arc<Device>> {
    wav_sinks()
        .iter()
        .rev()
        .filter(|e| e.path == path)
        .find_map(|e| e.device.upgrade())
}

/// The [`StopDelays`] of the wall-clock [`WavSink`] most recently opened at
/// `path` in this process, once its `stop` (or drop) has finished; `None`
/// if it has not stopped, if no wall-clock sink was opened there, or if
/// the record was dropped (more than [`WAV_SINK_STOP_RECORDS`] dropped
/// sinks at other paths were opened since). The record outlives the sink.
#[must_use]
pub fn wav_sink_stop_delays(path: &Path) -> Option<StopDelays> {
    wav_sinks()
        .iter()
        .rev()
        .find(|e| e.path == path)
        .and_then(|e| e.stop.get().copied())
}

/// The [`DriverDelays`] of the live wall-clock [`WavSink`] most recently
/// opened at `path` in this process; `None` if there is none (not opened,
/// dropped, or on the virtual clock).
#[must_use]
pub fn wav_sink_delays(path: &Path) -> Option<DriverDelays> {
    wav_sink_at(path).map(|d| d.delays())
}

/// Clears the [`DriverDelays`] of the live wall-clock [`WavSink`] most
/// recently opened at `path`, so that a later [`wav_sink_delays`] covers only
/// what follows (the first writes of a new file can be slow). Returns
/// `false` if there is no such sink.
pub fn reset_wav_sink_delays(path: &Path) -> bool {
    wav_sink_at(path).is_some_and(|d| {
        d.reset_delays();
        true
    })
}

/// Test fault injection: the next block of the live wall-clock [`WavSink`]
/// most recently opened at `path` blocks its driver thread for `stall`
/// after the file write (counted in [`DriverDelays::output`]). Returns
/// `false` if there is no such sink.
///
/// Test only: nothing in the shipped code calls it (the tests of this and
/// the `lanmixer` crate do, so it cannot be `cfg(test)`). Without a call the
/// driver never stalls; the idle cost is one relaxed atomic load per block.
pub fn inject_wav_sink_stall(path: &Path, stall: Duration) -> bool {
    wav_sink_at(path).is_some_and(|d| {
        d.inject_output_stall(stall);
        true
    })
}

impl WavSink {
    /// Validates `params`, creates the file and writes its header.
    ///
    /// # Errors
    ///
    /// [`AudioError::InvalidParameter`] if `params` is out of range (no file
    /// is created), or [`AudioError::Io`] if the file cannot be written.
    pub fn open(params: WavSinkParams, pacing: &Pacing) -> Result<Self, AudioError> {
        params.validate()?;
        let format = StreamFormat {
            sample_rate: params.sample_rate,
            channels: 2,
        };
        let writer = WavWriter::create(&params.path, format.sample_rate, format.channels)?;
        let timing = Timing::new(
            format.sample_rate,
            format.channels,
            params.block_frames,
            0.0,
            0,
        );
        let stream = Stream::new(
            pacing.clock(),
            timing,
            Kind::Playback(Output::Wav(writer)),
            SplitMix64::new(0),
        );
        if pacing.clock().is_none() {
            register_wav_sink(&params.path, stream.device());
        }
        Ok(Self {
            stream,
            format,
            block_frames: params.block_frames,
            id: params.path.display().to_string(),
        })
    }

    /// This sink's driver delays (all zero on the virtual clock).
    #[must_use]
    pub fn delays(&self) -> DriverDelays {
        self.stream.device().delays()
    }

    /// The record of this sink's `stop` ([`StopDelays`]); `None` before the
    /// stop and on the virtual clock.
    #[must_use]
    pub fn stop_delays(&self) -> Option<StopDelays> {
        self.stream.device().stop_delays()
    }
}

impl DeviceInfo for WavSink {
    fn name(&self) -> &str {
        "lanmixer WAV sink"
    }
    /// The file path.
    fn id(&self) -> &str {
        &self.id
    }
    fn is_default(&self) -> bool {
        false
    }
}

impl AudioPlayback for WavSink {
    fn format(&self) -> StreamFormat {
        self.format
    }
    fn period_frames(&self) -> u32 {
        self.block_frames
    }
    fn start(&mut self, callback: PlaybackCallback) -> Result<(), AudioError> {
        self.stream.start(Callback::Playback(callback))
    }
    fn stop(&mut self) -> Result<(), AudioError> {
        self.stream.stop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monotonic_ns;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// Story 2c1a06: a finalize error still leaves the stop record, equal
    /// to the one read by path, requested between clock reads around the
    /// stop and with its driver join and last block.
    #[test]
    fn finalize_error_still_leaves_the_stop_record() {
        let path = std::env::temp_dir().join(format!(
            "lanmixer-audio-finalize-error-{}.wav",
            std::process::id()
        ));
        let mut sink = WavSink::open(
            WavSinkParams {
                path: path.clone(),
                sample_rate: 48_000,
                block_frames: 480,
            },
            &Pacing::WallClock,
        )
        .unwrap();
        let blocks = Arc::new(AtomicU64::new(0));
        let b = Arc::clone(&blocks);
        sink.start(Box::new(move |out, _| {
            out.fill(0.25);
            b.fetch_add(1, Ordering::Relaxed);
        }))
        .unwrap();
        let give_up = std::time::Instant::now() + Duration::from_secs(10);
        while blocks.load(Ordering::Relaxed) < 3 {
            assert!(std::time::Instant::now() < give_up, "no blocks fired");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(sink.stream.device().latch_wav_error(), "a wav writer");
        assert_eq!(sink.stop_delays(), None, "not stopped yet");
        let before = monotonic_ns();
        let result = sink.stop();
        let after = monotonic_ns();
        assert!(
            matches!(&result, Err(AudioError::Io(e)) if e.to_string() == "injected finalize error"),
            "{result:?}"
        );
        let r = sink.stop_delays().expect("a record despite the error");
        assert_eq!(wav_sink_stop_delays(&path), Some(r));
        assert!(r.requested_ns >= before && r.requested_ns <= after, "{r}");
        assert!(r.join > Duration::ZERO, "{r}");
        assert!(r.last_block.is_some(), "{r}");
        drop(sink);
        let _ = std::fs::remove_file(path);
    }
}
