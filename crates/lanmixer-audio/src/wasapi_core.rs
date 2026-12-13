//! Platform-independent logic of the WASAPI backends (SPEC §6.1, §6.2).
//!
//! Everything here is plain Rust with no `unsafe` and no `windows`
//! dependency, so it compiles and is unit-tested on every OS:
//!
//! * [`RawFormat`] (the fields of a `WAVEFORMATEX` /
//!   `WAVEFORMATEXTENSIBLE`, copied out of the OS struct) and
//!   [`classify_render_format`], the 0.2.0 render format rule (Gate 1
//!   decision D7).
//! * [`match_endpoint`]: endpoint selection by friendly name.
//! * Period arithmetic: [`hns_to_frames`], [`wait_timeout_ms`], and the
//!   [`InitPath`] a shared stream was initialized with (decision D6).
//! * [`OsError`]: a `Copy` record of a failed OS call, cheap enough for the
//!   audio thread's error exit.
//! * The render loop over the small [`RenderDevice`] trait:
//!   [`render_wake`] (one wake) and [`run_render_loop`], and their traced
//!   forms for the wake log (story c59652). The WASAPI
//!   implementations of the trait are in `win_playback` and (the silent
//!   keepalive) `win_capture`; the tests below use a fake device.
//! * Loopback capture (story 534d97): [`classify_capture_format`], the
//!   SPEC §4.C [`Downmix`] and its [`Converter`], and the capture loop over
//!   the [`CaptureDevice`] trait: [`capture_wake`] and
//!   [`run_capture_loop`]. The WASAPI implementation is in `win_capture`;
//!   the `capture_tests` below use a fake device.
//!
//! The FFI that feeds these functions lives in `win_common` (shared COM
//! plumbing), `win_playback` (the render stream) and `win_capture` (the
//! loopback and its keepalive), all `cfg(windows)`.

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::wake_log::{WakeRecord, WakeTracer};
use crate::{BlockInfo, StreamFormat};

/// `WAVE_FORMAT_PCM`.
pub(crate) const WAVE_FORMAT_PCM: u16 = 0x0001;
/// `WAVE_FORMAT_IEEE_FLOAT`.
pub(crate) const WAVE_FORMAT_IEEE_FLOAT: u16 = 0x0003;
/// `WAVE_FORMAT_EXTENSIBLE`.
pub(crate) const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
/// `KSDATAFORMAT_SUBTYPE_PCM` as a `u128` (`GUID::to_u128` layout).
pub(crate) const SUBTYPE_PCM: u128 = 0x0000_0001_0000_0010_8000_00aa_0038_9b71;
/// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT` as a `u128`.
pub(crate) const SUBTYPE_IEEE_FLOAT: u128 = 0x0000_0003_0000_0010_8000_00aa_0038_9b71;
/// `cbSize` of a complete `WAVEFORMATEXTENSIBLE` tail.
pub(crate) const EXTENSIBLE_CB_SIZE: u16 = 22;
/// `SPEAKER_FRONT_LEFT`.
pub(crate) const SPEAKER_FRONT_LEFT: u32 = 0x1;
/// `SPEAKER_FRONT_RIGHT`.
pub(crate) const SPEAKER_FRONT_RIGHT: u32 = 0x2;
/// Most device channels accepted (decision D7).
pub(crate) const MAX_CHANNELS: u16 = 32;

/// The `WAVEFORMATEXTENSIBLE` tail of a [`RawFormat`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Extensible {
    /// `Samples.wValidBitsPerSample`.
    pub valid_bits: u16,
    /// `dwChannelMask` (0: no mask).
    pub channel_mask: u32,
    /// `SubFormat`, as `GUID::to_u128`.
    pub sub_format: u128,
}

/// The fields of a device format, copied out of the OS struct.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawFormat {
    /// `wFormatTag`.
    pub tag: u16,
    /// `nChannels`.
    pub channels: u16,
    /// `nSamplesPerSec`.
    pub rate: u32,
    /// `wBitsPerSample`.
    pub bits: u16,
    /// `nBlockAlign`.
    pub block_align: u16,
    /// `cbSize`.
    pub cb_size: u16,
    /// The extensible tail: present only when `tag` is
    /// `WAVE_FORMAT_EXTENSIBLE` and `cb_size` is at least
    /// 22 (`EXTENSIBLE_CB_SIZE`).
    pub ext: Option<Extensible>,
}

/// The sample encoding of a [`RawFormat`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Float,
    Pcm,
    Unknown,
}

impl RawFormat {
    fn encoding(&self) -> Encoding {
        match (self.tag, self.ext) {
            (WAVE_FORMAT_IEEE_FLOAT, _) => Encoding::Float,
            (WAVE_FORMAT_PCM, _) => Encoding::Pcm,
            (WAVE_FORMAT_EXTENSIBLE, Some(x)) if x.sub_format == SUBTYPE_IEEE_FLOAT => {
                Encoding::Float
            }
            (WAVE_FORMAT_EXTENSIBLE, Some(x)) if x.sub_format == SUBTYPE_PCM => Encoding::Pcm,
            _ => Encoding::Unknown,
        }
    }
}

impl fmt::Display for RawFormat {
    /// For example `32-bit float, 48000 Hz, 2 channels, block align 8
    /// (WAVE_FORMAT_EXTENSIBLE, channel mask 0x3)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.encoding() {
            Encoding::Float => write!(f, "{}-bit float", self.bits)?,
            Encoding::Pcm => write!(f, "{}-bit integer PCM", self.bits)?,
            Encoding::Unknown => write!(f, "{}-bit unknown encoding", self.bits)?,
        }
        write!(
            f,
            ", {} Hz, {} channels, block align {} (",
            self.rate, self.channels, self.block_align
        )?;
        match self.tag {
            WAVE_FORMAT_PCM => f.write_str("WAVE_FORMAT_PCM")?,
            WAVE_FORMAT_IEEE_FLOAT => f.write_str("WAVE_FORMAT_IEEE_FLOAT")?,
            WAVE_FORMAT_EXTENSIBLE => f.write_str("WAVE_FORMAT_EXTENSIBLE")?,
            t => write!(f, "format tag 0x{t:04X}")?,
        }
        match self.ext {
            Some(x) => {
                if x.sub_format != SUBTYPE_PCM && x.sub_format != SUBTYPE_IEEE_FLOAT {
                    write!(f, ", subformat {:032x}", x.sub_format)?;
                }
                if x.valid_bits != self.bits {
                    write!(f, ", {} valid bits", x.valid_bits)?;
                }
                write!(f, ", channel mask 0x{:X})", x.channel_mask)
            }
            None if self.tag == WAVE_FORMAT_EXTENSIBLE => {
                write!(f, ", cbSize {} is too short)", self.cb_size)
            }
            None => f.write_str(")"),
        }
    }
}

/// Why [`classify_render_format`] refused a format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FormatProblem {
    /// `WAVE_FORMAT_EXTENSIBLE` whose `cbSize` is below 22.
    TruncatedExtensible,
    /// Integer PCM (not supported in v1; SPEC §6.1).
    IntegerPcm,
    /// Neither float nor PCM.
    UnknownEncoding,
    /// Float, but not 32 bits per sample.
    FloatBits,
    /// Fewer than 1 or more than 32 channels.
    Channels,
    /// `nBlockAlign` is not 4 × channels.
    BlockAlign,
    /// Two or more channels with a mask that lacks front left or front
    /// right.
    ChannelMask,
}

impl fmt::Display for FormatProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TruncatedExtensible => "the WAVE_FORMAT_EXTENSIBLE header is truncated",
            Self::IntegerPcm => "integer PCM device formats are not supported (only 32-bit float)",
            Self::UnknownEncoding => "only 32-bit float is supported",
            Self::FloatBits => "only 32-bit float is supported",
            Self::Channels => "the channel count must be 1 to 32",
            Self::BlockAlign => "the block align must be 4 bytes per channel",
            Self::ChannelMask => "the channel mask must contain both front left and front right",
        })
    }
}

/// A device format that [`classify_render_format`] refused. Its text
/// states the format found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FormatError {
    /// The format found.
    pub found: RawFormat,
    /// What is wrong with it.
    pub problem: FormatProblem,
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "unsupported device mix format {}: {}",
            self.found, self.problem
        )
    }
}

/// The 0.2.0 render format rule (decision D7): 32-bit float
/// (`WAVE_FORMAT_IEEE_FLOAT`, or `WAVE_FORMAT_EXTENSIBLE` with the float
/// subformat), block align 4 × channels, 1 to 32 channels, and for two or
/// more channels either no channel mask or one with both front left and
/// front right. Channels appear in mask-bit order, so FL and FR are then
/// channels 0 and 1, which the SPEC §5.10 output mapping writes; every
/// other channel gets silence.
///
/// The rate is not checked here: the render host checks it against SPEC
/// §4.C.
pub(crate) fn classify_render_format(raw: &RawFormat) -> Result<StreamFormat, FormatError> {
    let fail = |problem| {
        Err(FormatError {
            found: *raw,
            problem,
        })
    };
    if raw.tag == WAVE_FORMAT_EXTENSIBLE && raw.ext.is_none() {
        return fail(FormatProblem::TruncatedExtensible);
    }
    match raw.encoding() {
        Encoding::Float => {}
        Encoding::Pcm => return fail(FormatProblem::IntegerPcm),
        Encoding::Unknown => return fail(FormatProblem::UnknownEncoding),
    }
    if raw.bits != 32 {
        return fail(FormatProblem::FloatBits);
    }
    if raw.channels == 0 || raw.channels > MAX_CHANNELS {
        return fail(FormatProblem::Channels);
    }
    if u32::from(raw.block_align) != 4 * u32::from(raw.channels) {
        return fail(FormatProblem::BlockAlign);
    }
    let mask = raw.ext.map_or(0, |x| x.channel_mask);
    let front = SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT;
    if raw.channels >= 2 && mask != 0 && mask & front != front {
        return fail(FormatProblem::ChannelMask);
    }
    Ok(StreamFormat {
        sample_rate: raw.rate,
        channels: raw.channels,
    })
}

/// The `output_device` (and `capture_device`) value that selects the
/// default endpoint.
pub const DEFAULT_DEVICE: &str = "default";

/// Why [`match_endpoint`] (or the default-endpoint lookup) found no
/// unique endpoint. The text lists the active endpoints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EndpointError {
    /// `"render"` or `"capture"`.
    pub direction: &'static str,
    /// The requested name (`"default"` for the default endpoint).
    pub request: String,
    /// The names that matched, when more than one did.
    pub ambiguous: Vec<String>,
    /// The friendly names of every active endpoint of `direction`.
    pub available: Vec<String>,
}

impl fmt::Display for EndpointError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let d = self.direction;
        if self.request == DEFAULT_DEVICE {
            write!(f, "there is no default {d} endpoint")?;
        } else if self.ambiguous.is_empty() {
            write!(f, "no active {d} endpoint matches {:?}", self.request)?;
        } else {
            write!(
                f,
                "{:?} matches {} active {d} endpoints ({}); use more of the name",
                self.request,
                self.ambiguous.len(),
                quoted_list(&self.ambiguous)
            )?;
        }
        if self.available.is_empty() {
            write!(f, "; there are no active {d} endpoints")
        } else {
            write!(
                f,
                "; active {d} endpoints: {}",
                quoted_list(&self.available)
            )
        }
    }
}

/// `"a", "b"`.
fn quoted_list(names: &[String]) -> String {
    names
        .iter()
        .map(|n| format!("{n:?}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether a failed `IMMDeviceEnumerator::GetDefaultAudioEndpoint` with
/// HRESULT `code` means "there is no default endpoint" (story 06af49). Only
/// `E_NOTFOUND` does; any other failure is an error of the lookup.
pub(crate) fn is_no_default_endpoint(code: i32) -> bool {
    code as u32 == 0x8007_0490
}

/// Selects one of `names` (the friendly names of the active endpoints) for
/// a requested name that is not [`DEFAULT_DEVICE`]: a case-insensitive
/// exact match first, then a case-insensitive unique substring. Returns
/// the index into `names`.
///
/// # Errors
///
/// [`EndpointError`] when nothing matches, or when more than one endpoint
/// matches at the first rule that matches at all.
pub(crate) fn match_endpoint(
    direction: &'static str,
    request: &str,
    names: &[String],
) -> Result<usize, EndpointError> {
    let want = request.to_lowercase();
    let lower: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
    let exact: Vec<usize> = (0..names.len()).filter(|&i| lower[i] == want).collect();
    let hits = if exact.is_empty() {
        (0..names.len())
            .filter(|&i| lower[i].contains(&want))
            .collect()
    } else {
        exact
    };
    match hits.as_slice() {
        [i] => Ok(*i),
        _ => Err(EndpointError {
            direction,
            request: request.to_owned(),
            ambiguous: hits.iter().map(|&i| names[i].clone()).collect(),
            available: names.to_vec(),
        }),
    }
}

/// Frames in `hns` 100-ns units at `rate`, rounded to nearest.
pub(crate) fn hns_to_frames(hns: i64, rate: u32) -> u32 {
    let frames = (i128::from(hns) * i128::from(rate) + 5_000_000) / 10_000_000;
    u32::try_from(frames.max(0)).unwrap_or(u32::MAX)
}

/// The render loop's bounded wait: 2 × period, rounded up to whole
/// milliseconds (SPEC §6.1), at least 1 ms.
pub(crate) fn wait_timeout_ms(period_frames: u32, rate: u32) -> u32 {
    if rate == 0 {
        return 1;
    }
    let ms = (2_000 * u64::from(period_frames)).div_ceil(u64::from(rate));
    u32::try_from(ms).unwrap_or(u32::MAX).max(1)
}

/// How a shared-mode stream was initialized (decision D6, SPEC §6.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InitPath {
    /// `IAudioClient3::InitializeSharedAudioStream` at the engine minimum.
    Minimum {
        /// The minimum period, frames.
        min: u32,
    },
    /// The minimum was refused with `AUDCLNT_E_ENGINE_PERIODICITY_LOCKED`;
    /// initialized at `GetCurrentSharedModeEnginePeriod`.
    Locked {
        /// The refused minimum, frames.
        min: u32,
        /// The engine's current period, frames.
        current: u32,
    },
    /// `IAudioClient3` is unavailable: `IAudioClient::Initialize` at the
    /// default device period.
    Fallback {
        /// The HRESULT of the failed `IAudioClient3` activation.
        client3_error: i32,
    },
    /// The stream at `refused` ran fast in the open-time check (story
    /// e96666): `IAudioClient::Initialize` at the default device period.
    DefaultAfterFast {
        /// The default period, frames.
        default: u32,
        /// The refused period, frames.
        refused: u32,
        /// The refused period was the engine minimum (else the locked
        /// current engine period).
        minimum: bool,
        /// What the stream consumed at the refused period, frames/s.
        consumed_fps: u32,
        /// The nominal rate, Hz.
        rate: u32,
    },
}

impl fmt::Display for InitPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Minimum { min } => write!(f, "IAudioClient3 at the minimum period ({min})"),
            Self::Locked { min, current } => write!(
                f,
                "IAudioClient3 at the current engine period ({current}; minimum {min} \
                 refused: AUDCLNT_E_ENGINE_PERIODICITY_LOCKED)"
            ),
            Self::Fallback { client3_error } => write!(
                f,
                "IAudioClient at the default period (IAudioClient3 unavailable: \
                 0x{client3_error:08X})"
            ),
            Self::DefaultAfterFast {
                default,
                refused,
                minimum,
                consumed_fps,
                rate,
            } => write!(
                f,
                "IAudioClient at the default period ({default}; {} {refused} refused: it \
                 consumed {consumed_fps} frames/s at {rate} Hz)",
                if *minimum { "minimum" } else { "engine period" }
            ),
        }
    }
}

/// A failed OS call: the call's name and its HRESULT. `Copy` and
/// allocation-free, so the audio thread can return it; the message text is
/// looked up later, on the thread that reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OsError {
    /// The failed call, for example `"IAudioClient::GetCurrentPadding"`.
    pub call: &'static str,
    /// Its HRESULT.
    pub code: i32,
}

impl OsError {
    /// The name of a well-known audio HRESULT, if `code` is one.
    pub(crate) fn code_name(code: i32) -> Option<&'static str> {
        // HRESULTs are conventionally written as u32 hex.
        Some(match code as u32 {
            0x8889_0004 => "AUDCLNT_E_DEVICE_INVALIDATED",
            0x8889_000A => "AUDCLNT_E_DEVICE_IN_USE",
            0x8889_0006 => "AUDCLNT_E_BUFFER_TOO_LARGE",
            0x8889_0003 => "AUDCLNT_E_WRONG_ENDPOINT_TYPE",
            0x8889_0010 => "AUDCLNT_E_SERVICE_NOT_RUNNING",
            0x8889_0026 => "AUDCLNT_E_ENGINE_PERIODICITY_LOCKED",
            0x8889_0008 => "AUDCLNT_E_UNSUPPORTED_FORMAT",
            0x8889_0001 => "AUDCLNT_E_NOT_INITIALIZED",
            0x8889_0002 => "AUDCLNT_E_ALREADY_INITIALIZED",
            0x8007_0490 => "E_NOTFOUND",
            0x8000_4002 => "E_NOINTERFACE",
            0x8007_000E => "E_OUTOFMEMORY",
            0x8000_4003 => "E_POINTER",
            _ => return None,
        })
    }
}

impl fmt::Display for OsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} failed: HRESULT 0x{:08X}", self.call, self.code)?;
        if let Some(name) = Self::code_name(self.code) {
            write!(f, " ({name})")?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Endpoint listing (`--list-devices`, story 632685)
// ---------------------------------------------------------------------------

/// The engine periods of an endpoint, as `--list-devices` shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeriodInfo {
    /// `IAudioClient3::GetSharedModeEnginePeriod` for the mix format
    /// (SPEC §6.1's table), frames.
    Engine {
        /// The mix rate the frame counts refer to, Hz.
        rate: u32,
        /// Default period.
        default: u32,
        /// Fundamental period.
        fundamental: u32,
        /// Minimum period.
        min: u32,
        /// Maximum period.
        max: u32,
    },
    /// `IAudioClient3` could not be activated: the default device period
    /// of `IAudioClient::GetDevicePeriod`, frames.
    Device {
        /// The mix rate the frame count refers to, Hz.
        rate: u32,
        /// Default device period.
        default: u32,
    },
}

/// The period field of an endpoint whose mix format could not be read: the
/// listing prints `engine period (frames): unavailable (no mix format)`, in
/// place of repeating the error that the mix format line already shows.
pub const NO_MIX_FORMAT: &str = "no mix format";

/// One active endpoint as `--list-devices` reports it. A field that could
/// not be read holds the error text instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointInfo {
    /// The friendly name, as `server.output_device` matches it.
    pub name: String,
    /// The endpoint ID.
    pub id: String,
    /// It is the default console endpoint.
    pub is_default: bool,
    /// The shared-mode mix format, or the error text.
    pub format: Result<RawFormat, String>,
    /// The engine periods, or the error text.
    pub period: Result<PeriodInfo, String>,
}

/// Milliseconds of `frames` at `rate`, three decimals.
fn frames_ms(frames: u32, rate: u32) -> String {
    if rate == 0 {
        return "? ms".to_owned();
    }
    // Thousandths of a millisecond, rounded to nearest.
    let micro = (u64::from(frames) * 1_000_000 + u64::from(rate) / 2) / u64::from(rate);
    format!("{}.{:03} ms", micro / 1000, micro % 1000)
}

/// `48000 Hz, 2 ch, 32-bit float` (see [`format_listing`]).
fn mix_format_text(f: &RawFormat) -> String {
    let mut s = format!("{} Hz, {} ch, ", f.rate, f.channels);
    match (f.encoding(), f.ext) {
        (Encoding::Float, _) => s.push_str(&format!("{}-bit float", f.bits)),
        (Encoding::Pcm, Some(x)) if x.valid_bits != f.bits => {
            s.push_str(&format!("{}-bit PCM in {}-bit", x.valid_bits, f.bits));
        }
        (Encoding::Pcm, _) => s.push_str(&format!("{}-bit PCM", f.bits)),
        (Encoding::Unknown, _) => s.push_str(&format!("format tag 0x{:X}", f.tag)),
    }
    if f.channels > 2
        && let Some(x) = f.ext
    {
        s.push_str(&format!(", mask 0x{:X}", x.channel_mask));
    }
    s
}

fn period_text(p: &PeriodInfo) -> String {
    match *p {
        PeriodInfo::Engine {
            rate,
            default,
            fundamental,
            min,
            max,
        } => format!(
            "engine period (frames): default {default} ({}), fundamental {fundamental}, min {min} ({}), max {max} ({})",
            frames_ms(default, rate),
            frames_ms(min, rate),
            frames_ms(max, rate),
        ),
        PeriodInfo::Device { rate, default } => format!(
            "device period: default {default} ({}) (IAudioClient3 unavailable)",
            frames_ms(default, rate)
        ),
    }
}

/// The `--list-devices` text for `endpoints` under `heading` (SPEC §3.1):
/// the heading line, then per endpoint a name line (`*` marks the default
/// console endpoint) and indented id, mix format and period lines; `(none)`
/// when the list is empty. Every line ends with a newline.
pub fn format_listing(heading: &str, endpoints: &[EndpointInfo]) -> String {
    let mut out = format!("{heading}\n");
    if endpoints.is_empty() {
        out.push_str("  (none)\n");
    }
    for e in endpoints {
        let mark = if e.is_default { '*' } else { ' ' };
        out.push_str(&format!("{mark} {}\n    id: {}\n", e.name, e.id));
        match &e.format {
            Ok(f) => out.push_str(&format!("    mix format: {}\n", mix_format_text(f))),
            Err(m) => out.push_str(&format!("    mix format: unavailable ({m})\n")),
        }
        match &e.period {
            Ok(p) => out.push_str(&format!("    {}\n", period_text(p))),
            Err(m) => out.push_str(&format!("    engine period (frames): unavailable ({m})\n")),
        }
    }
    out
}

/// The device side of the render loop: one shared-mode, event-driven
/// render endpoint. The WASAPI implementation is in `win_playback`; tests
/// use a fake.
///
/// Every method runs on the audio thread, between or around waits, and
/// MUST NOT allocate, lock or log.
pub(crate) trait RenderDevice {
    /// A failed device call. Returned out of the loop, so it should be
    /// cheap to construct ([`OsError`]).
    type Error;

    /// Waits for the device event up to `timeout_ms`. `Ok(true)` when
    /// signalled, `Ok(false)` on timeout (not an error).
    fn wait(&mut self, timeout_ms: u32) -> Result<bool, Self::Error>;

    /// Frames queued in the device buffer (`GetCurrentPadding`).
    fn padding(&mut self) -> Result<u32, Self::Error>;

    /// Gets `frames` (more than 0) frames of the device buffer, hands them
    /// to `fill` as interleaved `f32` (`frames × channels` samples), then
    /// releases them as written.
    fn write(&mut self, frames: u32, fill: &mut dyn FnMut(&mut [f32])) -> Result<(), Self::Error>;
}

/// Fixed parameters of the render loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LoopParams {
    /// The device buffer size, frames (`GetBufferSize`).
    pub buffer_frames: u32,
    /// The bounded wait, ms ([`wait_timeout_ms`]).
    pub timeout_ms: u32,
}

/// What one [`render_wake`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Wake {
    /// The wait timed out (not an error; the buffer is still topped up).
    pub timed_out: bool,
    /// Frames written (0: the buffer was full and the callback was not
    /// called).
    pub frames: u32,
}

/// One wake of the render loop (decision D5): wait for the event (bounded),
/// read the time, then top the device buffer up to full with one callback
/// writing directly into it. The block's [`BlockInfo::timestamp_ns`] is
/// `now()` read right after the wait returned (SPEC §5.6.2, OI-3). With no
/// space the callback is not called.
///
/// No allocation, lock or log: the closure passed to
/// [`RenderDevice::write`] borrows from this frame.
///
/// # Errors
///
/// The first device error; nothing after it runs.
pub(crate) fn render_wake<D: RenderDevice + ?Sized>(
    dev: &mut D,
    params: LoopParams,
    now: &mut impl FnMut() -> u64,
    callback: &mut (dyn FnMut(&mut [f32], &BlockInfo) + Send),
) -> Result<Wake, D::Error> {
    render_wake_traced(dev, params, now, callback, None)
}

/// [`render_wake`] that also records the wake in the wake log (story
/// c59652) when `trace` is `Some`: after a wake without a device error, one
/// extra `now()` (`t_done_ns`, after the write was released, or after the
/// padding read when nothing was written) and one wait-free
/// [`WakeTracer::push`]. With `None` the cost is one branch.
///
/// # Errors
///
/// The first device error; nothing after it runs and nothing is recorded.
pub(crate) fn render_wake_traced<D: RenderDevice + ?Sized>(
    dev: &mut D,
    params: LoopParams,
    now: &mut impl FnMut() -> u64,
    callback: &mut (dyn FnMut(&mut [f32], &BlockInfo) + Send),
    trace: Option<&mut WakeTracer>,
) -> Result<Wake, D::Error> {
    let signalled = dev.wait(params.timeout_ms)?;
    let info = BlockInfo::new(now());
    let padding = dev.padding()?;
    let frames = params.buffer_frames.saturating_sub(padding);
    if frames > 0 {
        dev.write(frames, &mut |out: &mut [f32]| callback(out, &info))?;
    }
    if let Some(t) = trace {
        t.push(WakeRecord {
            t_wake_ns: info.timestamp_ns,
            t_done_ns: now(),
            padding,
            frames,
            timed_out: !signalled,
        });
    }
    Ok(Wake {
        timed_out: !signalled,
        frames,
    })
}

/// The render loop: [`render_wake`] until `stop` is set. On a device error
/// it sets `fault` and returns the error at once, without calling the
/// callback again. The callback is borrowed, so it stays with the caller
/// (the backend thread hands it back to the thread that calls `stop`).
///
/// # Errors
///
/// The device error that ended the loop.
pub(crate) fn run_render_loop<D: RenderDevice + ?Sized>(
    dev: &mut D,
    params: LoopParams,
    stop: &AtomicBool,
    fault: &AtomicBool,
    now: impl FnMut() -> u64,
    callback: &mut (dyn FnMut(&mut [f32], &BlockInfo) + Send),
) -> Result<(), D::Error> {
    run_render_loop_traced(dev, params, stop, fault, now, callback, None)
}

/// [`run_render_loop`] with every wake recorded through `trace`
/// ([`render_wake_traced`]) when it is `Some`.
///
/// # Errors
///
/// The device error that ended the loop.
pub(crate) fn run_render_loop_traced<D: RenderDevice + ?Sized>(
    dev: &mut D,
    params: LoopParams,
    stop: &AtomicBool,
    fault: &AtomicBool,
    mut now: impl FnMut() -> u64,
    callback: &mut (dyn FnMut(&mut [f32], &BlockInfo) + Send),
    mut trace: Option<&mut WakeTracer>,
) -> Result<(), D::Error> {
    while !stop.load(Ordering::Acquire) {
        if let Err(e) = render_wake_traced(dev, params, &mut now, callback, trace.as_deref_mut()) {
            fault.store(true, Ordering::Release);
            return Err(e);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Open-time consumption check (story e96666, SPEC §6.1)
// ---------------------------------------------------------------------------

/// How long the open-time consumption check measures, ns (SPEC Appendix
/// B.1, **provisional**): it ends at the first wake at or after the
/// reference wake plus this.
pub(crate) const PERIOD_CHECK_WINDOW_NS: u64 = 200_000_000;

/// The open-time consumption check's bound (SPEC Appendix B.1,
/// **provisional**): a stream that consumes more than `1 + this` times its
/// nominal rate runs fast. Only the fast side is judged.
pub(crate) const PERIOD_CHECK_FAST: f64 = 0.10;

/// What [`measure_consumption`] saw: the frames written at the counted
/// wakes and the time they span.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Consumption {
    /// Frames written at every wake after the reference wake.
    pub frames: u64,
    /// From the reference wake to the last wake, ns.
    pub span_ns: u64,
    /// Wakes counted (the reference wake excluded).
    pub wakes: u32,
}

impl Consumption {
    /// The measured rate, frames per second (0 over an empty span).
    pub(crate) fn frames_per_second(&self) -> f64 {
        if self.span_ns == 0 {
            return 0.0;
        }
        self.frames as f64 * 1e9 / self.span_ns as f64
    }

    /// The rate rounded to whole frames per second, for the log and the
    /// open info.
    pub(crate) fn rounded_fps(&self) -> u32 {
        let r = self.frames_per_second().round();
        if r >= f64::from(u32::MAX) {
            u32::MAX
        } else {
            r as u32
        }
    }

    /// The stream runs fast at nominal rate `rate`: `frames > (1 +
    /// PERIOD_CHECK_FAST) × rate × span`. Only the fast side is judged: a
    /// late wake lets the buffer run dry and can only lower the count.
    pub(crate) fn is_fast(&self, rate: u32) -> bool {
        let allowed = (1.0 + PERIOD_CHECK_FAST) * f64::from(rate) * self.span_ns as f64 / 1e9;
        self.frames as f64 > allowed
    }
}

/// Measures what a started stream consumes (SPEC §6.1): [`render_wake`]
/// with a silent callback (the device buffer is zeroed by
/// [`RenderDevice::write`]) until the first wake at or after the reference
/// wake plus `window_ns`. The first wake is the reference: its time is
/// `t_0` and its frames are not counted.
///
/// Runs at open, before the stream is handed over, so it may take as long
/// as the window; it does not allocate.
///
/// # Errors
///
/// The first device error.
pub(crate) fn measure_consumption<D: RenderDevice + ?Sized>(
    dev: &mut D,
    params: LoopParams,
    now: &mut impl FnMut() -> u64,
    window_ns: u64,
) -> Result<Consumption, D::Error> {
    let mut silent = |_: &mut [f32], _: &BlockInfo| {};
    let mut t = 0u64;
    render_wake(
        dev,
        params,
        &mut || {
            t = now();
            t
        },
        &mut silent,
    )?;
    let t0 = t;
    let end = t0.saturating_add(window_ns);
    let mut c = Consumption {
        frames: 0,
        span_ns: 0,
        wakes: 0,
    };
    loop {
        let w = render_wake(
            dev,
            params,
            &mut || {
                t = now();
                t
            },
            &mut silent,
        )?;
        c.frames += u64::from(w.frames);
        c.wakes += 1;
        c.span_ns = t.saturating_sub(t0);
        if t >= end {
            return Ok(c);
        }
    }
}

/// The periods of an initialized render stream, for [`open_checked`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StreamPeriod {
    /// The stream's period, frames.
    pub period_frames: u32,
    /// The engine's default period for the format, frames
    /// (`GetSharedModeEnginePeriod`; the stream's own period on the
    /// `IAudioClient` paths).
    pub default_frames: u32,
    /// The period is the engine minimum (else the locked current engine
    /// period).
    pub minimum: bool,
    /// The stream's sample rate, Hz.
    pub rate: u32,
}

/// A period [`open_checked`] refused because the stream ran fast there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Refused {
    /// The refused period, frames.
    pub period_frames: u32,
    /// It was the engine minimum (else the locked current engine period).
    pub minimum: bool,
    /// What the stream consumed there, frames per second.
    pub consumed_fps: u32,
    /// The nominal rate, Hz.
    pub rate: u32,
}

impl Refused {
    /// `minimum 128` or `engine period 256`.
    fn label(&self) -> String {
        if self.minimum {
            format!("minimum {}", self.period_frames)
        } else {
            format!("engine period {}", self.period_frames)
        }
    }
}

/// The streams [`open_checked`] orders: the WASAPI render opens in
/// `win_playback` and the loopback keepalive in `win_capture`, fakes in
/// the tests.
pub(crate) trait PeriodOpener {
    /// An initialized, prefilled, stopped stream. Dropping it releases it.
    type Stream;

    /// Initializes a stream with the SPEC §6.1 period chain (the engine
    /// minimum, the locked current period, or the `IAudioClient` default).
    fn open_chain(&mut self) -> Result<Self::Stream, crate::AudioError>;

    /// Initializes a stream at the engine default period, after `refused`.
    fn open_default(&mut self, refused: &Refused) -> Result<Self::Stream, crate::AudioError>;

    /// The stream's periods and rate.
    fn period(&self, stream: &Self::Stream) -> StreamPeriod;

    /// Starts the stream, runs [`measure_consumption`] for
    /// [`PERIOD_CHECK_WINDOW_NS`], then returns it stopped and prefilled
    /// with silence, as it was.
    fn measure(&mut self, stream: &mut Self::Stream) -> Result<Consumption, crate::AudioError>;
}

/// The SPEC §6.1 open order: the period chain; a stream below the engine
/// default period is measured and, when it runs fast, released and
/// replaced by one at the default period, which is measured too. Returns
/// the stream and the refused period, if any.
///
/// A stream at the default period or above is not measured.
///
/// # Errors
///
/// The opener's errors, or [`AudioError::DeviceRate`](crate::AudioError::DeviceRate) naming
/// `endpoint`, both periods and both rates when the default period runs
/// fast too.
pub(crate) fn open_checked<O: PeriodOpener>(
    opener: &mut O,
    endpoint: &str,
) -> Result<(O::Stream, Option<Refused>), crate::AudioError> {
    let mut first = opener.open_chain()?;
    let p = opener.period(&first);
    if p.period_frames >= p.default_frames {
        return Ok((first, None));
    }
    let c = opener.measure(&mut first)?;
    if !c.is_fast(p.rate) {
        return Ok((first, None));
    }
    drop(first);
    let refused = Refused {
        period_frames: p.period_frames,
        minimum: p.minimum,
        consumed_fps: c.rounded_fps(),
        rate: p.rate,
    };
    let mut second = opener.open_default(&refused)?;
    let d = opener.period(&second);
    let c2 = opener.measure(&mut second)?;
    if !c2.is_fast(d.rate) {
        return Ok((second, Some(refused)));
    }
    Err(crate::AudioError::DeviceRate(format!(
        "render endpoint {endpoint:?} consumes audio more than {:.0} % faster than its \
         nominal rate of {} Hz at both periods tried: at its {} frames it consumed {} \
         frames/s, and at its default period of {} frames {} frames/s",
        PERIOD_CHECK_FAST * 100.0,
        d.rate,
        refused.label(),
        refused.consumed_fps,
        d.period_frames,
        c2.rounded_fps()
    )))
}

// ---------------------------------------------------------------------------
// Loopback capture (story 534d97)
// ---------------------------------------------------------------------------

/// The stream rates of SPEC §4.C (the same list as the packetizer's in
/// `lanmixer-protocol`).
pub(crate) const STREAM_RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

/// `SPEAKER_FRONT_CENTER`.
const SPEAKER_FRONT_CENTER: u32 = 0x4;
/// `SPEAKER_BACK_LEFT`.
const SPEAKER_BACK_LEFT: u32 = 0x10;
/// `SPEAKER_BACK_RIGHT`.
const SPEAKER_BACK_RIGHT: u32 = 0x20;
/// `SPEAKER_SIDE_LEFT`.
const SPEAKER_SIDE_LEFT: u32 = 0x200;
/// `SPEAKER_SIDE_RIGHT`.
const SPEAKER_SIDE_RIGHT: u32 = 0x400;
/// `SPEAKER_FRONT_LEFT_OF_CENTER`.
const SPEAKER_FRONT_LEFT_OF_CENTER: u32 = 0x40;
/// `SPEAKER_FRONT_RIGHT_OF_CENTER`.
const SPEAKER_FRONT_RIGHT_OF_CENTER: u32 = 0x80;
/// `SPEAKER_BACK_CENTER`.
const SPEAKER_BACK_CENTER: u32 = 0x100;
/// `SPEAKER_TOP_CENTER`.
const SPEAKER_TOP_CENTER: u32 = 0x800;
/// `SPEAKER_TOP_FRONT_LEFT`.
const SPEAKER_TOP_FRONT_LEFT: u32 = 0x1000;
/// `SPEAKER_TOP_FRONT_CENTER`.
const SPEAKER_TOP_FRONT_CENTER: u32 = 0x2000;
/// `SPEAKER_TOP_FRONT_RIGHT`.
const SPEAKER_TOP_FRONT_RIGHT: u32 = 0x4000;
/// `SPEAKER_TOP_BACK_LEFT`.
const SPEAKER_TOP_BACK_LEFT: u32 = 0x8000;
/// `SPEAKER_TOP_BACK_CENTER`.
const SPEAKER_TOP_BACK_CENTER: u32 = 0x1_0000;
/// `SPEAKER_TOP_BACK_RIGHT`.
const SPEAKER_TOP_BACK_RIGHT: u32 = 0x2_0000;
/// The −3 dB coefficient of the SPEC §4.C downmix (0.7071).
const MINUS_3_DB: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// The −6 dB coefficient of the SPEC §4.C downmix of the centre speakers
/// BC, TC, TFC and TBC, to both sides (provisional, SPEC Appendix B.1).
const MINUS_6_DB: f32 = 0.5;

/// Why [`classify_capture_format`] refused a loopback mix format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CaptureFormatProblem {
    /// The float32 / block-align / channel-count rule of
    /// [`classify_render_format`] (the channel-mask rule does not apply:
    /// the capture downmix reads the mask).
    Format(FormatProblem),
    /// The rate is not one of [`STREAM_RATES`].
    Rate,
}

/// A loopback mix format that [`classify_capture_format`] refused. Its
/// text states the format found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CaptureFormatError {
    /// The format found.
    pub found: RawFormat,
    /// What is wrong with it.
    pub problem: CaptureFormatProblem,
}

impl fmt::Display for CaptureFormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unsupported loopback mix format {}: ", self.found)?;
        match self.problem {
            CaptureFormatProblem::Format(p) => write!(f, "{p}"),
            CaptureFormatProblem::Rate => write!(
                f,
                "the rate must be one of 44100, 48000, 88200, 96000, 176400 or 192000 Hz \
                 (SPEC §4.C); change the endpoint's default format in Sound settings"
            ),
        }
    }
}

/// The 0.2.0 loopback format rule (Gate 1 decisions D7, D10): 32-bit float
/// with block align 4 × channels, 1 to 32 channels, at a SPEC §4.C rate.
/// Returns the device format and the [`Downmix`] that turns it into the
/// stream format (1 or 2 channels).
pub(crate) fn classify_capture_format(
    raw: &RawFormat,
) -> Result<(StreamFormat, Downmix), CaptureFormatError> {
    let fail = |problem| {
        Err(CaptureFormatError {
            found: *raw,
            problem,
        })
    };
    // The render rule minus its channel-mask check.
    let mut unmasked = *raw;
    if let Some(x) = unmasked.ext.as_mut() {
        x.channel_mask = 0;
    }
    if let Err(e) = classify_render_format(&unmasked) {
        return fail(CaptureFormatProblem::Format(e.problem));
    }
    if !STREAM_RATES.contains(&raw.rate) {
        return fail(CaptureFormatProblem::Rate);
    }
    let mask = raw.ext.map_or(0, |x| x.channel_mask);
    let downmix = Downmix::new(raw.channels, mask);
    Ok((
        StreamFormat {
            sample_rate: raw.rate,
            channels: downmix.out_channels(),
        },
        downmix,
    ))
}

/// How the loopback's device channels become the stream's 1 or 2 channels
/// (SPEC §4.C, decision D7).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Downmix {
    /// 1 or 2 device channels, delivered as they are (channel 0 left,
    /// channel 1 right).
    PassThrough {
        /// The device (and stream) channel count, 1 or 2.
        channels: u16,
    },
    /// More than 2 device channels: one `[left, right]` gain per device
    /// channel, from the channel mask. Allocated at open.
    Stereo {
        /// Gains, one entry per device channel.
        gains: Vec<[f32; 2]>,
    },
}

impl Downmix {
    /// The downmix for `channels` device channels with `mask`
    /// (`dwChannelMask`, 0 for none).
    ///
    /// * 1 or 2 channels: pass-through.
    /// * More: device channel *i* is the speaker of the *i*-th set bit of
    ///   the mask (the `WAVEFORMATEXTENSIBLE` order), and with
    ///   k = 0.7071,
    ///   `L = FL + k·(FC + SL + BL + FLC + TFL + TBL) + 0.5·(BC + TC + TFC + TBC)`,
    ///   `R = FR + k·(FC + SR + BR + FRC + TFR + TBR) + 0.5·(BC + TC + TFC + TBC)`.
    ///   The FL, FR, FC, SL, SR, BL and BR terms are ruled (Q4); the others
    ///   are provisional. LFE, every speaker above `SPEAKER_TOP_BACK_RIGHT`
    ///   and every channel beyond the mask's bits are dropped; there is no
    ///   normalization.
    /// * More than 2 channels and no mask: channels 0 and 1 are taken as
    ///   front left and right (as the render side's output mapping does)
    ///   and the rest are dropped.
    pub(crate) fn new(channels: u16, mask: u32) -> Self {
        if channels <= 2 {
            return Self::PassThrough {
                channels: channels.max(1),
            };
        }
        let mut gains = vec![[0.0f32; 2]; usize::from(channels)];
        if mask == 0 {
            if let Some(g) = gains.get_mut(0) {
                *g = [1.0, 0.0];
            }
            if let Some(g) = gains.get_mut(1) {
                *g = [0.0, 1.0];
            }
            return Self::Stereo { gains };
        }
        let speakers = (0..32u32).map(|b| 1u32 << b).filter(|bit| mask & bit != 0);
        for (g, speaker) in gains.iter_mut().zip(speakers) {
            *g = match speaker {
                SPEAKER_FRONT_LEFT => [1.0, 0.0],
                SPEAKER_FRONT_RIGHT => [0.0, 1.0],
                SPEAKER_FRONT_CENTER => [MINUS_3_DB, MINUS_3_DB],
                SPEAKER_SIDE_LEFT
                | SPEAKER_BACK_LEFT
                | SPEAKER_FRONT_LEFT_OF_CENTER
                | SPEAKER_TOP_FRONT_LEFT
                | SPEAKER_TOP_BACK_LEFT => [MINUS_3_DB, 0.0],
                SPEAKER_SIDE_RIGHT
                | SPEAKER_BACK_RIGHT
                | SPEAKER_FRONT_RIGHT_OF_CENTER
                | SPEAKER_TOP_FRONT_RIGHT
                | SPEAKER_TOP_BACK_RIGHT => [0.0, MINUS_3_DB],
                SPEAKER_BACK_CENTER
                | SPEAKER_TOP_CENTER
                | SPEAKER_TOP_FRONT_CENTER
                | SPEAKER_TOP_BACK_CENTER => [MINUS_6_DB, MINUS_6_DB],
                _ => [0.0, 0.0],
            };
        }
        Self::Stereo { gains }
    }

    /// Device channels per frame.
    pub(crate) fn in_channels(&self) -> usize {
        match self {
            Self::PassThrough { channels } => usize::from(*channels),
            Self::Stereo { gains } => gains.len(),
        }
    }

    /// Stream channels per frame: 1 or 2.
    pub(crate) fn out_channels(&self) -> u16 {
        match self {
            Self::PassThrough { channels } => *channels,
            Self::Stereo { .. } => 2,
        }
    }
}

/// One loopback packet as `IAudioCaptureClient::GetBuffer` returned it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Packet<'a> {
    /// Frames in the packet.
    pub frames: u32,
    /// `AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY` was set.
    pub discontinuity: bool,
    /// The samples, `frames × device channels` interleaved `f32`; `None`
    /// when the packet is flagged `AUDCLNT_BUFFERFLAGS_SILENT` (the data
    /// pointer is then not read).
    pub data: Option<&'a [f32]>,
}

/// The device side of the capture loop: one event-driven shared-mode
/// loopback stream. The WASAPI implementation is in `win_capture`; tests
/// use a fake.
///
/// Every method runs on the audio thread and MUST NOT allocate, lock or
/// log.
pub(crate) trait CaptureDevice {
    /// A failed device call ([`OsError`] for WASAPI).
    type Error;

    /// Waits for the device event up to `timeout_ms`. `Ok(true)` when
    /// signalled, `Ok(false)` on timeout (not an error).
    fn wait(&mut self, timeout_ms: u32) -> Result<bool, Self::Error>;

    /// Frames in the next packet, 0 when none is queued
    /// (`GetNextPacketSize`).
    fn next_packet_frames(&mut self) -> Result<u32, Self::Error>;

    /// Gets the next packet (`GetBuffer`), hands it to `f`, then releases
    /// it (`ReleaseBuffer`). The packet's data is valid only inside `f`.
    fn read(&mut self, f: &mut dyn FnMut(Packet<'_>)) -> Result<(), Self::Error>;
}

/// Turns packets into callback blocks: pass-through, silence or downmix.
/// Its scratch buffer is allocated once, at open.
#[derive(Debug)]
pub(crate) struct Converter {
    downmix: Downmix,
    /// Stream channels per frame.
    out_channels: usize,
    /// `scratch_frames × out_channels` samples.
    scratch: Vec<f32>,
    scratch_frames: usize,
}

impl Converter {
    /// A converter for `downmix` whose scratch holds `max_frames` frames
    /// (the loopback buffer size). Longer packets are delivered in
    /// `max_frames` pieces, which cannot happen with a real loopback
    /// stream (a packet never exceeds the buffer).
    pub(crate) fn new(downmix: Downmix, max_frames: u32) -> Self {
        let out_channels = usize::from(downmix.out_channels());
        let scratch_frames = usize::try_from(max_frames.max(1)).unwrap_or(1);
        Self {
            downmix,
            out_channels,
            scratch: vec![0.0; scratch_frames * out_channels],
            scratch_frames,
        }
    }

    /// Delivers one packet to `callback` with block metadata `info`: one
    /// call per packet (more only for a packet longer than the scratch),
    /// never with an empty slice. A packet of 0 frames, or whose data holds
    /// no whole frame, gives no call. No allocation, lock or log.
    pub(crate) fn deliver(
        &mut self,
        packet: &Packet<'_>,
        info: &BlockInfo,
        callback: &mut (dyn FnMut(&[f32], &BlockInfo) + Send),
    ) {
        let in_ch = self.downmix.in_channels();
        let out_ch = self.out_channels;
        let frames = usize::try_from(packet.frames).unwrap_or(usize::MAX);
        match (packet.data, &self.downmix) {
            (None, _) => {
                // SILENT: zeros, at most a scratch-full per call.
                let mut left = frames;
                while left > 0 {
                    let n = left.min(self.scratch_frames);
                    if let Some(block) = self.scratch.get_mut(..n * out_ch) {
                        block.fill(0.0);
                        callback(block, info);
                    }
                    left -= n;
                }
            }
            (Some(data), Downmix::PassThrough { .. }) => {
                let whole = (data.len() / in_ch).min(frames);
                if let Some(block) = data.get(..whole * in_ch)
                    && !block.is_empty()
                {
                    callback(block, info);
                }
            }
            (Some(data), Downmix::Stereo { gains }) => {
                let whole = (data.len() / in_ch).min(frames);
                let src = data.get(..whole * in_ch).unwrap_or(&[]);
                for piece in src.chunks(self.scratch_frames * in_ch) {
                    let n = piece.len() / in_ch;
                    let Some(block) = self.scratch.get_mut(..n * out_ch) else {
                        continue;
                    };
                    for (inp, out) in piece.chunks_exact(in_ch).zip(block.as_chunks_mut::<2>().0) {
                        let (mut l, mut r) = (0.0f32, 0.0f32);
                        for (s, g) in inp.iter().zip(gains.iter()) {
                            l += s * g[0];
                            r += s * g[1];
                        }
                        *out = [l, r];
                    }
                    if !block.is_empty() {
                        callback(block, info);
                    }
                }
            }
        }
    }
}

/// The most packets one wake drains. A safety bound against a device that
/// keeps reporting packets; at the measured 10 ms packets a wake drains one
/// or two. Packets left over are drained at the next wake.
pub(crate) const MAX_PACKETS_PER_WAKE: u32 = 256;

/// What one [`capture_wake`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CaptureWake {
    /// The wait timed out: nothing was read or sent.
    pub timed_out: bool,
    /// Packets read.
    pub packets: u32,
    /// Frames read.
    pub frames: u64,
}

/// One wake of the capture loop (decision D9): wait for the event
/// (bounded); on a timeout do nothing else (no timer-clocked fallback);
/// otherwise read the time once and drain the packets until
/// `GetNextPacketSize` is 0 (at most [`MAX_PACKETS_PER_WAKE`]), one callback
/// per packet, all stamped with the wake time (SPEC §5.6.2, OI-3).
/// `DATA_DISCONTINUITY` only increments `discontinuities`.
///
/// # Errors
///
/// The first device error; nothing after it runs.
pub(crate) fn capture_wake<D: CaptureDevice + ?Sized>(
    dev: &mut D,
    timeout_ms: u32,
    now: &mut impl FnMut() -> u64,
    conv: &mut Converter,
    discontinuities: &AtomicU64,
    callback: &mut (dyn FnMut(&[f32], &BlockInfo) + Send),
) -> Result<CaptureWake, D::Error> {
    let mut wake = CaptureWake {
        timed_out: false,
        packets: 0,
        frames: 0,
    };
    if !dev.wait(timeout_ms)? {
        wake.timed_out = true;
        return Ok(wake);
    }
    let info = BlockInfo::new(now());
    while wake.packets < MAX_PACKETS_PER_WAKE {
        if dev.next_packet_frames()? == 0 {
            break;
        }
        dev.read(&mut |p: Packet<'_>| {
            if p.discontinuity {
                discontinuities.fetch_add(1, Ordering::Relaxed);
            }
            wake.frames = wake.frames.saturating_add(u64::from(p.frames));
            conv.deliver(&p, &info, callback);
        })?;
        wake.packets += 1;
    }
    Ok(wake)
}

/// The capture loop: [`capture_wake`] until `stop` is set. On a device
/// error it sets `fault` and returns the error at once. The callback is
/// borrowed and stays with the caller.
///
/// # Errors
///
/// The device error that ended the loop.
#[expect(
    clippy::too_many_arguments,
    reason = "the loop's inputs; a struct would only rename them"
)]
pub(crate) fn run_capture_loop<D: CaptureDevice + ?Sized>(
    dev: &mut D,
    timeout_ms: u32,
    stop: &AtomicBool,
    fault: &AtomicBool,
    discontinuities: &AtomicU64,
    mut now: impl FnMut() -> u64,
    conv: &mut Converter,
    callback: &mut (dyn FnMut(&[f32], &BlockInfo) + Send),
) -> Result<(), D::Error> {
    while !stop.load(Ordering::Acquire) {
        if let Err(e) = capture_wake(dev, timeout_ms, &mut now, conv, discontinuities, callback) {
            fault.store(true, Ordering::Release);
            return Err(e);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanmixer_testkit::no_alloc::assert_no_alloc;
    use std::collections::VecDeque;

    fn float(channels: u16) -> RawFormat {
        RawFormat {
            tag: WAVE_FORMAT_IEEE_FLOAT,
            channels,
            rate: 48_000,
            bits: 32,
            block_align: 4 * channels,
            cb_size: 0,
            ext: None,
        }
    }

    fn extensible(sub_format: u128, bits: u16, channels: u16, mask: u32) -> RawFormat {
        RawFormat {
            tag: WAVE_FORMAT_EXTENSIBLE,
            channels,
            rate: 48_000,
            bits,
            block_align: bits / 8 * channels,
            cb_size: EXTENSIBLE_CB_SIZE,
            ext: Some(Extensible {
                valid_bits: bits,
                channel_mask: mask,
                sub_format,
            }),
        }
    }

    fn problem(raw: &RawFormat) -> FormatProblem {
        classify_render_format(raw).unwrap_err().problem
    }

    #[test]
    fn float_formats_are_accepted() {
        let f = classify_render_format(&float(2)).unwrap();
        assert_eq!(
            f,
            StreamFormat {
                sample_rate: 48_000,
                channels: 2
            }
        );
        let x = classify_render_format(&extensible(SUBTYPE_IEEE_FLOAT, 32, 2, 0x3)).unwrap();
        assert_eq!(x.channels, 2);
        // 7.1 with FL and FR: accepted, channels 0 and 1 are front L/R.
        assert_eq!(
            classify_render_format(&extensible(SUBTYPE_IEEE_FLOAT, 32, 8, 0x63F))
                .unwrap()
                .channels,
            8
        );
        // Mono with any mask, and multichannel with no mask.
        classify_render_format(&extensible(SUBTYPE_IEEE_FLOAT, 32, 1, 0x4)).unwrap();
        classify_render_format(&extensible(SUBTYPE_IEEE_FLOAT, 32, 6, 0)).unwrap();
        classify_render_format(&float(1)).unwrap();
        classify_render_format(&float(32)).unwrap();
    }

    #[test]
    fn pcm_formats_are_refused_with_the_found_format() {
        for bits in [16u16, 24, 32] {
            let mut pcm = float(2);
            pcm.tag = WAVE_FORMAT_PCM;
            pcm.bits = bits;
            pcm.block_align = bits / 8 * 2;
            let e = classify_render_format(&pcm).unwrap_err();
            assert_eq!(e.problem, FormatProblem::IntegerPcm);
            let text = e.to_string();
            assert!(text.contains(&format!("{bits}-bit integer PCM")), "{text}");
            assert!(text.contains("48000 Hz, 2 channels"), "{text}");
            assert!(text.contains("WAVE_FORMAT_PCM"), "{text}");

            let x = extensible(SUBTYPE_PCM, bits, 2, 0x3);
            let e = classify_render_format(&x).unwrap_err();
            assert_eq!(e.problem, FormatProblem::IntegerPcm);
            let text = e.to_string();
            assert!(text.contains("WAVE_FORMAT_EXTENSIBLE"), "{text}");
            assert!(text.contains("channel mask 0x3"), "{text}");
        }
    }

    #[test]
    fn malformed_formats_are_refused() {
        let mut f = float(2);
        f.bits = 64;
        f.block_align = 16;
        assert_eq!(problem(&f), FormatProblem::FloatBits);

        let mut f = float(2);
        f.block_align = 12;
        assert_eq!(problem(&f), FormatProblem::BlockAlign);
        assert!(
            classify_render_format(&f)
                .unwrap_err()
                .to_string()
                .contains("block align 12"),
        );

        assert_eq!(problem(&float(0)), FormatProblem::Channels);
        assert_eq!(problem(&float(33)), FormatProblem::Channels);

        let mut f = extensible(SUBTYPE_IEEE_FLOAT, 32, 2, 0x3);
        f.ext = None;
        f.cb_size = 0;
        assert_eq!(problem(&f), FormatProblem::TruncatedExtensible);
        assert!(
            classify_render_format(&f)
                .unwrap_err()
                .to_string()
                .contains("cbSize 0")
        );

        let unknown = extensible(0x1234, 32, 2, 0x3);
        assert_eq!(problem(&unknown), FormatProblem::UnknownEncoding);
        let mut tag = float(2);
        tag.tag = 0x0055;
        assert_eq!(problem(&tag), FormatProblem::UnknownEncoding);
        assert!(
            classify_render_format(&tag)
                .unwrap_err()
                .to_string()
                .contains("format tag 0x0055")
        );
    }

    #[test]
    fn channel_mask_rule() {
        // Two or more channels: FL and FR both required when a mask is set.
        assert_eq!(
            problem(&extensible(SUBTYPE_IEEE_FLOAT, 32, 2, 0x1 | 0x4)),
            FormatProblem::ChannelMask
        );
        assert_eq!(
            problem(&extensible(SUBTYPE_IEEE_FLOAT, 32, 2, 0x2 | 0x4)),
            FormatProblem::ChannelMask
        );
        assert_eq!(
            problem(&extensible(SUBTYPE_IEEE_FLOAT, 32, 4, 0x30)),
            FormatProblem::ChannelMask
        );
        classify_render_format(&extensible(SUBTYPE_IEEE_FLOAT, 32, 4, 0x33)).unwrap();
    }

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn endpoint_matching() {
        let all = names(&[
            "Speakers (USB DAC)",
            "Speakers (Realtek(R) Audio)",
            "Headphones (USB DAC)",
            "dac",
        ]);
        // Exact, case-insensitive, beats substrings.
        assert_eq!(match_endpoint("render", "DAC", &all), Ok(3));
        assert_eq!(match_endpoint("render", "speakers (usb dac)", &all), Ok(0));
        // Unique substring.
        assert_eq!(match_endpoint("render", "realtek", &all), Ok(1));
        assert_eq!(match_endpoint("render", "HEADPHONES", &all), Ok(2));

        // Ambiguous substring: both names in the error, and every endpoint.
        let e = match_endpoint("render", "usb", &all).unwrap_err();
        assert_eq!(
            e.ambiguous,
            names(&["Speakers (USB DAC)", "Headphones (USB DAC)"])
        );
        let text = e.to_string();
        assert!(
            text.contains("\"usb\" matches 2 active render endpoints"),
            "{text}"
        );
        assert!(text.contains("\"Speakers (Realtek(R) Audio)\""), "{text}");

        // Ambiguous exact (two identical devices).
        let twins = names(&["DAC", "dac"]);
        assert!(match_endpoint("render", "Dac", &twins).is_err());

        // No match: the error lists the active endpoints.
        let e = match_endpoint("render", "nothing", &all).unwrap_err();
        assert!(e.ambiguous.is_empty());
        let text = e.to_string();
        assert!(
            text.starts_with("no active render endpoint matches \"nothing\""),
            "{text}"
        );
        for n in &all {
            assert!(text.contains(&format!("{n:?}")), "{text}");
        }

        // No endpoints at all.
        let e = match_endpoint("render", "x", &[]).unwrap_err();
        assert!(
            e.to_string()
                .ends_with("there are no active render endpoints"),
            "{e}"
        );
    }

    #[test]
    fn default_endpoint_error_text() {
        let e = EndpointError {
            direction: "render",
            request: DEFAULT_DEVICE.to_owned(),
            ambiguous: Vec::new(),
            available: names(&["A"]),
        };
        assert_eq!(
            e.to_string(),
            "there is no default render endpoint; active render endpoints: \"A\""
        );
    }

    #[test]
    fn period_arithmetic() {
        assert_eq!(hns_to_frames(100_000, 48_000), 480);
        assert_eq!(hns_to_frames(70_000, 48_000), 336);
        assert_eq!(hns_to_frames(101_587, 44_100), 448);
        assert_eq!(hns_to_frames(-5, 48_000), 0);
        assert_eq!(wait_timeout_ms(336, 48_000), 14);
        assert_eq!(wait_timeout_ms(480, 48_000), 20);
        assert_eq!(wait_timeout_ms(441, 44_100), 20);
        assert_eq!(wait_timeout_ms(1, 192_000), 1);
        assert_eq!(wait_timeout_ms(480, 0), 1);
    }

    #[test]
    fn os_error_text() {
        let e = OsError {
            call: "IAudioClient::GetCurrentPadding",
            code: 0x8889_0004_u32 as i32,
        };
        assert_eq!(
            e.to_string(),
            "IAudioClient::GetCurrentPadding failed: HRESULT 0x88890004 \
             (AUDCLNT_E_DEVICE_INVALIDATED)"
        );
        let e = OsError {
            call: "X",
            code: 0x8000_FFFF_u32 as i32,
        };
        assert_eq!(e.to_string(), "X failed: HRESULT 0x8000FFFF");
        assert!(
            InitPath::Locked {
                min: 336,
                current: 480
            }
            .to_string()
            .contains("PERIODICITY_LOCKED")
        );
    }

    /// One scripted device step.
    #[derive(Debug, Clone, Copy)]
    enum Step {
        /// The wait returns (signalled or not), then `GetCurrentPadding`
        /// returns this.
        Wake { signalled: bool, padding: u32 },
        /// The wait fails.
        WaitError,
        /// The wait succeeds and the padding call fails.
        PaddingError,
        /// The wait and padding succeed and the buffer write fails.
        WriteError { padding: u32 },
    }

    /// A fake render endpoint: scripted steps, a preallocated buffer.
    struct Fake {
        steps: VecDeque<Step>,
        channels: usize,
        buffer: Vec<f32>,
        /// Padding to report for the current step.
        padding: Result<u32, ()>,
        write_fails: bool,
        waits: usize,
        writes: usize,
        last_written: u32,
        /// Sets this flag on the given wait (1-based), to stop the loop.
        stop_after: Option<(usize, &'static AtomicBool)>,
    }

    const CH: usize = 2;
    const BUFFER: u32 = 738;

    impl Fake {
        fn new(steps: &[Step]) -> Self {
            Self {
                steps: steps.iter().copied().collect(),
                channels: CH,
                buffer: vec![f32::NAN; BUFFER as usize * CH],
                padding: Ok(0),
                write_fails: false,
                waits: 0,
                writes: 0,
                last_written: 0,
                stop_after: None,
            }
        }
    }

    impl RenderDevice for Fake {
        type Error = OsError;

        fn wait(&mut self, timeout_ms: u32) -> Result<bool, OsError> {
            assert_eq!(timeout_ms, 14);
            self.waits += 1;
            if let Some((n, flag)) = self.stop_after
                && self.waits >= n
            {
                flag.store(true, Ordering::Release);
            }
            let err = |call| OsError { call, code: -1 };
            match self.steps.pop_front().expect("script ran out") {
                Step::Wake { signalled, padding } => {
                    self.padding = Ok(padding);
                    self.write_fails = false;
                    Ok(signalled)
                }
                Step::WaitError => Err(err("wait")),
                Step::PaddingError => {
                    self.padding = Err(());
                    Ok(true)
                }
                Step::WriteError { padding } => {
                    self.padding = Ok(padding);
                    self.write_fails = true;
                    Ok(true)
                }
            }
        }

        fn padding(&mut self) -> Result<u32, OsError> {
            self.padding.map_err(|()| OsError {
                call: "padding",
                code: -2,
            })
        }

        fn write(&mut self, frames: u32, fill: &mut dyn FnMut(&mut [f32])) -> Result<(), OsError> {
            assert!(frames > 0, "write of 0 frames");
            if self.write_fails {
                return Err(OsError {
                    call: "write",
                    code: -3,
                });
            }
            let n = frames as usize * self.channels;
            fill(&mut self.buffer[..n]);
            self.writes += 1;
            self.last_written = frames;
            Ok(())
        }
    }

    const PARAMS: LoopParams = LoopParams {
        buffer_frames: BUFFER,
        timeout_ms: 14,
    };

    /// The callback's record, preallocated so the callback never allocates.
    struct Record {
        calls: usize,
        lens: [usize; 16],
        times: [u64; 16],
    }

    fn record() -> Record {
        Record {
            calls: 0,
            lens: [0; 16],
            times: [0; 16],
        }
    }

    #[test]
    fn normal_wakes_top_the_buffer_up_without_allocating() {
        let mut dev = Fake::new(&[
            Step::Wake {
                signalled: true,
                padding: 402,
            },
            Step::Wake {
                signalled: true,
                padding: 400,
            },
            Step::Wake {
                signalled: true,
                padding: 0,
            },
        ]);
        let mut rec = record();
        let mut clock = 1_000u64;
        let mut now = || {
            clock += 7_000_000;
            clock
        };
        let mut cb = |out: &mut [f32], info: &BlockInfo| {
            out.fill(0.25);
            if let (Some(l), Some(t)) = (rec.lens.get_mut(rec.calls), rec.times.get_mut(rec.calls))
            {
                *l = out.len();
                *t = info.timestamp_ns;
            }
            rec.calls += 1;
        };
        let wakes = assert_no_alloc(|| {
            [
                render_wake(&mut dev, PARAMS, &mut now, &mut cb),
                render_wake(&mut dev, PARAMS, &mut now, &mut cb),
                render_wake(&mut dev, PARAMS, &mut now, &mut cb),
            ]
        });
        assert_eq!(
            wakes.map(Result::unwrap),
            [
                Wake {
                    timed_out: false,
                    frames: 336
                },
                Wake {
                    timed_out: false,
                    frames: 338
                },
                Wake {
                    timed_out: false,
                    frames: BUFFER
                },
            ]
        );
        assert_eq!(rec.calls, 3);
        assert_eq!(rec.lens[..3], [336 * CH, 338 * CH, BUFFER as usize * CH]);
        // The time is read once per wake, right after the wait.
        assert_eq!(rec.times[..3], [7_001_000, 14_001_000, 21_001_000]);
        assert!(dev.buffer.iter().all(|&s| s == 0.25));
    }

    #[test]
    fn timeout_is_not_an_error_and_zero_space_skips_the_callback() {
        let mut dev = Fake::new(&[
            Step::Wake {
                signalled: false,
                padding: 700,
            },
            Step::Wake {
                signalled: true,
                padding: BUFFER,
            },
            Step::Wake {
                signalled: false,
                padding: BUFFER + 5,
            },
        ]);
        let mut calls = 0usize;
        let mut cb = |out: &mut [f32], _: &BlockInfo| {
            assert!(!out.is_empty());
            out.fill(0.0);
            calls += 1;
        };
        let mut now = || 5u64;
        let w = assert_no_alloc(|| {
            [
                render_wake(&mut dev, PARAMS, &mut now, &mut cb),
                render_wake(&mut dev, PARAMS, &mut now, &mut cb),
                render_wake(&mut dev, PARAMS, &mut now, &mut cb),
            ]
        })
        .map(Result::unwrap);
        assert_eq!(
            w,
            [
                Wake {
                    timed_out: true,
                    frames: 38
                },
                Wake {
                    timed_out: false,
                    frames: 0
                },
                Wake {
                    timed_out: true,
                    frames: 0
                },
            ]
        );
        assert_eq!(calls, 1, "no callback without space");
        assert_eq!(dev.writes, 1);
        assert_eq!(dev.last_written, 38);
    }

    /// Runs the loop over `steps` (each ends in an error) and checks the
    /// fault flag, the error and that no callback ran after it.
    fn run_to_error(steps: &[Step], call: &str) {
        let mut dev = Fake::new(steps);
        let stop = AtomicBool::new(false);
        let fault = AtomicBool::new(false);
        let mut calls = 0usize;
        let mut cb = |out: &mut [f32], _: &BlockInfo| {
            out.fill(0.0);
            calls += 1;
        };
        let callback: &mut (dyn FnMut(&mut [f32], &BlockInfo) + Send) = &mut cb;
        let r =
            assert_no_alloc(|| run_render_loop(&mut dev, PARAMS, &stop, &fault, || 1, callback));
        assert_eq!(r.unwrap_err().call, call);
        assert!(fault.load(Ordering::Acquire), "fault flag set");
        assert!(dev.steps.is_empty(), "the loop exited at the error");
        // The callback is still ours (borrowed, handed back).
        cb(&mut [0.0; 2], &BlockInfo::new(0));
        // One normal wake before the error rendered once; nothing after
        // (plus the call just above).
        assert_eq!(calls, steps.len());
    }

    #[test]
    fn device_error_sets_the_fault_flag_and_ends_the_loop() {
        let ok = Step::Wake {
            signalled: true,
            padding: 400,
        };
        run_to_error(&[ok, Step::WaitError], "wait");
        run_to_error(&[ok, Step::PaddingError], "padding");
        run_to_error(&[ok, Step::WriteError { padding: 10 }], "write");
    }

    #[test]
    fn stop_flag_ends_the_loop_without_a_fault() {
        static STOP: AtomicBool = AtomicBool::new(false);
        let ok = Step::Wake {
            signalled: true,
            padding: 400,
        };
        let mut dev = Fake::new(&[ok, ok, ok, ok]);
        dev.stop_after = Some((3, &STOP));
        let fault = AtomicBool::new(false);
        let mut calls = 0usize;
        let mut cb = |out: &mut [f32], _: &BlockInfo| {
            out.fill(0.0);
            calls += 1;
        };
        let r = assert_no_alloc(|| run_render_loop(&mut dev, PARAMS, &STOP, &fault, || 1, &mut cb));
        assert!(r.is_ok());
        assert!(!fault.load(Ordering::Acquire));
        // The wake that saw the stop request still completes; then the
        // loop checks the flag and exits.
        assert_eq!(dev.waits, 3);
        assert_eq!(calls, 3);

        // A stop requested before the loop starts: no wait at all.
        let mut dev = Fake::new(&[]);
        let mut silent = |out: &mut [f32], _: &BlockInfo| out.fill(0.0);
        let r = run_render_loop(&mut dev, PARAMS, &STOP, &fault, || 1, &mut silent);
        assert!(r.is_ok());
        assert_eq!(dev.waits, 0);
    }

    // ---- wake log (story c59652) ----

    use crate::wake_log::{WakeRecord, wake_ring};

    /// A clock that advances 1 ms per read and counts its reads.
    struct Clock {
        t: u64,
        reads: usize,
    }

    impl Clock {
        fn new() -> Self {
            Self { t: 0, reads: 0 }
        }

        fn read(&mut self) -> u64 {
            self.t += 1_000_000;
            self.reads += 1;
            self.t
        }
    }

    #[test]
    fn wake_trace_records_every_wake() {
        let mut dev = Fake::new(&[
            Step::Wake {
                signalled: true,
                padding: 402,
            },
            // A timed-out wake: still recorded, still topped up.
            Step::Wake {
                signalled: false,
                padding: 700,
            },
            // No free space: no write, t_done after the padding read.
            Step::Wake {
                signalled: true,
                padding: BUFFER,
            },
            // A device error: nothing recorded.
            Step::WriteError { padding: 10 },
        ]);
        let (mut tracer, mut drain) = wake_ring(16);
        let mut clock = Clock::new();
        let mut now = || clock.read();
        let mut times = [0u64; 4];
        let mut calls = 0usize;
        let mut cb = |out: &mut [f32], info: &BlockInfo| {
            out.fill(0.0);
            if let Some(t) = times.get_mut(calls) {
                *t = info.timestamp_ns;
            }
            calls += 1;
        };
        let mut wake =
            || render_wake_traced(&mut dev, PARAMS, &mut now, &mut cb, Some(&mut tracer));
        let w = [wake(), wake(), wake()].map(Result::unwrap);
        assert!(wake().is_err());
        assert_eq!(
            w.map(|w| (w.timed_out, w.frames)),
            [(false, 336), (true, 38), (false, 0)]
        );
        let ms = 1_000_000;
        let expect = [
            WakeRecord {
                t_wake_ns: ms,
                t_done_ns: 2 * ms,
                padding: 402,
                frames: 336,
                timed_out: false,
            },
            WakeRecord {
                t_wake_ns: 3 * ms,
                t_done_ns: 4 * ms,
                padding: 700,
                frames: 38,
                timed_out: true,
            },
            WakeRecord {
                t_wake_ns: 5 * ms,
                t_done_ns: 6 * ms,
                padding: BUFFER,
                frames: 0,
                timed_out: false,
            },
        ];
        for e in expect {
            assert_eq!(drain.pop(), Some(e));
        }
        assert_eq!(drain.pop(), None, "the failed wake is not recorded");
        assert_eq!(drain.dropped(), 0);
        // t_wake is the block's timestamp.
        assert_eq!(calls, 2);
        assert_eq!(times[..2], [ms, 3 * ms]);
        // Two clock reads per recorded wake, one for the failed one.
        assert_eq!(clock.reads, 7);
    }

    #[test]
    fn wake_trace_full_ring_drops_and_counts() {
        let ok = Step::Wake {
            signalled: true,
            padding: 400,
        };
        let mut dev = Fake::new(&[ok; 6]);
        let (mut tracer, mut drain) = wake_ring(2);
        let mut t = 0u64;
        let mut now = || {
            t += 1;
            t
        };
        let mut cb = |out: &mut [f32], _: &BlockInfo| out.fill(0.0);
        for _ in 0..5 {
            render_wake_traced(&mut dev, PARAMS, &mut now, &mut cb, Some(&mut tracer)).unwrap();
        }
        assert_eq!(drain.dropped(), 3);
        // The first two are kept, in order.
        assert_eq!(drain.pop().map(|r| r.t_wake_ns), Some(1));
        assert_eq!(drain.pop().map(|r| r.t_wake_ns), Some(3));
        assert_eq!(drain.pop(), None);
        // Room again: the next wake is recorded.
        render_wake_traced(&mut dev, PARAMS, &mut now, &mut cb, Some(&mut tracer)).unwrap();
        assert_eq!(drain.pop().map(|r| r.t_wake_ns), Some(11));
        assert_eq!(drain.dropped(), 3);
    }

    #[test]
    fn wake_trace_wake_path_does_not_allocate() {
        let ok = Step::Wake {
            signalled: true,
            padding: 400,
        };
        static STOP: AtomicBool = AtomicBool::new(false);
        let mut dev = Fake::new(&[ok; 8]);
        dev.stop_after = Some((4, &STOP));
        let (mut tracer, mut drain) = wake_ring(4);
        let fault = AtomicBool::new(false);
        let mut t = 0u64;
        let mut cb = |out: &mut [f32], _: &BlockInfo| out.fill(0.5);
        // Single wakes, including one into a full ring, then the loop.
        let r = assert_no_alloc(|| {
            let mut now = || {
                t += 1;
                t
            };
            let w = [
                render_wake_traced(&mut dev, PARAMS, &mut now, &mut cb, Some(&mut tracer)),
                render_wake_traced(&mut dev, PARAMS, &mut now, &mut cb, Some(&mut tracer)),
            ];
            let l = run_render_loop_traced(
                &mut dev,
                PARAMS,
                &STOP,
                &fault,
                now,
                &mut cb,
                Some(&mut tracer),
            );
            (w, l)
        });
        assert!(r.0.iter().all(Result::is_ok));
        assert!(r.1.is_ok());
        // 2 single wakes plus 2 in the loop (it stops at the 4th wait).
        assert_eq!(dev.waits, 4);
        let mut n = 0;
        while drain.pop().is_some() {
            n += 1;
        }
        assert_eq!((n, drain.dropped()), (4, 0));
    }

    #[test]
    fn wake_trace_off_records_nothing() {
        let ok = Step::Wake {
            signalled: true,
            padding: 400,
        };
        let mut dev = Fake::new(&[ok, ok, ok]);
        // A ring exists but is not passed: nothing reaches it.
        let (_tracer, mut drain) = wake_ring(4);
        let mut clock = Clock::new();
        let mut now = || clock.read();
        let mut cb = |out: &mut [f32], _: &BlockInfo| out.fill(0.0);
        let w = assert_no_alloc(|| {
            [
                render_wake_traced(&mut dev, PARAMS, &mut now, &mut cb, None),
                render_wake(&mut dev, PARAMS, &mut now, &mut cb),
            ]
        });
        assert!(w.iter().all(Result::is_ok));
        // No extra clock read: one per wake.
        assert_eq!(clock.reads, 2);
        assert_eq!(drain.pop(), None);
        assert_eq!(drain.dropped(), 0);
    }

    #[test]
    fn only_e_notfound_means_no_default_endpoint() {
        let hr = |x: u32| x as i32;
        assert!(is_no_default_endpoint(hr(0x8007_0490)), "E_NOTFOUND");
        assert_eq!(OsError::code_name(hr(0x8007_0490)), Some("E_NOTFOUND"));
        assert!(!is_no_default_endpoint(hr(0x8000_4005)), "E_FAIL");
        assert!(!is_no_default_endpoint(hr(0x8007_0005)), "E_ACCESSDENIED");
        assert!(
            !is_no_default_endpoint(hr(0x8889_0010)),
            "service not running"
        );
        assert!(!is_no_default_endpoint(0), "S_OK");
    }
}

#[cfg(test)]
mod capture_tests {
    use super::*;
    use lanmixer_testkit::no_alloc::assert_no_alloc;
    use std::collections::VecDeque;

    fn ext_float(channels: u16, mask: u32, rate: u32) -> RawFormat {
        RawFormat {
            tag: WAVE_FORMAT_EXTENSIBLE,
            channels,
            rate,
            bits: 32,
            block_align: 4 * channels,
            cb_size: EXTENSIBLE_CB_SIZE,
            ext: Some(Extensible {
                valid_bits: 32,
                channel_mask: mask,
                sub_format: SUBTYPE_IEEE_FLOAT,
            }),
        }
    }

    const MASK_5_1_BACK: u32 = 0x3F; // FL FR FC LFE BL BR
    const MASK_5_1_SIDE: u32 = 0x60F; // FL FR FC LFE SL SR
    const MASK_7_1: u32 = 0x63F; // FL FR FC LFE BL BR SL SR

    /// Collects every block into preallocated storage (no allocation in the
    /// callback).
    struct Sink {
        samples: Vec<f32>,
        len: usize,
        calls: usize,
        lens: [usize; 16],
        times: [u64; 16],
    }

    impl Sink {
        fn new() -> Self {
            Self {
                samples: vec![f32::NAN; 1 << 16],
                len: 0,
                calls: 0,
                lens: [0; 16],
                times: [0; 16],
            }
        }

        fn push(&mut self, block: &[f32], info: &BlockInfo) {
            assert!(!block.is_empty(), "empty block");
            if let Some(dst) = self.samples.get_mut(self.len..self.len + block.len()) {
                dst.copy_from_slice(block);
            }
            self.len += block.len();
            if let (Some(l), Some(t)) = (
                self.lens.get_mut(self.calls),
                self.times.get_mut(self.calls),
            ) {
                *l = block.len();
                *t = info.timestamp_ns;
            }
            self.calls += 1;
        }

        fn got(&self) -> &[f32] {
            &self.samples[..self.len]
        }
    }

    fn deliver_one(conv: &mut Converter, packet: &Packet<'_>, sink: &mut Sink) {
        let info = BlockInfo::new(42);
        let mut cb = |b: &[f32], i: &BlockInfo| sink.push(b, i);
        assert_no_alloc(|| conv.deliver(packet, &info, &mut cb));
    }

    #[test]
    fn capture_format_rule() {
        let (f, d) = classify_capture_format(&ext_float(2, 0x3, 48_000)).unwrap();
        assert_eq!(
            f,
            StreamFormat {
                sample_rate: 48_000,
                channels: 2
            }
        );
        assert_eq!(d, Downmix::PassThrough { channels: 2 });
        let (f, _) = classify_capture_format(&ext_float(1, 0x4, 44_100)).unwrap();
        assert_eq!(f.channels, 1);
        let (f, d) = classify_capture_format(&ext_float(6, MASK_5_1_BACK, 96_000)).unwrap();
        assert_eq!(f.channels, 2);
        assert_eq!(d.in_channels(), 6);
        // A 2-channel mask without FL/FR is still accepted (pass-through).
        classify_capture_format(&ext_float(2, 0x5, 48_000)).unwrap();

        // Rate outside SPEC §4.C.
        let e = classify_capture_format(&ext_float(2, 0x3, 32_000)).unwrap_err();
        assert_eq!(e.problem, CaptureFormatProblem::Rate);
        let text = e.to_string();
        assert!(text.contains("32000 Hz"), "{text}");
        assert!(text.contains("SPEC §4.C"), "{text}");

        // Integer PCM: refused, naming the format.
        let mut pcm = ext_float(2, 0x3, 48_000);
        pcm.bits = 16;
        pcm.block_align = 4;
        if let Some(x) = pcm.ext.as_mut() {
            x.sub_format = SUBTYPE_PCM;
            x.valid_bits = 16;
        }
        let e = classify_capture_format(&pcm).unwrap_err();
        assert_eq!(
            e.problem,
            CaptureFormatProblem::Format(FormatProblem::IntegerPcm)
        );
        assert!(e.to_string().contains("16-bit integer PCM"), "{e}");
        assert!(e.to_string().contains("loopback mix format"), "{e}");
    }

    #[test]
    fn downmix_stereo_pass_through_and_mono() {
        let mut conv = Converter::new(Downmix::new(2, 0x3), 480);
        let data = [0.1f32, -0.2, 0.3, -0.4, 0.5, -0.6];
        let mut sink = Sink::new();
        let p = Packet {
            frames: 3,
            discontinuity: false,
            data: Some(&data),
        };
        deliver_one(&mut conv, &p, &mut sink);
        assert_eq!(sink.got(), data);
        assert_eq!(sink.calls, 1);

        let mut conv = Converter::new(Downmix::new(1, 0), 480);
        let mono = [0.25f32, 0.5, -1.0];
        let mut sink = Sink::new();
        deliver_one(
            &mut conv,
            &Packet {
                frames: 3,
                discontinuity: false,
                data: Some(&mono),
            },
            &mut sink,
        );
        assert_eq!(sink.got(), mono);
    }

    /// One frame with channel `i` = `vals[i]`, downmixed.
    fn downmix_frame(channels: u16, mask: u32, vals: &[f32]) -> [f32; 2] {
        let mut conv = Converter::new(Downmix::new(channels, mask), 16);
        let mut sink = Sink::new();
        deliver_one(
            &mut conv,
            &Packet {
                frames: 1,
                discontinuity: false,
                data: Some(vals),
            },
            &mut sink,
        );
        assert_eq!(sink.calls, 1);
        [sink.got()[0], sink.got()[1]]
    }

    fn close(a: [f32; 2], b: [f32; 2]) {
        assert!(
            (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6,
            "{a:?} != {b:?}"
        );
    }

    const K: f32 = std::f32::consts::FRAC_1_SQRT_2;

    #[test]
    fn downmix_5_1_back() {
        // FL FR FC LFE BL BR
        let v = [1.0, 2.0, 4.0, 100.0, 8.0, 16.0];
        close(
            downmix_frame(6, MASK_5_1_BACK, &v),
            [1.0 + K * 4.0 + K * 8.0, 2.0 + K * 4.0 + K * 16.0],
        );
    }

    #[test]
    fn downmix_5_1_side() {
        // FL FR FC LFE SL SR
        let v = [1.0, 2.0, 4.0, 100.0, 8.0, 16.0];
        close(
            downmix_frame(6, MASK_5_1_SIDE, &v),
            [1.0 + K * 4.0 + K * 8.0, 2.0 + K * 4.0 + K * 16.0],
        );
    }

    #[test]
    fn downmix_7_1() {
        // FL FR FC LFE BL BR SL SR; no normalization (values above 1 stay).
        let v = [1.0, 2.0, 4.0, 100.0, 8.0, 16.0, 32.0, 64.0];
        close(
            downmix_frame(8, MASK_7_1, &v),
            [
                1.0 + K * 4.0 + K * 8.0 + K * 32.0,
                2.0 + K * 4.0 + K * 16.0 + K * 64.0,
            ],
        );
    }

    #[test]
    fn downmix_without_a_mask_takes_channels_0_and_1() {
        let v = [1.0, 2.0, 4.0, 8.0];
        close(downmix_frame(4, 0, &v), [1.0, 2.0]);
        // Channels beyond the mask's bits are dropped too.
        let v = [1.0, 2.0, 4.0, 8.0];
        close(downmix_frame(4, 0x3, &v), [1.0, 2.0]);
    }

    /// A unit impulse on channel `i` of `channels`, downmixed.
    fn impulse(channels: u16, mask: u32, i: usize) -> [f32; 2] {
        let mut v = vec![0.0f32; usize::from(channels)];
        v[i] = 1.0;
        downmix_frame(channels, mask, &v)
    }

    #[test]
    fn downmix_6_1_back_centre() {
        // FL FR FC LFE BC SL SR
        close(impulse(7, 0x70F, 4), [0.5, 0.5]);
        close(impulse(7, 0x70F, 5), [K, 0.0]);
        close(impulse(7, 0x70F, 3), [0.0, 0.0]);
        // FL FR FC LFE BL BR BC
        let v = [1.0, 2.0, 4.0, 100.0, 8.0, 16.0, 50.0];
        close(
            downmix_frame(7, 0x13F, &v),
            [
                1.0 + K * 4.0 + K * 8.0 + 25.0,
                2.0 + K * 4.0 + K * 16.0 + 25.0,
            ],
        );
    }

    #[test]
    fn downmix_7_1_wide() {
        // FL FR FC LFE BL BR FLC FRC
        close(impulse(8, 0xFF, 6), [K, 0.0]);
        close(impulse(8, 0xFF, 7), [0.0, K]);
    }

    #[test]
    fn downmix_height_channels() {
        // FL FR FC LFE BL BR SL SR TFL TFR TBL TBR
        let m = 0x2D63F;
        close(impulse(12, m, 8), [K, 0.0]);
        close(impulse(12, m, 10), [K, 0.0]);
        close(impulse(12, m, 9), [0.0, K]);
        close(impulse(12, m, 11), [0.0, K]);
        // FL FR TC TFC TBC
        for i in 2..5 {
            close(impulse(5, 0x12803, i), [0.5, 0.5]);
        }
    }

    #[test]
    fn downmix_7_1_4_full_scale_is_not_normalized() {
        let got = downmix_frame(12, 0x2D63F, &[1.0; 12]);
        let want = 1.0 + 5.0 * K;
        assert!(
            (got[0] - want).abs() < 1e-5 && (got[1] - want).abs() < 1e-5,
            "{got:?} != {want}"
        );
    }

    #[test]
    fn downmix_drops_speakers_outside_the_spec_formula() {
        // FL FR LFE and bit 0x40000 (above TBR): only LFE and bits above
        // 0x20000 are dropped.
        let v = [1.0, 2.0, 100.0, 50.0];
        close(downmix_frame(4, 0x4000B, &v), [1.0, 2.0]);
    }

    #[test]
    fn silent_packet_gives_zeros_without_reading_data() {
        let mut conv = Converter::new(Downmix::new(2, 0x3), 480);
        let mut sink = Sink::new();
        let p = Packet {
            frames: 480,
            discontinuity: false,
            data: None,
        };
        deliver_one(&mut conv, &p, &mut sink);
        assert_eq!(sink.calls, 1);
        assert_eq!(sink.len, 960);
        assert!(sink.got().iter().all(|&s| s == 0.0));

        // Downmix: zeros in stereo.
        let mut conv = Converter::new(Downmix::new(6, MASK_5_1_BACK), 480);
        let mut sink = Sink::new();
        deliver_one(&mut conv, &p, &mut sink);
        assert_eq!(sink.len, 960);
        assert!(sink.got().iter().all(|&s| s == 0.0));

        // Zero frames: no call.
        let mut sink = Sink::new();
        let empty = Packet {
            frames: 0,
            discontinuity: false,
            data: None,
        };
        deliver_one(&mut conv, &empty, &mut sink);
        let none: [f32; 0] = [];
        let empty_data = Packet {
            frames: 0,
            discontinuity: false,
            data: Some(&none),
        };
        deliver_one(&mut conv, &empty_data, &mut sink);
        assert_eq!(sink.calls, 0);
    }

    #[test]
    fn short_and_long_packets() {
        // Short: one frame.
        let mut conv = Converter::new(Downmix::new(6, MASK_5_1_BACK), 4);
        let mut sink = Sink::new();
        let one = [1.0f32, 1.0, 0.0, 0.0, 0.0, 0.0];
        deliver_one(
            &mut conv,
            &Packet {
                frames: 1,
                discontinuity: false,
                data: Some(&one),
            },
            &mut sink,
        );
        assert_eq!(sink.got(), [1.0, 1.0]);

        // Long: 10 frames through a 4-frame scratch: 4 + 4 + 2, in order,
        // nothing lost.
        let data: Vec<f32> = (0..60).map(|i| (i / 6) as f32).collect();
        let mut sink = Sink::new();
        deliver_one(
            &mut conv,
            &Packet {
                frames: 10,
                discontinuity: false,
                data: Some(&data),
            },
            &mut sink,
        );
        assert_eq!(sink.calls, 3);
        assert_eq!(sink.lens[..3], [8, 8, 4]);
        let lefts: Vec<f32> = sink.got().as_chunks::<2>().0.iter().map(|f| f[0]).collect();
        for (i, l) in lefts.iter().enumerate() {
            let x = i as f32;
            assert!((l - (x + 2.0 * K * x)).abs() < 1e-4, "frame {i}: {l}");
        }
        // Long silent packet: 4 + 4 + 2 frames of zeros.
        let mut sink = Sink::new();
        deliver_one(
            &mut conv,
            &Packet {
                frames: 10,
                discontinuity: false,
                data: None,
            },
            &mut sink,
        );
        assert_eq!(sink.lens[..3], [8, 8, 4]);
        // Pass-through of a long packet is one call (no copy).
        let mut conv = Converter::new(Downmix::new(2, 0x3), 4);
        let data = [0.5f32; 20];
        let mut sink = Sink::new();
        deliver_one(
            &mut conv,
            &Packet {
                frames: 10,
                discontinuity: false,
                data: Some(&data),
            },
            &mut sink,
        );
        assert_eq!(sink.calls, 1);
        assert_eq!(sink.len, 20);
        // A trailing partial frame is not delivered.
        let odd = [0.5f32; 5];
        let mut sink = Sink::new();
        deliver_one(
            &mut conv,
            &Packet {
                frames: 3,
                discontinuity: false,
                data: Some(&odd),
            },
            &mut sink,
        );
        assert_eq!(sink.len, 4);
    }

    // ---- the capture loop against a fake device ----

    #[derive(Debug, Clone, Copy)]
    enum Step {
        /// The wait is signalled and these packets are queued: (frames,
        /// silent, discontinuity).
        Packets(&'static [(u32, bool, bool)]),
        /// The wait times out (packets may be queued; none must be read).
        Timeout,
        WaitError,
        SizeError,
        ReadError,
    }

    struct Fake {
        steps: VecDeque<Step>,
        queue: VecDeque<(u32, bool, bool)>,
        data: Vec<f32>,
        fail_size: bool,
        fail_read: bool,
        waits: usize,
        reads: usize,
        stop_after: Option<(usize, &'static AtomicBool)>,
    }

    impl Fake {
        fn new(steps: &[Step]) -> Self {
            Self {
                steps: steps.iter().copied().collect(),
                queue: VecDeque::with_capacity(64),
                data: (0..4096).map(|i| i as f32).collect(),
                fail_size: false,
                fail_read: false,
                waits: 0,
                reads: 0,
                stop_after: None,
            }
        }
    }

    fn err(call: &'static str) -> OsError {
        OsError { call, code: -1 }
    }

    impl CaptureDevice for Fake {
        type Error = OsError;

        fn wait(&mut self, timeout_ms: u32) -> Result<bool, OsError> {
            assert_eq!(timeout_ms, 20);
            self.waits += 1;
            if let Some((n, flag)) = self.stop_after
                && self.waits >= n
            {
                flag.store(true, Ordering::Release);
            }
            match self.steps.pop_front().expect("script ran out") {
                Step::Packets(p) => {
                    self.queue.extend(p.iter().copied());
                    Ok(true)
                }
                Step::Timeout => {
                    self.queue.push_back((480, false, false));
                    Ok(false)
                }
                Step::WaitError => Err(err("wait")),
                Step::SizeError => {
                    self.fail_size = true;
                    Ok(true)
                }
                Step::ReadError => {
                    self.queue.push_back((480, false, false));
                    self.fail_read = true;
                    Ok(true)
                }
            }
        }

        fn next_packet_frames(&mut self) -> Result<u32, OsError> {
            if self.fail_size {
                return Err(err("size"));
            }
            Ok(self.queue.front().map_or(0, |p| p.0))
        }

        fn read(&mut self, f: &mut dyn FnMut(Packet<'_>)) -> Result<(), OsError> {
            if self.fail_read {
                return Err(err("read"));
            }
            let (frames, silent, discontinuity) = self.queue.pop_front().expect("no packet");
            self.reads += 1;
            let data = if silent {
                None
            } else {
                Some(&self.data[..frames as usize * 2])
            };
            f(Packet {
                frames,
                discontinuity,
                data,
            });
            Ok(())
        }
    }

    const TIMEOUT: u32 = 20;

    #[test]
    fn steady_and_multi_packet_wakes() {
        let mut dev = Fake::new(&[
            Step::Packets(&[(480, false, true)]),
            Step::Packets(&[(480, false, false)]),
            Step::Packets(&[(480, false, false), (336, true, false), (100, false, false)]),
            Step::Packets(&[]),
        ]);
        let mut conv = Converter::new(Downmix::new(2, 0x3), 2048);
        let disc = AtomicU64::new(0);
        let mut sink = Sink::new();
        let mut clock = 0u64;
        let mut now = || {
            clock += 10_000_000;
            clock
        };
        let mut cb = |b: &[f32], i: &BlockInfo| sink.push(b, i);
        let wakes = assert_no_alloc(|| {
            [
                capture_wake(&mut dev, TIMEOUT, &mut now, &mut conv, &disc, &mut cb),
                capture_wake(&mut dev, TIMEOUT, &mut now, &mut conv, &disc, &mut cb),
                capture_wake(&mut dev, TIMEOUT, &mut now, &mut conv, &disc, &mut cb),
                capture_wake(&mut dev, TIMEOUT, &mut now, &mut conv, &disc, &mut cb),
            ]
        })
        .map(Result::unwrap);
        assert_eq!(
            wakes.map(|w| (w.timed_out, w.packets, w.frames)),
            [
                (false, 1, 480),
                (false, 1, 480),
                (false, 3, 916),
                (false, 0, 0)
            ]
        );
        assert_eq!(sink.calls, 5, "one callback per packet");
        assert_eq!(sink.lens[..5], [960, 960, 960, 672, 200]);
        // One timestamp per wake, shared by its packets.
        assert_eq!(
            sink.times[..5],
            [10_000_000, 20_000_000, 30_000_000, 30_000_000, 30_000_000]
        );
        // The discontinuity is counted; the data is delivered normally
        // (no gap, no reset: the frame count is unchanged).
        assert_eq!(disc.load(Ordering::Relaxed), 1);
        // The silent packet arrived as zeros.
        let silent = &sink.got()[2880..2880 + 672];
        assert!(silent.iter().all(|&s| s == 0.0));
        assert_eq!(sink.got()[0..4], [0.0, 1.0, 2.0, 3.0]);
    }

    #[test]
    fn a_wake_drains_at_most_max_packets_and_the_next_wake_takes_the_rest() {
        static MANY: [(u32, bool, bool); 300] = [(1, false, false); 300];
        let mut dev = Fake::new(&[Step::Packets(&MANY), Step::Packets(&[])]);
        let mut conv = Converter::new(Downmix::new(2, 0x3), 2048);
        let disc = AtomicU64::new(0);
        let mut calls = 0u32;
        let mut cb = |_: &[f32], _: &BlockInfo| calls += 1;
        let mut now = || 1u64;
        let w = capture_wake(&mut dev, TIMEOUT, &mut now, &mut conv, &disc, &mut cb).unwrap();
        assert_eq!(u64::from(w.packets), u64::from(MAX_PACKETS_PER_WAKE));
        assert_eq!(w.frames, u64::from(MAX_PACKETS_PER_WAKE));
        let w = capture_wake(&mut dev, TIMEOUT, &mut now, &mut conv, &disc, &mut cb).unwrap();
        assert_eq!((w.packets, w.frames), (300 - MAX_PACKETS_PER_WAKE, 44));
        assert_eq!(calls, 300, "nothing lost, nothing duplicated");
    }

    #[test]
    fn timeout_sends_nothing() {
        let mut dev = Fake::new(&[Step::Timeout, Step::Packets(&[])]);
        let mut conv = Converter::new(Downmix::new(2, 0x3), 2048);
        let disc = AtomicU64::new(0);
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let mut cb = |_: &[f32], _: &BlockInfo| {
            calls.fetch_add(1, Ordering::Relaxed);
        };
        let mut now = || 1u64;
        let w = assert_no_alloc(|| {
            capture_wake(&mut dev, TIMEOUT, &mut now, &mut conv, &disc, &mut cb)
        })
        .unwrap();
        assert!(w.timed_out);
        assert_eq!((w.packets, w.frames), (0, 0));
        assert_eq!(calls.load(Ordering::Relaxed), 0, "no callback on a timeout");
        assert_eq!(dev.reads, 0, "nothing read on a timeout");
        // The packet queued meanwhile is read at the next signalled wake.
        let w = capture_wake(&mut dev, TIMEOUT, &mut now, &mut conv, &disc, &mut cb).unwrap();
        assert_eq!((w.timed_out, w.packets), (false, 1));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    fn run_to_error(steps: &[Step], call: &str, expected_calls: usize) {
        let mut dev = Fake::new(steps);
        let mut conv = Converter::new(Downmix::new(2, 0x3), 2048);
        let stop = AtomicBool::new(false);
        let fault = AtomicBool::new(false);
        let disc = AtomicU64::new(0);
        let mut calls = 0usize;
        let mut cb = |_: &[f32], _: &BlockInfo| calls += 1;
        let callback: &mut (dyn FnMut(&[f32], &BlockInfo) + Send) = &mut cb;
        let r = assert_no_alloc(|| {
            run_capture_loop(
                &mut dev,
                TIMEOUT,
                &stop,
                &fault,
                &disc,
                || 1,
                &mut conv,
                callback,
            )
        });
        assert_eq!(r.unwrap_err().call, call);
        assert!(fault.load(Ordering::Acquire), "fault flag set");
        assert!(dev.steps.is_empty(), "the loop exited at the error");
        // The callback is handed back (still usable by the caller).
        cb(&[0.0, 0.0], &BlockInfo::new(0));
        assert_eq!(calls, expected_calls + 1);
    }

    #[test]
    fn device_error_sets_the_fault_flag_and_ends_the_loop() {
        let ok = Step::Packets(&[(480, false, false)]);
        run_to_error(&[ok, Step::WaitError], "wait", 1);
        run_to_error(&[ok, Step::SizeError], "size", 1);
        run_to_error(&[ok, Step::ReadError], "read", 1);
    }

    #[test]
    fn stop_flag_ends_the_loop_without_a_fault() {
        static STOP: AtomicBool = AtomicBool::new(false);
        let ok = Step::Packets(&[(480, false, false)]);
        let mut dev = Fake::new(&[ok, Step::Timeout, ok, ok, ok]);
        dev.stop_after = Some((4, &STOP));
        let mut conv = Converter::new(Downmix::new(2, 0x3), 2048);
        let fault = AtomicBool::new(false);
        let disc = AtomicU64::new(0);
        let mut calls = 0usize;
        let mut cb = |_: &[f32], _: &BlockInfo| calls += 1;
        let r = assert_no_alloc(|| {
            run_capture_loop(
                &mut dev,
                TIMEOUT,
                &STOP,
                &fault,
                &disc,
                || 1,
                &mut conv,
                &mut cb,
            )
        });
        assert!(r.is_ok());
        assert!(!fault.load(Ordering::Acquire));
        assert_eq!(dev.waits, 4);
        // Wakes 1, 3 and 4 delivered (3 also drains the packet queued
        // during the timeout); the wake that saw the stop completes.
        assert_eq!(calls, 4);
        assert_eq!(dev.steps.len(), 1);
    }
}

#[cfg(test)]
mod listing_tests {
    use super::*;

    fn fmt(tag: u16, channels: u16, bits: u16, ext: Option<Extensible>) -> RawFormat {
        RawFormat {
            tag,
            channels,
            rate: 48_000,
            bits,
            block_align: channels * bits / 8,
            cb_size: if ext.is_some() { 22 } else { 0 },
            ext,
        }
    }

    fn engine() -> PeriodInfo {
        PeriodInfo::Engine {
            rate: 48_000,
            default: 480,
            fundamental: 1,
            min: 336,
            max: 480,
        }
    }

    fn ep(name: &str, is_default: bool, format: RawFormat, period: PeriodInfo) -> EndpointInfo {
        EndpointInfo {
            name: name.to_owned(),
            id: format!("{{0.0.0.00000000}}.{{{name}}}"),
            is_default,
            format: Ok(format),
            period: Ok(period),
        }
    }

    #[test]
    fn float_and_pcm_with_default_marker() {
        let list = [
            ep(
                "Speakers (Mesh Card)",
                true,
                fmt(WAVE_FORMAT_IEEE_FLOAT, 2, 32, None),
                engine(),
            ),
            ep(
                "Realtek Digital Output (Realtek(R) Audio)",
                false,
                fmt(WAVE_FORMAT_PCM, 2, 16, None),
                PeriodInfo::Engine {
                    rate: 48_000,
                    default: 480,
                    fundamental: 480,
                    min: 480,
                    max: 480,
                },
            ),
        ];
        let text = format_listing("render endpoints (server.output_device):", &list);
        let expected = "render endpoints (server.output_device):\n\
* Speakers (Mesh Card)\n\
\x20   id: {0.0.0.00000000}.{Speakers (Mesh Card)}\n\
\x20   mix format: 48000 Hz, 2 ch, 32-bit float\n\
\x20   engine period (frames): default 480 (10.000 ms), fundamental 1, min 336 (7.000 ms), max 480 (10.000 ms)\n\
\x20 Realtek Digital Output (Realtek(R) Audio)\n\
\x20   id: {0.0.0.00000000}.{Realtek Digital Output (Realtek(R) Audio)}\n\
\x20   mix format: 48000 Hz, 2 ch, 16-bit PCM\n\
\x20   engine period (frames): default 480 (10.000 ms), fundamental 480, min 480 (10.000 ms), max 480 (10.000 ms)\n";
        assert_eq!(text, expected);
    }

    #[test]
    fn valid_bits_below_container_bits() {
        let x = Extensible {
            valid_bits: 24,
            channel_mask: 3,
            sub_format: SUBTYPE_PCM,
        };
        let f = fmt(WAVE_FORMAT_EXTENSIBLE, 2, 32, Some(x));
        assert_eq!(mix_format_text(&f), "48000 Hz, 2 ch, 24-bit PCM in 32-bit");
        // Equal valid bits: plain.
        let x = Extensible {
            valid_bits: 24,
            ..x
        };
        let f = fmt(WAVE_FORMAT_EXTENSIBLE, 2, 24, Some(x));
        assert_eq!(mix_format_text(&f), "48000 Hz, 2 ch, 24-bit PCM");
    }

    #[test]
    fn extensible_float() {
        let x = Extensible {
            valid_bits: 32,
            channel_mask: 3,
            sub_format: SUBTYPE_IEEE_FLOAT,
        };
        let f = fmt(WAVE_FORMAT_EXTENSIBLE, 2, 32, Some(x));
        assert_eq!(mix_format_text(&f), "48000 Hz, 2 ch, 32-bit float");
    }

    #[test]
    fn more_than_two_channels_show_the_mask() {
        let x = Extensible {
            valid_bits: 32,
            channel_mask: 0x63F,
            sub_format: SUBTYPE_IEEE_FLOAT,
        };
        let f = fmt(WAVE_FORMAT_EXTENSIBLE, 8, 32, Some(x));
        assert_eq!(
            mix_format_text(&f),
            "48000 Hz, 8 ch, 32-bit float, mask 0x63F"
        );
        // Not extensible: no mask to show.
        let f = fmt(WAVE_FORMAT_PCM, 4, 16, None);
        assert_eq!(mix_format_text(&f), "48000 Hz, 4 ch, 16-bit PCM");
    }

    #[test]
    fn unknown_tag() {
        let f = fmt(0x0055, 2, 16, None);
        assert_eq!(mix_format_text(&f), "48000 Hz, 2 ch, format tag 0x55");
        let x = Extensible {
            valid_bits: 16,
            channel_mask: 3,
            sub_format: 0x1234,
        };
        let f = fmt(WAVE_FORMAT_EXTENSIBLE, 2, 16, Some(x));
        assert_eq!(mix_format_text(&f), "48000 Hz, 2 ch, format tag 0xFFFE");
    }

    #[test]
    fn iaudioclient3_unavailable_period_line() {
        let p = PeriodInfo::Device {
            rate: 44_100,
            default: 441,
        };
        assert_eq!(
            period_text(&p),
            "device period: default 441 (10.000 ms) (IAudioClient3 unavailable)"
        );
    }

    #[test]
    fn milliseconds_have_three_decimals() {
        assert_eq!(frames_ms(480, 48_000), "10.000 ms");
        assert_eq!(frames_ms(336, 48_000), "7.000 ms");
        assert_eq!(frames_ms(128, 48_000), "2.667 ms");
        assert_eq!(frames_ms(1, 44_100), "0.023 ms");
        assert_eq!(frames_ms(5, 0), "? ms");
    }

    #[test]
    fn per_field_failures_continue_the_listing() {
        let bad = EndpointInfo {
            name: "Broken".to_owned(),
            id: "id1".to_owned(),
            is_default: false,
            format: Err("IAudioClient::GetMixFormat failed: HRESULT 0x88890004".to_owned()),
            period: Err("IMMDevice::Activate(IAudioClient) failed: HRESULT 0x88890004".to_owned()),
        };
        let good = ep(
            "Fine",
            false,
            fmt(WAVE_FORMAT_IEEE_FLOAT, 2, 32, None),
            engine(),
        );
        let text = format_listing("h:", &[bad, good]);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[1], "  Broken");
        assert_eq!(
            lines[3],
            "    mix format: unavailable (IAudioClient::GetMixFormat failed: HRESULT 0x88890004)"
        );
        assert_eq!(
            lines[4],
            "    engine period (frames): unavailable (IMMDevice::Activate(IAudioClient) failed: HRESULT 0x88890004)"
        );
        assert_eq!(lines[5], "  Fine");
        assert_eq!(lines.len(), 9);
    }

    /// Story 54134f: an unreadable mix format is not repeated on the period
    /// line.
    #[test]
    fn a_missing_mix_format_is_not_repeated_on_the_period_line() {
        let ep = EndpointInfo {
            name: "Broken".to_owned(),
            id: "id1".to_owned(),
            is_default: false,
            format: Err("X".to_owned()),
            period: Err(NO_MIX_FORMAT.to_owned()),
        };
        let text = format_listing("h:", &[ep]);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[3], "    mix format: unavailable (X)");
        assert_eq!(
            lines[4],
            "    engine period (frames): unavailable (no mix format)"
        );
    }

    #[test]
    fn empty_list_prints_none() {
        assert_eq!(format_listing("h:", &[]), "h:\n  (none)\n");
    }
}

#[cfg(test)]
mod period_check_tests {
    //! The open-time consumption check (story e96666): the measurement
    //! over a fake endpoint on a virtual clock, the verdict, and the open
    //! order of [`open_checked`] over a fake opener.

    use super::*;
    use crate::AudioError;
    use lanmixer_testkit::no_alloc::assert_no_alloc;
    use std::cell::Cell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    const FS: u32 = 48_000;
    const MS: u64 = 1_000_000;

    /// A render endpoint on a virtual clock: it drains its buffer at
    /// `rate_fps` (a continuous position, floored to whole frames) and
    /// wakes at scripted times. A buffer that runs dry loses the frames it
    /// could not play, as a real one does.
    struct Timed {
        clock: Rc<Cell<u64>>,
        rate_fps: f64,
        padding: u32,
        last_ns: u64,
        wakes: VecDeque<(u64, bool)>,
        scratch: Vec<f32>,
        writes: Vec<u32>,
    }

    impl Timed {
        fn new(clock: &Rc<Cell<u64>>, rate_fps: f64, buffer: u32, wakes: Vec<(u64, bool)>) -> Self {
            Self {
                clock: Rc::clone(clock),
                rate_fps,
                padding: buffer,
                last_ns: 0,
                wakes: wakes.into(),
                scratch: vec![0.0; buffer as usize * 2],
                writes: Vec::with_capacity(1024),
            }
        }

        fn position(&self, t_ns: u64) -> u64 {
            (self.rate_fps * t_ns as f64 / 1e9).floor() as u64
        }
    }

    impl RenderDevice for Timed {
        type Error = OsError;

        fn wait(&mut self, _timeout_ms: u32) -> Result<bool, OsError> {
            let (t, signalled) = self.wakes.pop_front().expect("wake script ran out");
            let consumed = self.position(t) - self.position(self.last_ns);
            self.padding = self
                .padding
                .saturating_sub(u32::try_from(consumed).unwrap_or(u32::MAX));
            self.last_ns = t;
            self.clock.set(t);
            Ok(signalled)
        }

        fn padding(&mut self) -> Result<u32, OsError> {
            Ok(self.padding)
        }

        fn write(&mut self, frames: u32, fill: &mut dyn FnMut(&mut [f32])) -> Result<(), OsError> {
            fill(&mut self.scratch[..frames as usize * 2]);
            self.padding += frames;
            self.writes.push(frames);
            Ok(())
        }
    }

    /// Wake times every `interval_ns` from `start_ns`, each moved by a
    /// deterministic jitter in ±`jitter_ns`, kept increasing, for 400 ms.
    fn cadence(start_ns: u64, interval_ns: u64, jitter_ns: u64) -> Vec<(u64, bool)> {
        let mut seed = 0x2545_f491_u64;
        let mut out = Vec::new();
        let mut prev = 0u64;
        let mut k = 0u64;
        loop {
            let nominal = start_ns + k * interval_ns;
            if nominal > start_ns + 400 * MS {
                return out;
            }
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let j = if jitter_ns == 0 {
                0
            } else {
                (seed >> 33) % (2 * jitter_ns + 1)
            };
            let t = (nominal + j).saturating_sub(jitter_ns).max(prev + 1);
            out.push((t, true));
            prev = t;
            k += 1;
        }
    }

    fn params(buffer: u32, period: u32) -> LoopParams {
        LoopParams {
            buffer_frames: buffer,
            timeout_ms: wait_timeout_ms(period, FS),
        }
    }

    /// Runs the check over `dev` with its virtual clock.
    fn measure(dev: &mut Timed, clock: &Rc<Cell<u64>>, p: LoopParams) -> Consumption {
        let c = Rc::clone(clock);
        let mut now = move || c.get();
        measure_consumption(dev, p, &mut now, PERIOD_CHECK_WINDOW_NS).expect("measure")
    }

    /// An endpoint at `period` (buffer `buffer`) consuming `rate` times the
    /// nominal rate, waking every period with `jitter_ns`.
    fn run(period: u32, buffer: u32, rate: f64, jitter_ns: u64) -> (Consumption, Timed) {
        let clock = Rc::new(Cell::new(0));
        let interval = u64::from(period) * 1_000_000_000 / u64::from(FS);
        let mut dev = Timed::new(
            &clock,
            rate * f64::from(FS),
            buffer,
            cadence(interval, interval, jitter_ns),
        );
        let c = measure(&mut dev, &clock, params(buffer, period));
        (c, dev)
    }

    #[test]
    fn period_check_passes_at_the_nominal_rate() {
        for (period, buffer) in [(128, 280), (336, 738), (480, 1056)] {
            for jitter in [0, 1_500_000] {
                let (c, _) = run(period, buffer, 1.0, jitter);
                let fps = c.frames_per_second();
                eprintln!("period {period}, jitter {jitter} ns: {c:?}, {fps:.1} frames/s");
                assert!(!c.is_fast(FS), "period {period} jitter {jitter}: {c:?}");
                assert!(c.span_ns >= PERIOD_CHECK_WINDOW_NS, "{c:?}");
                assert!((fps / f64::from(FS) - 1.0).abs() < 0.01, "{fps}");
            }
        }
    }

    #[test]
    fn period_check_flags_128_frames_every_2_ms() {
        for jitter in [0, 300_000] {
            let clock = Rc::new(Cell::new(0));
            let mut dev = Timed::new(&clock, 64_000.0, 280, cadence(2 * MS, 2 * MS, jitter));
            let c = measure(&mut dev, &clock, params(280, 128));
            eprintln!("jitter {jitter} ns: {c:?}, {} frames/s", c.rounded_fps());
            if jitter == 0 {
                // Every wake writes the 128-frame packet the device took.
                assert!(dev.writes.iter().all(|&w| w == 128), "{:?}", dev.writes);
                assert_eq!(c.wakes, 100);
            }
            assert!(c.is_fast(FS), "{c:?}");
            assert!(
                c.rounded_fps().abs_diff(64_000) <= 700,
                "{}",
                c.rounded_fps()
            );
        }
    }

    #[test]
    fn period_check_bound_is_ten_percent() {
        for (period, buffer) in [(128, 280), (480, 1056)] {
            let (slow, _) = run(period, buffer, 1.09, 0);
            let (fast, _) = run(period, buffer, 1.11, 0);
            assert!(!slow.is_fast(FS), "+9 % at {period}: {slow:?}");
            assert!(fast.is_fast(FS), "+11 % at {period}: {fast:?}");
        }
        // The verdict alone, at the boundary: 200 ms at 48 kHz is 9600
        // frames; 10 % more is 10 560.
        let at = |frames| Consumption {
            frames,
            span_ns: 200 * MS,
            wakes: 20,
        };
        assert!(!at(10_560).is_fast(FS));
        assert!(at(10_561).is_fast(FS));
    }

    #[test]
    fn period_check_ignores_the_first_wake_and_a_slow_device() {
        // The first wake comes 50 ms after start: the device has drained
        // the whole buffer (1056 frames), which that wake refills. Counted,
        // those frames would read 53 280 frames/s, which is fast.
        let clock = Rc::new(Cell::new(0));
        let mut dev = Timed::new(&clock, f64::from(FS), 1056, cadence(50 * MS, 10 * MS, 0));
        let c = measure(&mut dev, &clock, params(1056, 480));
        assert_eq!(dev.writes[0], 1056);
        let later: u64 = dev.writes[1..].iter().map(|&w| u64::from(w)).sum();
        assert_eq!(c.frames, later);
        assert_eq!(c.wakes as usize, dev.writes.len() - 1);
        assert_eq!(c.frames, 9600, "{c:?}");
        assert!(!c.is_fast(FS), "{c:?}");

        // A device at half the rate.
        let (c, _) = run(480, 1056, 0.5, 0);
        assert!(!c.is_fast(FS), "{c:?}");
        assert!(c.frames_per_second() < 25_000.0, "{c:?}");

        // Timeouts: every fifth wake is a timeout 20 ms after the one
        // before (at 480 frames the bounded wait is 20 ms). The buffer is
        // still topped up, and the count is not high.
        let clock = Rc::new(Cell::new(0));
        let mut t = 0u64;
        let wakes: Vec<(u64, bool)> = (1..=40u64)
            .map(|k| {
                let timeout = k % 5 == 0;
                t += if timeout { 20 * MS } else { 10 * MS };
                (t, !timeout)
            })
            .collect();
        let mut dev = Timed::new(&clock, f64::from(FS), 1056, wakes);
        let c = measure(&mut dev, &clock, params(1056, 480));
        assert!(!c.is_fast(FS), "{c:?}");
        assert!(c.frames_per_second() <= f64::from(FS) * 1.001, "{c:?}");

        // A dry buffer: 128-frame period, 280-frame buffer, a wake every
        // 8 ms (the buffer lasts 5.8 ms). Frames are lost, so the count is
        // low.
        let clock = Rc::new(Cell::new(0));
        let mut dev = Timed::new(&clock, f64::from(FS), 280, cadence(8 * MS, 8 * MS, 0));
        let c = measure(&mut dev, &clock, params(280, 128));
        assert!(!c.is_fast(FS), "{c:?}");
        assert!(c.frames_per_second() < 36_000.0, "{c:?}");
    }

    #[test]
    fn measurement_does_not_allocate() {
        let clock = Rc::new(Cell::new(0));
        let mut dev = Timed::new(&clock, 64_000.0, 280, cadence(2 * MS, 2 * MS, 0));
        let c = Rc::clone(&clock);
        let mut now = move || c.get();
        let r = assert_no_alloc(|| {
            measure_consumption(&mut dev, params(280, 128), &mut now, PERIOD_CHECK_WINDOW_NS)
        });
        assert!(r.expect("measure").is_fast(FS));
    }

    // ---- the open order ----

    /// A stream of the fake opener; counts live streams.
    struct FakeStream {
        name: &'static str,
        period: StreamPeriod,
        live: Rc<Cell<u32>>,
    }

    impl Drop for FakeStream {
        fn drop(&mut self) {
            self.live.set(self.live.get() - 1);
        }
    }

    /// Opens the chain stream at `chain`, the default one at `default`;
    /// each measurement runs [`measure_consumption`] on a [`Timed`] device
    /// consuming the next rate factor of `rates` at the stream's period.
    struct FakeOpener {
        chain: StreamPeriod,
        default: StreamPeriod,
        rates: VecDeque<f64>,
        measures: Vec<&'static str>,
        refused_seen: Option<Refused>,
        live: Rc<Cell<u32>>,
        /// The measurement of the stream with this name fails.
        fail_on: Option<&'static str>,
    }

    fn sp(period: u32, default: u32, minimum: bool) -> StreamPeriod {
        StreamPeriod {
            period_frames: period,
            default_frames: default,
            minimum,
            rate: FS,
        }
    }

    impl FakeOpener {
        fn new(chain: StreamPeriod, rates: &[f64]) -> Self {
            Self {
                chain,
                default: sp(480, 480, false),
                rates: rates.iter().copied().collect(),
                measures: Vec::new(),
                refused_seen: None,
                live: Rc::new(Cell::new(0)),
                fail_on: None,
            }
        }

        fn stream(&self, name: &'static str, period: StreamPeriod) -> FakeStream {
            self.live.set(self.live.get() + 1);
            FakeStream {
                name,
                period,
                live: Rc::clone(&self.live),
            }
        }
    }

    impl PeriodOpener for FakeOpener {
        type Stream = FakeStream;

        fn open_chain(&mut self) -> Result<FakeStream, AudioError> {
            Ok(self.stream("chain", self.chain))
        }

        fn open_default(&mut self, refused: &Refused) -> Result<FakeStream, AudioError> {
            assert_eq!(self.live.get(), 0, "the refused stream is released first");
            self.refused_seen = Some(*refused);
            Ok(self.stream("default", self.default))
        }

        fn period(&self, s: &FakeStream) -> StreamPeriod {
            s.period
        }

        fn measure(&mut self, s: &mut FakeStream) -> Result<Consumption, AudioError> {
            self.measures.push(s.name);
            if self.fail_on == Some(s.name) {
                return Err(AudioError::Os {
                    call: "IAudioClient::GetCurrentPadding",
                    code: 0x8889_0004_u32 as i32,
                    message: "AUDCLNT_E_DEVICE_INVALIDATED".to_owned(),
                });
            }
            let rate = self.rates.pop_front().expect("unexpected measurement");
            let p = s.period.period_frames;
            let buffer = p * 2 + 200;
            let (c, _) = run(p, buffer, rate, 0);
            Ok(c)
        }
    }

    #[test]
    fn open_falls_back_to_the_default_period_when_the_minimum_runs_fast() {
        let mut o = FakeOpener::new(sp(128, 480, true), &[4.0 / 3.0, 1.0]);
        let (s, refused) = open_checked(&mut o, "Sonic Studio").expect("open");
        assert_eq!(s.name, "default");
        assert_eq!(o.measures, ["chain", "default"]);
        let r = refused.expect("refused");
        assert_eq!(o.refused_seen, Some(r));
        assert_eq!((r.period_frames, r.minimum, r.rate), (128, true, FS));
        assert!(r.consumed_fps.abs_diff(64_000) <= 700, "{r:?}");
        assert_eq!(o.live.get(), 1);

        // A passing minimum is returned as it is, measured once.
        let mut o = FakeOpener::new(sp(128, 480, true), &[1.0]);
        let (s, refused) = open_checked(&mut o, "x").expect("open");
        assert_eq!((s.name, refused), ("chain", None));
        assert_eq!(o.measures, ["chain"]);
    }

    #[test]
    fn open_fails_when_the_default_period_runs_fast_too() {
        let mut o = FakeOpener::new(sp(128, 480, true), &[4.0 / 3.0, 1.25]);
        let Err(e) = open_checked(&mut o, "Sonic Studio Virtual Mixer") else {
            panic!("opened");
        };
        assert_eq!(o.measures, ["chain", "default"]);
        assert_eq!(o.live.get(), 0, "both streams released");
        let AudioError::DeviceRate(text) = &e else {
            panic!("{e:?}");
        };
        eprintln!("{text}");
        for part in [
            "\"Sonic Studio Virtual Mixer\"",
            "minimum 128 frames it consumed 640",
            "default period of 480 frames 60000 frames/s",
            "48000 Hz",
        ] {
            assert!(text.contains(part), "{part:?} not in {text:?}");
        }
        assert_eq!(e.to_string(), *text);
    }

    /// A failed call during the check is an open error: it propagates and
    /// the stream is released, on either stream.
    #[test]
    fn a_failed_measurement_releases_the_stream_and_fails_the_open() {
        for (fail_on, rates, measured) in [
            ("chain", &[][..], &["chain"][..]),
            ("default", &[4.0 / 3.0][..], &["chain", "default"][..]),
        ] {
            let mut o = FakeOpener::new(sp(128, 480, true), rates);
            o.fail_on = Some(fail_on);
            let Err(e) = open_checked(&mut o, "x") else {
                panic!("opened with a failed {fail_on} measurement");
            };
            assert!(
                matches!(
                    e,
                    AudioError::Os {
                        call: "IAudioClient::GetCurrentPadding",
                        ..
                    }
                ),
                "{e:?}"
            );
            assert_eq!(o.measures, measured);
            assert_eq!(o.live.get(), 0, "{fail_on}: stream released");
        }
    }

    #[test]
    fn a_stream_at_the_default_period_or_above_is_not_checked() {
        for chain in [sp(480, 480, true), sp(960, 480, false)] {
            let mut o = FakeOpener::new(chain, &[]);
            let (s, refused) = open_checked(&mut o, "Realtek").expect("open");
            assert_eq!((s.name, refused), ("chain", None));
            assert!(o.measures.is_empty(), "measured {:?}", o.measures);
        }
    }

    #[test]
    fn default_after_fast_init_path_text() {
        let p = InitPath::DefaultAfterFast {
            default: 480,
            refused: 128,
            minimum: true,
            consumed_fps: 64_000,
            rate: 48_000,
        };
        assert_eq!(
            p.to_string(),
            "IAudioClient at the default period (480; minimum 128 refused: it consumed \
             64000 frames/s at 48000 Hz)"
        );
        let p = InitPath::DefaultAfterFast {
            default: 480,
            refused: 256,
            minimum: false,
            consumed_fps: 60_000,
            rate: 48_000,
        };
        assert_eq!(
            p.to_string(),
            "IAudioClient at the default period (480; engine period 256 refused: it \
             consumed 60000 frames/s at 48000 Hz)"
        );
    }
}
