//! WASAPI loopback capture, optionally with a silent render keepalive and
//! an opt-in test tone running on their own threads.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_LOOPBACK, IAudioCaptureClient, IAudioClient, IMMDevice,
};

use crate::render::{self, Content, PeriodReq, RenderInit};
use crate::win::{
    self, ComGuard, Ctx, Event, FormatInfo, Qpc, Res, SampleKind, activate_client, mix_format,
};

/// Loopback buffer duration requested (100 ms): large enough not to overflow
/// in polling mode.
const CAPTURE_BUFFER_HNS: i64 = 1_000_000;
pub const WINDOW_S: f64 = 10.0;

#[derive(Clone, Copy, Debug)]
pub struct Packet {
    /// QPC ticks right after GetBuffer returned.
    pub t: i64,
    pub dev_qpc_hns: u64,
    pub devpos: u64,
    pub frames: u32,
    pub flags: u32,
    pub sumsq: f64,
    pub peak: f64,
}

pub struct Loopback {
    pub mode: String,
    pub fmt: FormatInfo,
    pub buffer_frames: u32,
    pub keepalive: Option<RenderInit>,
    pub tone: Option<RenderInit>,
    /// Side-stream (keepalive/tone) failures and warnings seen during or at
    /// the end of the capture; the report must show them.
    pub side_issues: Vec<String>,
    pub packets: Vec<Packet>,
    pub events: u64,
    pub timeouts: u64,
    pub window_events: Vec<u64>,
    pub window_packets: Vec<u64>,
    pub start: i64,
    pub end: i64,
    pub qpc: Qpc,
}

/// A render stream on its own COM thread, stopped via a flag.
struct Side {
    name: &'static str,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<Res<Vec<String>>>>,
}

impl Side {
    fn start(
        name: &'static str,
        endpoint_id: &str,
        req: PeriodReq,
        content: Content,
    ) -> Res<(Self, RenderInit)> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<RenderInit>();
        let id = endpoint_id.to_string();
        let s2 = stop.clone();
        let handle = std::thread::spawn(move || -> Res<Vec<String>> {
            let _com = ComGuard::init()?;
            let en = win::enumerator()?;
            let dev = win::device_by_id(&en, &id)?;
            let mut on_ready = |i: &RenderInit| {
                let _ = tx.send(i.clone());
            };
            render::run(&dev, req, content, None, Some(s2), &mut on_ready).map(|r| r.2)
        });
        let mut side = Side {
            name,
            stop,
            handle: Some(handle),
        };
        match rx.recv_timeout(Duration::from_secs(3)) {
            Ok(init) => Ok((side, init)),
            Err(_) => {
                let err = side
                    .finish()
                    .err()
                    .unwrap_or_else(|| "did not start in 3 s".into());
                Err(err)
            }
        }
    }

    fn finish(&mut self) -> Res<Vec<String>> {
        self.stop.store(true, Ordering::SeqCst);
        match self.handle.take() {
            Some(h) => h.join().map_err(|_| "render thread panicked".to_string())?,
            None => Ok(Vec::new()),
        }
    }
}

impl Drop for Side {
    fn drop(&mut self) {
        if let Err(e) = self.finish() {
            eprintln!("warning: side stream ({}): {e}", self.name);
        }
    }
}

pub fn run(
    endpoint_id: &str,
    device: &IMMDevice,
    seconds: f64,
    keepalive: bool,
    tone: Option<Content>,
) -> Res<Loopback> {
    let qpc = Qpc::new()?;
    let mut sides = Vec::new();
    let ka = if keepalive {
        let (s, i) = Side::start("keepalive", endpoint_id, PeriodReq::Min, Content::Silence)
            .map_err(|e| format!("keepalive: {e}"))?;
        sides.push(s);
        Some(i)
    } else {
        None
    };
    let tone_init = match tone {
        Some(c) => {
            let (s, i) = Side::start("tone", endpoint_id, PeriodReq::Default, c)
                .map_err(|e| format!("tone: {e}"))?;
            sides.push(s);
            Some(i)
        }
        None => None,
    };
    if !sides.is_empty() {
        std::thread::sleep(Duration::from_millis(300));
    }

    let (client, fmt, ev, mode) = init_capture(device)?;
    let info = fmt.info();
    // SAFETY: valid, initialised client.
    let (cap, buffer_frames) = unsafe {
        let cap: IAudioCaptureClient =
            client.GetService().ctx("GetService(IAudioCaptureClient)")?;
        let buf = client
            .GetBufferSize()
            .ctx("IAudioClient::GetBufferSize(loopback)")?;
        (cap, buf)
    };

    let n_windows = (seconds / WINDOW_S).ceil().max(1.0) as usize;
    let mut out = Loopback {
        mode,
        fmt: info.clone(),
        buffer_frames,
        keepalive: ka,
        tone: tone_init,
        side_issues: Vec::new(),
        packets: Vec::with_capacity(200_000),
        events: 0,
        timeouts: 0,
        window_events: vec![0; n_windows],
        window_packets: vec![0; n_windows],
        start: 0,
        end: 0,
        qpc,
    };
    let win_ticks = (WINDOW_S * qpc.freq as f64) as i64;

    // SAFETY: initialised client.
    unsafe { client.Start() }.ctx("IAudioClient::Start(loopback)")?;
    let _running = Running(client.clone());
    let deadline = Instant::now() + Duration::from_secs_f64(seconds);
    out.start = qpc.now()?;
    while Instant::now() < deadline && !win::stop_requested() {
        let widx = |t: i64| (((t - out.start) / win_ticks) as usize).min(n_windows - 1);
        match &ev {
            Some(e) => {
                if e.wait(100)? {
                    out.events += 1;
                    let w = widx(qpc.now()?);
                    out.window_events[w] += 1;
                } else {
                    out.timeouts += 1;
                }
            }
            None => std::thread::sleep(Duration::from_millis(1)),
        }
        loop {
            // SAFETY: running capture stream.
            let n = unsafe { cap.GetNextPacketSize() }.ctx("GetNextPacketSize")?;
            if n == 0 {
                break;
            }
            let mut data: *mut u8 = std::ptr::null_mut();
            let (mut frames, mut flags, mut devpos, mut qpcpos) = (0u32, 0u32, 0u64, 0u64);
            // SAFETY: valid out pointers; the buffer is released below before the next GetBuffer.
            unsafe {
                cap.GetBuffer(
                    &mut data,
                    &mut frames,
                    &mut flags,
                    Some(&mut devpos),
                    Some(&mut qpcpos),
                )
            }
            .ctx("IAudioCaptureClient::GetBuffer")?;
            let t = qpc.now()?;
            let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
            let (sumsq, peak) = if silent || data.is_null() {
                (0.0, 0.0)
            } else {
                let bytes = frames as usize * info.block_align as usize;
                // SAFETY: WASAPI guarantees `frames * nBlockAlign` readable bytes until ReleaseBuffer.
                let buf = unsafe { std::slice::from_raw_parts(data, bytes) };
                energy(buf, &info)
            };
            // SAFETY: releasing exactly the frames obtained.
            unsafe { cap.ReleaseBuffer(frames) }.ctx("IAudioCaptureClient::ReleaseBuffer")?;
            out.window_packets[widx(t)] += 1;
            out.packets.push(Packet {
                t,
                dev_qpc_hns: qpcpos,
                devpos,
                frames,
                flags,
                sumsq,
                peak,
            });
        }
    }
    out.end = qpc.now()?;
    drop(_running);
    // Best-effort: a side-stream error must not discard a completed capture.
    for mut s in sides {
        match s.finish() {
            Ok(ws) => out
                .side_issues
                .extend(ws.into_iter().map(|w| format!("{}: {w}", s.name))),
            Err(e) => {
                eprintln!("warning: side stream ({}): {e}", s.name);
                out.side_issues
                    .push(format!("{} stream FAILED: {e}", s.name));
            }
        }
    }
    Ok(out)
}

struct Running(IAudioClient);

impl Drop for Running {
    fn drop(&mut self) {
        // SAFETY: valid client; Stop on a stopped stream returns S_FALSE.
        if let Err(e) = unsafe { self.0.Stop() } {
            eprintln!("warning: IAudioClient::Stop(loopback) failed: {e}");
        }
    }
}

/// Event-driven loopback; falls back to polling if event init fails.
fn init_capture(device: &IMMDevice) -> Res<(IAudioClient, win::CoFormat, Option<Event>, String)> {
    let c = activate_client(device)?;
    let fmt = mix_format(&c)?;
    // SAFETY: valid, uninitialised client; shared mode only.
    let r = unsafe {
        c.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            CAPTURE_BUFFER_HNS,
            0,
            fmt.0,
            None,
        )
    }
    .ctx("Initialize(LOOPBACK|EVENTCALLBACK)");
    let ev_err = match r {
        Ok(()) => {
            let ev = Event::new()?;
            // SAFETY: valid client and event (kept alive with the client).
            match unsafe { c.SetEventHandle(ev.0) }.ctx("SetEventHandle(loopback)") {
                Ok(()) => return Ok((c, fmt, Some(ev), "event-driven".into())),
                Err(e) => e,
            }
        }
        Err(e) => e,
    };
    let c = activate_client(device)?;
    // SAFETY: valid, uninitialised client; shared mode only.
    unsafe {
        c.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            CAPTURE_BUFFER_HNS,
            0,
            fmt.0,
            None,
        )
    }
    .ctx("Initialize(LOOPBACK, polling)")?;
    Ok((
        c,
        fmt,
        None,
        format!("polling 1 ms (event init failed: {ev_err})"),
    ))
}

/// Sum of squares (full-scale = 1.0) and peak over all samples of a packet.
fn energy(buf: &[u8], f: &FormatInfo) -> (f64, f64) {
    let ch = f.channels as usize;
    if ch == 0 || f.block_align == 0 {
        return (0.0, 0.0);
    }
    let bps = f.block_align as usize / ch;
    let mut ss = 0.0;
    let mut pk: f64 = 0.0;
    for frame in buf.chunks_exact(f.block_align as usize) {
        for s in frame.chunks_exact(bps).take(ch) {
            let v = match f.kind {
                SampleKind::F32 => f32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64,
                SampleKind::I16 => i16::from_le_bytes([s[0], s[1]]) as f64 / 32768.0,
                SampleKind::I24 => {
                    (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f64 / 8_388_608.0
                }
                SampleKind::I32 => {
                    i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64 / 2_147_483_648.0
                }
                SampleKind::Unsupported => 0.0,
            };
            ss += v * v;
            pk = pk.max(v.abs());
        }
    }
    (ss, pk)
}
