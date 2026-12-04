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
//!   [`render_wake`] (one wake) and [`run_render_loop`]. The WASAPI
//!   implementation of the trait is in `win_playback`; the tests below use
//!   a fake device.
//!
//! The FFI that feeds these functions lives in `win_common` (shared COM
//! plumbing) and `win_playback` (the render stream), both
//! `cfg(windows)`.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};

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
pub(crate) struct Extensible {
    /// `Samples.wValidBitsPerSample`.
    pub valid_bits: u16,
    /// `dwChannelMask` (0: no mask).
    pub channel_mask: u32,
    /// `SubFormat`, as `GUID::to_u128`.
    pub sub_format: u128,
}

/// The fields of a device format, copied out of the OS struct.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RawFormat {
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
    /// [`WAVE_FORMAT_EXTENSIBLE`] and `cb_size` is at least
    /// [`EXTENSIBLE_CB_SIZE`].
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
    /// Integer PCM (16/24/32-bit PCM output is story 06af49, 0.2.1).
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
            Self::IntegerPcm => {
                "integer PCM device formats are not supported yet (only 32-bit float)"
            }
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

/// The `output_device` value that selects the default endpoint.
pub(crate) const DEFAULT_DEVICE: &str = "default";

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
    let signalled = dev.wait(params.timeout_ms)?;
    let info = BlockInfo::new(now());
    let padding = dev.padding()?;
    let frames = params.buffer_frames.saturating_sub(padding);
    if frames > 0 {
        dev.write(frames, &mut |out: &mut [f32]| callback(out, &info))?;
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
    mut now: impl FnMut() -> u64,
    callback: &mut (dyn FnMut(&mut [f32], &BlockInfo) + Send),
) -> Result<(), D::Error> {
    while !stop.load(Ordering::Acquire) {
        if let Err(e) = render_wake(dev, params, &mut now, callback) {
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
}
