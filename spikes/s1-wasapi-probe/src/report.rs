//! Markdown report sections and CSV output for each phase.

use std::fmt::Write as _;
use std::path::Path;

use crate::capture::{Loopback, WINDOW_S};
use crate::render::{RenderInit, Wake};
use crate::stats::{counts, deviation_histogram, linear_fit, mode, residual_stats, summarize};
use crate::win::{Endpoint, EngineInfo, Res, SampleKind, hns_to_ms, redact};

/// Render wakes in the first second are excluded from statistics (warm-up).
const WARMUP_S: f64 = 1.0;

pub fn ms(frames: u32, rate: u32) -> f64 {
    frames as f64 * 1000.0 / rate as f64
}

pub fn dbfs(x: f64) -> String {
    if x <= 0.0 {
        "-inf".into()
    } else {
        format!("{:.1}", 20.0 * x.log10())
    }
}

pub fn endpoint_section(s: &mut String, e: &Endpoint, info: &Res<EngineInfo>) {
    let _ = writeln!(
        s,
        "### Endpoint {}{}: {}\n",
        e.index,
        if e.is_default { " (default)" } else { "" },
        redact(&e.name)
    );
    let _ = writeln!(s, "- id: `{}`", redact(&e.id));
    match info {
        Err(err) => {
            let _ = writeln!(s, "- engine info unavailable: {err}\n");
        }
        Ok(i) => {
            let r = i.mix.rate;
            let _ = writeln!(s, "- mix format: {}", i.mix.describe());
            let _ = writeln!(
                s,
                "- GetDevicePeriod: default {:.3} ms, min {:.3} ms",
                hns_to_ms(i.dev_period_default_hns),
                hns_to_ms(i.dev_period_min_hns)
            );
            match &i.engine {
                Ok((d, f, mn, mx)) => {
                    let _ = writeln!(
                        s,
                        "- GetSharedModeEnginePeriod (frames): default {d} ({:.3} ms), \
                         fundamental {f} ({:.3} ms), min {mn} ({:.3} ms), max {mx} ({:.3} ms)",
                        ms(*d, r),
                        ms(*f, r),
                        ms(*mn, r),
                        ms(*mx, r)
                    );
                }
                Err(err) => {
                    let _ = writeln!(s, "- GetSharedModeEnginePeriod: {err}");
                }
            }
            match &i.current_engine {
                Ok(c) => {
                    let _ = writeln!(
                        s,
                        "- GetCurrentSharedModeEnginePeriod (before probe streams): {c} frames ({:.3} ms)",
                        ms(*c, r)
                    );
                }
                Err(err) => {
                    let _ = writeln!(s, "- GetCurrentSharedModeEnginePeriod: {err}");
                }
            }
            let _ = writeln!(s);
        }
    }
}

pub fn init_lines(s: &mut String, i: &RenderInit) {
    let r = i.fmt.rate;
    let _ = writeln!(s, "- init: {}", i.path);
    let _ = writeln!(s, "- format: {}", i.fmt.describe());
    let _ = writeln!(
        s,
        "- period used: {} frames ({:.3} ms); wait timeout {} ms",
        i.period_frames,
        ms(i.period_frames, r),
        i.wait_timeout_ms
    );
    let _ = writeln!(
        s,
        "- post-init GetBufferSize: {} frames ({:.3} ms)",
        i.buffer_frames,
        ms(i.buffer_frames, r)
    );
    let _ = writeln!(
        s,
        "- post-init GetStreamLatency: {:.3} ms",
        hns_to_ms(i.stream_latency_hns)
    );
    match &i.current_engine {
        Ok(c) => {
            let _ = writeln!(
                s,
                "- post-init GetCurrentSharedModeEnginePeriod: {c} frames ({:.3} ms)",
                ms(*c, r)
            );
        }
        Err(e) => {
            let _ = writeln!(s, "- post-init GetCurrentSharedModeEnginePeriod: {e}");
        }
    }
    let _ = writeln!(
        s,
        "- IAudioClock frequency: {} Hz; MMCSS: {}",
        i.clock_freq, i.mmcss
    );
}

/// Key numbers of a render run, for the summary table.
pub struct RenderKey {
    pub name: String,
    pub period_ms: f64,
    pub buffer_ms: f64,
    pub latency_ms: f64,
    pub p50: f64,
    pub p99: f64,
    pub max: f64,
    pub timeouts: usize,
    pub wake_rms: f64,
    pub clock_rms: f64,
}

pub fn render_section(
    s: &mut String,
    name: &str,
    i: &RenderInit,
    rows: &[Wake],
    qpc_freq: i64,
    csv: &Path,
) -> Res<RenderKey> {
    let rate = i.fmt.rate as f64;
    let to_us = |t: i64| t as f64 * 1e6 / qpc_freq as f64;
    let _ = writeln!(s, "### Render, {name} period (silence)\n");
    init_lines(s, i);
    if rows.len() < 3 {
        let _ = writeln!(s, "\nToo few wakes ({}) for statistics.\n", rows.len());
        return Err(format!("render {name}: too few wakes"));
    }
    let t0 = rows[0].t;
    // Cumulative frames consumed by the engine at each wake:
    // prefill + frames written before this wake − padding at this wake.
    let mut written_before = i.buffer_frames as u64;
    let mut consumed = Vec::with_capacity(rows.len());
    for r in rows {
        consumed.push(written_before as f64 - r.padding as f64);
        written_before += r.written as u64;
    }
    let start = rows
        .iter()
        .position(|r| to_us(r.t - t0) >= WARMUP_S * 1e6)
        .unwrap_or(0);
    let body = &rows[start..];
    let intervals: Vec<f64> = body.windows(2).map(|w| to_us(w[1].t - w[0].t)).collect();
    let nominal_us = i.period_frames as f64 * 1e6 / rate;
    let st = summarize(&intervals);
    let timeouts = rows.iter().filter(|r| r.timed_out).count();
    let dur = to_us(rows[rows.len() - 1].t - t0) / 1e6;
    let _ = writeln!(
        s,
        "- run: {:.1} s, {} wakes ({} timed out), first {:.0} s excluded from stats",
        dur,
        rows.len(),
        timeouts,
        WARMUP_S
    );
    let _ = writeln!(s, "- inter-wake interval: {}", st.line("us"));
    let wr: Vec<u32> = body.iter().map(|r| r.written).collect();
    let wc = counts(&wr);
    let _ = writeln!(
        s,
        "- frames written per wake: min {} / mode {} / max {}; padding at wake min {} / max {}",
        wr.iter().min().copied().unwrap_or(0),
        mode(&wc).unwrap_or(0),
        wr.iter().max().copied().unwrap_or(0),
        body.iter().map(|r| r.padding).min().unwrap_or(0),
        body.iter().map(|r| r.padding).max().unwrap_or(0)
    );
    let _ = writeln!(s, "\nInter-wake histogram:\n");
    let _ = writeln!(s, "{}", deviation_histogram(&intervals, nominal_us));

    // OI-3: (a) QPC at wake vs cumulative consumed frames; (b) IAudioClock
    // position vs its own QPC stamp. Both fitted as t = a + b·frames.
    let _ = writeln!(
        s,
        "OI-3 timestamp quality (residuals against a linear fit t = a + b*frames):\n"
    );
    let _ = writeln!(
        s,
        "| series | n | rms us | p99 abs us | max abs us | rate vs nominal ppm |"
    );
    let _ = writeln!(s, "| :--- | ---: | ---: | ---: | ---: | ---: |");
    let mut wake_rms = f64::NAN;
    let mut clock_rms = f64::NAN;
    let tw: Vec<f64> = body.iter().map(|r| to_us(r.t - t0)).collect();
    let xw: Vec<f64> = consumed[start..].to_vec();
    if let Some((b, res)) = linear_fit(&xw, &tw) {
        let (rms, p99, max) = residual_stats(&res);
        wake_rms = rms;
        let ppm = (1e6 / b / rate - 1.0) * 1e6;
        let _ = writeln!(
            s,
            "| (a) QPC at wake vs frames consumed | {} | {rms:.1} | {p99:.1} | {max:.1} | ≈ {ppm:+.0} ±1 |",
            res.len()
        );
    }
    let freq = i.clock_freq.max(1) as f64;
    let xc: Vec<f64> = body
        .iter()
        .map(|r| r.clock_pos as f64 * rate / freq)
        .collect();
    let tc: Vec<f64> = body
        .iter()
        .map(|r| r.clock_qpc_hns as f64 / 10.0 - to_us(t0))
        .collect();
    if let Some((b, res)) = linear_fit(&xc, &tc) {
        let (rms, p99, max) = residual_stats(&res);
        clock_rms = rms;
        let ppm = (1e6 / b / rate - 1.0) * 1e6;
        let _ = writeln!(
            s,
            "| (b) IAudioClock::GetPosition vs its QPC stamp | {} | {rms:.1} | {p99:.1} | {max:.1} | ≈ {ppm:+.0} ±1 |",
            res.len()
        );
    }
    let lag: Vec<f64> = body
        .iter()
        .map(|r| to_us(r.t) - r.clock_qpc_hns as f64 / 10.0)
        .collect();
    let _ = writeln!(
        s,
        "\n- wake QPC minus GetPosition QPC stamp: {}",
        summarize(&lag).line("us")
    );
    let pos_minus_consumed: Vec<f64> = body
        .iter()
        .zip(&consumed[start..])
        .map(|(r, c)| r.clock_pos as f64 * rate / freq - c)
        .collect();
    let _ = writeln!(
        s,
        "- GetPosition frames minus frames consumed (padding view): {}\n",
        summarize(&pos_minus_consumed).line("frames")
    );

    let mut c = String::from(
        "idx,t_us,interval_us,timed_out,padding,written,consumed,clock_pos_frames,clock_qpc_us\n",
    );
    for (k, r) in rows.iter().enumerate() {
        let iv = if k == 0 {
            0.0
        } else {
            to_us(r.t - rows[k - 1].t)
        };
        let _ = writeln!(
            c,
            "{k},{:.1},{:.1},{},{},{},{:.0},{:.1},{:.1}",
            to_us(r.t - t0),
            iv,
            r.timed_out as u8,
            r.padding,
            r.written,
            consumed[k],
            r.clock_pos as f64 * rate / freq,
            r.clock_qpc_hns as f64 / 10.0 - to_us(t0)
        );
    }
    // A CSV write failure must not lose the report: log it and carry on.
    match std::fs::write(csv, c) {
        Ok(()) => {
            let _ = writeln!(s, "- raw CSV: `{}`\n", file_name(csv));
        }
        Err(e) => {
            eprintln!("warning: write {}: {e}", csv.display());
            let _ = writeln!(s, "- raw CSV: NOT WRITTEN ({e})\n");
        }
    }
    Ok(RenderKey {
        name: name.into(),
        period_ms: nominal_us / 1000.0,
        buffer_ms: ms(i.buffer_frames, i.fmt.rate),
        latency_ms: hns_to_ms(i.stream_latency_hns),
        p50: st.p50,
        p99: st.p99,
        max: st.max,
        timeouts,
        wake_rms,
        clock_rms,
    })
}

/// Key numbers of a loopback run.
pub struct LoopKey {
    pub name: String,
    pub frames_min: u32,
    pub frames_mode: u32,
    pub frames_max: u32,
    pub ev_per_10s: String,
    pub max_gap_ms: f64,
    pub jitter_p99: f64,
    pub rms_dbfs: String,
    pub rms: f64,
    pub peak: f64,
    pub observed: &'static str,
}

pub fn loopback_section(
    s: &mut String,
    name: &str,
    declared_signal: &str,
    lb: &Loopback,
    volume: &Res<(f32, f32, bool)>,
    csv: &Path,
) -> Res<LoopKey> {
    let q = lb.qpc;
    let rate = lb.fmt.rate;
    let _ = writeln!(s, "### Loopback, {name}\n");
    let _ = writeln!(s, "- capture mode: {}", lb.mode);
    let _ = writeln!(s, "- format: {}", lb.fmt.describe());
    let _ = writeln!(
        s,
        "- capture buffer: {} frames ({:.3} ms)",
        lb.buffer_frames,
        ms(lb.buffer_frames, rate)
    );
    match &lb.keepalive {
        Some(k) => {
            let _ = writeln!(
                s,
                "- keepalive: ON, {} frames ({:.3} ms), {}",
                k.period_frames,
                ms(k.period_frames, k.fmt.rate),
                k.path
            );
            if let Ok(c) = &k.current_engine {
                let _ = writeln!(s, "- engine period with keepalive running: {c} frames");
            }
        }
        None => {
            let _ = writeln!(s, "- keepalive: OFF");
        }
    }
    if let Some(t) = &lb.tone {
        if t.fmt.kind == SampleKind::Unsupported {
            let _ = writeln!(
                s,
                "- test tone: NO TONE PLAYED (the mix format is not one the probe can write); {}",
                t.path
            );
        } else {
            let _ = writeln!(s, "- test tone: ON ({})", t.path);
        }
    }
    if !lb.side_issues.is_empty() {
        let _ = writeln!(
            s,
            "- **WARNING: side-stream problem; the keepalive/tone state above may not have held for the whole capture:**"
        );
        for w in &lb.side_issues {
            let _ = writeln!(s, "  - {w}");
        }
    }
    match volume {
        Ok((sc, db, m)) => {
            let _ = writeln!(
                s,
                "- endpoint volume (read-only): scalar {sc:.3}, {db:.2} dB, mute {m}"
            );
        }
        Err(e) => {
            let _ = writeln!(s, "- endpoint volume: {e}");
        }
    }
    let _ = writeln!(s, "- declared signal: {declared_signal}");

    let p = &lb.packets;
    let elapsed = q.ticks_to_us(lb.end - lb.start) / 1e6;
    let fr: Vec<u32> = p.iter().map(|x| x.frames).collect();
    let fc = counts(&fr);
    let total_frames: u64 = fr.iter().map(|&f| f as u64).sum();
    let (mut silent, mut disc, mut tserr, mut other) = (0, 0, 0, 0);
    for x in p {
        if x.flags & 2 != 0 {
            silent += 1;
        }
        if x.flags & 1 != 0 {
            disc += 1;
        }
        if x.flags & 4 != 0 {
            tserr += 1;
        }
        if x.flags & !7 != 0 {
            other += 1;
        }
    }
    let _ = writeln!(
        s,
        "- run {:.1} s: {} packets, {} frames ({:.1}% of wall-clock frames)",
        elapsed,
        p.len(),
        total_frames,
        100.0 * total_frames as f64 / (elapsed * rate as f64).max(1.0)
    );
    let fmin = fr.iter().min().copied().unwrap_or(0);
    let fmax = fr.iter().max().copied().unwrap_or(0);
    let fmode = mode(&fc).unwrap_or(0);
    let _ = writeln!(
        s,
        "- frames per GetBuffer: min {fmin} / mode {fmode} ({:.3} ms) / max {fmax}",
        ms(fmode, rate)
    );
    let mut top: Vec<(u32, usize)> = fc.iter().map(|(k, v)| (*k, *v)).collect();
    top.sort_by_key(|x| std::cmp::Reverse(x.1));
    let top: Vec<String> = top
        .iter()
        .take(8)
        .map(|(k, v)| format!("{k}x{v}"))
        .collect();
    let _ = writeln!(
        s,
        "- frame-count distribution (top 8, frames x packets): {}",
        top.join(", ")
    );
    let _ = writeln!(
        s,
        "- flags: SILENT {silent}, DATA_DISCONTINUITY {disc}, TIMESTAMP_ERROR {tserr}, other {other}"
    );
    let _ = writeln!(
        s,
        "- events {} (wait timeouts at 100 ms: {}); events per {WINDOW_S:.0} s window: {:?}; packets per window: {:?}",
        lb.events, lb.timeouts, lb.window_events, lb.window_packets
    );
    let tus: Vec<f64> = p.iter().map(|x| q.ticks_to_us(x.t - lb.start)).collect();
    let mut gaps: Vec<f64> = tus.windows(2).map(|w| w[1] - w[0]).collect();
    if let Some(first) = tus.first() {
        gaps.push(*first);
    }
    match tus.last() {
        Some(last) => gaps.push(q.ticks_to_us(lb.end - lb.start) - last),
        // No packet at all: the whole run is one stall.
        None => gaps.push(q.ticks_to_us(lb.end - lb.start)),
    }
    let max_gap_ms = gaps.iter().copied().fold(0.0, f64::max) / 1000.0;
    let stalls = gaps.iter().filter(|g| **g > 100_000.0).count();
    let _ = writeln!(
        s,
        "- stall check: longest gap without a packet {max_gap_ms:.1} ms; gaps > 100 ms: {stalls}"
    );
    let dev: Vec<f64> = p
        .windows(2)
        .filter(|w| w[0].dev_qpc_hns != 0 && w[1].dev_qpc_hns != 0)
        .map(|w| (w[1].dev_qpc_hns as f64 - w[0].dev_qpc_hns as f64) / 10.0)
        .collect();
    let host: Vec<f64> = tus.windows(2).map(|w| w[1] - w[0]).collect();
    let sd = summarize(&dev);
    let _ = writeln!(
        s,
        "- inter-packet interval, packet QPC stamps: {}",
        sd.line("us")
    );
    let _ = writeln!(
        s,
        "- inter-packet interval, QPC at GetBuffer: {}",
        summarize(&host).line("us")
    );
    let sumsq: f64 = p.iter().map(|x| x.sumsq).sum();
    let ns = total_frames as f64 * lb.fmt.channels as f64;
    let rms = if ns > 0.0 { (sumsq / ns).sqrt() } else { 0.0 };
    let peak = p.iter().map(|x| x.peak).fold(0.0, f64::max);
    let observed = if p.is_empty() {
        "no data (stalled)"
    } else if peak == 0.0 {
        "digital silence"
    } else if peak < 1e-6 {
        "near-silence (peak < -120 dBFS)"
    } else {
        "signal present"
    };
    let _ = writeln!(
        s,
        "- level: RMS {} dBFS, peak {} dBFS -> observed: {observed}",
        dbfs(rms),
        dbfs(peak)
    );

    let mut c = String::from("idx,t_us,dev_qpc_us,devpos,frames,flags,rms_dbfs,peak_dbfs\n");
    let dq0 = p
        .first()
        .map(|x| x.dev_qpc_hns as f64 / 10.0)
        .unwrap_or(0.0);
    for (k, x) in p.iter().enumerate() {
        let n = x.frames as f64 * lb.fmt.channels as f64;
        let r = if n > 0.0 { (x.sumsq / n).sqrt() } else { 0.0 };
        let _ = writeln!(
            c,
            "{k},{:.1},{:.1},{},{},{},{},{}",
            tus[k],
            x.dev_qpc_hns as f64 / 10.0 - dq0,
            x.devpos,
            x.frames,
            x.flags,
            dbfs(r),
            dbfs(x.peak)
        );
    }
    // A CSV write failure must not lose the report: log it and carry on.
    match std::fs::write(csv, c) {
        Ok(()) => {
            let _ = writeln!(s, "- raw CSV: `{}`\n", file_name(csv));
        }
        Err(e) => {
            eprintln!("warning: write {}: {e}", csv.display());
            let _ = writeln!(s, "- raw CSV: NOT WRITTEN ({e})\n");
        }
    }
    Ok(LoopKey {
        name: name.into(),
        frames_min: fmin,
        frames_mode: fmode,
        frames_max: fmax,
        ev_per_10s: format!("{:?}", lb.window_events),
        max_gap_ms,
        jitter_p99: sd.p99,
        rms_dbfs: dbfs(rms),
        rms,
        peak,
        observed,
    })
}

pub fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// UTC timestamp `YYYYMMDDTHHMMSSZ` from the system clock.
pub fn utc_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil-from-days (H. Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z",
        rem / 3600,
        (rem / 60) % 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dbfs_formats() {
        assert_eq!(dbfs(1.0), "0.0");
        assert_eq!(dbfs(0.01), "-40.0");
        assert_eq!(dbfs(0.0), "-inf");
    }

    #[test]
    fn stamp_shape() {
        let s = utc_stamp();
        assert_eq!(s.len(), 16);
        assert!(s.ends_with('Z'));
    }
}
