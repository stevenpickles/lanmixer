//! End-to-end acceptance (story 9e8f77): real servers and real clients on
//! localhost, with mock captures and the WAV file sink.
//!
//! The thresholds are the contract of the story. A host that is too loaded
//! to run `two_clients_mix_to_the_wav` fails its gate; no check is loosened
//! for it.
//!
//! Host load (story e00bda): a stall is allowed for only where the test
//! itself measured it: the 2 ms sleep monitor ([`monitor_stalls`], and the
//! one that runs during each shutdown, [`common::check_shutdown`]), and, for
//! the single retry of a missed gate only, the WAV driver's record of its
//! own sleeps and file writes ([`host_stall`]). With neither showing a
//! stall, every limit is the unloaded one. A host that starves the server's
//! own threads without these records showing it fails the test.
//!
//! What counts as a stall (story 326842): for the shutdown allowance, a
//! monitor overshoot of [`common::STALL`] (20 ms) or more, capped at
//! [`common::SHUTDOWN_ALLOWANCE_CAP`]; for the retry, a monitor overshoot of
//! [`common::STALL`] or a WAV driver sleep overrun or file write of
//! [`common::DRIVER_STALL`] (100 ms, the render gap) or more. Shorter
//! overshoots are the per-sleep delay of a loaded host: each attempt prints
//! them in one uncaptured `STALLS` line ([`common::stalls_line`]), and they
//! feed no limit.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, UdpSocket};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use lanmixer::client::{self, Client, ClientParams, ClientStatsSnapshot};
use lanmixer::config::{
    CaptureMode, ClientConfig, Config, MockConfig, Network, OutputBackend, Role, ServerAddr,
    ServerConfig, StateDir, WavConfig,
};
use lanmixer::server::runtime::{Server, ServerHandle, StartError};
use lanmixer::server::telemetry::TelemetrySample;
use lanmixer_audio::mock::{
    BlockSizes, DriverDelays, MockCapture, MockCaptureParams, Pacing, inject_wav_sink_stall,
    reset_wav_sink_delays, wav_sink_delays,
};
use lanmixer_audio::monotonic_ns;
use lanmixer_dsp::ingest::SlotState;
use lanmixer_dsp::plc::StreamState;
use lanmixer_dsp::telemetry::{RenderSample, SlotTelemetrySnapshot};
use lanmixer_testkit::analysis::{thd_n_db_excluding, to_f64, tone_frequency_hz, tone_level_db};

mod common;
use common::parts::{SampleSource, fresh_session, until_parts};
use common::{
    FS, MonitorWatch, SetOnDrop, WIN, check_shutdown, driver_text, evidence_bounds, host_stall,
    levels, monitor_stalls, print_stalls, read_wav, retry_warning, rms, scratch_in, stop_server,
    wait_for,
};

// --------------------------------------------------------------- watchdog

/// Ends the process if the test still runs after its limit. Every wait in a
/// test has its own deadline; this is the backstop. Dropping it disarms it,
/// so a test binds it first (dropped last).
struct Watchdog {
    _disarm: mpsc::Sender<()>,
}

fn watchdog(name: &'static str, limit: Duration) -> Watchdog {
    watchdog_with(name, limit, || ())
}

/// [`watchdog`] that runs `cleanup` before it exits.
fn watchdog_with(
    name: &'static str,
    limit: Duration,
    cleanup: impl FnOnce() + Send + 'static,
) -> Watchdog {
    let (tx, rx) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        if rx.recv_timeout(limit) == Err(RecvTimeoutError::Timeout) {
            let _ = writeln!(std::io::stderr(), "{name}: WATCHDOG: over {limit:?}");
            cleanup();
            std::process::exit(101);
        }
    });
    Watchdog { _disarm: tx }
}

const LIMIT: Duration = Duration::from_secs(60);
/// Two attempts of [`GATE_DEADLINE`], plus start, stop and analysis: the
/// two-client tests other than
/// [`two_clients_retry_after_a_render_stall`], which have at most two
/// attempts ([`next_step`]).
const LIMIT_TWO_CLIENTS: Duration = Duration::from_secs(300);
/// Three attempts of [`GATE_DEADLINE`], plus start, stop and analysis:
/// [`two_clients_retry_after_a_render_stall`], whose unstalled attempt has
/// its own host-stall retry (story ad72f1).
const LIMIT_RETRY_TEST: Duration = Duration::from_secs(440);

// ------------------------------------------------------ servers and clients

/// (TCP control, UDP audio); 0 lets the OS choose.
type Ports = (u16, u16);

/// `dscp_ef = true`: the skeleton runs the marking path on every OS
/// (story 1655a2; on Windows the mark may be dropped without a QoS policy).
fn network() -> Network {
    Network {
        bind_ip: Ipv4Addr::LOCALHOST,
        dscp_ef: true,
    }
}

fn server_config(wav: &Path, max_clients: u8, (control_port, audio_port): Ports) -> Config {
    Config {
        role: Role::Server,
        network: network(),
        server: Some(ServerConfig {
            control_port,
            audio_port,
            mdns_enabled: false,
            output_device: "default".to_owned(),
            output_backend: OutputBackend::Wav,
            target_latency_ms: Some(50.0),
            max_target_ms: None,
            max_clients,
            master_gain_db: 0.0,
            limiter_ceiling_db: -0.3,
            api_bind: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 55_102),
            clients: BTreeMap::new(),
            state_dir: StateDir::None,
            wav: Some(WavConfig {
                path: wav.to_string_lossy().into_owned(),
                sample_rate: FS,
                block_frames: 480,
            }),
        }),
        client: None,
    }
}

/// Client A of the mix: 48 kHz stereo, 997 Hz.
const TONE_A: f64 = 997.0;
/// Client B of the mix: 44.1 kHz mono, 440 Hz.
const TONE_B: f64 = 440.0;
/// The amplitude of both tones (-20 dBFS).
const AMP: f64 = 0.1;
/// No clock drift (`two_clients_mix_to_the_wav`).
const NO_DRIFT_PPM: [f64; 2] = [0.0, 0.0];
/// Clock drift of client A's mock capture in `two_clients_track_opposing_drift`
/// (positive: the capture clock is fast). SPEC §7 M1 item 5 runs its
/// integration scenarios at +100 and at -100 ppm, one client each, in the
/// pipeline simulation; this test runs both at once, in opposite directions,
/// through real clients and UDP.
const DRIFT_A_PPM: f64 = 100.0;
/// Clock drift of client B's mock capture there (SPEC §7 M1 item 5).
const DRIFT_B_PPM: f64 = -100.0;

fn mock(
    sample_rate: u32,
    channels: u16,
    frequency_hz: f64,
    block_frames: u32,
) -> MockCaptureParams {
    MockCaptureParams {
        sample_rate,
        channels,
        frequency_hz,
        level_dbfs: -20.0,
        drift_ppm: 0.0,
        block_frames,
        block_sizes: BlockSizes::Fixed,
        jitter_ns: 0,
        seed: 0,
        elevate: false,
    }
}

fn mock_a() -> MockCaptureParams {
    mock(48_000, 2, TONE_A, 480)
}

fn mock_b() -> MockCaptureParams {
    mock(44_100, 1, TONE_B, 441)
}

/// `Client` is not `Send`: start and stop it on the test thread.
fn start_client(server: SocketAddrV4, name: &str, mock: &MockCaptureParams) -> Client {
    let params = ClientParams {
        bind_ip: Ipv4Addr::LOCALHOST,
        server,
        name: name.to_owned(),
        packet_duration_ms: 1,
        reconnect_backoff_ms: 200,
        dscp_ef: true,
        client_uuid: None,
    };
    let capture = MockCapture::new(mock, &Pacing::WallClock).expect("mock capture");
    Client::start(params, Box::new(capture)).expect("client starts")
}

// --------------------------------------------------------------- telemetry

/// Reads a server's 1 Hz samples, each once.
struct Samples<'a> {
    server: &'a ServerHandle,
    at_ns: Option<u64>,
    log: Vec<TelemetrySample>,
}

impl<'a> Samples<'a> {
    fn of(server: &'a ServerHandle) -> Self {
        Self {
            server,
            at_ns: None,
            log: Vec::new(),
        }
    }

    /// Polls every 10 ms until `f` returns a value for a new sample or
    /// `limit` passes.
    fn until<T>(
        &mut self,
        limit: Duration,
        mut f: impl FnMut(&TelemetrySample) -> Option<T>,
    ) -> Option<T> {
        wait_for(limit, || {
            let s = self
                .server
                .telemetry()
                .filter(|s| Some(s.at_ns) != self.at_ns)?;
            self.at_ns = Some(s.at_ns);
            eprintln!("{}", s.summary_line());
            let out = f(&s);
            self.log.push(s);
            out
        })
    }

    /// Waits until slot `id` is Active; returns its generation.
    fn active(&mut self, id: u16, limit: Duration) -> Option<u32> {
        self.until(limit, |s| {
            let t = s.slot(id)?;
            (t.slot_state == SlotState::Active).then_some(t.generation)
        })
    }

    /// The samples up to `limit` from now, as a [`SampleSource`].
    fn within(&mut self, limit: Duration) -> Within<'_, 'a> {
        Within(self, limit)
    }

    /// Waits until slot `id` is Active with a render part in Streaming. A
    /// render part absent from one sample (SPEC §5.12) delays it by one
    /// sample.
    fn streaming(&mut self, id: u16, limit: Duration) -> Option<SlotTelemetrySnapshot> {
        self.until(limit, |s| s.slot(id).copied().filter(is_streaming))
    }

    /// Waits until slot `id` is Free.
    fn free(&mut self, id: u16) -> Option<()> {
        self.until(FREE_WITHIN, |s| {
            (s.slot(id)?.slot_state == SlotState::Free).then_some(())
        })
    }

    /// Waits until every slot is Free.
    fn all_free(&mut self) -> Option<()> {
        self.until(FREE_WITHIN, |s| {
            s.slots
                .iter()
                .all(|(_, t)| t.slot_state == SlotState::Free)
                .then_some(())
        })
    }

    /// No datagram was dropped as malformed or without a session.
    fn assert_no_drops(&self) {
        for s in &self.log {
            let drops = (s.global.malformed, s.global.unknown_session);
            assert_eq!(drops, (0, 0), "{}", s.summary_line());
        }
    }
}

/// [`Samples`] up to a time limit.
struct Within<'s, 'a>(&'s mut Samples<'a>, Duration);

impl SampleSource for Within<'_, '_> {
    fn feed<T>(&mut self, f: impl FnMut(&TelemetrySample) -> Option<T>) -> Option<T> {
        self.0.until(self.1, f)
    }
}

fn is_streaming(t: &SlotTelemetrySnapshot) -> bool {
    t.slot_state == SlotState::Active
        && t.render
            .is_some_and(|r| r.state == Some(StreamState::Streaming))
}

const ACTIVE_WITHIN: Duration = Duration::from_secs(5);
const FREE_WITHIN: Duration = Duration::from_secs(2);

// -------------------------------------------------------------------- gate

/// Consecutive clean 1 Hz sample pairs that open the gate.
///
/// With N pairs that end at sample t, the counters and the target hold over
/// [t-N, t], and the meters, whose readings are one sample late, over
/// [t-N-1, t-1]; both hold only over [t-N, t-1]. The measured window is
/// [t-11.5, t-1.5], so N is 12.
const GATE_PAIRS: usize = 12;
/// Deadline of the gate, per attempt. A quiet attempt opens it about 33 s
/// after both slots stream: [`SETTLE`], then [`GATE_PAIRS`] samples. Since
/// story c11f29 a target change after the first lock moves only the
/// setpoint (SPEC §5.6.3), so it no longer restarts the settle run. What
/// still delays the gate: a target rise in Streaming moves the setpoint at 0.05 ms/s with the
/// trim about 50 ppm off the drift (SPEC §5.6.3), outside
/// [`TRIM_TOLERANCE_PPM`], so a rise of R ms closes the gate for about
/// 20·R s (60 s for 3 ms); a re-buffer, an underrun or any other break of
/// Streaming restarts the settle run (20 s plus the 12 pairs). A render-side
/// stall long enough to overrun the slot ring (1.2 s) restarts the stream
/// through Priming; since story a00397 the render DLL keeps the device
/// timeline across it (SPEC §5.6.2, render gap), so the stream restarts at
/// the target and the gate opens 17 to 18 s after the stall (33 to 34 s
/// after the gate starts; [`two_clients_recover_after_a_render_stall`]). Render stalls that come
/// faster than the settle run never let it open; the retry on a
/// render-side host stall handles them ([`two_clients_retry_after_a_render_stall`]).
///
/// With a 50 ms target and 10 ms blocks, one arrival interval above about
/// 38 ms after the first lock, that is a host stall of about 28 ms that
/// holds a sender, raises the target by 10 ms or more (SPEC §5.6.4) and
/// closes the gate for the rest of the attempt (story ad72f1). Such an
/// attempt ends as a miss as soon as the ramp can no longer end before this
/// deadline ([`ramp_miss`]), and a miss is retried only with host-stall
/// evidence.
const GATE_DEADLINE: Duration = Duration::from_secs(120);
/// Start and end of the measured window, before the gate sample.
const WINDOW_NS: (u64, u64) = (11_500_000_000, 1_500_000_000);
/// Tracking clamp and slew limit of the clock loop (SPEC §5.6.3). The 0.2
/// ppm allow for the sample stamp, which is not the render block's.
const TRACKING_CLAMP_PPM: f64 = 500.0;
const TRACKING_SLEW_PPM_S: f64 = 8.0;
/// The largest `|delta_ppm - drift|` in a clean pair, for both samples and
/// each slot: the TH-7 peak bound inside the post-lock settle and the
/// post-refill recovery windows (SPEC §5.11). A locked loop tracks the
/// client's drift; one that does not track it never opens the gate.
const TRIM_TOLERANCE_PPM: f64 = 16.0;

/// How long each slot must have streamed, without a break, before the
/// first sample of a clean pair: SPEC TH-6 (lock within 15 s of Streaming)
/// plus the post-lock settle window of SPEC §5.11 (5 s). The other
/// conditions show a steady stream, not a locked loop: during a quiet
/// acquisition the 1 Hz trim can stay inside the tracking slew limit.
const SETTLE: Duration = Duration::from_secs(20);

/// One telemetry sample and both clients' counters when it was first seen.
struct GateSample {
    telemetry: TelemetrySample,
    clients: [ClientStatsSnapshot; 2],
}

/// Why the pair is not clean; `None` if it is. `drift` is each slot's client
/// drift in ppm.
fn unclean(a: &GateSample, b: &GateSample, drift: [f64; 2]) -> Option<&'static str> {
    let (x, y) = (&a.telemetry, &b.telemetry);
    let dt_ns = y.at_ns - x.at_ns;
    if dt_ns >= 2_000_000_000 {
        return Some("samples 2 s apart");
    }
    if y.global.limiter_gr_db != 0.0 {
        return Some("limiter gain reduction");
    }
    let drops = |s: &TelemetrySample| (s.global.malformed, s.global.unknown_session);
    if drops(x) != drops(y) {
        return Some("malformed or unknown_session");
    }
    for id in 0..2u16 {
        let (Some(p), Some(q)) = (x.slot(id), y.slot(id)) else {
            return Some("no slot");
        };
        let i = usize::from(id);
        let reason = unclean_slot(p, q, dt_ns as f64 * 1e-9, drift[i])
            .or_else(|| unclean_client(&a.clients[i], &b.clients[i]));
        if reason.is_some() {
            return reason;
        }
    }
    None
}

/// A part absent from a sample (SPEC §5.12) makes its two pairs unclean,
/// which delays the gate and never fails it by itself.
fn unclean_slot(
    p: &SlotTelemetrySnapshot,
    q: &SlotTelemetrySnapshot,
    dt: f64,
    drift: f64,
) -> Option<&'static str> {
    let active = |t: &SlotTelemetrySnapshot| t.slot_state == SlotState::Active;
    if !active(p) || !active(q) || p.generation != q.generation {
        return Some("not the same Active session");
    }
    let (Some(r), Some(s)) = (p.render, q.render) else {
        return Some("no render part");
    };
    if p.ingest.is_none() || q.ingest.is_none() {
        return Some("no ingest part");
    }
    if !is_streaming(p) || !is_streaming(q) {
        return Some("not Streaming");
    }
    let counters = |r: &RenderSample| {
        (
            r.underrun,
            r.rebuffers,
            r.reacquires,
            r.pending_overflow,
            r.render_faults,
        )
    };
    if counters(&r) != counters(&s) {
        return Some("render counters");
    }
    if p.ingest != q.ingest {
        return Some("ingest counters");
    }
    if r.target_ms != s.target_ms || s.target_ms < 50.0 {
        return Some("target_ms");
    }
    if r.delta_ppm.abs() > TRACKING_CLAMP_PPM || s.delta_ppm.abs() > TRACKING_CLAMP_PPM {
        return Some("trim outside the tracking clamp");
    }
    // The loop runs: a frozen one repeats the value exactly.
    if r.delta_ppm == s.delta_ppm {
        return Some("trim frozen");
    }
    if (r.delta_ppm - s.delta_ppm).abs() > TRACKING_SLEW_PPM_S * dt + 0.2 {
        return Some("trim slew");
    }
    let off = |r: &RenderSample| (r.delta_ppm - drift).abs() > TRIM_TOLERANCE_PPM;
    if off(&r) || off(&s) {
        return Some("trim off the drift");
    }
    // This reading covers the second before `p` (it lags by one sample).
    let Some(m) = q.meters else {
        return Some("no meter reading");
    };
    let full = AMP * std::f64::consts::FRAC_1_SQRT_2;
    let level = |r: &f32| (0.998..=1.06).contains(&(f64::from(*r) / full));
    if !m.rms.iter().all(level) {
        return Some("meter RMS");
    }
    None
}

fn unclean_client(a: &ClientStatsSnapshot, b: &ClientStatsSnapshot) -> Option<&'static str> {
    if a.sessions != 1 || b.sessions != 1 {
        return Some("client sessions");
    }
    let counters = |c: &ClientStatsSnapshot| {
        (
            c.dropped_frames,
            c.gaps_skipped,
            c.stream_resets,
            c.send_errors,
        )
    };
    (counters(a) != counters(b)).then_some("client counters")
}

/// What identifies an unbroken run of a slot's stream: its generation,
/// `rebuffers` and `reacquires`.
type RunKey = (u32, u64, u64);

/// The [`RunKey`]; `None` unless the slot is Active and Streaming.
fn run_key(t: &SlotTelemetrySnapshot) -> Option<RunKey> {
    let r = t.render.filter(|_| is_streaming(t))?;
    Some((t.generation, r.rebuffers, r.reacquires))
}

/// The rate at which the PI setpoint moves towards the target after the
/// first lock, ms per second (SPEC §5.6.3, "Setpoint rate").
const SETPOINT_RATE_MS_S: f64 = 0.05;
/// A setpoint this far from the target or more is a ramp for [`ramp_miss`].
const RAMP_MIN_MS: f64 = 0.5;

/// The early-miss rule of [`gate`] (story ad72f1): while the setpoint ramps
/// towards the target (SPEC §5.6.3), the trim is about 50 ppm off the drift,
/// outside [`TRIM_TOLERANCE_PPM`], so, barring a re-buffer, no run of
/// [`GATE_PAIRS`] clean pairs can end before the ramp does. (An underrun
/// with the setpoint 1 ms or more below the target re-buffers (SPEC
/// §5.5.2), and the new start of Streaming puts the setpoint on the target,
/// which ends the ramp at once; the gate then needs [`SETTLE`] and
/// [`GATE_PAIRS`] again. The rule does not wait for such an underrun: an
/// attempt it ends is a miss, retried only with host-stall evidence.) If a
/// ramp of [`RAMP_MIN_MS`] or more needs at least the `left` time to the
/// deadline, returns the line that ends the attempt as a miss. Slot `id`
/// streams with a render part of `target_ms` and `setpoint_ms`. [`gate`]
/// applies it only when [`ramp_may_end`] allows.
fn ramp_miss(id: u16, target_ms: f64, setpoint_ms: f64, left: Duration) -> Option<String> {
    let ramp_ms = (target_ms - setpoint_ms).abs();
    let needs_s = ramp_ms / SETPOINT_RATE_MS_S;
    let left_s = left.as_secs_f64();
    (ramp_ms >= RAMP_MIN_MS && needs_s >= left_s).then(|| {
        format!(
            "gate: slot {id} target {target_ms:.2} ms, setpoint {setpoint_ms:.2} ms: the ramp \
             needs {needs_s:.1} s, {left_s:.1} s are left; the attempt ends as a miss"
        )
    })
}

/// May a ramp miss ([`ramp_miss`]) end an attempt stalled as `stall` says
/// now, `elapsed` into the gate, the last stall injected `injected` into it
/// (Gate 2 of ad72f1)?
///
/// * Never in an attempt that must miss ([`Stalls::must_miss`]): it ends by
///   [`StallStep::Miss`] with the injected write as its render-side
///   evidence; an earlier end on a host stall would lose that evidence.
/// * Not before [`Stalls::len`] plus [`STALL_END_MARGIN`] after an injected
///   stall: the WAV driver may still be blocked in the injected write, and
///   the attempt must not read its record or stop the clients then (the
///   reason for [`stall_fits`]).
/// * Otherwise, and in an unstalled attempt, yes.
fn ramp_may_end(stall: Option<&Stalls>, injected: Option<Duration>, elapsed: Duration) -> bool {
    match stall {
        Some(st) if st.must_miss() => false,
        Some(st) => injected.is_none_or(|at| elapsed >= at + st.len + STALL_END_MARGIN),
        None => true,
    }
}

/// One sample's target check of [`gate`], before its pair check: records
/// each change of a streaming slot's `target_ms` since the last sample in
/// which that slot streamed in the same generation (`targets`, per slot)
/// into `changes`, for both slots, then returns the [`ramp_miss`] line of
/// the first slot whose ramp outlasts the deadline, if both slots have
/// streamed (`both`) and the rule may end the attempt (`may_end`,
/// [`ramp_may_end`]). `slots` are the two slots of the sample, `elapsed`
/// how long after the gate began it was read.
fn target_step(
    slots: [Option<&SlotTelemetrySnapshot>; 2],
    elapsed: Duration,
    both: bool,
    may_end: bool,
    targets: &mut [Option<(u32, f64)>; 2],
    changes: &mut Vec<TargetChange>,
) -> Option<String> {
    let mut ramp = None;
    for ((id, t), last) in (0..2u16).zip(slots).zip(targets) {
        let Some(t) = t.filter(|t| is_streaming(t)) else {
            continue;
        };
        let Some(r) = t.render else { continue };
        if let Some((generation, from_ms)) = *last
            && generation == t.generation
            && from_ms != r.target_ms
        {
            changes.push(TargetChange {
                slot: id,
                at: elapsed,
                from_ms,
                to_ms: r.target_ms,
                burst_ms: r.burst_ms,
            });
        }
        *last = Some((t.generation, r.target_ms));
        if both && may_end && ramp.is_none() {
            let left = GATE_DEADLINE.saturating_sub(elapsed);
            ramp = ramp_miss(id, r.target_ms, r.setpoint_ms, left);
        }
    }
    ramp
}

/// A change of a slot's `target_ms` between two samples in which it streams.
#[derive(Debug, Clone, Copy)]
struct TargetChange {
    slot: u16,
    /// How long after the gate began.
    at: Duration,
    from_ms: f64,
    to_ms: f64,
    /// `burst_ms` of the sample with the new target.
    burst_ms: f64,
}

/// Why the gate stayed shut (story ad72f1): how often each reason of
/// [`unclean`] (or "not settled") broke a run of pairs, and each change of
/// a streaming slot's target. Part of [`Miss::record`].
#[derive(Debug, Default)]
struct Shut {
    reasons: BTreeMap<&'static str, usize>,
    changes: Vec<TargetChange>,
}

impl std::fmt::Display for Shut {
    /// `gate reasons: trim off the drift 90, trim slew 10; target changes:
    /// slot 0 at 31.4 s 52.00 -> 66.23 ms (burst_ms 42.49)`; the reasons
    /// most frequent first, "none" for an empty list.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut reasons: Vec<_> = self.reasons.iter().collect();
        reasons.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let reasons: Vec<String> = reasons.iter().map(|(r, n)| format!("{r} {n}")).collect();
        let changes: Vec<String> = self
            .changes
            .iter()
            .map(|c| {
                format!(
                    "slot {} at {:.1} s {:.2} -> {:.2} ms (burst_ms {:.2})",
                    c.slot,
                    c.at.as_secs_f64(),
                    c.from_ms,
                    c.to_ms,
                    c.burst_ms
                )
            })
            .collect();
        let list = |v: Vec<String>| {
            if v.is_empty() {
                "none".to_string()
            } else {
                v.join(", ")
            }
        };
        write!(
            f,
            "gate reasons: {}; target changes: {}",
            list(reasons),
            list(changes)
        )
    }
}

/// Waits until the last [`GATE_PAIRS`] sample pairs are clean and each
/// slot's run had lasted [`SETTLE`] at the first sample of each of them, and
/// returns them ([`GATE_PAIRS`] + 1 samples); `None` at [`GATE_DEADLINE`],
/// once [`Stalls::gate_within`] has passed since the first injected stall,
/// as soon as a repeated stall ([`Stalls::every`]) no longer fits before
/// the deadline ([`stall_fits`]), or as soon as a setpoint ramp can no
/// longer end before the deadline ([`ramp_miss`]; not in an attempt that
/// must miss, nor while an injected stall may still block the WAV driver,
/// [`ramp_may_end`]). `shut` receives why the gate was shut ([`Shut`]).
/// `drift` is each slot's client drift in ppm. With `stall`, the WAV sink at
/// that path stalls as [`Stalls`] says; `injected` receives the at_ns of the
/// sample at which the first stall was injected.
fn gate(
    samples: &mut Samples,
    clients: [&Client; 2],
    drift: [f64; 2],
    stall: Option<(&Path, Stalls)>,
    injected: &mut Option<u64>,
    shut: &mut Shut,
) -> Option<Vec<GateSample>> {
    let mut log: Vec<GateSample> = Vec::new();
    // Per slot: the generation and target_ms of the last sample in which it
    // streamed.
    let mut targets: [Option<(u32, f64)>; 2] = [None; 2];
    // Per slot: the key of the current run and the at_ns of its first sample.
    let mut runs: [Option<(RunKey, u64)>; 2] = [None; 2];
    // The at_ns of the first sample in which both slots stream.
    let mut both: Option<u64> = None;
    // When the next stall is due.
    let mut next: Option<u64> = None;
    // How long after the gate began the last stall was injected.
    let mut last_injected: Option<Duration> = None;
    let started = Instant::now();
    let passed = samples.until(GATE_DEADLINE, |s| {
        if both.is_none() && (0..2u16).all(|id| s.slot(id).is_some_and(is_streaming)) {
            both = Some(s.at_ns);
            next = stall.map(|_| s.at_ns + STALL_AFTER.as_nanos() as u64);
        }
        if let (Some(due), Some((wav, st))) = (next, stall)
            && s.at_ns >= due
        {
            let step = stall_step(started.elapsed(), &st);
            if step == StallStep::Inject {
                assert!(inject_wav_sink_stall(wav, st.len), "no WAV sink at {wav:?}");
                injected.get_or_insert(s.at_ns);
                last_injected = Some(started.elapsed());
                eprintln!(
                    "inject: the WAV driver stalls for {:?}, {:.1} s after both slots streamed",
                    st.len,
                    (s.at_ns - both.unwrap_or(s.at_ns)) as f64 * 1e-9
                );
                next = st.every.map(|e| s.at_ns + e.as_nanos() as u64);
            } else {
                // It could still block the WAV driver when the attempt stops
                // its clients at the deadline (Gate 2 of a00397): no more
                // stalls in this attempt.
                eprintln!(
                    "inject: skipped, {:?} would not end {STALL_END_MARGIN:?} before the gate deadline",
                    st.len
                );
                next = None;
                // With repeated stalls the attempt ends here as a miss: run
                // stall-free to the deadline, it could open its own gate
                // about 17 s after the last stall (dev CI 47742685721: "gate
                // 101.0 s after the injected stall"; story 9d75c4 item 3).
                if step == StallStep::Miss {
                    eprintln!("gate: repeated stalls no longer fit; the attempt ends as a miss");
                    return Some(false);
                }
            }
        }
        if let (
            Some(at),
            Some((
                _,
                Stalls {
                    gate_within: Some(w),
                    ..
                },
            )),
        ) = (*injected, stall)
            && s.at_ns.saturating_sub(at) > w.as_nanos() as u64
        {
            eprintln!("gate: not open {w:?} after the injected stall");
            return Some(false);
        }
        let elapsed = started.elapsed();
        let may_end = ramp_may_end(stall.as_ref().map(|(_, st)| st), last_injected, elapsed);
        if let Some(line) = target_step(
            [s.slot(0), s.slot(1)],
            elapsed,
            both.is_some(),
            may_end,
            &mut targets,
            &mut shut.changes,
        ) {
            eprintln!("{line}");
            return Some(false);
        }
        for (id, run) in (0..2u16).zip(&mut runs) {
            let t = s.slot(id);
            let key = t.and_then(run_key);
            *run = match (key, *run) {
                (Some(k), Some((old, start))) if k == old => Some((k, start)),
                (Some(k), _) => Some((k, s.at_ns)),
                // A render part absent from one sample of the session (SPEC
                // §5.12) neither ends the run nor continues it: the next
                // sample with the part decides. The pairs with this sample
                // are unclean anyway.
                (None, Some((old, start)))
                    if t.is_some_and(|t| {
                        t.slot_state == SlotState::Active
                            && t.generation == old.0
                            && t.render.is_none()
                    }) =>
                {
                    Some((old, start))
                }
                (None, _) => None,
            };
        }
        log.push(GateSample {
            telemetry: s.clone(),
            clients: clients.map(Client::stats),
        });
        let settled = |a: &GateSample| {
            runs.iter().all(|r| {
                r.is_some_and(|(_, start)| {
                    a.telemetry.at_ns.saturating_sub(start) >= SETTLE.as_nanos() as u64
                })
            })
        };
        if let [.., a, b] = log.as_slice()
            && let Some(reason) = unclean(a, b, drift).or((!settled(a)).then_some("not settled"))
        {
            eprintln!("gate: not clean: {reason}");
            *shut.reasons.entry(reason).or_default() += 1;
            // No later run of clean pairs can contain this one.
            log.drain(..log.len() - 1);
        }
        (log.len() == GATE_PAIRS + 1).then_some(true)
    });
    (passed == Some(true)).then_some(log)
}

// ---------------------------------------------------------- 1. the mixed WAV

/// Two real clients are mixed to the WAV: frequency, level, THD+N and
/// continuity of both tones in 10 s of audio, with zero counter deltas.
///
/// The zero `underrun`, `rebuffers` and `restarts` deltas cover every loss
/// of an audible stream inside the session: an entry into Concealing, a
/// re-buffer, or a timeline restart in Streaming (a stall of the sender or
/// of the host, story 2161ad). The gate's meter condition on each slot, the
/// 10 ms RMS check and THD+N check the audio itself.
///
/// The gate needs [`GATE_PAIRS`] clean 1 Hz sample pairs, the first sample
/// of each at least [`SETTLE`] (lock and post-lock settle) into an unbroken
/// Streaming run of both slots: the steady-stream conditions alone can pass
/// during a quiet acquisition, before the loop has locked.
///
/// The measured window is the 10 s of wall time from 11.5 s to 1.5 s before
/// the gate sample. The WAV driver's deadlines are computed from the frame
/// position, so its lateness never accumulates and frame n of the WAV is
/// rendered at `start + n / fs`; the test asserts that this anchor is good
/// to 0.25 s, inside the 0.5 s that the gate covers beyond both window ends.
///
/// If the gate is missed, the test fails, except that a host stall during
/// the attempt ([`host_stall`]: a 2 ms monitor sleep overrunning by
/// [`common::STALL`] (20 ms) or more, or the server's WAV driver thread
/// overrunning one of its own sleeps or spending one file write of
/// [`common::DRIVER_STALL`] (100 ms, the render gap) or more, never its
/// render callback) allows one more attempt on a fresh server with fresh
/// clients. No other check is retried, every check that does not need the
/// window runs on a missed gate too, and a second miss fails. Each attempt
/// prints the WAV driver's delay record, so a miss shows which part of the
/// render thread's time was long (story 8e80f2), and writes one uncaptured
/// `STALLS` line ([`common::stalls_line`]).
#[test]
#[ignore = "timing-sensitive; run in release (CI job skeleton)"]
fn two_clients_mix_to_the_wav() {
    two_clients(
        "two_clients_mix_to_the_wav",
        &[("mix", None), ("mix_retry", None)],
        NO_DRIFT_PPM,
        Evidence::Any,
    );
}

/// When the first injected render stall happens: about where the stall of
/// story 8e80f2's failed CI run was (17 s into the gate, both slots
/// streaming from its first second).
const STALL_AFTER: Duration = Duration::from_secs(15);
/// The injected render stall: long enough to overrun the 1.2 s slot ring
/// (`lanmixer_dsp::ringbuf::SLOT_RING_FRAMES`, 57,600 frames) by about as
/// much as in that run (772 datagrams of 1 ms).
const INJECTED_STALL: Duration = Duration::from_secs(2);
/// The recovering attempt must open the gate this long after the injected
/// stall at the latest: [`SETTLE`] and [`GATE_PAIRS`] (33 s) plus the
/// restart, with margin (story a00397).
const RECOVER_WITHIN: Duration = Duration::from_secs(60);
/// The period of the repeated stalls of the retry test: shorter than
/// [`GATE_PAIRS`] clean pairs, so no run of them exists while the stalls
/// last. (20 s, the Gate 1 value, is not: since story a00397 the gate opens
/// about 17 s after a stall, before the next one.)
const STALL_EVERY: Duration = Duration::from_secs(10);

/// A stall must end at least this long before [`GATE_DEADLINE`], so that it
/// is over when the attempt stops its clients.
const STALL_END_MARGIN: Duration = Duration::from_secs(5);

/// May a stall of `len` start `elapsed` into the gate? Only if it ends
/// [`STALL_END_MARGIN`] or more before [`GATE_DEADLINE`].
fn stall_fits(elapsed: Duration, len: Duration) -> bool {
    elapsed + len + STALL_END_MARGIN <= GATE_DEADLINE
}

/// Render stalls injected into one attempt's WAV driver.
#[derive(Debug, Clone, Copy)]
struct Stalls {
    /// The length of each stall.
    len: Duration,
    /// The first stall comes [`STALL_AFTER`] after both slots stream; with
    /// `every`, another one every `every` after it while one still fits
    /// before the deadline ([`stall_fits`]); the first that does not ends
    /// the attempt as a miss.
    every: Option<Duration>,
    /// The gate counts as missed if it has not opened this long after the
    /// first stall.
    gate_within: Option<Duration>,
}

/// What [`gate`] does when a stall falls due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StallStep {
    /// The stall fits before the deadline: inject it.
    Inject,
    /// A single stall that does not fit: skip it, the attempt goes on.
    Skip,
    /// A repeated stall that no longer fits: the attempt ends as a miss.
    Miss,
}

/// The decision of [`gate`] for a stall due `elapsed` after the gate began.
fn stall_step(elapsed: Duration, st: &Stalls) -> StallStep {
    if stall_fits(elapsed, st.len) {
        StallStep::Inject
    } else if st.every.is_some() {
        StallStep::Miss
    } else {
        StallStep::Skip
    }
}

impl Stalls {
    /// An attempt stalled with `every` must miss: no run of clean pairs
    /// exists while the stalls last, and the first that no longer fits ends
    /// the attempt ([`StallStep::Miss`]). Its miss does not use up the
    /// host-stall retry of the unstalled attempts ([`next_step`]).
    fn must_miss(&self) -> bool {
        self.every.is_some()
    }
}

/// Stalls of the retry test: one of [`INJECTED_STALL`] every [`STALL_EVERY`]
/// while one fits, so that no run of clean pairs exists.
const REPEATED_STALLS: Stalls = Stalls {
    len: INJECTED_STALL,
    every: Some(STALL_EVERY),
    gate_within: None,
};

/// One stall of [`INJECTED_STALL`] that the attempt must recover from
/// within [`RECOVER_WITHIN`].
const ONE_STALL: Stalls = Stalls {
    len: INJECTED_STALL,
    every: None,
    gate_within: Some(RECOVER_WITHIN),
};

/// Which host stalls allow the retry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Evidence {
    /// The 2 ms monitor ([`common::STALL`]), or the WAV driver's own sleeps
    /// and file writes ([`common::DRIVER_STALL`]; [`host_stall`]).
    Any,
    /// The 2 ms monitor only: the injected stall fills the driver record.
    Monitor,
}

/// [`two_clients_mix_to_the_wav`] with the WAV driver stalled once for
/// [`INJECTED_STALL`] after a file write, [`STALL_AFTER`] after both slots
/// stream (the failure of story 8e80f2): the stalled attempt itself must
/// open the gate within [`RECOVER_WITHIN`] of the injection and pass every
/// check (story a00397: the render DLL keeps the device timeline across a
/// render gap, SPEC §5.6.2).
///
/// It is retried only if the 2 ms monitor saw a host stall of
/// [`common::STALL`] or more (the driver record does not count: the
/// injection fills it), and the retry is stalled the same way.
#[test]
#[ignore = "timing-sensitive; run in release (CI job skeleton)"]
fn two_clients_recover_after_a_render_stall() {
    two_clients(
        "two_clients_recover_after_a_render_stall",
        &[
            ("recover", Some(ONE_STALL)),
            ("recover_retry", Some(ONE_STALL)),
        ],
        NO_DRIFT_PPM,
        Evidence::Monitor,
    );
}

/// [`two_clients_mix_to_the_wav`] with its first attempt's WAV driver
/// stalled for [`INJECTED_STALL`] after a file write every [`STALL_EVERY`]
/// from [`STALL_AFTER`] after both slots stream, while one still fits before
/// the gate deadline (the attempt then ends as a miss at once):
/// no settled run of clean pairs exists, so the attempt misses the gate, is
/// abandoned with a `RETRY` line that names the render-side stall (a file
/// write of [`INJECTED_STALL`], above [`common::DRIVER_STALL`]), and the
/// fresh, unstalled attempt passes. This covers the retry path end to end
/// (story 8e80f2); a single stall is recovered from
/// ([`two_clients_recover_after_a_render_stall`]).
///
/// The stalled attempt is a fixture that must miss, so its retry does not
/// use up the host-stall allowance of the unstalled attempt (story ad72f1):
/// if that one misses with a host stall, a second `RETRY` line follows and a
/// third attempt, also unstalled, runs on a fresh server with fresh clients;
/// a miss of the third attempt fails ([`next_step`]). Watchdog:
/// [`LIMIT_RETRY_TEST`].
#[test]
#[ignore = "timing-sensitive; run in release (CI job skeleton)"]
fn two_clients_retry_after_a_render_stall() {
    let why = two_clients(
        "two_clients_retry_after_a_render_stall",
        &[
            ("stall", Some(REPEATED_STALLS)),
            ("stall_retry", None),
            ("stall_retry2", None),
        ],
        NO_DRIFT_PPM,
        Evidence::Any,
    );
    let why = why.expect("the stalled attempt missed the gate and was retried");
    assert!(
        why.contains("render-side stall: a WAV driver file write took"),
        "the retry names the render-side stall: {why}"
    );
}

/// [`two_clients_mix_to_the_wav`] with the two clients' clocks drifting in
/// opposite directions ([`DRIFT_A_PPM`], [`DRIFT_B_PPM`]); the WAV sink's
/// clock does not drift. The gate needs each slot's trim within
/// [`TRIM_TOLERANCE_PPM`] of its client's drift, and each tone must sit at
/// its nominal frequency scaled by `1 + drift x 1e-6`: the server resamples
/// each stream from its client's clock to its own.
#[test]
#[ignore = "timing-sensitive; run in release (CI job skeleton)"]
fn two_clients_track_opposing_drift() {
    two_clients(
        "two_clients_track_opposing_drift",
        &[("drift", None), ("drift_retry", None)],
        [DRIFT_A_PPM, DRIFT_B_PPM],
        Evidence::Any,
    );
}

/// The body of the two-client tests: the `attempts`, each in its scratch
/// directory and with the WAV driver stalled as its [`Stalls`] say, if
/// given, each on a fresh server with fresh clients, until [`next_step`]
/// says pass or fail. A miss is retried only with a host stall of the
/// `kind` (each kind with its own bound, [`host_stall`]); each retry writes
/// an uncaptured `RETRY` line (and a `::warning` under GitHub Actions).
/// Returns the reason of the first retry, if there was one.
fn two_clients(
    name: &'static str,
    attempts: &[(&str, Option<Stalls>)],
    drift: [f64; 2],
    kind: Evidence,
) -> Option<String> {
    let limit = if attempts.len() > 2 {
        LIMIT_RETRY_TEST
    } else {
        LIMIT_TWO_CLIENTS
    };
    let _watchdog = watchdog(name, limit);
    let plan: Vec<Option<Stalls>> = attempts.iter().map(|a| a.1).collect();
    let mut outcomes: Vec<Option<Miss>> = Vec::new();
    let mut first = None;
    for (dir, stall) in attempts {
        outcomes.push(mix(dir, drift, *stall, kind).err());
        match next_step(name, &plan, &outcomes) {
            Next::Pass => return first,
            Next::Retry(why) => {
                // Not captured by libtest, so it shows in a passing run.
                let _ = writeln!(std::io::stderr(), "RETRY {why}");
                if let Some(w) = retry_warning(
                    "skeleton retry",
                    &why,
                    std::env::var_os("GITHUB_ACTIONS").is_some(),
                ) {
                    let _ = writeln!(std::io::stderr(), "{w}");
                }
                first.get_or_insert(why);
            }
            Next::Fail(message) => panic!("{message}"),
        }
    }
    unreachable!("next_step retries only while an attempt is left")
}

/// What [`two_clients`] does after an attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Next {
    /// The gate opened and every check passed: the test passes.
    Pass,
    /// Run the next attempt; the reason of the retry.
    Retry(String),
    /// The test fails with this message.
    Fail(String),
}

/// The retry rule of the two-client tests (stories 8e80f2, ad72f1), given
/// the `plan` (the [`Stalls`] of each attempt) and the `outcomes` so far
/// (`None` for a pass, the [`Miss`] otherwise; the last one is the attempt
/// just run).
///
/// A pass ends the test. A miss with no host stall ([`Miss::evidence`] is
/// `None`) fails it. An attempt stalled with [`Stalls::every`] is a fixture
/// that must miss: its miss is retried and does not count. Of the other
/// attempts, the first miss with a host stall is retried; a second one
/// fails, whatever its evidence. So a test without a fixture has at most
/// two attempts, and the retry test at most three.
fn next_step(name: &str, plan: &[Option<Stalls>], outcomes: &[Option<Miss>]) -> Next {
    let Some(Some(last)) = outcomes.last() else {
        return Next::Pass;
    };
    let misses = || outcomes.iter().flatten();
    let Some(evidence) = &last.evidence else {
        return Next::Fail(if outcomes.len() == 1 {
            format!(
                "gate missed after {:?}, with no host stall ({}): {}",
                last.took,
                evidence_bounds(false),
                last.record
            )
        } else {
            missed_text(misses())
        });
    };
    let natural = plan
        .iter()
        .zip(outcomes)
        .filter(|(st, o)| o.is_some() && !st.is_some_and(|st| st.must_miss()))
        .count();
    if natural > 1 || outcomes.len() >= plan.len() {
        return Next::Fail(missed_text(misses()));
    }
    Next::Retry(format!(
        "{name}: gate missed after {:?}; {evidence}",
        last.took
    ))
}

/// `gate missed twice: after A (evidence), then after B (evidence; record)`:
/// every miss with its host stall, and the record of the last one.
fn missed_text<'m>(misses: impl Iterator<Item = &'m Miss>) -> String {
    let misses: Vec<&Miss> = misses.collect();
    let count = match misses.len() {
        2 => "twice".to_string(),
        n => format!("{n} times"),
    };
    let items: Vec<String> = misses
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let ev = m
                .evidence
                .clone()
                .unwrap_or_else(|| format!("no host stall ({})", evidence_bounds(false)));
            if i + 1 == misses.len() {
                format!("after {:?} ({ev}; {})", m.took, m.record)
            } else {
                format!("after {:?} ({ev})", m.took)
            }
        })
        .collect();
    format!("gate missed {count}: {}", items.join(", then "))
}

/// What one attempt leaves for the checks after the server has stopped.
struct Mixed {
    gate: Option<Vec<GateSample>>,
    gate_took: Duration,
    samples: Vec<TelemetrySample>,
    /// The WAV driver's delay record over the gate (reset when B starts,
    /// read when the gate closed).
    driver: Option<DriverDelays>,
    /// The at_ns of the sample at which the first stall was injected.
    injected_ns: Option<u64>,
    /// Why the gate was shut.
    shut: Shut,
    start_ns: u64,
    end_ns: u64,
}

/// A missed gate, every other check of the attempt passed.
struct Miss {
    /// How long the gate waited.
    took: Duration,
    /// The host stall that allows the retry ([`host_stall`]), if any.
    evidence: Option<String>,
    /// The WAV driver's delay record, the monitor's worst overshoot and why
    /// the gate was shut ([`Shut`]).
    record: String,
}

/// One attempt with every check (the WAV driver stalled as `stall` says, if
/// given); a [`Miss`] if the gate was missed and every other check passed,
/// with the host stall of the `evidence` kind that allows a retry, if any.
/// Writes one uncaptured `STALLS` line ([`common::stalls_line`]).
fn mix(name: &str, drift: [f64; 2], stall: Option<Stalls>, evidence: Evidence) -> Result<(), Miss> {
    let wav = scratch_in("skeleton", name).join("out.wav");
    let done = AtomicBool::new(false);
    let (m, monitor) = std::thread::scope(|s| {
        let monitor = s.spawn(|| monitor_stalls(&done));
        // Set on a panic too, so the scope ends.
        let end = SetOnDrop(&done);
        let m = run_mix(&wav, drift, stall);
        drop(end);
        (m, monitor.join().unwrap())
    });
    print_stalls(name, &monitor, None, m.driver, None);
    let worst = monitor.worst;
    let record = format!(
        "{}; worst monitor overshoot {worst:?}; {}",
        driver_text(m.driver, m.start_ns),
        m.shut
    );
    eprintln!("attempt {name}: {record}");

    // ---- the whole run
    // Each slot must have published a render part. A part may be absent from
    // one sample (SPEC §5.12), but a part absent from two consecutive
    // samples of one session is a failure (no data is never a pass).
    // The rule also covers the first two samples of a session. That is safe:
    // both writers publish within one block or one datagram (about 10 ms) of
    // the bind, and the samples are 1 s apart.
    let mut published = [false; 2];
    // Per slot: the generation and the absent parts (render, ingest) of the
    // previous sample, if the slot was Active in it.
    let mut previous: [Option<(u32, bool, bool)>; 2] = [None; 2];
    for s in &m.samples {
        let line = s.summary_line();
        assert_eq!(s.global.limiter_gr_db, 0.0, "{line}");
        assert_eq!(s.global.malformed, 0, "{line}");
        assert_eq!(s.global.unknown_session, 0, "{line}");
        for (id, t) in &s.slots {
            let i = usize::from(*id);
            let previous = previous.get_mut(i).expect("two slots");
            if t.slot_state != SlotState::Active {
                *previous = None;
                continue;
            }
            if let Some(r) = t.render {
                assert_eq!(r.render_faults, 0, "slot {id}: {line}");
                published[i] = true;
            }
            let (render, ingest) = (t.render.is_none(), t.ingest.is_none());
            if let Some((g, r, n)) = *previous
                && g == t.generation
            {
                assert!(
                    !(r && render),
                    "slot {id}: the render part is absent from two consecutive samples: {line}"
                );
                assert!(
                    !(n && ingest),
                    "slot {id}: the ingest part is absent from two consecutive samples: {line}"
                );
            }
            *previous = Some((t.generation, render, ingest));
        }
    }
    assert!(
        published.iter().all(|p| *p),
        "a slot never published a render part"
    );
    let x = read_wav(&wav);
    let frames = x.left.len();
    let wav_s = frames as f64 / f64::from(FS);
    let wall_s = (m.end_ns - m.start_ns) as f64 * 1e-9;
    eprintln!(
        "wav: {wav_s:.3} s for {wall_s:.3} s of wall time, anchor error {:+.3} s",
        wav_s - wall_s
    );
    assert!(
        (wav_s - wall_s).abs() <= 0.25,
        "the WAV has {wav_s:.3} s for {wall_s:.3} s of wall time"
    );
    let peak = |x: &[f32]| {
        assert!(x.iter().all(|s| s.is_finite()), "a non-finite sample");
        x.iter().fold(0.0f32, |p, s| p.max(s.abs()))
    };
    let (left, right) = (peak(&x.left), peak(&x.right));
    eprintln!("whole-run peak: left {left:.5}, right {right:.5}");
    assert!(left <= 0.21 && right <= 0.21, "peak {left} / {right}");
    for id in 0..2u16 {
        let last = m.samples.iter().rev().find_map(|s| s.slot(id)?.render);
        if let Some(r) = last {
            eprintln!(
                "slot {id}: whole-run underrun {}, rebuffers {}, reacquires {}",
                r.underrun, r.rebuffers, r.reacquires
            );
        }
    }

    // ---- the measured window
    let Some(gate) = &m.gate else {
        return Err(Miss {
            took: m.gate_took,
            evidence: host_stall(
                worst,
                if evidence == Evidence::Any {
                    m.driver
                } else {
                    None
                },
                m.start_ns,
            ),
            record,
        });
    };
    eprintln!(
        "gate after {:.1} s, worst host stall {worst:?}",
        m.gate_took.as_secs_f64()
    );
    if let Some(at) = m.injected_ns {
        let gate_at = gate.last().map_or(at, |g| g.telemetry.at_ns);
        eprintln!(
            "gate {:.1} s after the injected stall",
            gate_at.saturating_sub(at) as f64 * 1e-9
        );
    }
    for (id, d) in (0..2u16).zip(drift) {
        let trims: Vec<f64> = gate
            .iter()
            .map(|g| {
                g.telemetry
                    .slot(id)
                    .and_then(|t| t.render)
                    .unwrap()
                    .delta_ppm
            })
            .collect();
        let lo = trims.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = trims.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let off = trims.iter().map(|t| (t - d).abs()).fold(0.0, f64::max);
        eprintln!(
            "slot {id}: gate trim {lo:+.2} to {hi:+.2} ppm over {} samples, drift {d:+.1} ppm, \
             largest |trim - drift| {off:.2} ppm",
            trims.len()
        );
    }
    let (first, last) = (&gate[0].telemetry, &gate[gate.len() - 1].telemetry);
    for id in 0..2u16 {
        let (a, b) = (first.slot(id).unwrap(), last.slot(id).unwrap());
        assert_eq!(a.generation, b.generation, "slot {id}");
        let (p, q) = (a.render.expect("render"), b.render.expect("render"));
        let delta = [
            q.underrun.wrapping_sub(p.underrun),
            q.rebuffers.wrapping_sub(p.rebuffers),
            q.restarts.wrapping_sub(p.restarts),
            q.render_faults.wrapping_sub(p.render_faults),
        ];
        eprintln!(
            "slot {id}: underrun, rebuffers, restarts, render_faults deltas {delta:?}, \
             target {:.2} ms, trim {:+.2} to {:+.2} ppm",
            q.target_ms, p.delta_ppm, q.delta_ppm
        );
        assert_eq!(delta, [0, 0, 0, 0], "slot {id}");
    }
    let frame = |before_ns: u64| {
        let ns = last.at_ns - before_ns - m.start_ns;
        usize::try_from(ns * u64::from(FS) / 1_000_000_000).unwrap()
    };
    let from = frame(WINDOW_NS.0);
    assert!(frame(WINDOW_NS.1) - from >= 10 * FS as usize - 1);
    let window = from..from + 10 * FS as usize;
    assert!(window.end <= frames, "window {window:?} of {frames} frames");
    check_window(&x.left[window.clone()], &x.right[window], drift);
    Ok(())
}

/// Runs the server and both clients, with client A's and B's mock captures
/// at `drift` ppm, until the gate passes or its deadline (the WAV driver
/// stalled as `stall` says, if given), and stops them.
fn run_mix(wav: &Path, drift: [f64; 2], stall: Option<Stalls>) -> Mixed {
    let cfg = server_config(wav, 2, (0, 0));
    let before = monotonic_ns();
    let h = Server::start(&cfg).expect("server starts");
    let after = monotonic_ns();
    assert!(
        after - before < 100_000_000,
        "Server::start took {} ms",
        (after - before) / 1_000_000
    );
    let mut samples = Samples::of(&h);
    let mock_a = MockCaptureParams {
        drift_ppm: drift[0],
        ..mock_a()
    };
    let mock_b = MockCaptureParams {
        drift_ppm: drift[1],
        ..mock_b()
    };
    let a = start_client(h.control_addr(), "a", &mock_a);
    samples
        .active(0, ACTIVE_WITHIN)
        .expect("slot 0 Active before B starts");
    let b = start_client(h.control_addr(), "b", &mock_b);
    // The record covers the gate only: the first writes of a new WAV file
    // can take tens of ms on Windows (24 ms seen on A), and nothing before
    // the gate can cost it.
    assert!(reset_wav_sink_delays(wav), "no WAV sink at {wav:?}");
    let t = Instant::now();
    let mut injected_ns = None;
    let mut shut = Shut::default();
    let gate = gate(
        &mut samples,
        [&a, &b],
        drift,
        stall.map(|st| (wav, st)),
        &mut injected_ns,
        &mut shut,
    );
    let gate_took = t.elapsed();
    let driver = wav_sink_delays(wav);

    a.stop().expect("A stops");
    b.stop().expect("B stops");
    samples
        .all_free()
        .expect("every slot Free within 2 s of the stop");
    let samples = samples.log;
    stop_server(h);
    Mixed {
        gate,
        gate_took,
        samples,
        driver,
        injected_ns,
        shut,
        start_ns: before.midpoint(after),
        end_ns: monotonic_ns(),
    }
}

/// How far from `nominal x (1 + drift x 1e-6)` each tone's frequency may be:
/// [`TRIM_TOLERANCE_PPM`], plus 4 ppm for the trim's slew between two 1 Hz
/// samples.
const FREQUENCY_TOLERANCE_PPM: f64 = 20.0;
/// Half-width of the search for each tone's peak around its expected
/// frequency.
const FREQUENCY_SEARCH_HZ: f64 = 5.0;

/// THD+N limit of each tone, the other excluded (Gate 2 round 1 rule: every
/// required evidence row read -96 dB or lower with the settle gate).
const THD_N_LIMIT_DB: f64 = -90.0;

/// The two FFT records: the first and the last 5.46 s of the window.
const RECORD: usize = 1 << 18;

/// `drift` is client A's and B's drift in ppm.
fn check_window(left: &[f32], right: &[f32], drift: [f64; 2]) {
    let fs = f64::from(FS);
    let expected = [
        TONE_A * (1.0 + drift[0] * 1e-6),
        TONE_B * (1.0 + drift[1] * 1e-6),
    ];
    let records = |x: &[f32]| [to_f64(&x[..RECORD]), to_f64(&x[x.len() - RECORD..])];
    let mut freq = Vec::new();
    let mut level = Vec::new();
    let mut thd_n = Vec::new();
    for (i, (l, r)) in records(left).iter().zip(&records(right)).enumerate() {
        // The level and THD+N look 3 bins (0.55 Hz) around the frequency
        // given, so they get the measured one.
        let f = expected.map(|e| tone_frequency_hz(l, fs, e, FREQUENCY_SEARCH_HZ));
        for (tone, nominal) in [TONE_A, TONE_B].into_iter().enumerate() {
            let at = format!("record {i}, {nominal} Hz");
            let ppm = |reference: f64| (f[tone] / reference - 1.0) * 1e6;
            let dl = tone_level_db(l, fs, f[tone]) + 20.0;
            let dr = tone_level_db(r, fs, f[tone]) + 20.0;
            let d = thd_n_db_excluding(l, fs, f[tone], &[f[1 - tone]], 20.0, 20_000.0);
            eprintln!(
                "{at}: frequency {:.5} Hz, {:+.2} ppm from nominal, {:+.2} ppm from the expected \
                 {:.5} Hz, level error {dl:+.4} dB left, {dr:+.4} dB right, THD+N {d:.2} dB",
                f[tone],
                ppm(nominal),
                ppm(expected[tone]),
                expected[tone]
            );
            freq.push((at.clone(), ppm(expected[tone])));
            level.push((format!("{at}, left"), dl));
            level.push((format!("{at}, right"), dr));
            thd_n.push((at, d));
        }
    }
    let db: Vec<f64> = levels(left)
        .iter()
        .map(|l| 20.0 * (l / AMP).log10())
        .collect();
    assert_eq!(db.len(), 1000, "10 ms windows");
    let lo = db.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = db.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    eprintln!("10 ms RMS: {lo:+.3} to {hi:+.3} dB");

    for (at, d) in freq {
        assert!(
            d.abs() <= FREQUENCY_TOLERANCE_PPM,
            "{at}: frequency {d:+.2} ppm from the expected"
        );
    }
    for (at, d) in level {
        assert!(d.abs() <= 0.5, "{at}: level off by {d:+.3} dB");
    }
    for (at, d) in thd_n {
        assert!(d <= THD_N_LIMIT_DB, "{at}: THD+N {d:.2} dB");
    }
    assert!(
        lo >= -1.0 && hi <= 1.0,
        "10 ms RMS from {lo:+.3} to {hi:+.3} dB"
    );
}

// ---------------------------------------------------------- 2. slot reuse

#[test]
fn stopped_clients_free_their_slots() {
    let _watchdog = watchdog("stopped_clients_free_their_slots", LIMIT);
    let wav = scratch_in("skeleton", "slots").join("out.wav");
    let h = Server::start(&server_config(&wav, 2, (0, 0))).expect("server starts");
    let mut samples = Samples::of(&h);
    // A placeholder takes slot 0, so B gets slot 1 and stays there for all
    // three cycles.
    let placeholder = start_client(h.control_addr(), "placeholder", &mock_a());
    let first = samples.active(0, ACTIVE_WITHIN).expect("slot 0 Active");
    let b = start_client(h.control_addr(), "b", &mock_b());
    // A part absent from one sample (SPEC §5.12) is waited out, here and
    // below; a part that is present and wrong fails at once.
    let b_start = until_parts(
        &mut samples.within(ACTIVE_WITHIN),
        1,
        |t| t.slot_state == SlotState::Active,
        is_streaming,
        |_| Ok(()),
    )
    .unwrap_or_else(|e| panic!("B streams: {e}"))
    .1;
    let b_ingest = b_start.ingest.expect("B's ingest part");
    placeholder.stop().expect("placeholder stops");
    samples.free(0).expect("slot 0 Free within 2 s");

    let mut generations = vec![first];
    for cycle in 1..=3 {
        let a = start_client(h.control_addr(), "a", &mock_a());
        // Every reading of this session up to the first Streaming sample
        // with both parts: no counter has moved yet.
        let mut session = None;
        let up = until_parts(
            &mut samples.within(ACTIVE_WITHIN),
            0,
            |t| t.slot_state == SlotState::Active,
            is_streaming,
            |t| {
                let g = *session.get_or_insert(t.generation);
                if t.generation != g {
                    return Err(format!("generation {} after {g}", t.generation));
                }
                fresh_session(t)
            },
        );
        let up = up.unwrap_or_else(|e| panic!("cycle {cycle}: A's first readings: {e}"));
        let generation = up.1.generation;
        assert!(
            !generations.contains(&generation),
            "cycle {cycle}: generation {generation} again ({generations:?})"
        );
        generations.push(generation);
        a.stop().expect("A stops");
        samples
            .free(0)
            .unwrap_or_else(|| panic!("cycle {cycle}: slot 0 not Free within 2 s"));
    }

    let b_end = until_parts(
        &mut samples.within(ACTIVE_WITHIN),
        1,
        |_| true,
        |_| true,
        |t| {
            if (t.slot_state, t.generation) != (SlotState::Active, b_start.generation) {
                return Err(format!(
                    "B's slot is {:?} in generation {}, not Active in {}",
                    t.slot_state, t.generation, b_start.generation
                ));
            }
            match t.ingest {
                Some(i) if i != b_ingest => {
                    Err(format!("B's ingest counters {i:?}, expected {b_ingest:?}"))
                }
                _ => Ok(()),
            }
        },
    )
    .unwrap_or_else(|e| panic!("B's end: {e}"))
    .1;
    assert_eq!(b_end.slot_state, SlotState::Active);
    assert_eq!(b_end.generation, b_start.generation, "B's generation");
    assert_eq!(b_end.ingest, Some(b_ingest), "B's ingest counters");
    assert_eq!(b.stats().sessions, 1, "B's sessions");
    b.stop().expect("B stops");
    samples.all_free().expect("every slot Free within 2 s");
    samples.assert_no_drops();
    drop(samples);
    stop_server(h);
}

// ------------------------------------------------ 3. the client role's stop

/// One test only: the stop flag and the Ctrl-C handler are process-wide.
#[test]
fn client_role_stops_on_request() {
    let _watchdog = watchdog("client_role_stops_on_request", LIMIT);
    let wav = scratch_in("skeleton", "role").join("out.wav");
    let h = Server::start(&server_config(&wav, 1, (0, 0))).expect("server starts");
    let cfg = Config {
        role: Role::Client,
        network: network(),
        server: None,
        client: Some(ClientConfig {
            server_addr: ServerAddr::Addr(h.control_addr()),
            name: "role".to_owned(),
            packet_duration_ms: 1.0,
            capture_mode: CaptureMode::Mock,
            capture_device: "default".to_owned(),
            mute_local_output: false,
            reconnect_backoff_ms: 200,
            mock: Some(MockConfig {
                frequency_hz: TONE_A,
                level_dbfs: -20.0,
                sample_rate: FS,
                channels: 2,
                block_frames: 480,
                drift_ppm: 0.0,
            }),
        }),
    };
    let role = std::thread::spawn(move || {
        let mut err = Vec::new();
        let code = client::run_role(&cfg, &mut err);
        (code, String::from_utf8(err).unwrap_or_default())
    });
    let mut samples = Samples::of(&h);
    samples.active(0, ACTIVE_WITHIN).expect("slot 0 Active");
    let t = Instant::now();
    client::request_stop();
    wait_for(Duration::from_secs(3), || role.is_finished().then_some(()))
        .expect("run_role returns within 3 s");
    let took = t.elapsed();
    assert_eq!(role.join().unwrap(), (0, String::new()));
    samples.free(0).expect("slot 0 Free within 2 s");
    eprintln!("run_role returned {took:?} after the request");
    drop(samples);
    stop_server(h);
}

// --------------------------------------------------------------- 4. restart

fn free_ports() -> Ports {
    let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    (
        tcp.local_addr().unwrap().port(),
        udp.local_addr().unwrap().port(),
    )
}

/// The number of 10 ms windows with the tone throughout (-20 dBFS, within
/// 1 dB).
fn tone_windows(x: &[f32]) -> usize {
    let full = AMP * std::f64::consts::FRAC_1_SQRT_2;
    x.as_chunks::<WIN>()
        .0
        .iter()
        .filter(|w| (20.0 * (rms(*w) / full).log10()).abs() <= 1.0)
        .count()
}

#[test]
fn client_reconnects_after_a_server_restart_on_the_same_port() {
    const RECONNECT_WITHIN: Duration = Duration::from_secs(8);
    let _watchdog = watchdog(
        "client_reconnects_after_a_server_restart_on_the_same_port",
        LIMIT,
    );
    let dir = scratch_in("skeleton", "restart");
    let (wav1, wav2) = (dir.join("first.wav"), dir.join("second.wav"));
    let mut ports = free_ports();
    let first = match Server::start(&server_config(&wav1, 1, ports)) {
        // Someone took a port since it was picked.
        Err(StartError::Bind { .. }) => {
            ports = free_ports();
            Server::start(&server_config(&wav1, 1, ports))
        }
        r => r,
    };
    let h = first.expect("server starts");
    let c = start_client(h.control_addr(), "restart", &mock_a());
    let uuid = c.client_uuid().to_owned();
    Samples::of(&h)
        .streaming(0, ACTIVE_WITHIN)
        .expect("Streaming on the first server");
    assert_eq!(c.stats().sessions, 1);

    let again = server_config(&wav2, 1, ports);
    // The 1 s bound allows for the stalls seen during the call only.
    let watch = MonitorWatch::start();
    let t = Instant::now();
    let ((stopped, record), returned) = (h.shutdown_with_timings(), Instant::now());
    // The re-bind: the statement after the shutdown, no sleep, no retry.
    let second = Server::start(&again);
    // The monitor runs on through the second start; only the part of each
    // overshoot's sleep before `shutdown` returned counts (story 326842).
    let during = watch.stop();
    let took = returned - t;
    let h = second.expect("the same ports bind again at once");
    stopped.expect("clean shutdown");
    check_shutdown(took, returned, &during, record.as_ref());

    // Counted from the return of `shutdown`, just before the second start.
    let since_start = || t.elapsed() - took;
    let mut samples = Samples::of(&h);
    samples
        .streaming(0, RECONNECT_WITHIN.saturating_sub(since_start()))
        .expect("Streaming on the second server within 8 s");
    let reconnected = since_start();
    eprintln!("streaming again {reconnected:?} after the second start; shutdown took {took:?}");
    assert!(
        reconnected <= RECONNECT_WITHIN,
        "reconnected after {reconnected:?}"
    );
    assert_eq!(c.stats().sessions, 2, "sessions");
    assert_eq!(c.client_uuid(), uuid);

    // Leaves more than 1 s of tone in the second WAV.
    let more = Instant::now();
    samples.until(Duration::from_secs(4), |_| {
        (more.elapsed() >= Duration::from_secs(2)).then_some(())
    });
    if let Some(s) = samples.log.last() {
        eprintln!(
            "second server: unknown_session {}, malformed {}",
            s.global.unknown_session, s.global.malformed
        );
    }
    drop(samples);
    c.stop().expect("client stops");
    stop_server(h);
    let windows = tone_windows(&read_wav(&wav2).left);
    eprintln!("second WAV: {windows} windows of 10 ms with the tone");
    assert!(windows >= 100, "{windows} windows of 10 ms with the tone");
}

// ------------------------------------------------ 5. capture rate change

/// A wall-clock mock capture that faults once `faults` exceeds its index,
/// like a WASAPI loopback whose device was invalidated by a rate change.
/// It records the longest interval between two of its capture callbacks in
/// `gaps` (story 80a844).
struct FaultingMock {
    inner: MockCapture,
    index: usize,
    faults: Arc<AtomicUsize>,
    gaps: Arc<CaptureGaps>,
}

/// The longest interval between the wake-up times of two consecutive
/// capture callbacks, per opening of the client's mock (0: 48 kHz, 1: the
/// re-open at 44.1 kHz), and the `monotonic_ns` at its end. Both mocks run
/// 10 ms blocks; an interval well over 10 ms is a late wake-up of the mock's
/// driver thread, which is the host's scheduling, not the client's code
/// (diagnostic, story 80a844). `lanmixer-audio` keeps a `DriverDelays`
/// record for the WAV sink only, so this is read from the callback.
#[derive(Default)]
struct CaptureGaps {
    worst_ns: [std::sync::atomic::AtomicU64; 2],
    at_ns: [std::sync::atomic::AtomicU64; 2],
}

impl CaptureGaps {
    /// `"N ms ending T s after the fault"` for opening `i`.
    fn text(&self, i: usize, fault_ns: u64) -> String {
        let ns = self.worst_ns[i].load(Ordering::Relaxed);
        if ns == 0 {
            return "no interval recorded".to_owned();
        }
        let at = self.at_ns[i].load(Ordering::Relaxed) as f64 - fault_ns as f64;
        format!(
            "{:.2} ms ending {:.2} s after the fault",
            ns as f64 * 1e-6,
            at * 1e-9
        )
    }
}

impl lanmixer_audio::DeviceInfo for FaultingMock {
    fn name(&self) -> &str {
        "faulting mock"
    }
    fn id(&self) -> &str {
        "faulting mock"
    }
    fn is_default(&self) -> bool {
        false
    }
}

impl lanmixer_audio::AudioCapture for FaultingMock {
    fn format(&self) -> lanmixer_audio::StreamFormat {
        self.inner.format()
    }
    fn period_frames(&self) -> u32 {
        self.inner.period_frames()
    }
    fn start(
        &mut self,
        mut callback: lanmixer_audio::CaptureCallback,
    ) -> Result<(), lanmixer_audio::AudioError> {
        let (gaps, i) = (Arc::clone(&self.gaps), self.index.min(1));
        let mut last_ns = None;
        // Two relaxed loads or stores per block; no allocation or lock.
        self.inner.start(Box::new(move |x, info| {
            if let Some(last) = last_ns {
                let gap = info.timestamp_ns.saturating_sub(last);
                if gap > gaps.worst_ns[i].load(Ordering::Relaxed) {
                    gaps.worst_ns[i].store(gap, Ordering::Relaxed);
                    gaps.at_ns[i].store(info.timestamp_ns, Ordering::Relaxed);
                }
            }
            last_ns = Some(info.timestamp_ns);
            callback(x, info);
        }))
    }
    fn stop(&mut self) -> Result<(), lanmixer_audio::AudioError> {
        self.inner.stop()
    }
    fn is_faulted(&self) -> bool {
        self.faults.load(Ordering::Relaxed) > self.index
    }
}

/// Slot 0's render side in one 1 Hz sample, as the settled-window rule
/// reads it (story 80a844).
#[derive(Debug, Clone, Copy, PartialEq)]
struct RateSample {
    streaming: bool,
    target_ms: f64,
    burst_ms: f64,
    delta_ppm: f64,
    /// `underrun`, `rebuffers`, `reacquires`.
    counts: [u64; 3],
}

impl RateSample {
    /// An absent slot or render part (SPEC §5.12) reads as not Streaming.
    fn of(t: Option<&SlotTelemetrySnapshot>) -> Self {
        match t.and_then(|t| t.render) {
            Some(r) => Self {
                streaming: t.is_some_and(is_streaming),
                target_ms: r.target_ms,
                burst_ms: r.burst_ms,
                delta_ppm: r.delta_ppm,
                counts: [r.underrun, r.rebuffers, r.reacquires],
            },
            None => Self {
                streaming: false,
                target_ms: f64::NAN,
                burst_ms: f64::NAN,
                delta_ppm: f64::NAN,
                counts: [0; 3],
            },
        }
    }
}

/// Consecutive settled samples that make a settled window. At 1 Hz they
/// span about 2 s, more than the 1.37 s analysis tail plus its 0.5 s gap.
const SETTLED_SAMPLES: usize = 3;
/// The largest `|delta_ppm|` of a settled sample: TH-9's tracking clamp,
/// half of the ±1 Hz pitch tolerance (±1003 ppm at 997 Hz). A test
/// condition, not a product threshold.
const SETTLED_PPM: f64 = 500.0;
/// The tone's pitch and level tolerances in the settled window.
const PITCH_TOLERANCE_HZ: f64 = 1.0;
const LEVEL_TOLERANCE_DB: f64 = 1.0;
/// The shortest time from the capture fault to the stop: the "stays
/// Streaming" check covers at least this long.
const AFTER_FAULT: Duration = Duration::from_secs(5);
/// The longest wait for a settled window, from Streaming at 44.1 kHz. A
/// rise of `observed_burst` needs a new maximum each time, so slews die
/// out; a loop still off after this is a lasting error. The waits measured
/// (story eb7b19) are 4.0 to 10.0 s: six `dev` CI runs on both jobs after
/// a00397, and A idle and loaded; 25 s is 2.5 times the largest, a margin
/// kept for a noisy runner.
const SETTLE_DEADLINE: Duration = Duration::from_secs(25);
/// The gap between the end of the analysed tail and the end of the WAV.
const TAIL_GAP: Duration = Duration::from_millis(500);
/// The longest stop (from the last settled sample to the return of the
/// server shutdown) that keeps the tail in the settled window. Measured
/// 19 to 51 ms on CI and 21 to 130 ms on A (idle and loaded).
const STOP_WITHIN: Duration = Duration::from_millis(400);
const _: () = assert!(STOP_WITHIN.as_millis() < TAIL_GAP.as_millis());

/// The indices of the last [`SETTLED_SAMPLES`] of `w` if they are settled:
/// all Streaming, all within [`SETTLED_PPM`], one `target_ms`, and no new
/// underrun, re-buffer or re-acquisition between them.
fn settled_tail(w: &[RateSample]) -> Option<std::ops::Range<usize>> {
    let at = w.len().checked_sub(SETTLED_SAMPLES)?;
    let first = w[at];
    w[at..]
        .iter()
        .all(|s| {
            s.streaming
                && s.delta_ppm.abs() <= SETTLED_PPM
                && s.target_ms == first.target_ms
                && s.counts == first.counts
        })
        .then_some(at..w.len())
}

/// Takes samples from `next` (`None` once [`SETTLE_DEADLINE`] has passed)
/// until the last ones are a settled window ([`settled_tail`]) and
/// `ready()`; returns that window. The error holds every line taken.
fn settle(
    mut next: impl FnMut() -> Option<(RateSample, String)>,
    ready: impl Fn() -> bool,
) -> Result<Vec<RateSample>, String> {
    let (mut seen, mut lines) = (Vec::new(), Vec::new());
    while let Some((s, line)) = next() {
        seen.push(s);
        lines.push(line);
        if ready()
            && let Some(r) = settled_tail(&seen)
        {
            return Ok(seen[r].to_vec());
        }
    }
    Err(format!(
        "no settled window ({SETTLED_SAMPLES} samples Streaming, |delta_ppm| <= {SETTLED_PPM}, \
         one target_ms, no new underrun, rebuffer or reacquire) within {SETTLE_DEADLINE:?} of \
         Streaming at 44.1 kHz; the samples since then:\n{}",
        lines.join("\n")
    ))
}

/// Why the tone in the settled window misses 997 Hz ±1 Hz at -20 dBFS
/// ±1 dB, if it does.
fn tone_miss(f_hz: f64, level_dbfs: f64) -> Option<String> {
    let pitch = (f_hz - TONE_A).abs() <= PITCH_TOLERANCE_HZ;
    let level = (level_dbfs + 20.0).abs() <= LEVEL_TOLERANCE_DB;
    match (pitch, level) {
        (true, true) => None,
        (false, _) => Some(format!("{f_hz} Hz")),
        (true, false) => Some(format!("{level_dbfs} dBFS")),
    }
}

/// Why the stop took too long for the tail to stay in the settled window,
/// if it did: the tone ends when the client stops and the WAV ends during
/// the server shutdown, so `delay` bounds the time from the last settled
/// sample to the end of the WAV (short only by the telemetry delivery
/// latency, about a millisecond on loopback, which the 100 ms between
/// [`STOP_WITHIN`] and [`TAIL_GAP`] absorbs).
fn stop_miss(delay: Duration) -> Option<String> {
    (delay >= STOP_WITHIN).then(|| {
        format!(
            "the stop took {delay:?}, not under {STOP_WITHIN:?}: the analysed tail ends \
             {TAIL_GAP:?} before the end of the WAV and would leave the settled window"
        )
    })
}

/// Story fc1f21: a supervised client streams 3 s at 48 kHz, its capture
/// faults and re-opens at 44.1 kHz, and it streams in the same session
/// until the clock loop has settled (at least 5 s; story 80a844); the
/// server adopts the new rate without a click.
#[test]
fn client_rate_change_keeps_the_session() {
    let _watchdog = watchdog("client_rate_change_keeps_the_session", LIMIT);
    let wav = scratch_in("skeleton", "rate_change").join("out.wav");
    let h = Server::start(&server_config(&wav, 1, (0, 0))).expect("server starts");
    let faults = Arc::new(AtomicUsize::new(0));
    let opened = Arc::new(AtomicUsize::new(0));
    let gaps = Arc::new(CaptureGaps::default());
    let opener: client::supervisor::CaptureOpener = {
        let (faults, opened, gaps) = (Arc::clone(&faults), Arc::clone(&opened), Arc::clone(&gaps));
        Arc::new(move || {
            let index = opened.fetch_add(1, Ordering::Relaxed);
            let params = if index == 0 {
                mock(48_000, 2, TONE_A, 480)
            } else {
                mock(44_100, 2, TONE_A, 441)
            };
            let inner = MockCapture::new(&params, &Pacing::WallClock)?;
            Ok(Box::new(FaultingMock {
                inner,
                index,
                faults: Arc::clone(&faults),
                gaps: Arc::clone(&gaps),
            }) as Box<dyn lanmixer_audio::AudioCapture>)
        })
    };
    let params = ClientParams {
        bind_ip: Ipv4Addr::LOCALHOST,
        server: h.control_addr(),
        name: "rate".to_owned(),
        packet_duration_ms: 1,
        reconnect_backoff_ms: 200,
        dscp_ef: true,
        client_uuid: None,
    };
    let c = Client::start_supervised(params, opener).expect("client starts");
    let mut samples = Samples::of(&h);
    let first = samples
        .streaming(0, ACTIVE_WITHIN)
        .expect("Streaming at 48 kHz");
    let generation = first.generation;
    let since = Instant::now();
    samples.until(Duration::from_secs(5), |_| {
        (since.elapsed() >= Duration::from_secs(3)).then_some(())
    });
    let before = samples
        .log
        .iter()
        .rev()
        .find_map(|s| s.slot(0)?.ingest)
        .expect("an ingest part before the change");

    let (t_change, fault_ns) = (Instant::now(), monotonic_ns());
    faults.fetch_add(1, Ordering::Relaxed);
    wait_for(Duration::from_secs(2), || {
        (c.stats().format_updates == 1).then_some(())
    })
    .expect("format_update sent within 2 s");
    // The first Streaming sample taken well after the format_update: the
    // stream re-primed at the new rate (the 1 Hz samples can miss the
    // short Idle and Priming in between).
    let announced_ns = monotonic_ns() + 300_000_000;
    let limit = Duration::from_secs(5).saturating_sub(t_change.elapsed());
    let back = samples
        .until(limit, |s| {
            let t = s.slot(0)?;
            assert_eq!(
                (t.slot_state, t.generation),
                (SlotState::Active, generation),
                "the slot keeps its session: {}",
                s.summary_line()
            );
            (is_streaming(t) && s.at_ns > announced_ns).then_some(())
        })
        .map(|()| t_change.elapsed());
    let back = back.expect("Streaming at 44.1 kHz within 5 s of the change");
    let t_back = Instant::now();
    eprintln!("Streaming at 44.1 kHz {back:?} after the change");
    let streaming_again = samples.log.len();
    // Story 80a844: the pitch is measured only in a settled window, which
    // ends with the latest sample; the stop follows at once.
    let window = {
        let line = |s: &TelemetrySample| (RateSample::of(s.slot(0)), s.summary_line());
        let mut first = samples.log.last().map(line);
        settle(
            || {
                first.take().or_else(|| {
                    let left = SETTLE_DEADLINE.checked_sub(t_back.elapsed())?;
                    samples.until(left, |s| Some(line(s)))
                })
            },
            || t_change.elapsed() >= AFTER_FAULT,
        )
    };
    let t_settled = Instant::now();
    let window = window.unwrap_or_else(|e| panic!("{e}"));
    eprintln!(
        "settled window after {:?} from Streaming at 44.1 kHz ({:?} after the change); \
         target_ms/burst_ms/delta_ppm: {}",
        t_settled - t_back,
        t_settled - t_change,
        window
            .iter()
            .map(|w| format!("{:.2}/{:.2}/{:.0}", w.target_ms, w.burst_ms, w.delta_ppm))
            .collect::<Vec<_>>()
            .join(", ")
    );
    for s in &samples.log[streaming_again..] {
        let t = s.slot(0).expect("slot 0");
        assert_eq!(
            (t.slot_state, t.generation),
            (SlotState::Active, generation)
        );
        if t.render.is_some() {
            assert!(is_streaming(t), "stays Streaming: {}", s.summary_line());
        }
    }
    for s in &samples.log {
        if let Some(r) = s.slot(0).and_then(|t| t.render) {
            assert_eq!(r.render_faults, 0, "{}", s.summary_line());
        }
    }
    let after = samples
        .log
        .iter()
        .rev()
        .find_map(|s| s.slot(0)?.ingest)
        .expect("an ingest part after the change");
    let wrong_epoch = after.wrong_epoch - before.wrong_epoch;
    let st = c.stats();
    eprintln!("wrong_epoch +{wrong_epoch}; client {st:?}");
    assert!(wrong_epoch <= 50, "wrong_epoch rose by {wrong_epoch}");
    assert_eq!((st.sessions, st.format_updates), (1, 1), "{st:?}");
    assert_eq!((st.capture_faults, st.capture_reopens), (1, 1), "{st:?}");

    drop(samples);
    c.stop().expect("client stops");
    stop_server(h);
    let stop_delay = t_settled.elapsed();
    eprintln!("stopped {stop_delay:?} after the last sample of the settled window");
    if let Some(miss) = stop_miss(stop_delay) {
        panic!("{miss}");
    }
    eprintln!(
        "client mock capture, longest interval between callbacks (10 ms blocks): \
         48 kHz {}; 44.1 kHz {}",
        gaps.text(0, fault_ns),
        gaps.text(1, fault_ns)
    );
    let x = read_wav(&wav);
    let fs = f64::from(FS);
    // In the settled window, which ends just before the stop (the WAV ends
    // a few ms after it): 2^16 frames (1.37 s, the analysis length) ending
    // `TAIL_GAP` before it.
    let end = x
        .left
        .len()
        .saturating_sub((fs * TAIL_GAP.as_secs_f64()) as usize);
    let tail = |ch: &[f32]| to_f64(&ch[end - (1 << 16)..end]);
    for (name, ch) in [("left", &x.left), ("right", &x.right)] {
        let t = tail(ch);
        let f = tone_frequency_hz(&t, fs, TONE_A, 20.0);
        let level = tone_level_db(&t, fs, f);
        eprintln!("{name}: settled window {f:.3} Hz at {level:.2} dBFS");
        if let Some(miss) = tone_miss(f, level) {
            panic!("{name}: {miss}");
        }
        // Click-free (TH-14 at the output): no step larger than 1.5 x the
        // tone's own largest step.
        let bound = 1.5 * AMP * std::f64::consts::TAU * TONE_A / fs;
        let (at, step) = ch
            .windows(2)
            .enumerate()
            .map(|(i, w)| (i, f64::from((w[1] - w[0]).abs())))
            .fold((0, 0.0), |a, b| if b.1 > a.1 { b } else { a });
        eprintln!("{name}: largest step {step:.5} at frame {at} (bound {bound:.5})");
        assert!(step <= bound, "{name}: step {step} at frame {at}");
    }
}

/// A Streaming [`RateSample`] with no underrun, re-buffer or re-acquisition.
fn rate(target_ms: f64, burst_ms: f64, delta_ppm: f64) -> RateSample {
    RateSample {
        streaming: true,
        target_ms,
        burst_ms,
        delta_ppm,
        counts: [0; 3],
    }
}

/// The slot 0 samples from Streaming at 44.1 kHz to the stop in the four
/// CI failures of story 80a844 (its `## Evidence`), as
/// `(target_ms, burst_ms, delta_ppm)`.
fn failed_ci_timelines() -> [(&'static str, Vec<RateSample>); 4] {
    let run = |s: &[(f64, f64, f64)]| s.iter().map(|&(t, b, d)| rate(t, b, d)).collect();
    [
        (
            "ubuntu 13.34 ms (995.097 Hz)",
            run(&[
                (52.02, 10.88, 16.0),
                (55.26, 13.34, -2000.0),
                (55.26, 13.34, -1627.0),
                (55.26, 13.34, 105.0),
            ]),
        ),
        (
            "windows 18.97 ms (995.031 Hz)",
            run(&[
                (52.02, 10.88, -30.0),
                (52.02, 10.88, 74.0),
                (52.02, 10.88, -12.0),
                (60.00, 18.97, -2000.0),
                (60.00, 18.97, -2000.0),
            ]),
        ),
        (
            "windows 18.69 ms (995.006 Hz)",
            run(&[
                (52.02, 10.88, 6.0),
                (60.00, 18.69, -2000.0),
                (60.00, 18.69, -2000.0),
                (60.00, 18.69, -2000.0),
                (60.00, 18.69, -2000.0),
            ]),
        ),
        (
            "check 17.90 ms (995.006 Hz)",
            run(&[
                (60.00, 17.90, -2000.0),
                (60.00, 17.90, -2000.0),
                (60.00, 17.90, -2000.0),
                (60.00, 17.90, -2000.0),
            ]),
        ),
    ]
}

/// Feeds `w` to [`settle`], with `ready` true from sample `ready_at` on.
fn settle_on(w: &[RateSample], ready_at: usize) -> Result<Vec<RateSample>, String> {
    let taken = std::cell::Cell::new(0);
    let mut it = w.iter().enumerate();
    settle(
        || {
            let (i, s) = it.next()?;
            taken.set(i + 1);
            Some((*s, format!("sample {i}: {s:?}")))
        },
        || taken.get() > ready_at,
    )
}

/// Story 80a844: where the old test measured (the end of each recorded
/// timeline), none of the four CI failures has a settled window; the
/// recorded slews are the reason, not the rule.
#[test]
fn settled_window_absent_in_the_failed_ci_runs() {
    for (name, w) in failed_ci_timelines() {
        assert_eq!(settled_tail(&w), None, "{name}");
        // The old stop: at least 5 s after the fault, at the last sample.
        assert!(settle_on(&w, w.len() - 1).is_err(), "{name}");
    }
    // Two more samples within the clamp after the ubuntu slew settle it.
    let [(_, mut w), ..] = failed_ci_timelines();
    w.extend([rate(55.26, 13.34, 40.0), rate(55.26, 13.34, -12.0)]);
    assert_eq!(settled_tail(&w), Some(3..6));
    assert_eq!(settle_on(&w, 0).unwrap(), w[3..].to_vec());
}

/// Story 80a844: three Streaming samples at one target within ±500 ppm and
/// with no new underrun, re-buffer or re-acquisition are a settled window;
/// any one of those conditions broken is not.
#[test]
fn settled_window_needs_three_settled_samples() {
    let clean = [
        rate(52.02, 10.88, -30.0),
        rate(52.02, 10.88, 74.0),
        rate(52.02, 10.88, -500.0),
    ];
    assert_eq!(settled_tail(&clean), Some(0..3));
    assert_eq!(settled_tail(&clean[1..]), None, "two samples");
    let mut longer = vec![rate(52.02, 10.88, -2000.0)];
    longer.extend(clean);
    assert_eq!(settled_tail(&longer), Some(1..4), "the last three");

    let broken = |what: &str, f: &dyn Fn(&mut RateSample)| {
        for i in 0..3 {
            let mut w = clean;
            f(&mut w[i]);
            assert_eq!(settled_tail(&w), None, "{what} in sample {i}");
        }
    };
    broken("a target change", &|s| s.target_ms = 55.26);
    broken("+501 ppm", &|s| s.delta_ppm = 501.0);
    broken("-501 ppm", &|s| s.delta_ppm = -501.0);
    broken("not Streaming", &|s| s.streaming = false);
    broken("no render part", &|s| *s = RateSample::of(None));
    broken("an underrun", &|s| s.counts[0] += 1);
    broken("a re-buffer", &|s| s.counts[1] += 1);
    broken("a re-acquisition", &|s| s.counts[2] += 1);
}

/// Story 80a844: without a settled window the wait ends at the deadline
/// (the sample source runs dry) with an error that holds every sample
/// line; it does not pass.
#[test]
fn settle_fails_at_the_deadline_with_the_samples() {
    let mut w = failed_ci_timelines()[2].1.clone();
    w.extend([rate(60.00, 18.69, -2000.0); 20]);
    let e = settle_on(&w, 0).unwrap_err();
    assert!(e.starts_with("no settled window"), "{e}");
    for i in 0..w.len() {
        assert!(
            e.contains(&format!("sample {i}: ")),
            "sample {i} missing: {e}"
        );
    }
}

/// Story 80a844: the settled window keeps the bound of 997 Hz ±1 Hz (and
/// -20 dBFS ±1 dB); the clamp held over the window (±2000 ppm) and the
/// tone resampled at the wrong rate both miss it.
#[test]
fn tone_miss_keeps_the_one_hertz_bound() {
    for f in [997.03, 996.01, 997.99] {
        assert_eq!(tone_miss(f, -20.0), None, "{f} Hz");
    }
    // -2000 ppm, +2000 ppm, 44.1 kHz read as 48 kHz, and the reverse;
    // then just outside ±1 Hz and a level 1.5 dB off.
    for (f, level) in [
        (995.006, -20.0),
        (998.994, -20.0),
        (1085.2, -20.0),
        (916.0, -20.0),
        (995.99, -20.0),
        (998.01, -20.0),
        (997.0, -21.5),
        (f64::NAN, -20.0),
    ] {
        assert!(tone_miss(f, level).is_some(), "{f} Hz at {level} dBFS");
    }
}

/// Story eb7b19: a stop under 400 ms keeps the tail (which ends 0.5 s
/// before the end of the WAV) in the settled window; 400 ms or more does not.
#[test]
fn stop_delay_keeps_the_tail_in_the_settled_window() {
    for ms in [0, 130, 399] {
        assert_eq!(stop_miss(Duration::from_millis(ms)), None, "{ms} ms");
    }
    for d in [
        Duration::from_millis(400),
        Duration::from_millis(401),
        Duration::from_millis(500),
        Duration::from_secs(2),
    ] {
        let miss = stop_miss(d).unwrap_or_else(|| panic!("{d:?} passes"));
        assert!(miss.contains(&format!("{d:?}")), "{miss}");
        assert!(miss.contains(&format!("{STOP_WITHIN:?}")), "{miss}");
    }
}

// ----------------------------------------------------------- 6. the binaries

/// The children, shared with the watchdog.
#[derive(Clone, Default)]
struct Children(Arc<Mutex<Vec<Child>>>);

impl Children {
    fn with<T>(&self, f: impl FnOnce(&mut Vec<Child>) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn kill_all(&self) {
        self.with(|all| {
            for c in all {
                let _ = c.kill();
                let _ = c.wait();
            }
        });
    }

    fn spawn(&self, dir: &Path, config: &Path) -> Process {
        let mut child = Command::new(env!("CARGO_BIN_EXE_lanmixer"))
            .arg("--config")
            .arg(config)
            .current_dir(dir)
            // The per-user state directories, in case a config leaves
            // `server.state_dir` at "default" (9c2f1b), and the home
            // directory behind the macOS default and the Linux fallback
            // (`~/.local/state`), so no run reaches the real one (2d474c).
            .env("LOCALAPPDATA", dir.join("localappdata"))
            .env("XDG_STATE_HOME", dir.join("xdg-state"))
            .env("HOME", dir.join("home"))
            .env("USERPROFILE", dir.join("home"))
            // Plain log lines, so a test can match `field=value`.
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stderr = child.stderr.take().unwrap();
        let index = self.with(|all| {
            all.push(child);
            all.len() - 1
        });
        let log = Arc::new(Mutex::new(String::new()));
        let sink = Arc::clone(&log);
        let reader = std::thread::spawn(move || {
            for line in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                let mut log = sink.lock().unwrap_or_else(PoisonError::into_inner);
                log.push_str(&String::from_utf8_lossy(&line));
                log.push('\n');
            }
        });
        Process {
            all: self.clone(),
            index,
            log,
            reader,
        }
    }
}

/// Kills the children on every exit path, a panic included.
struct KillOnDrop(Children);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        self.0.kill_all();
    }
}

/// One child; a thread drains its stderr until it exits.
struct Process {
    all: Children,
    index: usize,
    log: Arc<Mutex<String>>,
    reader: JoinHandle<()>,
}

impl Process {
    fn exited(&self) -> Option<ExitStatus> {
        self.all.with(|all| all[self.index].try_wait().unwrap())
    }

    fn log(&self) -> String {
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The whole log, once the child has exited.
    fn finish(self) -> String {
        let _ = self.reader.join();
        let log = self.log.lock().unwrap_or_else(PoisonError::into_inner);
        log.clone()
    }

    #[cfg(unix)]
    fn interrupt_and_expect_exit_0(&self) {
        let pid = self.all.with(|all| all[self.index].id()).to_string();
        let k = Command::new("kill").args(["-INT", &pid]).status().unwrap();
        assert!(k.success());
        let status = wait_for(Duration::from_secs(5), || self.exited());
        let status = status.unwrap_or_else(|| panic!("no exit in 5 s:\n{}", self.log()));
        assert_eq!(status.code(), Some(0), "{}", self.log());
    }
}

/// Spawns the WAV server on free ports and waits until it listens. Picks
/// the ports again once if it exits 1 because one was taken.
fn spawn_server(all: &Children, dir: &Path, wav: &Path) -> (Process, SocketAddrV4) {
    let config = dir.join("server.toml");
    for attempt in 1..=2 {
        let (control, audio) = free_ports();
        let text = format!(
            "role = \"server\"\n[network]\nbind_ip = \"127.0.0.1\"\ncontrol_port = {control}\n\
             audio_port = {audio}\nmdns_enabled = false\n[server]\noutput_backend = \"wav\"\n\
             state_dir = \"none\"\n[server.wav]\npath = '{}'\n",
            wav.display()
        );
        std::fs::write(&config, text).unwrap();
        let server = all.spawn(dir, &config);
        let up = wait_for(Duration::from_secs(10), || {
            if let Some(status) = server.exited() {
                return Some(Err(status));
            }
            server.log().contains("server listening").then_some(Ok(()))
        });
        match up {
            Some(Ok(())) => return (server, SocketAddrV4::new(Ipv4Addr::LOCALHOST, control)),
            Some(Err(status)) => {
                let log = server.finish();
                let taken =
                    log.contains("network.control_port") || log.contains("network.audio_port");
                assert!(
                    attempt == 1 && status.code() == Some(1) && taken,
                    "the server exited with {status}:\n{log}"
                );
            }
            None => panic!("the server does not listen:\n{}", server.log()),
        }
    }
    unreachable!("the second attempt returns or panics")
}

#[test]
fn binaries_reach_a_streaming_summary() {
    let all = Children::default();
    let to_kill = all.clone();
    let _watchdog = watchdog_with("binaries_reach_a_streaming_summary", LIMIT, move || {
        to_kill.kill_all();
    });
    let _kill = KillOnDrop(all.clone());
    let dir = scratch_in("skeleton", "binaries");
    let wav = dir.join("out.wav");
    let (server, addr) = spawn_server(&all, &dir, &wav);
    let config = dir.join("client.toml");
    let text = format!(
        "role = \"client\"\n[network]\nbind_ip = \"127.0.0.1\"\nserver_addr = \"{addr}\"\n\
         [client]\nname = \"smoke\"\ncapture_mode = \"mock\"\n[client.mock]\n\
         frequency_hz = 997.0\nlevel_dbfs = -20.0\nsample_rate = 48000\nchannels = 2\n\
         block_frames = 480\ndrift_ppm = 0.0\n"
    );
    std::fs::write(&config, text).unwrap();
    let client = all.spawn(&dir, &config);
    let t = Instant::now();
    let seen = wait_for(Duration::from_secs(20), || {
        server
            .log()
            .lines()
            .any(|l| l.contains("clients=1") && l.contains("state=streaming"))
            .then(|| t.elapsed())
    });
    let Some(took) = seen else {
        panic!(
            "no streaming summary in 20 s; server:\n{}\nclient:\n{}",
            server.log(),
            client.log()
        );
    };
    eprintln!("streaming summary {took:?} after the client's start");
    assert_eq!(server.exited(), None, "{}", server.log());
    assert_eq!(client.exited(), None, "{}", client.log());
    // The mock capture's driver elevated itself (story a567ca); CI runners
    // may have no MMCSS service, so `failed` is allowed on Windows.
    let log = client.log();
    let started = log
        .lines()
        .find(|l| l.contains("session started"))
        .unwrap_or_else(|| panic!("no session started line:\n{log}"));
    let wanted: &[&str] = if cfg!(windows) {
        &["capture_priority=ok", "capture_priority=failed"]
    } else {
        &["capture_priority=unsupported"]
    };
    assert!(wanted.iter().any(|w| started.contains(w)), "{started}");

    // On Windows a console control event cannot be sent to the children from
    // a test; they are killed, and the WAV header is not finalized.
    #[cfg(unix)]
    {
        // Leaves some tone in the WAV.
        std::thread::sleep(Duration::from_millis(500));
        client.interrupt_and_expect_exit_0();
        server.interrupt_and_expect_exit_0();
        // The session's two log lines come as one pair (story 47e5b3).
        let log = client.log();
        let count = |what: &str| log.lines().filter(|l| l.contains(what)).count();
        assert_eq!(count("session started"), 1, "{log}");
        assert_eq!(count("session ended"), 1, "{log}");
        assert_eq!(count("session ended before start"), 0, "{log}");
        // 95f520 (story 9b69fc): the summary carries the default follows.
        assert!(
            log.lines().any(|l| l.contains("session ended")
                && l.contains("capture_reopens=0 capture_default_follows=0")),
            "{log}"
        );
        let windows = tone_windows(&read_wav(&wav).left);
        eprintln!("WAV: {windows} windows of 10 ms with the tone");
        assert!(windows >= 20, "{windows} windows of 10 ms with the tone");
    }
    all.kill_all();
    let logs = [server.finish(), client.finish()];
    assert!(logs.iter().all(|l| !l.is_empty()));
}

// ------------------------------------------------- 6. the retry's evidence

/// A stall that would still block the WAV driver within
/// [`STALL_END_MARGIN`] of the gate deadline is not injected (a00397 Gate 2:
/// a stall at 119 s outlived the stop of the clients).
#[test]
fn stalls_end_before_the_gate_deadline() {
    let len = INJECTED_STALL;
    let last = GATE_DEADLINE - len - STALL_END_MARGIN;
    assert!(stall_fits(Duration::ZERO, len));
    assert!(stall_fits(last, len));
    assert!(!stall_fits(last + Duration::from_millis(1), len));
    assert!(!stall_fits(Duration::from_secs(119), len));
    assert!(!stall_fits(GATE_DEADLINE, len));
}

/// A repeated stall that no longer fits ends the attempt as a miss; a single
/// one is skipped (story 3bb75e, PR #109 Gate 2: no run has taken this
/// branch).
#[test]
fn repeated_stalls_that_no_longer_fit_end_the_attempt() {
    let last = GATE_DEADLINE - INJECTED_STALL - STALL_END_MARGIN;
    let ms = Duration::from_millis(1);
    for (st, past) in [
        (REPEATED_STALLS, StallStep::Miss),
        (ONE_STALL, StallStep::Skip),
    ] {
        assert_eq!(stall_step(last, &st), StallStep::Inject);
        assert_eq!(stall_step(last + ms, &st), past);
    }
    assert_eq!(
        stall_step(Duration::ZERO, &REPEATED_STALLS),
        StallStep::Inject
    );
    assert_eq!(
        stall_step(Duration::from_secs(119), &REPEATED_STALLS),
        StallStep::Miss
    );
    // The stretch between two stalls cannot hold the clean pairs a gate
    // needs; the shortest stretch after the last fitting stall cannot
    // either. A longer stretch after it is ended by the early miss above,
    // not by this bound.
    let least = Duration::from_secs(GATE_PAIRS as u64);
    assert!(STALL_EVERY < least);
    assert!(INJECTED_STALL + STALL_END_MARGIN < least);
}

/// The retry rule's evidence (stories 8e80f2 and 326842): a WAV driver
/// sleep overrun or file write of [`common::DRIVER_STALL`] (100 ms, the
/// render gap) or more, or a monitor overshoot of [`common::STALL`] (20 ms)
/// or more, allows the retry; a long render callback, which is the server's
/// own code, never does.
#[test]
fn host_stall_evidence_is_never_the_render_callback() {
    use lanmixer_audio::mock::WorstDelay;
    let ms = |m: u64, at_s: u64| WorstDelay {
        duration: Duration::from_millis(m),
        at_ns: at_s * 1_000_000_000,
    };
    let short = DriverDelays {
        wake: ms(3, 1),
        callback: ms(2, 2),
        output: ms(1, 3),
    };
    let none = host_stall(Duration::from_millis(5), Some(short), 0);
    assert_eq!(none, None);
    let callback = DriverDelays {
        callback: ms(2000, 17),
        ..short
    };
    assert_eq!(host_stall(Duration::ZERO, Some(callback), 0), None);
    let write = DriverDelays {
        output: ms(2000, 17),
        ..short
    };
    assert_eq!(
        host_stall(Duration::ZERO, Some(write), 0).as_deref(),
        Some("render-side stall: a WAV driver file write took 2000.0 ms ending 17.0 s in")
    );
    let wake = DriverDelays {
        wake: ms(100, 9),
        ..short
    };
    assert_eq!(
        host_stall(Duration::ZERO, Some(wake), 0).as_deref(),
        Some("render-side stall: a WAV driver sleep overran by 100.0 ms ending 9.0 s in")
    );
    // Just under the render gap: neither a write nor a wake overshoot.
    assert_eq!(common::DRIVER_STALL, Duration::from_millis(100));
    let under = DriverDelays {
        wake: ms(99, 9),
        output: ms(99, 17),
        ..short
    };
    assert_eq!(host_stall(Duration::ZERO, Some(under), 0), None);
    let write = DriverDelays {
        output: ms(100, 17),
        ..short
    };
    assert_eq!(
        host_stall(Duration::ZERO, Some(write), 0).as_deref(),
        Some("render-side stall: a WAV driver file write took 100.0 ms ending 17.0 s in")
    );
    assert_eq!(
        host_stall(Duration::from_millis(20), None, 0).as_deref(),
        Some("host stall: a 2 ms monitor sleep overran by 20ms")
    );
    assert_eq!(host_stall(Duration::from_millis(19), None, 0), None);
}

// ------------------------------------------- 7. the retry rule (story ad72f1)

/// A miss of `took_s` seconds with `evidence`, if any.
fn miss(took_s: u64, evidence: Option<&str>) -> Option<Miss> {
    Some(Miss {
        took: Duration::from_secs(took_s),
        evidence: evidence.map(str::to_string),
        record: format!("record {took_s}"),
    })
}

/// The steps of [`next_step`] after each of `outcomes` in turn.
fn steps(plan: &[Option<Stalls>], outcomes: Vec<Option<Miss>>) -> Vec<Next> {
    let mut so_far = Vec::new();
    let mut out = Vec::new();
    for o in outcomes {
        so_far.push(o);
        out.push(next_step("t", plan, &so_far));
    }
    out
}

const RENDER: &str = "render-side stall: a WAV driver file write took 2000.6 ms ending 72.0 s in";
const HOST: &str = "host stall: a 2 ms monitor sleep overran by 44.9ms";

/// The unstalled attempt of the retry test has its own host-stall retry;
/// the other tests keep at most two attempts (story ad72f1, R1).
#[test]
fn the_retry_tests_unstalled_attempt_has_its_own_host_stall_retry() {
    let retry_plan = [Some(REPEATED_STALLS), None, None];
    let injected = || miss(80, Some(RENDER));
    let first = Next::Retry(format!("t: gate missed after 80s; {RENDER}"));
    let second = Next::Retry(format!("t: gate missed after 120s; {HOST}"));

    // [injected miss, pass]: one retry.
    assert_eq!(
        steps(&retry_plan, vec![injected(), None]),
        [first.clone(), Next::Pass]
    );
    // [injected miss, miss with a host stall, pass]: two retries.
    assert_eq!(
        steps(&retry_plan, vec![injected(), miss(120, Some(HOST)), None]),
        [first.clone(), second.clone(), Next::Pass]
    );
    // [injected miss, miss without a host stall]: fails.
    assert_eq!(
        steps(&retry_plan, vec![injected(), miss(120, None)]),
        [
            first.clone(),
            Next::Fail(format!(
                "gate missed twice: after 80s ({RENDER}), then after 120s (no host stall ({}); \
                 record 120)",
                evidence_bounds(false)
            ))
        ]
    );
    // [injected miss, miss with a host stall, miss with a host stall]: fails,
    // and the panic lists all three misses.
    assert_eq!(
        steps(
            &retry_plan,
            vec![injected(), miss(120, Some(HOST)), miss(33, Some(HOST))]
        ),
        [
            first,
            second,
            Next::Fail(format!(
                "gate missed 3 times: after 80s ({RENDER}), then after 120s ({HOST}), \
                 then after 33s ({HOST}; record 33)"
            ))
        ]
    );

    // A plain test: [miss with a host stall, miss with a host stall] fails
    // after two attempts, even with a longer plan (no third).
    for plan in [&[None, None][..], &[None, None, None][..]] {
        assert_eq!(
            steps(plan, vec![miss(120, Some(HOST)), miss(120, Some(HOST))]),
            [
                Next::Retry(format!("t: gate missed after 120s; {HOST}")),
                Next::Fail(format!(
                    "gate missed twice: after 120s ({HOST}), then after 120s ({HOST}; record 120)"
                ))
            ]
        );
    }
    // [miss without evidence]: fails at once, in every test.
    for plan in [&[None, None][..], &retry_plan[..]] {
        let [Next::Fail(m)] = &steps(plan, vec![miss(120, None)])[..] else {
            panic!("a miss without a host stall fails at once");
        };
        assert!(
            m.starts_with("gate missed after 120s, with no host stall ("),
            "{m}"
        );
        assert!(m.ends_with("): record 120"), "{m}");
    }
    // The recover test's stall is not a fixture: its attempts are natural.
    assert!(!ONE_STALL.must_miss());
    assert!(REPEATED_STALLS.must_miss());
    // A pass of the fixture ends the test; the retry test then fails on its
    // missing retry reason (`two_clients_retry_after_a_render_stall`).
    assert_eq!(steps(&retry_plan, vec![None]), [Next::Pass]);
}

/// The early miss on a setpoint ramp that outlasts the gate (story ad72f1,
/// R2), with the values of the failed CI run 47906700837.
#[test]
fn a_ramp_that_outlasts_the_deadline_ends_the_attempt() {
    let s = Duration::from_secs;
    assert_eq!(
        ramp_miss(0, 66.23, 52.05, s(87)).as_deref(),
        Some(
            "gate: slot 0 target 66.23 ms, setpoint 52.05 ms: the ramp needs 283.6 s, \
             87.0 s are left; the attempt ends as a miss"
        )
    );
    // A 3 ms rise needs 60 s.
    assert_eq!(ramp_miss(1, 55.0, 52.0, s(100)), None);
    assert!(ramp_miss(1, 55.0, 52.0, s(59)).is_some());
    // Under 0.5 ms is no ramp.
    assert_eq!(ramp_miss(0, 52.49, 52.0, s(1)), None);
    // A falling target: the setpoint ramps down.
    assert_eq!(
        ramp_miss(1, 52.0, 66.0, s(87)).as_deref(),
        Some(
            "gate: slot 1 target 52.00 ms, setpoint 66.00 ms: the ramp needs 280.0 s, \
             87.0 s are left; the attempt ends as a miss"
        )
    );
    // On the target: no ramp.
    assert_eq!(ramp_miss(0, 52.0, 52.0, Duration::ZERO), None);
}

/// A miss says why the gate stayed shut (story ad72f1, R3).
#[test]
fn a_miss_records_the_gate_reasons_and_target_changes() {
    let mut shut = Shut::default();
    assert_eq!(shut.to_string(), "gate reasons: none; target changes: none");
    for (reason, n) in [
        ("not settled", 9),
        ("target_ms", 1),
        ("trim off the drift", 90),
        ("trim slew", 10),
    ] {
        shut.reasons.insert(reason, n);
    }
    shut.changes.push(TargetChange {
        slot: 0,
        at: Duration::from_millis(31_420),
        from_ms: 52.0,
        to_ms: 66.226,
        burst_ms: 42.49,
    });
    assert_eq!(
        shut.to_string(),
        "gate reasons: trim off the drift 90, trim slew 10, not settled 9, target_ms 1; \
         target changes: slot 0 at 31.4 s 52.00 -> 66.23 ms (burst_ms 42.49)"
    );
}

/// The ramp rule never ends an attempt that must miss, nor one whose
/// injected stall may still block the WAV driver (Gate 2 of ad72f1).
#[test]
fn the_ramp_rule_waits_out_injected_stalls() {
    let s = Duration::from_secs;
    // Fixture attempt: never, before, during or long after a stall.
    for (injected, elapsed) in [(None, s(10)), (Some(s(15)), s(16)), (Some(s(15)), s(100))] {
        assert!(!ramp_may_end(Some(&REPEATED_STALLS), injected, elapsed));
    }
    // Single stall: yes before it, no inside len + STALL_END_MARGIN after
    // it, yes from then on.
    let window = INJECTED_STALL + STALL_END_MARGIN;
    assert!(ramp_may_end(Some(&ONE_STALL), None, s(10)));
    assert!(!ramp_may_end(Some(&ONE_STALL), Some(s(15)), s(15)));
    assert!(!ramp_may_end(Some(&ONE_STALL), Some(s(15)), s(16)));
    assert!(!ramp_may_end(
        Some(&ONE_STALL),
        Some(s(15)),
        s(15) + window - Duration::from_millis(1)
    ));
    assert!(ramp_may_end(Some(&ONE_STALL), Some(s(15)), s(15) + window));
    // Unstalled attempt: always.
    assert!(ramp_may_end(None, None, s(1)));
}

/// A streaming slot of generation 1 with the given gauges.
fn streaming_slot(target_ms: f64, setpoint_ms: f64, burst_ms: f64) -> SlotTelemetrySnapshot {
    SlotTelemetrySnapshot {
        slot_state: SlotState::Active,
        generation: 1,
        ingest: None,
        render: Some(RenderSample {
            state: Some(StreamState::Streaming),
            target_ms,
            setpoint_ms,
            burst_ms,
            ..RenderSample::default()
        }),
        meters: None,
    }
}

/// The wiring of the target check in [`gate`], with samples 31 to 34 of
/// the failed run's unstalled attempt (CI 47906700837; client 0 | client 1).
#[test]
fn the_target_step_records_changes_and_ends_on_the_failed_runs_ramp() {
    let s = Duration::from_secs;
    let samples = [
        (31, [(52.00, 52.00, 10.94), (52.02, 52.02, 10.91)]),
        (32, [(66.23, 52.00, 42.49), (52.02, 52.02, 36.69)]),
        (33, [(66.23, 52.05, 48.72), (52.02, 52.02, 36.69)]),
        (34, [(66.23, 52.10, 48.72), (52.02, 52.02, 36.69)]),
    ];
    let slots = |g: [(f64, f64, f64); 2]| g.map(|(t, p, b)| streaming_slot(t, p, b));
    let line = "gate: slot 0 target 66.23 ms, setpoint 52.00 ms: the ramp needs 284.6 s, \
                88.0 s are left; the attempt ends as a miss";

    // Unstalled attempt: sample 32 ends it, and its target change is
    // recorded.
    let mut targets = [None; 2];
    let mut changes = Vec::new();
    let mut ends = Vec::new();
    for (at, g) in samples {
        let [a, b] = slots(g);
        ends.push(target_step(
            [Some(&a), Some(&b)],
            s(at),
            true,
            true,
            &mut targets,
            &mut changes,
        ));
    }
    assert_eq!(ends[0], None);
    assert_eq!(ends[1].as_deref(), Some(line));
    let shut = Shut {
        changes,
        ..Shut::default()
    };
    assert_eq!(
        shut.to_string(),
        "gate reasons: none; target changes: slot 0 at 32.0 s 52.00 -> 66.23 ms (burst_ms 42.49)"
    );

    // Before both slots stream, or when the rule may not end the attempt:
    // no miss, the change is still recorded once.
    for (both, may_end) in [(false, true), (true, false)] {
        let mut targets = [None; 2];
        let mut changes = Vec::new();
        for (at, g) in samples {
            let [a, b] = slots(g);
            let end = target_step(
                [Some(&a), Some(&b)],
                s(at),
                both,
                may_end,
                &mut targets,
                &mut changes,
            );
            assert_eq!(end, None);
        }
        assert_eq!(changes.len(), 1);
    }

    // Both slots' changes in the sample that ends the attempt are recorded.
    let mut targets = [None; 2];
    let mut changes = Vec::new();
    let [a, b] = slots(samples[0].1);
    target_step(
        [Some(&a), Some(&b)],
        s(31),
        true,
        true,
        &mut targets,
        &mut changes,
    );
    let (a, b) = (
        streaming_slot(66.23, 52.0, 42.49),
        streaming_slot(64.0, 52.02, 40.0),
    );
    let end = target_step(
        [Some(&a), Some(&b)],
        s(32),
        true,
        true,
        &mut targets,
        &mut changes,
    );
    assert_eq!(end.as_deref(), Some(line));
    assert_eq!(changes.iter().map(|c| c.slot).collect::<Vec<_>>(), [0, 1]);

    // A slot that does not stream is skipped and keeps its last target.
    let mut idle = streaming_slot(66.23, 52.0, 42.49);
    idle.render = idle.render.map(|r| RenderSample {
        state: Some(StreamState::Concealing),
        ..r
    });
    let mut targets = [Some((1, 52.0)), None];
    let mut changes = Vec::new();
    assert_eq!(
        target_step(
            [Some(&idle), None],
            s(40),
            true,
            true,
            &mut targets,
            &mut changes
        ),
        None
    );
    assert!(changes.is_empty());
    assert_eq!(targets, [Some((1, 52.0)), None]);
}
