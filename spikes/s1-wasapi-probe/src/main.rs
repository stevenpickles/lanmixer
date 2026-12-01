//! Spike S1 (Skald story f69926): WASAPI shared-mode latency probe.
//!
//! Throwaway measurement tool, not shipped. See RUN-ON-C.md.
//!
//! Safety rules (hard): shared mode only; never sets the default device,
//! endpoint/session volume, mute or device format; silence is written with
//! AUDCLNT_BUFFERFLAGS_SILENT; the test tone is opt-in, ≤ −40 dBFS with a
//! 50 ms fade, and refused for `--label win-a`; each run is ≤ 5 minutes;
//! Ctrl+C stops and releases every stream.

#![cfg(windows)]

mod capture;
mod render;
mod report;
mod stats;
mod win;

use std::fmt::Write as _;
use std::io::{BufRead, Write as _};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use render::{Content, PeriodReq};
use report::{LoopKey, RenderKey};
use win::{ComGuard, Res, SampleKind};

const MAX_RUN_S: f64 = 290.0;
/// Longest wait for the engine to return to its default period between phases.
/// On A the engine kept a 7 ms period for ~10 s after a low-latency stream closed.
const SETTLE_MAX_S: f64 = 15.0;

/// One volume step: label, read-only endpoint volume, loopback result.
type VolRow = (String, Res<(f32, f32, bool)>, Option<LoopKey>);
const USAGE: &str = "\
s1-wasapi-probe --label win-a|win-c <command> [options]

commands:
  list                       render endpoints, mix format, device/engine periods
  render   [--period min|default|both] [--seconds N]      (default both, 60 s each)
  loopback [--keepalive off|on|both] [--seconds N] [--signal silent|playing] [--tone]
                                                          (default both, 20 s each)
  volume   [--seconds N] [--tone]   interactive: loopback RMS at human-set volume
                                    levels and at mute (default 5 s per step)
  all      [--signal silent|playing]  list + render both (60 s each) + loopback both (20 s each)

options:
  --device <index|endpoint-id|name-substring>   default: the default render endpoint
  --out <dir>                                   default: the directory of the exe
  --tone-dbfs <dB>                              tone level, must be <= -40 (default -40)

Output: <out>/s1-<label>-<command>-<UTC>.md plus CSVs. Ctrl+C stops cleanly.";

struct Args {
    label: String,
    cmd: String,
    device: Option<String>,
    out: Option<PathBuf>,
    period: String,
    keepalive: String,
    seconds: Option<f64>,
    signal: String,
    tone: bool,
    tone_dbfs: f64,
}

fn parse_args() -> Res<Args> {
    let mut a = Args {
        label: String::new(),
        cmd: String::new(),
        device: None,
        out: None,
        period: "both".into(),
        keepalive: "both".into(),
        seconds: None,
        signal: "unspecified".into(),
        tone: false,
        tone_dbfs: -40.0,
    };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        let mut val = |n: &str| it.next().ok_or_else(|| format!("{n} needs a value"));
        match x.as_str() {
            "--label" => a.label = val("--label")?,
            "--device" => a.device = Some(val("--device")?),
            "--out" => a.out = Some(PathBuf::from(val("--out")?)),
            "--period" => a.period = val("--period")?,
            "--keepalive" => a.keepalive = val("--keepalive")?,
            "--signal" => a.signal = val("--signal")?,
            "--seconds" => {
                a.seconds = Some(
                    val("--seconds")?
                        .parse()
                        .map_err(|_| "--seconds must be a number")?,
                )
            }
            "--tone" => a.tone = true,
            "--tone-dbfs" => {
                a.tone_dbfs = val("--tone-dbfs")?
                    .parse()
                    .map_err(|_| "--tone-dbfs must be a number")?
            }
            "-h" | "--help" => return Err(USAGE.into()),
            c if !c.starts_with('-') && a.cmd.is_empty() => a.cmd = c.into(),
            other => return Err(format!("unknown argument {other:?}\n\n{USAGE}")),
        }
    }
    if !["list", "render", "loopback", "volume", "all"].contains(&a.cmd.as_str()) {
        return Err(USAGE.into());
    }
    if !["win-a", "win-c"].contains(&a.label.as_str()) {
        return Err(format!("--label win-a|win-c is required\n\n{USAGE}"));
    }
    if !["min", "default", "both"].contains(&a.period.as_str()) {
        return Err("--period must be min, default or both".into());
    }
    if !["off", "on", "both"].contains(&a.keepalive.as_str()) {
        return Err("--keepalive must be off, on or both".into());
    }
    if !["unspecified", "silent", "playing"].contains(&a.signal.as_str()) {
        return Err("--signal must be silent or playing".into());
    }
    if let Some(s) = a.seconds
        && !(1.0..=120.0).contains(&s)
    {
        return Err("--seconds must be between 1 and 120".into());
    }
    if a.tone {
        if a.label == "win-a" {
            return Err("--tone is refused with --label win-a (no tones on A)".into());
        }
        if a.tone_dbfs.is_nan() || a.tone_dbfs > -40.0 {
            return Err("--tone-dbfs must be <= -40".into());
        }
    }
    Ok(a)
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    if let Err(e) = win::install_ctrl_c().and_then(|_| run(&args)) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn run(a: &Args) -> Res<()> {
    let _com = ComGuard::init()?;
    let en = win::enumerator()?;
    let ep = win::select_endpoint(&en, a.device.as_deref())?;
    let out_dir = match &a.out {
        Some(p) => p.clone(),
        None => std::env::current_exe()
            .map_err(|e| format!("current_exe: {e}"))?
            .parent()
            .ok_or("exe has no parent directory")?
            .to_path_buf(),
    };
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("create out dir: {e}"))?;
    let base = format!("s1-{}-{}-{}", a.label, a.cmd, report::utc_stamp());
    let csv = |suffix: &str| out_dir.join(format!("{base}-{suffix}.csv"));

    // Runtime plan, checked against the 5-minute limit before any stream opens.
    let periods: Vec<PeriodReq> = match (a.cmd.as_str(), a.period.as_str()) {
        ("render", "min") => vec![PeriodReq::Min],
        ("render", "default") => vec![PeriodReq::Default],
        ("render", _) | ("all", _) => vec![PeriodReq::Min, PeriodReq::Default],
        _ => vec![],
    };
    let kas: Vec<bool> = match (a.cmd.as_str(), a.keepalive.as_str()) {
        ("loopback", "off") => vec![false],
        ("loopback", "on") => vec![true],
        ("loopback", _) | ("all", _) => vec![false, true],
        _ => vec![],
    };
    let render_s = if a.cmd == "all" {
        60.0
    } else {
        a.seconds.unwrap_or(60.0)
    };
    let loop_s = if a.cmd == "all" {
        20.0
    } else {
        a.seconds.unwrap_or(20.0)
    };
    let phases = (periods.len() + kas.len()) as f64;
    let planned =
        periods.len() as f64 * render_s + kas.len() as f64 * loop_s + phases * (SETTLE_MAX_S + 1.0);
    if planned > MAX_RUN_S {
        return Err(format!(
            "planned runtime {planned:.0} s exceeds the {MAX_RUN_S:.0} s limit; reduce --seconds"
        ));
    }
    let hard_deadline = Instant::now() + Duration::from_secs_f64(MAX_RUN_S + 10.0);

    let mut s = String::new();
    let _ = writeln!(s, "# S1 WASAPI probe report ({}, `{}`)\n", a.label, a.cmd);
    let _ = writeln!(s, "- probe: s1-wasapi-probe {}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(s, "- UTC: {}", report::utc_stamp());
    let _ = writeln!(s, "- OS: {}", win::os_version());
    let _ = writeln!(
        s,
        "- endpoint under test: [{}] {}{}",
        ep.index,
        win::redact(&ep.name),
        if ep.is_default { " (default)" } else { "" }
    );
    let _ = writeln!(s, "- command line: `{}`\n", redacted_cmdline());
    let info = win::engine_info(&ep.device);
    if a.cmd == "list" || a.cmd == "all" {
        let _ = writeln!(s, "## Endpoints\n");
        for e in win::render_endpoints(&en)? {
            let i = win::engine_info(&e.device);
            report::endpoint_section(&mut s, &e, &i);
        }
    } else {
        let _ = writeln!(s, "## Endpoint\n");
        report::endpoint_section(&mut s, &ep, &info);
    }

    let mut rkeys: Vec<RenderKey> = Vec::new();
    if !periods.is_empty() {
        let _ = writeln!(
            s,
            "## Render timing (silence, AUDCLNT_BUFFERFLAGS_SILENT)\n"
        );
    }
    for p in periods {
        if win::stop_requested() || Instant::now() > hard_deadline {
            break;
        }
        settle(&mut s, &ep, &info, &format!("render {}", p.name()));
        eprintln!("render: {} period, {render_s:.0} s (silence) ...", p.name());
        let deadline = Instant::now() + Duration::from_secs_f64(render_s);
        let mut on_ready = |_: &render::RenderInit| {};
        match render::run(
            &ep.device,
            p,
            Content::Silence,
            Some(deadline),
            None,
            &mut on_ready,
        ) {
            Ok((init, rows, _warnings)) => {
                let q = win::Qpc::new()?;
                match report::render_section(
                    &mut s,
                    p.name(),
                    &init,
                    &rows,
                    q.freq,
                    &csv(&format!("render-{}", p.name())),
                ) {
                    Ok(k) => rkeys.push(k),
                    Err(e) => {
                        eprintln!("render {}: {e}", p.name());
                        let _ = writeln!(s, "### Render, {} period\n\nFAILED: {e}\n", p.name());
                    }
                }
            }
            Err(e) => {
                let _ = writeln!(s, "### Render, {} period\n\nFAILED: {e}\n", p.name());
            }
        }
    }

    let tone = a.tone.then(|| Content::Tone {
        amp: 10f64.powf(a.tone_dbfs / 20.0),
        hz: 1000.0,
        fade_ms: 50.0,
    });
    let mut lkeys: Vec<LoopKey> = Vec::new();
    if !kas.is_empty() {
        let _ = writeln!(s, "## Loopback matrix\n");
        if a.label == "win-a" {
            let _ = writeln!(
                s,
                "> Dry run on A: NON-AUTHORITATIVE for §6.2 (C is the loopback client). \
                 Whatever A happened to be playing is reported as the observed signal.\n"
            );
        }
    }
    for ka in kas {
        if win::stop_requested() || Instant::now() > hard_deadline {
            break;
        }
        let name = format!("keepalive {}", if ka { "on" } else { "off" });
        settle(&mut s, &ep, &info, &format!("loopback {name}"));
        eprintln!("loopback: {name}, {loop_s:.0} s ...");
        let vol = win::read_volume(&ep.device);
        match capture::run(&ep.id, &ep.device, loop_s, ka, tone) {
            Ok(lb) => {
                let suffix = format!("loopback-ka-{}", if ka { "on" } else { "off" });
                match report::loopback_section(&mut s, &name, &a.signal, &lb, &vol, &csv(&suffix)) {
                    Ok(k) => lkeys.push(k),
                    Err(e) => {
                        eprintln!("loopback {name}: {e}");
                        let _ = writeln!(s, "### Loopback, {name}\n\nFAILED: {e}\n");
                    }
                }
            }
            Err(e) => {
                let _ = writeln!(s, "### Loopback, {name}\n\nFAILED: {e}\n");
            }
        }
    }

    if a.cmd == "volume" {
        volume_phase(&mut s, a, &ep, tone, &csv)?;
    }

    summary(&mut s, &rkeys, &lkeys, &a.signal);
    if win::stop_requested() {
        let _ = writeln!(s, "\n**Interrupted by Ctrl+C: partial results.**");
    }
    let md = out_dir.join(format!("{base}.md"));
    std::fs::write(&md, &s).map_err(|e| format!("write report: {e}"))?;
    println!("{s}");
    eprintln!("report written: {}", md.display());
    Ok(())
}

fn summary(s: &mut String, r: &[RenderKey], l: &[LoopKey], signal: &str) {
    if r.is_empty() && l.is_empty() {
        return;
    }
    let _ = writeln!(s, "## Summary\n");
    if !r.is_empty() {
        let _ = writeln!(
            s,
            "| render | period ms | buffer ms | stream latency ms | wake p50 us | p99 us | max us | timeouts | OI-3 wake rms us | OI-3 clock rms us |"
        );
        let _ = writeln!(
            s,
            "| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
        );
        for k in r {
            let _ = writeln!(
                s,
                "| {} | {:.3} | {:.3} | {:.3} | {:.1} | {:.1} | {:.1} | {} | {:.1} | {:.1} |",
                k.name,
                k.period_ms,
                k.buffer_ms,
                k.latency_ms,
                k.p50,
                k.p99,
                k.max,
                k.timeouts,
                k.wake_rms,
                k.clock_rms
            );
        }
        let _ = writeln!(s);
    }
    if !l.is_empty() {
        let _ = writeln!(
            s,
            "| loopback ({signal}) | frames min/mode/max | events per 10 s | longest gap ms | inter-packet p99 us | RMS dBFS | observed |"
        );
        let _ = writeln!(s, "| :--- | :--- | :--- | ---: | ---: | ---: | :--- |");
        for k in l {
            let _ = writeln!(
                s,
                "| {} | {}/{}/{} | {} | {:.1} | {:.1} | {} | {} |",
                k.name,
                k.frames_min,
                k.frames_mode,
                k.frames_max,
                k.ev_per_10s,
                k.max_gap_ms,
                k.jitter_p99,
                k.rms_dbfs,
                k.observed
            );
        }
        let _ = writeln!(s);
    }
}

/// Interactive volume/mute phase (run on C). The probe only *reads*
/// `IAudioEndpointVolume`; the human changes volume and mute by hand.
fn volume_phase(
    s: &mut String,
    a: &Args,
    ep: &win::Endpoint,
    tone: Option<Content>,
    csv: &dyn Fn(&str) -> PathBuf,
) -> Res<()> {
    let secs = a.seconds.unwrap_or(5.0).min(20.0);
    let steps = [
        (
            "level-1",
            "Leave the volume where it is (a normal listening level, not muted).",
        ),
        (
            "level-2",
            "Change the volume of this device to a clearly different level (e.g. half of step 1), not muted.",
        ),
        (
            "mute",
            "Mute this device (speaker icon). Do not change the volume slider.",
        ),
        (
            "unmuted",
            "Unmute this device again (optional check; press Enter).",
        ),
    ];
    let tone_unsupported = tone.is_some()
        && win::engine_info(&ep.device).is_ok_and(|i| i.mix.kind == SampleKind::Unsupported);
    let _ = writeln!(s, "## Volume / mute phase (interactive)\n");
    let _ = writeln!(
        s,
        "- signal: {}; keepalive ON; {secs:.0} s capture per step\n",
        if tone.is_some() && !tone_unsupported {
            "probe test tone"
        } else if tone.is_some() {
            "NO TONE PLAYED (the mix format is not one the probe can write); play music instead"
        } else {
            "human-played music"
        }
    );
    if tone.is_none() || tone_unsupported {
        eprintln!(
            "Start playing music on this device now and keep it playing for the whole phase."
        );
    }
    let stdin = std::io::stdin();
    let started = Instant::now();
    let mut rows: Vec<VolRow> = Vec::new();
    for (i, (label, instr)) in steps.iter().enumerate() {
        if win::stop_requested() || started.elapsed() > Duration::from_secs(600) {
            break;
        }
        eprint!(
            "\nStep {}/{}: {instr}\nPress Enter when done (or type q + Enter to finish): ",
            i + 1,
            steps.len()
        );
        let _ = std::io::stderr().flush();
        let mut line = String::new();
        match stdin.lock().read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) if line.trim().eq_ignore_ascii_case("q") => break,
            Ok(_) => {}
        }
        if win::stop_requested() {
            break;
        }
        let vol = win::read_volume(&ep.device);
        eprintln!("capturing {secs:.0} s ...");
        match capture::run(&ep.id, &ep.device, secs, true, tone) {
            Ok(lb) => {
                match report::loopback_section(
                    s,
                    &format!("volume step {label}"),
                    "playing",
                    &lb,
                    &vol,
                    &csv(&format!("volume-{label}")),
                ) {
                    Ok(k) => {
                        eprintln!("  -> RMS {} dBFS", k.rms_dbfs);
                        rows.push((label.to_string(), vol, Some(k)));
                    }
                    Err(e) => {
                        eprintln!("volume step {label}: {e}");
                        let _ = writeln!(s, "### volume step {label}\n\nFAILED: {e}\n");
                        rows.push((label.to_string(), vol, None));
                    }
                }
            }
            Err(e) => {
                let _ = writeln!(s, "### volume step {label}\n\nFAILED: {e}\n");
                rows.push((label.to_string(), vol, None));
            }
        }
    }
    let _ = writeln!(s, "### Volume / mute summary\n");
    let _ = writeln!(
        s,
        "| step | endpoint scalar | endpoint dB | mute | loopback RMS dBFS | peak dBFS | d(RMS) vs step 1 dB | d(endpoint) vs step 1 dB |"
    );
    let _ = writeln!(
        s,
        "| :--- | ---: | ---: | :--- | ---: | ---: | ---: | ---: |"
    );
    let base = rows.first().and_then(|r| match (&r.1, &r.2) {
        (Ok(v), Some(k)) if k.rms > 0.0 => Some((v.1, k.rms)),
        _ => None,
    });
    for (label, vol, k) in &rows {
        let (sc, db, m) = match vol {
            Ok((a, b, c)) => (format!("{a:.3}"), format!("{b:.2}"), c.to_string()),
            Err(e) => (e.clone(), String::new(), String::new()),
        };
        let (rms, peak, drms, ddb) = match (k, base, vol) {
            (Some(k), Some((bdb, brms)), Ok(v)) => (
                k.rms_dbfs.clone(),
                report::dbfs(k.peak),
                if k.rms > 0.0 {
                    format!("{:+.1}", 20.0 * (k.rms / brms).log10())
                } else {
                    "-inf".into()
                },
                format!("{:+.2}", v.1 - bdb),
            ),
            (Some(k), _, _) => (
                k.rms_dbfs.clone(),
                report::dbfs(k.peak),
                "n/a".into(),
                "n/a".into(),
            ),
            _ => ("failed".into(), String::new(), String::new(), String::new()),
        };
        let _ = writeln!(
            s,
            "| {label} | {sc} | {db} | {m} | {rms} | {peak} | {drms} | {ddb} |"
        );
    }
    let _ = writeln!(
        s,
        "\nReading: if d(RMS) tracks d(endpoint) and mute gives -inf, loopback is post-volume; \
         if RMS stays constant, loopback is pre-volume. Music level varies, so compare within ~1-2 dB.\n"
    );
    Ok(())
}

/// Waits (≤ SETTLE_MAX_S) until the endpoint's current engine period is back
/// at its default, so one phase's low-latency stream does not leak into the
/// next, and records what was seen.
fn settle(s: &mut String, ep: &win::Endpoint, info: &Res<win::EngineInfo>, phase: &str) {
    let Ok(Ok((default, ..))) = info.as_ref().map(|i| i.engine.clone()) else {
        return;
    };
    let t0 = Instant::now();
    let mut cur = win::activate_client3(&ep.device).and_then(|c| win::current_engine_period(&c));
    while matches!(cur, Ok(c) if c != default)
        && t0.elapsed() < Duration::from_secs_f64(SETTLE_MAX_S)
        && !win::stop_requested()
    {
        std::thread::sleep(Duration::from_millis(250));
        cur = win::activate_client3(&ep.device).and_then(|c| win::current_engine_period(&c));
    }
    let waited = t0.elapsed().as_secs_f64();
    let _ = match cur {
        Ok(c) => writeln!(
            s,
            "> before {phase}: engine period {c} frames (default {default}){}
",
            if waited > 0.1 {
                format!(", reached after waiting {waited:.1} s")
            } else {
                String::new()
            }
        ),
        Err(e) => writeln!(
            s,
            "> before {phase}: engine period unknown ({e})
"
        ),
    };
}

/// The command line with user/machine names removed (paths may contain them).
fn redacted_cmdline() -> String {
    let args: Vec<String> = std::env::args()
        .enumerate()
        .map(|(i, x)| {
            if i == 0 {
                "s1-wasapi-probe.exe".to_string()
            } else {
                win::redact(&x)
            }
        })
        .collect();
    args.join(" ")
}
