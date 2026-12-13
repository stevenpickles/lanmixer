//! Audio device backends for lanmixer: playback and capture per operating
//! system, plus a deterministic mock.
//!
//! This crate defines the backend-neutral interface that the server and
//! client runtimes program against:
//!
//! * [`AudioCapture`]: a stream that **pushes** captured blocks to a
//!   [`CaptureCallback`].
//! * [`AudioPlayback`]: a stream that **pulls** blocks to render from a
//!   [`PlaybackCallback`].
//! * [`DeviceInfo`]: the identity of the device a stream is open on.
//! * [`StreamFormat`], [`BlockInfo`] and [`AudioError`].
//! * [`denormals`]: FTZ/DAZ for the render callback (SPEC §5.2), with
//!   `asm!`.
//! * [`thread_priority`]: elevated priority for the latency-path threads
//!   outside this crate (the server's network thread, the client's
//!   sender), without `unsafe` in the caller.
//! * [`device_watch`]: endpoint change notifications (SPEC §6.1): a
//!   [`device_watch::DeviceSignal`] with an event count and the default
//!   render endpoint's ID, kept up to date by a
//!   [`device_watch::DeviceWatch`] (Windows; other OSes report
//!   [`AudioError::Unsupported`]). The file is cross-platform and has no
//!   `unsafe`.
//! * [`wake_log`]: the opt-in WASAPI render wake log (story c59652, SPEC
//!   §6.1), a diagnostic the server turns on with `LANMIXER_WAKE_LOG`.
//!
//! `unsafe` code lives in [`denormals`] and in the Windows FFI modules: the
//! private `win_common` (COM, events, MMCSS, endpoints, shared-mode
//! initialization), `win_playback` (the WASAPI render stream),
//! `win_capture` (the WASAPI loopback capture and its silent keepalive) and
//! `win_notify` (the `IMMNotificationClient` behind
//! [`device_watch::DeviceWatch`]).
//! The platform-independent part of the WASAPI backends (format rules, the
//! capture downmix, endpoint matching, the render and capture loops) is the
//! private, `unsafe`-free `wasapi_core`, compiled and tested on every OS.
//!
//! The OS backends (WASAPI, CoreAudio, PipeWire) implement the two stream
//! traits. The [`mock`] module implements them without any OS dependency,
//! on a virtual clock for deterministic simulation tests or on the wall
//! clock for the `mock`/`wav` test backends of SPEC §3.6.
//!
//! # Sample layout
//!
//! Every block is **interleaved `f32`** with [`StreamFormat::channels`]
//! samples per frame: `[f0c0, f0c1, f1c0, f1c1, ...]`. The slice length
//! passed to a callback is authoritative and is always a non-zero whole
//! number of frames (a multiple of `channels`). It may differ from
//! [`AudioCapture::period_frames`] / [`AudioPlayback::period_frames`] and
//! from block to block (WASAPI loopback packets, PipeWire quantum changes),
//! and no upper bound is promised. A callback that uses fixed-size scratch
//! space must process a long block in sub-blocks rather than assume it fits.
//! Conversion from device formats (PCM, more than two channels, §5.10
//! mapping) happens inside a backend, never in the callback contract.
//!
//! # Real-time contract (SPEC §5.1)
//!
//! Callbacks run on an **audio thread**: an OS callback, a backend event
//! loop, or the mock driver. Inside a callback the code MUST NOT:
//!
//! * allocate or free memory (`Vec` growth, `String`, `Box`, `format!`,
//!   cloning heap data, dropping heap data);
//! * take locks (`Mutex`, `RwLock`, `Condvar`) or block without a bound;
//! * log (`tracing` macros, `println!`) or do file or socket I/O;
//! * index in a way that can panic: use checked access, iterators,
//!   `chunks_exact`, or bounds proven by construction.
//!
//! Allowed: pre-allocated buffers, lock-free SPSC rings, atomics, bounded
//! math, and a non-blocking wake of another thread (`Thread::unpark`). Work
//! that needs any of the forbidden operations belongs on another thread,
//! fed through an SPSC ring (SPEC §6.5).
//!
//! **Backend code on the audio thread.** The same rules bind the backend's
//! own code that runs on the audio thread around the callback, not only the
//! callback: the WASAPI event loop between waits, the CoreAudio IOProc and
//! PipeWire `process` handler bodies, format conversion and channel mapping,
//! and the bookkeeping before and after each invocation. The one extra
//! allowance is a bounded wait that is part of the audio API contract (a
//! WASAPI event loop waiting on its event handle with a timeout, SPEC §5.1).
//!
//! **"No callback after `stop`" in real backends.** A real backend MUST NOT
//! take a lock around each callback invocation to implement the `stop`
//! guarantee. It gets the guarantee from an atomic stop flag that the audio
//! thread checks plus a join of that thread (WASAPI event loop), or from
//! an OS stop or teardown call that itself waits for an in-flight callback
//! (candidates, to be confirmed by the CoreAudio and PipeWire backend
//! stories: `AudioDeviceStop` for a CoreAudio IOProc, or disconnecting the
//! PipeWire stream and stopping its loop). Each backend documents which
//! one it relies on. The [`mock`] takes an internal mutex around each
//! callback so that `stop` can wait for it; that is a test-harness
//! exception only.
//!
//! **Threading.** A stream invokes its callback from **one thread at a
//! time**: calls never overlap, but successive calls may come from different
//! threads (for example after a backend re-initializes its event loop), so
//! callbacks are `FnMut + Send + 'static`. A callback must not call `stop`
//! on its own stream (that would wait for itself; the mock panics).
//!
//! **Device notification callbacks.** The `IMMNotificationClient`
//! callbacks of `win_notify` are OS callbacks on a system thread, not
//! audio threads, but they follow a stricter rule: an atomic increment and
//! one non-blocking wake (`Thread::unpark`) of the `lanmixer-device-watch`
//! thread, nothing else (no allocation, lock, logging or COM call), under
//! an abort-on-panic guard. That thread owns all COM work of the watch:
//! the registration, the default endpoint lookups and the unregistration.
//!
//! **Panics.** A panic in a callback is a bug. Real backends MUST wrap every
//! callback invocation so that a panic **aborts the process** (SPEC §5.1,
//! PLAN §4): unwinding into OS code is undefined behavior, and the release
//! profile already uses `panic = "abort"`. The mock's virtual driver lets
//! the panic propagate into the test that called
//! [`mock::VirtualClock::run_until`]; its wall-clock driver aborts.
//!
//! **Lifecycle.** A stream is created stopped, runs its callback between a
//! successful `start` and `stop` (or `Drop`), and is single-use: after `stop`
//! it cannot be started again (open a new stream instead, as a backend does
//! after device invalidation). When `stop` returns, or the stream has been
//! dropped, the callback will never be called again and has been dropped on
//! the calling thread, so it may own resources such as a ring producer.
//!
//! # Timestamps
//!
//! [`BlockInfo::timestamp_ns`] is the backend's **wake time** for the block,
//! in nanoseconds on one monotonic time base per process. Real backends and
//! the wall-clock mock use [`monotonic_ns`], which the network receive path
//! also uses for datagram arrival times, so the arrival and render DLLs of
//! SPEC §5.6.2 compare instants on the same axis. The virtual mock uses its
//! own [`mock::VirtualClock`] instead. OI-3 is decided (SPEC §5.6.2,
//! Appendix B): the timestamp is the wake-up time. A backend stamps each
//! block by calling [`monotonic_ns`] when it wakes (the WASAPI render loop:
//! right after its event wait returns), and does not convert OS-reported
//! timestamps, which this base cannot represent (see [`monotonic_ns`]).

use std::fmt;
use std::sync::OnceLock;
use std::time::Instant;

pub mod denormals;
pub mod device_watch;
pub mod mock;
pub mod thread_priority;
// Fed only by the Windows render stream; compiled and tested everywhere.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub mod wake_log;

#[cfg(target_os = "linux")]
pub mod linux_capture;
#[cfg(target_os = "macos")]
pub mod macos_capture;
// Used only by the Windows backends; compiled and unit-tested everywhere.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
mod wasapi_core;
pub use wasapi_core::{
    DEFAULT_DEVICE, EndpointInfo, Extensible, PeriodInfo, RawFormat, format_listing,
};
#[cfg(target_os = "windows")]
pub mod win_capture;
#[cfg(target_os = "windows")]
mod win_common;
#[cfg(target_os = "windows")]
pub mod win_devices;
#[cfg(target_os = "windows")]
mod win_notify;
#[cfg(target_os = "windows")]
pub mod win_playback;

/// Format of the samples a stream exchanges with its callback.
///
/// The sample type is always `f32`, interleaved, nominal full scale ±1.0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StreamFormat {
    /// Frames per second, for example 48000.
    pub sample_rate: u32,
    /// Samples per frame (interleaved). At least 1.
    pub channels: u16,
}

/// Per-block metadata passed to every callback.
///
/// `#[non_exhaustive]`: later stories may add fields (for example a device
/// clock position or a discontinuity flag). Construct it with
/// [`BlockInfo::new`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct BlockInfo {
    /// Monotonic time, in nanoseconds, at which the backend woke up to
    /// deliver (capture) or request (playback) this block.
    ///
    /// Non-decreasing across the blocks of one stream. Real backends use the
    /// [`monotonic_ns`] time base; the virtual mock uses its
    /// [`mock::VirtualClock`]. This is the `t_j` of the render DLL in SPEC
    /// §5.6.2 (OI-3 decided: the wake-up time), and the capture-side wake
    /// time on clients.
    pub timestamp_ns: u64,
}

impl BlockInfo {
    /// Creates block metadata with the given wake time.
    pub const fn new(timestamp_ns: u64) -> Self {
        Self { timestamp_ns }
    }
}

/// Callback that receives captured blocks. See the [crate docs](crate) for
/// the real-time contract.
///
/// Arguments: the interleaved samples of one block (read-only, valid only
/// for the duration of the call) and the block's [`BlockInfo`].
pub type CaptureCallback = Box<dyn FnMut(&[f32], &BlockInfo) + Send + 'static>;

/// Callback that renders blocks for playback. See the [crate docs](crate)
/// for the real-time contract.
///
/// Arguments: the interleaved output block to fill and the block's
/// [`BlockInfo`]. The slice's contents on entry are unspecified; the
/// callback MUST overwrite every sample (write silence when it has nothing
/// to play).
pub type PlaybackCallback = Box<dyn FnMut(&mut [f32], &BlockInfo) + Send + 'static>;

/// Identity of the audio device a stream is open on.
///
/// Kept minimal on purpose; device enumeration and selection are later
/// stories.
pub trait DeviceInfo {
    /// Human-readable device name (for example the WASAPI friendly name).
    fn name(&self) -> &str;
    /// Backend-specific stable identifier (for example the WASAPI endpoint
    /// ID or the PipeWire `node.name`).
    fn id(&self) -> &str;
    /// True if this is the system default device for its direction.
    fn is_default(&self) -> bool;
}

/// A capture stream that pushes blocks to a [`CaptureCallback`].
///
/// Implementations need not be `Send` (COM objects are apartment-bound);
/// the mock implementations are. See the [crate docs](crate) for the
/// sample layout, real-time contract, lifecycle and timestamp rules, which
/// every implementation and every callback MUST follow. The real-time
/// contract covers the implementation's own audio-thread code around the
/// callback too, and `stop` must not rely on a per-callback lock.
pub trait AudioCapture: DeviceInfo {
    /// The format of the blocks delivered to the callback. Fixed for the
    /// lifetime of the stream (format changes re-open the stream).
    fn format(&self) -> StreamFormat;

    /// The nominal block size, in frames, that the device reports (WASAPI
    /// period, PipeWire quantum, CoreAudio buffer size). Use it to size
    /// rings and estimate latency. Delivered blocks may differ; the slice
    /// length is authoritative.
    fn period_frames(&self) -> u32;

    /// Starts the stream. `callback` is invoked once per captured block, on
    /// an audio thread, until [`stop`](Self::stop) or `Drop`.
    ///
    /// # Errors
    ///
    /// [`AudioError::AlreadyStarted`] if the stream is running,
    /// [`AudioError::Stopped`] if it was stopped before, or a backend error.
    /// On error the callback is dropped without having been called.
    fn start(&mut self, callback: CaptureCallback) -> Result<(), AudioError>;

    /// Stops the stream. When this returns, whether `Ok` or `Err`, the
    /// callback is not running, will never be called again, and has been
    /// dropped. Calling `stop` on a stopped or never-started stream is a
    /// no-op that returns `Ok(())`. `Drop` stops the stream the same way and
    /// ignores errors.
    ///
    /// Must not be called from inside the stream's own callback.
    ///
    /// # Errors
    ///
    /// A backend error while shutting down, or the device error that
    /// stopped a faulted stream (see [`is_faulted`](Self::is_faulted)). The
    /// stream is stopped anyway.
    fn stop(&mut self) -> Result<(), AudioError>;

    /// True once the stream has failed by itself because of a device error
    /// (for WASAPI loopback: any failed call in the capture loop or in its
    /// keepalive render stream). The owner should call
    /// [`stop`](Self::stop), which returns the error. Cheap: an atomic
    /// load. The default is false (streams that cannot fault).
    fn is_faulted(&self) -> bool {
        false
    }

    /// The outcome of a capture whose driver thread elevates itself
    /// through [`thread_priority`]; valid once [`start`](Self::start) has
    /// returned. `None` by default: the WASAPI capture's MMCSS outcome is
    /// on its `capture opened` line (`mmcss=`), not here.
    fn driver_priority(&self) -> Option<thread_priority::Priority> {
        None
    }
}

/// A playback stream that pulls blocks from a [`PlaybackCallback`].
///
/// Same rules as [`AudioCapture`]; see the [crate docs](crate).
pub trait AudioPlayback: DeviceInfo {
    /// The format of the blocks the callback must fill. Fixed for the
    /// lifetime of the stream.
    fn format(&self) -> StreamFormat;

    /// The nominal render period, in frames, that the device reports. Use it
    /// to size buffers and compute the latency target (SPEC §5.6.4).
    /// Requested blocks may differ; the slice length is authoritative.
    fn period_frames(&self) -> u32;

    /// Starts the stream. `callback` is invoked once per block the device
    /// needs, on an audio thread, until [`stop`](Self::stop) or `Drop`.
    ///
    /// # Errors
    ///
    /// [`AudioError::AlreadyStarted`] if the stream is running,
    /// [`AudioError::Stopped`] if it was stopped before, or a backend error.
    /// On error the callback is dropped without having been called.
    fn start(&mut self, callback: PlaybackCallback) -> Result<(), AudioError>;

    /// Stops the stream. Same guarantees as [`AudioCapture::stop`]: when it
    /// returns, the callback is not running, will never be called again, and
    /// has been dropped. Idempotent; `Drop` does the same and ignores errors.
    ///
    /// Must not be called from inside the stream's own callback.
    ///
    /// # Errors
    ///
    /// A backend error while shutting down (for the WAV sink: finalizing the
    /// file), or the device error that stopped a faulted stream (see
    /// [`is_faulted`](Self::is_faulted)). The stream is stopped anyway.
    fn stop(&mut self) -> Result<(), AudioError>;

    /// True once the stream has stopped rendering by itself because of a
    /// device error (for WASAPI: any failed call in the render loop, such as
    /// `AUDCLNT_E_DEVICE_INVALIDATED`). The callback is no longer called;
    /// the owner should treat the device as lost, call
    /// [`stop`](Self::stop) (which returns the error) and reopen. Cheap: an
    /// atomic load. The default is false (streams that cannot fault).
    fn is_faulted(&self) -> bool {
        false
    }
}

/// Errors reported by audio backends.
///
/// `#[non_exhaustive]`: OS backends add their own variants.
#[derive(Debug)]
#[non_exhaustive]
pub enum AudioError {
    /// A constructor parameter is outside its allowed range.
    InvalidParameter {
        /// Parameter name, for example `"block_frames"`.
        name: &'static str,
        /// What is wrong, including the allowed range.
        message: String,
    },
    /// `start` was called on a running stream.
    AlreadyStarted,
    /// `start` was called on a stream that was stopped; streams are
    /// single-use.
    Stopped,
    /// An I/O error (for example writing the WAV test sink, or spawning a
    /// driver thread).
    Io(std::io::Error),
    /// No device matches the request (for example `server.output_device`).
    /// The text lists the available devices.
    DeviceNotFound(String),
    /// The device's format is not supported. The text states the format
    /// found.
    UnsupportedFormat(String),
    /// The operation is not available on this OS or backend (for
    /// example [`device_watch::DeviceWatch`] off Windows). The text says
    /// what.
    Unsupported(String),
    /// An OS audio API call failed.
    Os {
        /// The failed call, for example `"IAudioClient::Initialize"`.
        call: &'static str,
        /// The OS error code (an HRESULT on Windows).
        code: i32,
        /// The OS's text for the code, or a well-known name; may be empty.
        message: String,
    },
    /// The device consumes audio faster than its nominal rate at every
    /// period tried (SPEC §6.1, the open-time consumption check). The text
    /// names the endpoint, the periods and the measured rates.
    DeviceRate(String),
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidParameter { name, message } => write!(f, "{name}: {message}"),
            Self::AlreadyStarted => f.write_str("audio stream is already started"),
            Self::Stopped => f.write_str("audio stream was stopped and cannot be restarted"),
            Self::Io(e) => write!(f, "audio I/O error: {e}"),
            Self::DeviceNotFound(m)
            | Self::UnsupportedFormat(m)
            | Self::Unsupported(m)
            | Self::DeviceRate(m) => f.write_str(m),
            Self::Os {
                call,
                code,
                message,
            } => {
                // HRESULTs are written as unsigned hex.
                write!(f, "{call} failed: 0x{:08X}", *code as u32)?;
                if message.is_empty() {
                    Ok(())
                } else {
                    write!(f, " ({message})")
                }
            }
        }
    }
}

impl std::error::Error for AudioError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for AudioError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// Nanoseconds on the process-wide monotonic time base used for
/// [`BlockInfo::timestamp_ns`] by real backends and the wall-clock mock.
///
/// The base is [`Instant`] (QPC on Windows, `CLOCK_UPTIME_RAW` on macOS,
/// `CLOCK_MONOTONIC` on Linux), with zero at the first call in the process.
/// Network code that timestamps datagram arrivals for clock recovery MUST
/// use this function too. Call it once during initialization so the base is
/// set before any audio thread runs; after that, a call only reads the
/// clock and does not allocate, lock or block.
///
/// # Limitation: OS timestamps cannot be mapped
///
/// The base is an opaque [`Instant`] captured at the first call, so there
/// is no way to convert a raw timestamp that an audio API reports (a QPC
/// count from `IAudioCaptureClient::GetBuffer` or `IAudioClock`, a mach host
/// time in a CoreAudio `AudioTimeStamp`, `pw_time.now` from PipeWire) onto
/// this axis. Backends therefore read `monotonic_ns()` when they wake and
/// use that as [`BlockInfo::timestamp_ns`]; they must not mix in OS-reported
/// times. OI-3 is decided (SPEC §5.6.2, Appendix B): the render DLL uses
/// the wake-up time, so no conversion of raw platform clock values to this
/// base is needed.
pub fn monotonic_ns() -> u64 {
    static BASE: OnceLock<Instant> = OnceLock::new();
    let base = *BASE.get_or_init(Instant::now);
    u64::try_from(base.elapsed().as_nanos()).unwrap_or(u64::MAX)
}
