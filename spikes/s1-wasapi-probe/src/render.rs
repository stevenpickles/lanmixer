//! Shared-mode, event-driven render streams: the timing probe (silence),
//! the loopback keepalive (silence) and the opt-in test tone.
//!
//! Silence is always written with `AUDCLNT_BUFFERFLAGS_SILENT`.

use std::f64::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_ENGINE_PERIODICITY_LOCKED, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, IAudioClient, IAudioClient3, IAudioClock,
    IAudioRenderClient, IMMDevice,
};
use windows::core::Interface;

use crate::win::{
    self, CoFormat, Ctx, Event, FormatInfo, Mmcss, Qpc, Res, SampleKind, activate_client,
    activate_client3, current_engine_period, mix_format,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeriodReq {
    /// `IAudioClient3::InitializeSharedAudioStream` at the engine minimum.
    Min,
    /// `IAudioClient::Initialize`, shared, event-driven, default period
    /// (the SPEC §6.1 fallback path).
    Default,
}

impl PeriodReq {
    pub fn name(self) -> &'static str {
        match self {
            PeriodReq::Min => "min",
            PeriodReq::Default => "default",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Content {
    Silence,
    /// Sine tone; amplitude is linear (≤ −40 dBFS is enforced by the CLI),
    /// with a linear fade in and out of `fade_ms`.
    Tone {
        amp: f64,
        hz: f64,
        fade_ms: f64,
    },
}

/// What the stream actually got after initialisation.
#[derive(Clone, Debug)]
pub struct RenderInit {
    pub path: String,
    pub fmt: FormatInfo,
    pub period_frames: u32,
    pub buffer_frames: u32,
    pub stream_latency_hns: i64,
    pub current_engine: Result<u32, String>,
    pub clock_freq: u64,
    pub mmcss: String,
    pub wait_timeout_ms: u32,
}

/// One render wake-up.
#[derive(Clone, Copy, Debug)]
pub struct Wake {
    /// QPC ticks immediately after the wait returned.
    pub t: i64,
    pub timed_out: bool,
    pub padding: u32,
    pub written: u32,
    /// `IAudioClock::GetPosition` in device-clock units, and its QPC stamp (100 ns).
    pub clock_pos: u64,
    pub clock_qpc_hns: u64,
}

/// Result of [`run`]: the init facts, the wake rows, and non-fatal warnings
/// (fade-out timeout, fade tail) that the report must also show.
pub type RunOut = (RenderInit, Vec<Wake>, Vec<String>);

/// Starts the engine stream and keeps it fed until `deadline`, the global
/// Ctrl+C flag or `stop` (whichever comes first). Must be called on a thread
/// with COM initialised. `ready` is called once the stream is running.
pub fn run(
    device: &IMMDevice,
    req: PeriodReq,
    content: Content,
    deadline: Option<Instant>,
    stop: Option<Arc<AtomicBool>>,
    ready: &mut dyn FnMut(&RenderInit),
) -> Res<RunOut> {
    let qpc = Qpc::new()?;
    let (client, fmt, path, period_frames) = init(device, req)?;
    let info = fmt.info();

    let ev = Event::new()?;
    // SAFETY: valid initialised client and event handle (owned by `ev`, outlives the stream).
    unsafe { client.SetEventHandle(ev.0) }.ctx("IAudioClient::SetEventHandle")?;
    // SAFETY: valid initialised client.
    let (rc, clock, buffer_frames, latency) = unsafe {
        let rc: IAudioRenderClient = client.GetService().ctx("GetService(IAudioRenderClient)")?;
        let clock: IAudioClock = client.GetService().ctx("GetService(IAudioClock)")?;
        let buf = client.GetBufferSize().ctx("IAudioClient::GetBufferSize")?;
        let lat = client
            .GetStreamLatency()
            .ctx("IAudioClient::GetStreamLatency")?;
        (rc, clock, buf, lat)
    };
    // SAFETY: valid clock.
    let clock_freq = unsafe { clock.GetFrequency() }.ctx("IAudioClock::GetFrequency")?;
    let current_engine = match client.cast::<IAudioClient3>() {
        Ok(c3) => current_engine_period(&c3),
        Err(e) => Err(format!("IAudioClient3 unavailable: {e}")),
    };

    // Pre-fill the whole buffer with silence (flag only, no sample writes).
    // SAFETY: requesting exactly the buffer size on a stopped, empty stream.
    unsafe {
        rc.GetBuffer(buffer_frames)
            .ctx("IAudioRenderClient::GetBuffer(prefill)")?;
        rc.ReleaseBuffer(buffer_frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
            .ctx("IAudioRenderClient::ReleaseBuffer(prefill)")?;
    }

    let (_mmcss, mmcss_txt) = Mmcss::pro_audio();
    let period_ms = period_frames as f64 * 1000.0 / info.rate as f64;
    let wait_timeout_ms = ((2.0 * period_ms).ceil() as u32).max(5);
    let init = RenderInit {
        path,
        fmt: info.clone(),
        period_frames,
        buffer_frames,
        stream_latency_hns: latency,
        current_engine,
        clock_freq,
        mmcss: mmcss_txt,
        wait_timeout_ms,
    };

    // SAFETY: initialised client.
    unsafe { client.Start() }.ctx("IAudioClient::Start")?;
    let _running = Running(client.clone());
    ready(&init);

    let mut tone = ToneState::new(content, info.rate, info.kind);
    let mut rows = Vec::with_capacity(if deadline.is_some() { 120_000 } else { 0 });
    // Wall-clock cap on the fade-out: if the engine stalls without an error,
    // `fill` never advances; give up after ~1 s instead of spinning forever.
    let mut fade_since: Option<Instant> = None;
    let mut warnings: Vec<String> = Vec::new();
    loop {
        let stop_now = win::stop_requested()
            || stop.as_ref().is_some_and(|s| s.load(Ordering::SeqCst))
            || deadline.is_some_and(|d| Instant::now() >= d);
        if stop_now {
            match tone.as_mut() {
                Some(t) if !t.done() => {
                    t.begin_fade_out();
                    let since = *fade_since.get_or_insert_with(Instant::now);
                    if since.elapsed() > Duration::from_secs(1) {
                        let w = "tone fade-out did not finish in 1 s; stopped early".to_string();
                        eprintln!("warning: {w}");
                        warnings.push(w);
                        break;
                    }
                }
                _ => break,
            }
        }
        let signalled = ev.wait(wait_timeout_ms)?;
        let t = qpc.now()?;
        // SAFETY: running stream; buffer pointers are used only within [0, avail).
        let (padding, written) = unsafe {
            let pad = client
                .GetCurrentPadding()
                .ctx("IAudioClient::GetCurrentPadding")?;
            let avail = buffer_frames.saturating_sub(pad);
            if avail > 0 {
                let p = rc.GetBuffer(avail).ctx("IAudioRenderClient::GetBuffer")?;
                let flags = match tone.as_mut() {
                    Some(ts) => {
                        let bytes = avail as usize * info.block_align as usize;
                        let buf = std::slice::from_raw_parts_mut(p, bytes);
                        ts.fill(buf, &info);
                        0u32
                    }
                    _ => AUDCLNT_BUFFERFLAGS_SILENT.0 as u32,
                };
                rc.ReleaseBuffer(avail, flags)
                    .ctx("IAudioRenderClient::ReleaseBuffer")?;
            }
            (pad, avail)
        };
        let (mut pos, mut pos_qpc) = (0u64, 0u64);
        // SAFETY: valid clock and out pointers.
        unsafe { clock.GetPosition(&mut pos, Some(&mut pos_qpc)) }
            .ctx("IAudioClock::GetPosition")?;
        if deadline.is_some() {
            rows.push(Wake {
                t,
                timed_out: !signalled,
                padding,
                written,
                clock_pos: pos,
                clock_qpc_hns: pos_qpc,
            });
        }
    }
    // After a tone's fade-out: queue one buffer of silence and let the engine
    // play out the already-queued tail, so `Stop()` does not cut the fade
    // short as a step.
    if tone.is_some() {
        // Best-effort: an error here must not discard a completed run.
        let tail = || -> Res<()> {
            // SAFETY: running stream; the buffer is filled only within [0, avail).
            unsafe {
                let pad = client
                    .GetCurrentPadding()
                    .ctx("IAudioClient::GetCurrentPadding(tail)")?;
                let avail = buffer_frames.saturating_sub(pad);
                if avail > 0 {
                    rc.GetBuffer(avail)
                        .ctx("IAudioRenderClient::GetBuffer(tail)")?;
                    rc.ReleaseBuffer(avail, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
                        .ctx("IAudioRenderClient::ReleaseBuffer(tail)")?;
                }
            }
            Ok(())
        };
        if let Err(e) = tail() {
            let w = format!("tone fade tail: {e}");
            eprintln!("warning: {w}");
            warnings.push(w);
        }
        let drain_ms = (buffer_frames as f64 * 1000.0 / info.rate as f64).ceil() as u64 + 5;
        std::thread::sleep(Duration::from_millis(drain_ms));
    }
    Ok((init, rows, warnings))
}

/// Stops the stream on drop (also on error paths and Ctrl+C).
struct Running(IAudioClient);

impl Drop for Running {
    fn drop(&mut self) {
        // SAFETY: valid client; Stop on a stopped stream returns S_FALSE.
        if let Err(e) = unsafe { self.0.Stop() } {
            eprintln!("warning: IAudioClient::Stop failed: {e}");
        }
    }
}

fn init(device: &IMMDevice, req: PeriodReq) -> Res<(IAudioClient, CoFormat, String, u32)> {
    if req == PeriodReq::Min {
        match init_min(device) {
            Ok(x) => return Ok(x),
            Err(e) => {
                let (c, f, p, n) = init_default(device)?;
                return Ok((
                    c,
                    f,
                    format!("{p} [fallback: min-period init failed: {e}]"),
                    n,
                ));
            }
        }
    }
    init_default(device)
}

fn init_min(device: &IMMDevice) -> Res<(IAudioClient, CoFormat, String, u32)> {
    let c3 = activate_client3(device)?;
    let fmt = mix_format(&c3)?;
    let (mut def, mut fund, mut min, mut max) = (0u32, 0u32, 0u32, 0u32);
    // SAFETY: valid client, format pointer and out pointers.
    unsafe { c3.GetSharedModeEnginePeriod(fmt.0, &mut def, &mut fund, &mut min, &mut max) }
        .ctx("GetSharedModeEnginePeriod")?;
    // SAFETY: valid, uninitialised client; shared mode only.
    let r = unsafe {
        c3.InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, min, fmt.0, None)
    };
    match r {
        Ok(()) => {
            let client: IAudioClient = c3.cast().ctx("cast IAudioClient3 -> IAudioClient")?;
            Ok((
                client,
                fmt,
                format!("IAudioClient3::InitializeSharedAudioStream(EVENTCALLBACK, {min} frames)"),
                min,
            ))
        }
        Err(e) if e.code() == AUDCLNT_E_ENGINE_PERIODICITY_LOCKED => {
            // Another low-latency stream holds the engine at its own period:
            // join it at that period on a fresh client.
            let cur = current_engine_period(&c3)?;
            let c3b = activate_client3(device)?;
            // SAFETY: valid, uninitialised client; shared mode only.
            unsafe {
                c3b.InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, cur, fmt.0, None)
            }
            .ctx("InitializeSharedAudioStream(current period after PERIODICITY_LOCKED)")?;
            let client: IAudioClient = c3b.cast().ctx("cast IAudioClient3 -> IAudioClient")?;
            Ok((
                client,
                fmt,
                format!(
                    "IAudioClient3::InitializeSharedAudioStream at locked engine period {cur} \
                     (min {min} refused: ENGINE_PERIODICITY_LOCKED)"
                ),
                cur,
            ))
        }
        Err(e) => Err(format!(
            "InitializeSharedAudioStream({min}) failed: HRESULT 0x{:08X} ({})",
            e.code().0,
            e.message()
        )),
    }
}

fn init_default(device: &IMMDevice) -> Res<(IAudioClient, CoFormat, String, u32)> {
    let c = activate_client(device)?;
    let fmt = mix_format(&c)?;
    let rate = fmt.info().rate;
    let mut def = 0i64;
    // SAFETY: valid client and out pointer.
    unsafe { c.GetDevicePeriod(Some(&mut def), None) }.ctx("GetDevicePeriod")?;
    // SAFETY: valid, uninitialised client; shared mode only, default buffer/period.
    unsafe {
        c.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            0,
            0,
            fmt.0,
            None,
        )
    }
    .ctx("IAudioClient::Initialize(SHARED, EVENTCALLBACK, 0, 0)")?;
    let frames = ((def as f64) * rate as f64 / 1e7).round() as u32;
    Ok((
        c,
        fmt,
        "IAudioClient::Initialize(SHARED, EVENTCALLBACK, default period)".into(),
        frames,
    ))
}

struct ToneState {
    amp: f64,
    step: f64,
    phase: f64,
    fade: u64,
    n: u64,
    /// Frame index at which the fade-out completes, once requested.
    end: Option<u64>,
}

impl ToneState {
    fn new(c: Content, rate: u32, kind: SampleKind) -> Option<Self> {
        match c {
            // An unsupported mix format cannot carry a tone: stay silent
            // rather than wait for a fade that never runs.
            Content::Silence => None,
            Content::Tone { .. } if kind == SampleKind::Unsupported => None,
            Content::Tone { amp, hz, fade_ms } => Some(ToneState {
                amp,
                step: TAU * hz / rate as f64,
                phase: 0.0,
                fade: ((fade_ms * rate as f64 / 1000.0).round() as u64).max(1),
                n: 0,
                end: None,
            }),
        }
    }

    fn begin_fade_out(&mut self) {
        if self.end.is_none() {
            self.end = Some(self.n + self.fade);
        }
    }

    fn done(&self) -> bool {
        self.end.is_some_and(|e| self.n >= e)
    }

    fn gain(&self) -> f64 {
        let fin = (self.n as f64 / self.fade as f64).min(1.0);
        let fout = match self.end {
            Some(e) => (e.saturating_sub(self.n) as f64 / self.fade as f64).min(1.0),
            None => 1.0,
        };
        fin.min(fout)
    }

    fn fill(&mut self, buf: &mut [u8], f: &FormatInfo) {
        let ch = f.channels as usize;
        let bps = f.block_align as usize / ch.max(1);
        for frame in buf.chunks_exact_mut(f.block_align as usize) {
            let v = self.amp * self.gain() * self.phase.sin();
            self.phase = (self.phase + self.step) % TAU;
            self.n += 1;
            for s in frame.chunks_exact_mut(bps).take(ch) {
                match f.kind {
                    SampleKind::F32 => s[..4].copy_from_slice(&(v as f32).to_le_bytes()),
                    SampleKind::I16 => {
                        s[..2].copy_from_slice(&((v * 32767.0) as i16).to_le_bytes())
                    }
                    SampleKind::I24 => {
                        s[..3].copy_from_slice(&((v * 8_388_607.0) as i32).to_le_bytes()[..3])
                    }
                    SampleKind::I32 => {
                        s[..4].copy_from_slice(&((v * 2_147_483_647.0) as i32).to_le_bytes())
                    }
                    SampleKind::Unsupported => s.fill(0),
                }
            }
        }
    }
}
