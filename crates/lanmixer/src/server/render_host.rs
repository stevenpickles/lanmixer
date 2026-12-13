//! The render host: the device runtime around the [`Mixer`] (SPEC §5.3.4,
//! §5.6.2, §6.1).
//!
//! [`RenderHost`] has no thread or timer of its own. Its owner (the server
//! runtime, story 9e8f77) drives it from one host thread:
//!
//! * [`RenderHost::open`] with a stopped [`AudioPlayback`] stream: the
//!   format is validated, the [`KernelSet`] for the device rate is built or
//!   reused, [`Mixer::on_device_open`] runs (so `device_open` is true before
//!   the first block), and the stream starts with a callback that owns the
//!   `Box<Mixer>`.
//! * [`RenderHost::device_lost`] when the owner detects loss (a stream
//!   fault, [`RenderHost::is_faulted`]) or leaves the device (a change of
//!   the default endpoint, story e89c32, compared with
//!   [`RenderHost::device_id`]): the stream is stopped, the `Mixer` comes back over the
//!   hand-off channel, and [`Mixer::on_device_lost`] runs.
//! * [`RenderHost::service`] every 10 ms while there is no device, and a
//!   new [`RenderHost::open`] about every 1 s (the owner's timers).
//! * [`RenderHost::shutdown`] returns the `Mixer` in either state.
//!
//! # The callback
//!
//! The callback body is [`denormals::enable`] then [`Mixer::process`] with
//! the block's [`BlockInfo::timestamp_ns`]: no allocation, lock or logging.
//! FTZ/DAZ is set on every call because a backend may move its callback to
//! another thread.
//!
//! # Hand-off (c2fa21 decision 6)
//!
//! The callback owns the `Box<Mixer>` inside a wrapper whose `Drop` sends
//! it back over a one-slot channel created for that open. The audio API
//! contract drops the callback on the thread that calls `stop` (or that
//! drops the stream, or whose `start` failed), which is always the host
//! thread here, so the `Mixer` and everything it owns is never dropped on
//! the audio thread. No lock and no `unsafe`.
//!
//! # Kernels
//!
//! The [`KernelSet`] is built on the host thread before
//! [`Mixer::on_device_open`]. When the new `fs_out` equals the rate of the
//! set the `Mixer` already holds, that set is cloned instead (a clone
//! copies tables; a build designs filters). The set the `Mixer` hands back
//! is dropped on the host thread.
//!
//! # Open validation
//!
//! A stream is rejected, and the host stays in the no-device state with
//! its `Mixer`, when its rate is outside SPEC §4.C, it has no channels, or
//! its nominal period exceeds `floor(0.040 · fs)` frames (c2fa21
//! decision 9; the `Mixer` still splits a longer callback).
//!
//! # Panics
//!
//! The `Mixer` is not restored after a panic. A panic inside
//! [`RenderHost::open`] (in [`Mixer::on_device_open`], in the stream's
//! `start`, or in `take_home` after a failed `start`, where the callback
//! was not dropped) or [`RenderHost::device_lost`] leaves the host
//! without its `Mixer` for good: a later `device_lost` or `shutdown`
//! panics, `open` fails with [`OpenError::AlreadyOpen`], `service` does
//! nothing and `mixer` returns `None`. A panic inside
//! [`RenderHost::shutdown`] loses the `Mixer` with the host, which
//! `shutdown` consumes, so nothing is observable afterwards. This is reachable
//! only under `catch_unwind` in a debug or test build: release builds abort
//! on panic (`panic = "abort"`), and a panic on a runtime thread aborts the
//! process (0a9415 decision 10).

use std::fmt;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};

use lanmixer_audio::{AudioError, AudioPlayback, BlockInfo, denormals};
use lanmixer_dsp::channel::MeterReader;
use lanmixer_dsp::mixer::{Mixer, MixerConfig};
use lanmixer_dsp::render::{KERNEL_RATES, KernelSet};
use lanmixer_dsp::slot::RenderSlots;

use crate::config::{OutputBackend, ServerConfig};

/// Longest accepted nominal device period, ms (c2fa21 decision 9).
pub const MAX_PERIOD_MS: u32 = 40;

/// The longest nominal period accepted at `fs`: `floor(0.040 · fs)`
/// frames.
#[must_use]
pub fn max_period_frames(fs: u32) -> u32 {
    let frames = u64::from(fs) * u64::from(MAX_PERIOD_MS) / 1000;
    u32::try_from(frames).unwrap_or(u32::MAX)
}

/// Why [`RenderHost::open`] refused a stream. The host keeps its `Mixer`
/// and stays in the no-device state (or keeps its open stream, for
/// [`OpenError::AlreadyOpen`]).
#[derive(Debug)]
#[non_exhaustive]
pub enum OpenError {
    /// A device is open already; call [`RenderHost::device_lost`] first.
    AlreadyOpen,
    /// The device rate is not one of SPEC §4.C.
    UnsupportedRate(u32),
    /// The device format has no channels.
    NoChannels,
    /// The nominal period is longer than 40 ms at the device rate.
    PeriodTooLong {
        /// The device's nominal period, frames.
        period_frames: u32,
        /// `floor(0.040 · fs)`.
        max_frames: u32,
    },
    /// The stream did not start.
    Start(AudioError),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyOpen => f.write_str("an output device is already open"),
            Self::UnsupportedRate(fs) => {
                write!(f, "output rate {fs} Hz is not one of {KERNEL_RATES:?}")
            }
            Self::NoChannels => f.write_str("output format has no channels"),
            Self::PeriodTooLong {
                period_frames,
                max_frames,
            } => write!(
                f,
                "device period of {period_frames} frames is longer than \
                 {MAX_PERIOD_MS} ms ({max_frames} frames)"
            ),
            Self::Start(e) => write!(f, "output stream did not start: {e}"),
        }
    }
}

impl std::error::Error for OpenError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Start(e) => Some(e),
            _ => None,
        }
    }
}

/// The host's device state.
enum State {
    /// No device: the host owns the `Mixer` and runs service passes.
    NoDevice(Box<Mixer>),
    /// A stream is running; its callback owns the `Mixer`, which comes
    /// back over `home` when the callback is dropped.
    Open {
        stream: Box<dyn AudioPlayback>,
        home: Receiver<Box<Mixer>>,
    },
}

/// The device runtime around the [`Mixer`]. See the module docs.
pub struct RenderHost {
    /// `None` only transiently inside a method, or for good after a panic
    /// while the `Mixer` was taken out (see "Panics" in the module docs).
    state: Option<State>,
    kernel_builds: u64,
}

impl fmt::Debug for RenderHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RenderHost")
            .field("open", &self.is_open())
            .field("kernel_builds", &self.kernel_builds)
            .finish_non_exhaustive()
    }
}

/// The mixer settings for `cfg`. The initial `fs_out` is the WAV sink's
/// rate for the `wav` backend and 48 kHz otherwise; the first open sets
/// the real one.
#[must_use]
pub fn mixer_config(cfg: &ServerConfig) -> MixerConfig {
    let fs_out = match (cfg.output_backend, &cfg.wav) {
        (OutputBackend::Wav, Some(wav)) => wav.sample_rate,
        _ => MixerConfig::default().fs_out,
    };
    // The dB values are validated config ranges; f32 is the DSP type.
    MixerConfig {
        fs_out,
        target_latency_ms: cfg.target_latency_ms,
        max_target_ms: cfg.max_target_ms,
        ceiling_db: cfg.limiter_ceiling_db as f32,
        master_gain_db: cfg.master_gain_db as f32,
    }
}

impl RenderHost {
    /// Builds the [`Mixer`] on the render bundle (the caller builds and
    /// splits the slot table) with the settings from `cfg`. Returns the
    /// host, with no device, and the slots' [`MeterReader`]s in slot
    /// order.
    #[must_use]
    pub fn new(slots: RenderSlots, cfg: &ServerConfig) -> (Self, Vec<MeterReader>) {
        let (mixer, readers) = Mixer::new(slots, mixer_config(cfg));
        let host = Self {
            state: Some(State::NoDevice(Box::new(mixer))),
            kernel_builds: 0,
        };
        (host, readers)
    }

    /// A stream is open.
    #[must_use]
    pub fn is_open(&self) -> bool {
        matches!(self.state, Some(State::Open { .. }))
    }

    /// The open stream reports a device fault
    /// ([`AudioPlayback::is_faulted`]): it stopped rendering by itself and
    /// the owner should call [`Self::device_lost`]. False without a device.
    #[must_use]
    pub fn is_faulted(&self) -> bool {
        match &self.state {
            Some(State::Open { stream, .. }) => stream.is_faulted(),
            _ => false,
        }
    }

    /// The open stream's [`DeviceInfo::id`](lanmixer_audio::DeviceInfo::id)
    /// (for WASAPI the endpoint ID), or `None` without a device.
    #[must_use]
    pub fn device_id(&self) -> Option<&str> {
        match &self.state {
            Some(State::Open { stream, .. }) => Some(stream.id()),
            _ => None,
        }
    }

    /// The open stream's [`DeviceInfo::name`](lanmixer_audio::DeviceInfo::name), or `None` without a device.
    #[must_use]
    pub fn device_name(&self) -> Option<&str> {
        match &self.state {
            Some(State::Open { stream, .. }) => Some(stream.name()),
            _ => None,
        }
    }

    /// The `Mixer`, while there is no device (`None` while a callback owns
    /// it).
    #[must_use]
    pub fn mixer(&self) -> Option<&Mixer> {
        match &self.state {
            Some(State::NoDevice(m)) => Some(m),
            _ => None,
        }
    }

    /// How many times [`KernelSet::new`] ran (a reopen at the same rate
    /// clones the current set instead).
    #[must_use]
    pub fn kernel_builds(&self) -> u64 {
        self.kernel_builds
    }

    /// Opens `stream` (created stopped): validates its format and period,
    /// prepares the `Mixer` for it on this thread and starts it.
    ///
    /// # Errors
    ///
    /// See [`OpenError`]. On any error the stream is dropped and, except
    /// for [`OpenError::AlreadyOpen`], the host is in the no-device state
    /// with its `Mixer` (after a failed start, [`Mixer::on_device_lost`]
    /// has run again, so `device_open` is false; between
    /// [`Mixer::on_device_open`] and the failed `start` it was briefly
    /// true, with no block rendered).
    pub fn open(&mut self, mut stream: Box<dyn AudioPlayback>) -> Result<(), OpenError> {
        // Validation and the kernel build run before the Mixer is taken
        // out of `state`, so a panic in them cannot lose it; a panic in
        // `on_device_open` or `start` can (module docs, "Panics").
        let Some(current) = self.mixer() else {
            return Err(OpenError::AlreadyOpen);
        };
        validate(stream.as_ref())?;
        let format = stream.format();
        let fs = format.sample_rate;
        let kernels = match current.kernels() {
            Some(k) if k.fs_out() == fs => k.clone(),
            _ => {
                let k = KernelSet::new(fs);
                self.kernel_builds += 1;
                k
            }
        };
        let Some(State::NoDevice(mut mixer)) = self.state.take() else {
            unreachable_state()
        };
        // The previous set is dropped here, on the host thread.
        drop(mixer.on_device_open(fs, usize::from(format.channels), kernels));

        let (tx, home) = sync_channel(1);
        let mut cb = CallbackMixer {
            mixer: Some(mixer),
            home: tx,
        };
        let started = stream.start(Box::new(move |out: &mut [f32], info: &BlockInfo| {
            cb.render(out, info);
        }));
        match started {
            Ok(()) => {
                self.state = Some(State::Open { stream, home });
                Ok(())
            }
            Err(e) => {
                // `start` dropped the callback on this thread: the Mixer
                // is in the channel.
                drop(stream);
                let mut mixer = take_home(&home);
                mixer.on_device_lost();
                self.state = Some(State::NoDevice(mixer));
                Err(OpenError::Start(e))
            }
        }
    }

    /// The owner detected device loss: stops and drops the stream, takes
    /// the `Mixer` back and calls [`Mixer::on_device_lost`]. Then call
    /// [`Self::service`] every 10 ms until the next [`Self::open`]. A no-op
    /// without a device.
    ///
    /// # Errors
    ///
    /// The stream's `stop` error. The host is in the no-device state with
    /// its `Mixer` either way.
    pub fn device_lost(&mut self) -> Result<(), AudioError> {
        let (mixer, result) = match self.state.take() {
            Some(State::Open { stream, home }) => {
                let (mut mixer, result) = close(stream, &home);
                mixer.on_device_lost();
                (mixer, result)
            }
            Some(State::NoDevice(m)) => (m, Ok(())),
            None => unreachable_state(),
        };
        self.state = Some(State::NoDevice(mixer));
        result
    }

    /// One no-device service pass ([`Mixer::service`]). Returns false, and
    /// does nothing, while a device is open.
    pub fn service(&mut self) -> bool {
        match &mut self.state {
            Some(State::NoDevice(m)) => {
                m.service();
                true
            }
            _ => false,
        }
    }

    /// Stops the stream if one is open (as [`Self::device_lost`], ignoring
    /// its `stop` error) and returns the `Mixer`.
    #[must_use]
    pub fn shutdown(mut self) -> Box<Mixer> {
        match self.state.take() {
            Some(State::Open { stream, home }) => {
                let (mut mixer, _) = close(stream, &home);
                mixer.on_device_lost();
                mixer
            }
            Some(State::NoDevice(m)) => m,
            None => unreachable_state(),
        }
    }
}

/// Format and period checks of [`RenderHost::open`].
fn validate(stream: &dyn AudioPlayback) -> Result<(), OpenError> {
    let format = stream.format();
    let fs = format.sample_rate;
    if !KERNEL_RATES.contains(&fs) {
        return Err(OpenError::UnsupportedRate(fs));
    }
    if format.channels == 0 {
        return Err(OpenError::NoChannels);
    }
    let period_frames = stream.period_frames();
    let max_frames = max_period_frames(fs);
    if period_frames > max_frames {
        return Err(OpenError::PeriodTooLong {
            period_frames,
            max_frames,
        });
    }
    Ok(())
}

/// Stops and drops `stream`, then takes the `Mixer` its callback sent
/// home when it was dropped.
fn close(
    mut stream: Box<dyn AudioPlayback>,
    home: &Receiver<Box<Mixer>>,
) -> (Box<Mixer>, Result<(), AudioError>) {
    let result = stream.stop();
    drop(stream);
    (take_home(home), result)
}

/// The `Mixer` from the hand-off channel. The callback has been dropped
/// by now (the `stop` / `Drop` / failed-`start` contract of
/// [`AudioPlayback`]), and its `Drop` always sends the `Mixer`.
///
/// `Empty` means the backend broke that contract and the callback is still
/// alive. The host panics here; when the backend later drops the callback,
/// its `try_send` fails (this receiver is gone by then) and the `Mixer` is
/// dropped wherever the backend drops the callback, possibly on the audio
/// thread. Only a contract-breaking backend can reach that.
fn take_home(home: &Receiver<Box<Mixer>>) -> Box<Mixer> {
    match home.try_recv() {
        Ok(m) => m,
        Err(TryRecvError::Empty) => panic!(
            "audio backend broke the AudioPlayback contract: \
             the callback was not dropped by stop"
        ),
        Err(TryRecvError::Disconnected) => {
            panic!("render callback dropped without returning the Mixer")
        }
    }
}

#[cold]
fn unreachable_state() -> ! {
    unreachable!("render host state is only taken inside a method")
}

/// The callback's state: owns the `Mixer` and sends it home on drop.
struct CallbackMixer {
    /// `Some` until `Drop`.
    mixer: Option<Box<Mixer>>,
    home: SyncSender<Box<Mixer>>,
}

impl CallbackMixer {
    /// The callback body: FTZ/DAZ, then one [`Mixer::process`].
    #[inline]
    fn render(&mut self, out: &mut [f32], info: &BlockInfo) {
        denormals::enable();
        match self.mixer.as_mut() {
            Some(m) => m.process(info.timestamp_ns, out),
            None => out.fill(0.0),
        }
    }
}

impl Drop for CallbackMixer {
    /// Runs on the thread that stops or drops the stream (the host
    /// thread), never in a callback. The channel has one free slot per
    /// open, so the send cannot fail while the host waits on it.
    fn drop(&mut self) {
        if let Some(m) = self.mixer.take() {
            // A failed send drops the Mixer here, which is still the host
            // thread (the receiver is gone only if the host is too).
            let _ = self.home.try_send(m);
        }
    }
}
