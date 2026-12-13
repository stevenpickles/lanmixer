//! Server runtime (0a9415): `Server::start` / `ServerHandle` over real
//! sockets on localhost with the wall-clock WAV sink. The client side is a
//! raw-socket fake built from `lanmixer-protocol`.
//!
//! Timing checks and host load (story e00bda): a bound that assumes the
//! host runs the test's threads on time allows for a stall only where the
//! test itself measured one: the 2 ms sleep monitor ([`monitor_stalls`],
//! and the one that runs during each shutdown, [`common::check_shutdown`]),
//! the tone sender's record of its own pauses ([`send_tone_with`]), and,
//! for the single retry of a miss only (a missed gate or an ingest
//! overrun, story afbe54), the WAV driver's record of
//! its own sleeps and file writes ([`common::host_stall`]). With none of
//! them showing a stall, every limit is the unloaded one. A host that
//! starves the server's own threads without any of these records showing
//! it fails the test; no check is loosened for it.
//!
//! What counts as a stall (story 326842): an overshoot of the monitor of
//! [`STALL`] (20 ms) or more, for the shutdown allowance (capped at
//! [`common::SHUTDOWN_ALLOWANCE_CAP`]) and for the gap count; for the retry,
//! one bound per kind: [`STALL`] for the monitor, [`SENDER_STALL`] (50 ms)
//! for the sender and [`common::DRIVER_STALL`] (100 ms) for the WAV driver.
//! The overshoots and pauses of [`BREAKING_STALL`] (10 ms) are the per-sleep
//! delay of a loaded host: they are printed (one `STALLS` line per attempt
//! that reaches the gap checks; one that fails earlier prints none)
//! and feed no limit of those rules.
//!
//! The idle network-loop period ([`check_idle_loop`], story d2a788) has
//! the 2 ms monitor run over its window and prints its mean period beside
//! the loop's (one `IDLE` line per run); the bound stays [`IDLE_PERIOD`]
//! (20 ms) on every host. The same line gives the wake thread's own record
//! over the window (story 498115): the wakes sent and the wake thread's
//! sleeps, so a slow loop shows whether the wakes left late or the
//! receives returned late.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use lanmixer::config::{Config, Network, OutputBackend, Role, ServerConfig, StateDir, WavConfig};
use lanmixer::server::burst_memory::decode_state;
use lanmixer::server::burst_state::{BURST_STATE_FILE_NAME, LoadOutcome};
use lanmixer::server::runtime::{
    DeviceWatchState, ReopenTrigger, Server, ServerHandle, StartError,
};
use lanmixer::server::telemetry::TelemetrySample;
use lanmixer_audio::device_watch::DeviceSignal;
use lanmixer_audio::mock::{
    StopDelays, inject_wav_sink_stall, reset_wav_sink_delays, wav_sink_delays, wav_sink_stop_delays,
};
use lanmixer_audio::monotonic_ns;
use lanmixer_dsp::ingest::{IngestCounters, SlotState};
use lanmixer_dsp::plc::StreamState;
use lanmixer_dsp::telemetry::RenderSample;
use lanmixer_protocol::control::{
    ClientHello, ControlMessage, FrameDecoder, Goodbye, GoodbyeReason, Os, Ping, ServerWelcome,
    encode_frame,
};
use lanmixer_protocol::packet::{Header, encode};

mod common;
use common::parts::{SampleSource, until_parts};
use common::{
    BREAKING_STALL, FS, GapKind, GapPath, GapSample, IDLE_PERIOD, IngestVerdict, MonitorWatch,
    Overshoots, Pauses, ReopenRecord, ReopenSample, ReopenWatch, SENDER_STALL, STALL, SetOnDrop,
    ToneCounts, WIN, after_reopen, driver_text, evidence_bounds, host_stall_or_sender,
    ingest_verdict, levels, monitor_stalls, not_streaming_after_reopen, print_reopen, print_stalls,
    read_wav, reopen_line, retry_warning, rms, scratch, stall_events, stop_server, test_label,
    wait_for,
};

const FRAMES: u16 = 48;
const TONE_HZ: f64 = 997.0;
const AMP: f32 = 0.25;

fn config(wav: &Path, max_clients: u8) -> Config {
    Config {
        role: Role::Server,
        network: Network {
            bind_ip: Ipv4Addr::LOCALHOST,
            dscp_ef: false,
        },
        server: Some(ServerConfig {
            control_port: 0,
            audio_port: 0,
            mdns_enabled: false,
            output_device: "default".to_owned(),
            output_backend: OutputBackend::Wav,
            target_latency_ms: Some(20.0),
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

fn start(name: &str, max_clients: u8) -> (ServerHandle, PathBuf) {
    let wav = scratch(name).join("out.wav");
    let h = Server::start(&config(&wav, max_clients)).expect("server starts");
    (h, wav)
}

/// A one-slot server whose WAV goes to `wav` and whose `server.state_dir`
/// is `state_dir`.
fn start_with_state(wav: &Path, state_dir: StateDir) -> ServerHandle {
    let mut cfg = config(wav, 1);
    if let Some(s) = cfg.server.as_mut() {
        s.state_dir = state_dir;
    }
    Server::start(&cfg).expect("server starts")
}

// ------------------------------------------------------------ fake client

struct Client {
    stream: TcpStream,
    dec: FrameDecoder,
    pending: Vec<u8>,
}

impl Client {
    fn connect(addr: SocketAddrV4) -> Self {
        let stream = TcpStream::connect(addr).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        Self {
            stream,
            dec: FrameDecoder::new(),
            pending: Vec::new(),
        }
    }

    fn send(&mut self, msg: &ControlMessage) {
        self.stream
            .write_all(&encode_frame(msg).expect("encode"))
            .expect("send");
    }

    fn hello(&mut self, uuid: &str, name: &str) {
        self.send(&ControlMessage::ClientHello(ClientHello {
            protocol_version: 1,
            client_uuid: uuid.to_owned(),
            client_name: name.to_owned(),
            os: Os::Linux,
            sample_rate: FS,
            channels: 2,
            sample_format: "f32le".to_owned(),
            packet_duration_ms: 1,
            capture_block_frames: u32::from(FRAMES),
        }));
    }

    /// The next message; `None` on EOF, error or the 2 s read timeout.
    fn recv(&mut self) -> Option<ControlMessage> {
        loop {
            let mut input: &[u8] = &self.pending;
            let r = self.dec.decode(&mut input).expect("server frames decode");
            let used = self.pending.len() - input.len();
            self.pending.drain(..used);
            if let Some(m) = r {
                return Some(m);
            }
            let mut buf = [0u8; 4096];
            match self.stream.read(&mut buf) {
                Ok(0) | Err(_) => return None,
                Ok(n) => self.pending.extend_from_slice(&buf[..n]),
            }
        }
    }

    fn welcome(&mut self) -> Result<ServerWelcome, Option<ControlMessage>> {
        match self.recv() {
            Some(ControlMessage::ServerWelcome(w)) => Ok(w),
            other => Err(other),
        }
    }

    /// Reads until EOF, skipping pongs; returns any goodbye seen.
    fn until_eof(&mut self) -> Option<Goodbye> {
        let mut bye = None;
        while let Some(m) = self.recv() {
            if let ControlMessage::Goodbye(g) = m {
                bye = Some(g);
            }
        }
        bye
    }
}

const UUID_A: &str = "6f1c2a9e-3b7d-4c55-9a0e-2f4b8d1e7c33";
const UUID_B: &str = "0b8e7c1d-5a2f-4e9b-8c3d-7f6a5b4c3d2e";

/// A welcome for a fresh session, retrying while the server is full (a
/// slot that is still Releasing).
fn admitted(addr: SocketAddrV4, uuid: &str, name: &str) -> (Client, ServerWelcome) {
    for _ in 0..40 {
        let mut c = Client::connect(addr);
        c.hello(uuid, name);
        match c.welcome() {
            Ok(w) => return (c, w),
            Err(Some(ControlMessage::Goodbye(g))) if g.reason == GoodbyeReason::ServerFull => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(other) => panic!("expected a welcome, got {other:?}"),
        }
    }
    panic!("the slot never became free");
}

// ------------------------------------------------- tone and host stalls

/// What a tone sender did.
#[derive(Debug, Clone)]
struct Sent {
    /// The ms of tone sent.
    ms: u32,
    /// The sender's pauses ([`send_tone_with`]): the worst, and each of
    /// [`BREAKING_STALL`] or more with when it ended.
    pauses: Overshoots,
}

/// Sends the tone as 1 ms datagrams paced by the wall clock until `stop`.
fn send_tone(udp: &UdpSocket, to: SocketAddrV4, w: &ServerWelcome, stop: &AtomicBool) -> Sent {
    send_tone_with(udp, to, w, stop, None, || ())
}

/// [`send_tone`] with an optional network hold (c11f29): every `every`, the
/// sender sends nothing for `hold`, then the datagrams that came due, back
/// to back. Runs `first_sent` once the first datagram is sent.
///
/// The sender records its own pauses: a pause is the time by which one pass
/// of the send loop came later than its 2 ms nap (and a designed hold, which
/// is not a pause) asked, measured around the nap as [`monitor_stalls`]
/// measures. It returns the worst and each pause of [`BREAKING_STALL`] or
/// more (when it ended and how long it was, as the monitor's
/// [`Overshoots`]), and prints those as the monitor prints its stalls. A
/// pause of the sender ends the stream's timeline after 50 ms of debt (SPEC
/// §5.5.2), and the sender then sends everything that came due at once: the
/// WAV has a gap about as long as the pause. A shorter pause costs at most
/// one counted underrun. So a pause of [`STALL`] or more counts as a stall
/// event in the gap count ([`stall_events`]), and one of [`SENDER_STALL`]
/// or more is evidence for the retry ([`host_stall_or_sender`]). The sender
/// is test code on a test thread, so no server defect can lengthen its
/// pauses short of one that hogs the CPUs (the caveat of the monitor). It
/// is not evidence about the server's threads: a stall of those alone does
/// not show here.
fn send_tone_with(
    udp: &UdpSocket,
    to: SocketAddrV4,
    w: &ServerWelcome,
    stop: &AtomicBool,
    hold: Option<(Duration, Duration)>,
    first_sent: impl FnOnce(),
) -> Sent {
    const NAP: Duration = Duration::from_millis(2);
    let start = Instant::now();
    let mut next_hold = hold.map(|(every, _)| every);
    let mut buf = vec![0u8; 1500];
    let mut samples = Vec::with_capacity(usize::from(FRAMES) * 2);
    let mut seq = 0u32;
    let mut first_sent = Some(first_sent);
    // When the last nap started.
    let mut napped: Option<Instant> = None;
    let mut pauses = Overshoots {
        start: Some(start),
        ..Overshoots::default()
    };
    while !stop.load(Ordering::Acquire) {
        let mut asked = NAP;
        if let (Some((every, len)), Some(at)) = (hold, next_hold)
            && start.elapsed() >= at
        {
            std::thread::sleep(len);
            asked += len;
            next_hold = Some(at + every);
        }
        if let Some(t) = napped {
            let over = t.elapsed().saturating_sub(asked);
            pauses.worst = pauses.worst.max(over);
            if over >= BREAKING_STALL {
                pauses.breaking.push((start.elapsed(), over));
            }
        }
        let due = u32::try_from(start.elapsed().as_millis()).unwrap();
        while seq < due.max(1) {
            let fi = seq * u32::from(FRAMES);
            samples.clear();
            for k in 0..u32::from(FRAMES) {
                let t = f64::from(fi + k) / f64::from(FS);
                let x = ((std::f64::consts::TAU * TONE_HZ * t).sin() as f32) * AMP;
                samples.extend_from_slice(&[x, x]);
            }
            let header = Header {
                flags: 0,
                client_id: w.client_id,
                channels: 2,
                session_id: w.session_id,
                seq,
                frame_index: fi,
                frame_count: FRAMES,
                stream_epoch: 0,
            };
            let n = encode(&header, &samples, &mut buf).unwrap();
            udp.send_to(&buf[..n], to).unwrap();
            seq += 1;
        }
        if let Some(f) = first_sent.take() {
            f();
        }
        napped = Some(Instant::now());
        std::thread::sleep(NAP);
    }
    let text: Vec<String> = pauses
        .breaking
        .iter()
        .map(|(at, over)| format!("PAUSE at {} over {}", at.as_millis(), over.as_millis()))
        .collect();
    eprintln!("sender pauses: {}", text.join(", "));
    Sent { ms: seq, pauses }
}

/// The WAV sink's block (`P`) and the level window (`W`) of
/// [`tone_gap_limit`]'s priming term, ms.
const PRIMING_BLOCK_MS: f64 = 10.0;
const LEVEL_WINDOW_MS: f64 = 10.0;

/// The longest silence allowed in the tone's WAV (story 7fd335).
///
/// The cause is the 50 ms after which a stream that gets no audio ends its
/// timeline, or the worst stall that the 2 ms monitor or the sender saw,
/// whichever is longest. `n` is the `restarts + rebuffers` that the
/// longest gap's bracket gained, and `T` and `U` its larger `target_ms` and
/// `burst_ms` ([`common::gap_path`]):
///
/// ```text
/// priming(T, U) = P + U + T + P + 2·W        P = W = 10 ms
/// limit = cause + 30 ms                               n = 0
/// limit = cause + (n − 1)·50 ms + n·priming(T, U)     n ≥ 1
/// ```
///
/// `n` counts the two paths that count a restart or re-buffer and end in a
/// Priming to the applied target:
///
/// * a **restart** in Streaming (`restarts`): the 50 ms inter-arrival
///   timer ended the timeline while audio was still buffered, so the
///   `Reset` reaches the stream in Streaming; the buffered audio plays to
///   the `Reset`'s `at`, fades out, and the stream primes to `T` (SPEC
///   §5.3.4, §5.5.3);
/// * a **re-buffer** from Concealing (`rebuffers`, §5.5.2): after the first
///   lock, with the target at least 1 ms above the setpoint, the stream
///   leaves Concealing for Priming and fills to `T`.
///
/// The terms: `P`, the block that applies the `Reset` or the re-buffer;
/// `U`, the wait for the next burst of the sender (the server's largest
/// measured arrival interval, §5.6.4); `T`, the fill to the applied target
/// before Priming ends (§5.3.4, §5.6.4); `P`, the aligned start at the
/// next block (§5.6.3); `2·W`, the two edge windows of the level
/// measurement; 50 ms, the inter-arrival timeout before each further
/// restart in the same gap. The limit never falls below `cause + 30 ms`,
/// so with no counted restart and no stall it is 80 ms and the target and
/// burst have no effect.
///
/// A stream that drains, conceals past 50 ms of debt, stalls and primes
/// again on the restart `Reset` (§5.5.2 check 4) counts only `underrun`:
/// its gap shows as `single` or `chain` with `n = 0` and keeps
/// `cause + 30 ms` (see d89766). The three kinds of over-limit gap in
/// be2d1b's loaded batches: a restart (the priming term above); a chain of
/// underruns before the first lock under a starved sender, which now ends
/// in a counted re-buffer (the server's pre-lock refill, story dcf2fb), so
/// its `n` already gets the priming term; and a single underrun at the
/// start, which keeps the limit (d89766).
///
/// Measured in a71b96's batch (300 loaded runs on A): 50 attempts with a
/// counted re-buffer under a sender pause or monitor overshoot of 10 ms
/// or more had a `restart (n)` gap within its limit. Chains remain: 3 of
/// the 300 runs had one with no starved sender. Runs 2 (110 ms against 80
/// ms) and 124 (216 gaps, passed under a `restart (1)` limit) followed a
/// fill-bound re-prime on a wrong fill reading (story 10ae96, SPEC §5.6.3
/// Limits (2); not reproduced in `clock_sim`, origin open); run 21 (90 ms
/// against 80 ms, no re-buffer) was before the first lock (story 21ec31).
///
/// The formula is written twice: `restart_gap::bound_ms` in
/// `crates/lanmixer-dsp/tests/pipeline_sim/restart_gap.rs` is the other
/// copy, pinned to the same vectors by
/// `bound_ms_matches_the_tone_gap_limit_vectors`. No simulated case needs
/// the `n` term (95a11c's real-time drop at the run-241 inputs gave 80 ms,
/// not the record's 130 ms); its evidence is the loaded batch records.
///
/// Known limit: telemetry is 1 Hz, so a restart counted anywhere in the
/// bracket (up to about 2 s wide under load) is credited to the gap.
fn tone_gap_limit(monitor: Duration, sender: Duration, path: &GapPath) -> Duration {
    let cause = monitor.max(sender).max(Duration::from_millis(50));
    let floor = cause + Duration::from_millis(30);
    if path.n == 0 {
        return floor;
    }
    let ns = |ms: f64| Duration::from_nanos((ms * 1e6).round() as u64);
    let priming = ns(2.0 * PRIMING_BLOCK_MS
        + path.burst_ms.max(0.0)
        + path.target_ms.max(0.0)
        + 2.0 * LEVEL_WINDOW_MS);
    // An absurd n saturates instead of overflowing.
    let n = u32::try_from(path.n).unwrap_or(u32::MAX);
    let further = Duration::from_millis(50).saturating_mul(n - 1);
    cause
        .saturating_add(further)
        .saturating_add(priming.saturating_mul(n))
        .max(floor)
}

/// Consecutive clean 1 Hz sample pairs that count as "steady".
///
/// With N pairs that end at sample t, the counters and the target hold over
/// [t-N, t], and the meters, whose readings are one sample late, over
/// [t-N-1, t-1]; both hold only over [t-N, t-1]. The judged window is
/// [t-4.3, t-1.3], so N must be at least 5 (whole samples).
///
/// Limit: the test needs about 8 s without a stall that breaks the audio, in
/// one of two 90 s attempts.
const GATE_PAIRS: usize = 5;
/// Overall deadline for the gate.
const GATE_DEADLINE: Duration = Duration::from_secs(90);
/// Tracking clamp and slew limit of the clock loop (SPEC §5.6.3). The slew
/// bound holds only in tracking (acquisition slews up to 20000 ppm/s), so a
/// trim that respects it for [`GATE_PAIRS`] s is steady. That does not prove
/// the lock: the samples of a quiet acquisition can agree too. What makes
/// one audible is a target change, so [`clean_pair`] excludes that (after a
/// lock it would count `reacquires`).
const TRACKING_CLAMP_PPM: f64 = 500.0;
const TRACKING_SLEW_PPM_S: f64 = 8.0;

/// A 1 s meter window of the uninterrupted tone has at least this part of
/// its RMS: 4 ms of silence in it is less. Not every break is an underrun:
/// a sender that stalls for 50 ms ends the timeline (SPEC §5.3.4), and the
/// stream fades out and primes again without counting one.
const STEADY_RMS: f32 = 0.998;

/// The render part of slot 0.
fn render(s: &TelemetrySample) -> Option<RenderSample> {
    s.slot(0).and_then(|t| t.render)
}

/// Whether the tone ran undisturbed and the trim was steady from `a` to `b`.
fn clean_pair(a: &TelemetrySample, b: &TelemetrySample) -> bool {
    let (Some(x), Some(y)) = (render(a), render(b)) else {
        return false;
    };
    // This reading covers the second before `a` (it lags by one sample).
    let Some(m) = b.slot(0).and_then(|t| t.meters) else {
        return false;
    };
    let full = AMP * std::f32::consts::FRAC_1_SQRT_2;
    let dt = (b.at_ns - a.at_ns) as f64 * 1e-9;
    let streaming = |r: &RenderSample| r.state == Some(StreamState::Streaming);
    streaming(&x)
        && streaming(&y)
        && dt < 2.0
        && m.rms.iter().all(|r| *r >= STEADY_RMS * full)
        && (x.underrun, x.rebuffers, x.reacquires) == (y.underrun, y.rebuffers, y.reacquires)
        && x.target_ms == y.target_ms
        && y.delta_ppm.abs() <= TRACKING_CLAMP_PPM
        // The loop runs: a frozen one repeats the value exactly.
        && x.delta_ppm != y.delta_ppm
        // 0.2 ppm: the sample stamp is not the render block's.
        && (x.delta_ppm - y.delta_ppm).abs() <= TRACKING_SLEW_PPM_S * dt + 0.2
}

/// Polls telemetry every 10 ms and pings every 500 ms until `f` returns a
/// value for a new sample or `limit` passes.
fn poll_samples<T>(
    h: &ServerHandle,
    c: &mut Client,
    limit: Duration,
    mut f: impl FnMut(TelemetrySample) -> Option<T>,
) -> Option<T> {
    let start = Instant::now();
    let (mut pings, mut at) = (0u32, None);
    while start.elapsed() < limit {
        if start.elapsed() >= Duration::from_millis(500) * pings {
            pings += 1;
            c.send(&ControlMessage::Ping(Ping {
                seq: pings,
                client_monotonic_us: 0,
                last_rtt_us: None,
            }));
        }
        if let Some(s) = h.telemetry()
            && at != Some(s.at_ns)
        {
            at = Some(s.at_ns);
            if let Some(x) = f(s) {
                return Some(x);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

/// [`poll_samples`] up to `limit`, taking only samples read after
/// `after_ns`, as a [`SampleSource`].
struct Polled<'a> {
    h: &'a ServerHandle,
    c: &'a mut Client,
    limit: Duration,
    after_ns: u64,
}

impl SampleSource for Polled<'_> {
    fn feed<T>(&mut self, mut f: impl FnMut(&TelemetrySample) -> Option<T>) -> Option<T> {
        let after_ns = self.after_ns;
        poll_samples(self.h, self.c, self.limit, |s| {
            (s.at_ns > after_ns).then(|| f(&s)).flatten()
        })
    }
}

/// Waits until the last [`GATE_PAIRS`] sample pairs are clean, and returns
/// their mean trim (ppm); `None` at [`GATE_DEADLINE`]. Pushes every sample
/// to `log`.
fn gate(h: &ServerHandle, c: &mut Client, log: &mut Vec<TelemetrySample>) -> Option<f64> {
    poll_samples(h, c, GATE_DEADLINE, |s| {
        eprintln!("{}", s.summary_line());
        log.push(s);
        let tail = &log[log.len().checked_sub(GATE_PAIRS + 1)?..];
        if !tail.windows(2).all(|p| clean_pair(&p[0], &p[1])) {
            return None;
        }
        let sum: f64 = tail.iter().filter_map(render).map(|r| r.delta_ppm).sum();
        Some(sum / (GATE_PAIRS + 1) as f64)
    })
}

// ------------------------------------------------------------ WAV reading

/// Each 10 ms window has the tone (its RMS is 0.177).
const LOUD: f64 = 0.1;
/// Each 10 ms window has the tone throughout: no fade or silence of 1 ms.
const FULL: f64 = 0.17;

/// The tone's phase in a window, in cycles (least-squares sine fit at
/// [`TONE_HZ`], phase zero at the window's first frame).
fn phase(w: &[f32]) -> f64 {
    let (mut ss, mut sc, mut cc, mut xs, mut xc) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (k, x) in w.iter().enumerate() {
        let (s, c) = (std::f64::consts::TAU * TONE_HZ * k as f64 / f64::from(FS)).sin_cos();
        ss += s * s;
        sc += s * c;
        cc += c * c;
        xs += f64::from(*x) * s;
        xc += f64::from(*x) * c;
    }
    let det = ss * cc - sc * sc;
    let a = (xs * cc - xc * sc) / det;
    let b = (xc * ss - xs * sc) / det;
    b.atan2(a) / std::f64::consts::TAU
}

/// The phase error of each window against the one before it, in cycles:
/// 0 for the exact tone, `TONE_HZ * 0.01 * delta` for a trim `delta`, and
/// 0.0208 per frame dropped or inserted between (and partly inside) them.
fn phase_steps(x: &[f32]) -> Vec<f64> {
    let p: Vec<f64> = x.as_chunks::<WIN>().0.iter().map(|w| phase(w)).collect();
    let step = TONE_HZ * WIN as f64 / f64::from(FS);
    p.windows(2)
        .map(|w| {
            let d = w[1] - w[0] - step;
            d - d.round()
        })
        .collect()
}

// ------------------------------------------------------------------ tests

#[test]
fn binds_only_bind_ip_and_reports_addresses() {
    let (h, _) = start("bind", 2);
    for a in [h.control_addr(), h.audio_addr()] {
        assert_eq!(*a.ip(), Ipv4Addr::LOCALHOST);
        assert_ne!(a.port(), 0);
    }
    assert_eq!(h.device_rate(), Some(FS));
    // The listener answers on the reported port.
    drop(TcpStream::connect(h.control_addr()).expect("listening"));
    stop_server(h);
}

/// Story 495628: a normal stop leaves a phase record of a clean shutdown:
/// the network thread joined after `net::run` returned, the stop wake
/// sent, every phase measured, and the phases within the total. No timing
/// bound beyond `stop_server`'s is checked here.
#[test]
fn a_clean_shutdown_has_a_phase_record() {
    let (h, wav) = start("phase-record", 1);
    // The receive has returned at least once: the wakes arrive.
    let woken = wait_for(Duration::from_secs(5), || {
        (h.stats().network_passes >= 2).then_some(())
    });
    assert!(woken.is_some(), "no receive returned: {:?}", h.stats());
    let watch = MonitorWatch::start();
    let before_ns = monotonic_ns();
    let t = Instant::now();
    let (stopped, record) = h.shutdown_with_timings();
    let returned = Instant::now();
    let during = watch.stop();
    stopped.expect("clean shutdown");
    let took = returned - t;
    let r = record.expect("a phase record after shutdown");
    eprintln!("clean shutdown in {took:?}: {r}");
    let net = r.net;
    assert!(net.joined, "{r}");
    assert!(net.returned, "{r}");
    assert!(net.passes_after >= net.passes_before, "{r}");
    assert!(net.passes_before >= 2, "{r}");
    assert!(net.wakes_sent >= 1, "the stop wake: {r}");
    assert_eq!(net.send_failures, 0, "{r}");
    // Each phase is a join, a wait or a file close: none takes no time.
    for (name, d) in [
        ("control join", r.control_join),
        ("network stop", net.waited),
        ("wake join", net.wake_join),
        ("device stop", r.device_stop),
    ] {
        assert!(d > Duration::ZERO, "{name}: {r}");
    }
    assert!(r.phases_sum() <= r.total, "{r}");
    assert!(r.total <= took, "{r}");
    // Story 11a734: the WAV sink's stop record splits the device stop.
    let d = r.device_stop_detail.expect("the wav backend's stop record");
    // Story 2c1a06: the record is this shutdown's own.
    assert!(d.requested_ns >= before_ns, "an earlier stop's record: {r}");
    let parts = d.join + d.lock + d.flush + d.close;
    assert!(parts <= r.device_stop, "{parts:?} of the device stop: {r}");
    let text = r.to_string();
    for part in ["driver join", "last block", "lock", "flush", "close"] {
        assert!(text.contains(part), "{part}: {text}");
    }
    // Story be2d1b: the finalize has no sync step.
    assert!(!text.contains("; sync "), "{text}");
    common::check_shutdown(took, returned, &during, Some(&r));
    // The device stop finalized the WAV.
    let _ = read_wav(&wav);
}

/// Story 2c1a06: a stop while the device is away stopped no device, so
/// the shutdown record carries no WAV stop detail (the registry still
/// holds the loss's own stop record at the path).
#[test]
fn a_stop_while_the_device_is_away_has_no_device_stop_detail() {
    let (h, wav) = start("away-stop", 1);
    h.report_device_lost();
    let away = wait_for(Duration::from_millis(500), || {
        h.device_rate().is_none().then_some(())
    });
    assert!(away.is_some(), "the loss was not seen");
    // The loss's own stop has finished (its record is at the path), so the
    // clock read below is after its request: a detail requested at or after
    // it can only be the stop of a reopened sink (Gate 2 finding 1).
    let loss_stop = wait_for(Duration::from_secs(5), || wav_sink_stop_delays(&wav));
    assert!(loss_stop.is_some(), "the loss stop left no record");
    let after_loss_ns = monotonic_ns();
    let (stopped, record) = h.shutdown_with_timings();
    stopped.expect("shutdown");
    let r = record.expect("a phase record after shutdown");
    match r.device_stop_detail {
        None => eprintln!("stopped while away: no detail: {r}"),
        Some(d) => {
            // The reopen won the race on a slow host: the stop was real.
            eprintln!("the reopen won the race: {r}");
            assert!(d.requested_ns >= after_loss_ns, "an earlier record: {r}");
        }
    }
}

/// Story 1655a2 R2: the network thread reports its priority outcome to
/// the host before its loop, and the server still shuts down cleanly.
#[test]
fn net_thread_priority_is_reported() {
    use lanmixer_audio::thread_priority::Priority;
    let (h, _) = start("net-priority", 2);
    let p = h
        .stats()
        .net_priority
        .expect("reported before start returned");
    if cfg!(windows) {
        // CI runners may have no MMCSS service (Gate 1 decision D3).
        assert!(
            matches!(p, Priority::Elevated | Priority::Failed(_)),
            "{p:?}"
        );
    } else {
        assert_eq!(p, Priority::Unsupported);
    }
    stop_server(h);
}

#[test]
fn bind_failures_name_the_key() {
    let wav = scratch("bind_fail").join("out.wav");
    let taken = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut cfg = config(&wav, 1);
    cfg.server.as_mut().unwrap().control_port = taken.local_addr().unwrap().port();
    let e = Server::start(&cfg).expect_err("port in use");
    assert!(matches!(e, StartError::Bind { .. }), "{e:?}");
    assert!(e.to_string().starts_with("network.control_port: "), "{e}");

    let taken = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut cfg = config(&wav, 1);
    cfg.server.as_mut().unwrap().audio_port = taken.local_addr().unwrap().port();
    let e = Server::start(&cfg).expect_err("port in use");
    assert!(e.to_string().starts_with("network.audio_port: "), "{e}");
}

#[test]
fn wav_open_failure_names_the_key() {
    let wav = scratch("wav_fail").join("missing-dir").join("out.wav");
    let e = Server::start(&config(&wav, 1)).expect_err("no such directory");
    assert!(e.to_string().starts_with("server.wav.path: "), "{e}");
}

/// Handshake plus a tone produces a WAV with the tone; goodbye frees the
/// slot; shutdown finalizes the header.
///
/// Host load cannot be told from a defect by the audio alone: a late sender
/// (the arrival side) moves the buffer target, and the clock loop then
/// follows it at its acquisition clamp, or re-buffers to it before the
/// first lock when a hold underran (the pre-lock refill, story dcf2fb). So
/// the steady-state
/// checks apply to 3 s shortly before the tone ends, which it does only
/// once telemetry has shown [`GATE_PAIRS`] s of steady trim without a break
/// ([`gate`]). The checks on the whole run allow for the breaks that
/// telemetry counted and for the stalls that the test itself measured: the
/// 2 ms monitor's ([`monitor_stalls`]) and the tone sender's own pauses
/// ([`send_tone_with`]); see [`tone_session`]. If the gate is missed, the
/// test fails, except that a host stall allows one more attempt on a fresh
/// server. The evidence for that is [`host_stall_or_sender`], with one
/// bound per kind: a monitor overshoot of [`STALL`] (20 ms), a sender pause
/// of [`SENDER_STALL`] (50 ms), or a WAV driver sleep overrun or file write
/// of [`common::DRIVER_STALL`] (100 ms) or more; never the server's render
/// callback. The test also ends an attempt as a miss when the sample read
/// after the tone shows an overrun of the slot ring with that same
/// evidence ([`common::ingest_verdict`], story afbe54): datagrams the server
/// dropped for space while a host stall held its render side back. Either
/// cause allows **one** retry in all; the retry must pass every check. A
/// miss without evidence fails (for an overrun that is already the
/// verdict's failure), and so does a second miss of either cause. No other
/// check is retried. On a missed gate no check is skipped; on an overrun
/// the WAV checks are skipped (see [`tone_session`]). Each attempt that
/// reaches the gap checks writes one uncaptured `STALLS` line
/// ([`common::stalls_line`]); one that fails earlier (at the shutdown or
/// the WAV checks) writes none. An overrun attempt also writes an
/// `OVERRUN` line, and a retry a `RETRY` line that names the cause.
#[test]
fn raw_socket_session_writes_the_tone_to_the_wav() {
    if let Err(miss) = tone_session("tone", Drive::Gate) {
        let Some(evidence) = &miss.evidence else {
            panic!(
                "{}, with no host stall ({}): {}",
                miss.cause_text(),
                evidence_bounds(true),
                miss.record
            );
        };
        // Not captured by libtest, so it shows in a passing run.
        let _ = writeln!(
            std::io::stderr(),
            "raw_socket_session_writes_the_tone_to_the_wav: RETRY: {}; {evidence}",
            miss.cause_text()
        );
        if let Some(w) = retry_warning(
            "server_runtime retry",
            &format!("{}; {evidence}", miss.cause_text()),
            std::env::var_os("GITHUB_ACTIONS").is_some(),
        ) {
            let _ = writeln!(std::io::stderr(), "{w}");
        }
        if let Err(again) = tone_session("tone_retry", Drive::Gate) {
            panic!(
                "missed twice: {} ({evidence}), then {} ({}; {})",
                miss.cause_text(),
                again.cause_text(),
                again.evidence.as_deref().unwrap_or("no host stall"),
                again.record
            );
        }
    }
}

/// How [`tone_session`] runs the tone.
#[derive(Debug, Clone, Copy)]
enum Drive {
    /// Until the gate ([`gate`]) opens or its deadline passes; then the
    /// steady part is checked.
    Gate,
    /// Fault injection (story afbe54): once the slot streams, the WAV
    /// driver stalls once for this long ([`inject_wav_sink_stall`]), and
    /// the tone ends once a telemetry sample from after the stall shows the
    /// slot streaming with a fill. No gate and no steady part.
    Inject(Duration),
}

/// Why an attempt of [`tone_session`] is a miss.
#[derive(Debug, Clone)]
enum MissCause {
    /// The gate was missed.
    Gate,
    /// The sample after the tone showed an overrun streak
    /// ([`IngestVerdict::StallOverrun`]); these are its counters (boxed:
    /// the miss is an `Err`).
    Overrun(Box<IngestCounters>),
}

/// A miss of [`tone_session`]: every check that does not depend on the
/// cause passed.
struct ToneMiss {
    /// Why.
    cause: MissCause,
    /// How long the gate (or the injected run) took.
    took: Duration,
    /// The host stall that allows the retry ([`host_stall_or_sender`]), if
    /// any; always present for [`MissCause::Overrun`].
    evidence: Option<String>,
    /// The WAV driver's delay record, the monitor's worst overshoot and the
    /// sender's worst pause.
    record: String,
}

impl ToneMiss {
    /// The cause and its figures, for the `RETRY` line and the panics.
    fn cause_text(&self) -> String {
        match &self.cause {
            MissCause::Gate => format!("gate: not steady after {:?}", self.took),
            MissCause::Overrun(c) => format!(
                "overrun: the ring overran after {:?} (overrun {}, lost {}, timeline_reset {})",
                self.took, c.overrun, c.lost, c.timeline_reset
            ),
        }
    }
}

/// One session with every check; a [`ToneMiss`] if the gate was missed, or
/// the ring overran in a host stall, and every check that does not depend
/// on that passed.
///
/// The sample read after the tone applies [`common::ingest_verdict`] with
/// the evidence of a missed gate ([`host_stall_or_sender`]): all counters 0
/// passes; an overrun streak with a host stall (story afbe54) makes the
/// attempt a miss; anything else fails. On an overrun the slot, render and
/// protocol checks and the shutdown still run and must pass, but the WAV
/// checks (span, gaps, phase steps, the steady part) are skipped: the tone
/// has a hole of about `overrun` ms and a timeline reset, which the gap
/// rules do not model. The gaps are printed, and an uncaptured `OVERRUN`
/// line gives the counters, the evidence and the size of the episode (the
/// count and sum of the monitor's overshoots and the sender's pauses of
/// [`STALL`] or more).
///
/// The gap checks of the whole run allow for a stall only where the test
/// measured one: the 2 ms monitor ([`monitor_stalls`]) and the tone
/// sender's record of its own pauses ([`send_tone_with`]), both test
/// threads that observe nothing of the server. A gap longer than
/// [`tone_gap_limit`] of those (and of the restarts counted across the
/// gap, story 7fd335) fails, and so do more gaps than the counted
/// breaks plus the distinct stall events of [`STALL`] or more that they
/// saw ([`stall_events`]: a monitor overshoot and a sender pause that
/// overlap are one event). A silence that telemetry does not count needs
/// the stream's timeline to end, which takes 50 ms without audio (SPEC
/// §5.5.2); 20 ms keeps a margin below that. The overshoots and pauses of
/// [`BREAKING_STALL`] (the per-sleep delay of a loaded host) are printed,
/// not counted. The WAV driver's
/// record is not a cause of a gap (a late driver fires its overdue blocks
/// back to back, which leaves no silence): it is used only as evidence for
/// the retry of a miss (a missed gate or an ingest overrun).
fn tone_session(name: &str, drive: Drive) -> Result<(), ToneMiss> {
    let start_ns = monotonic_ns();
    let (h, wav) = start(name, 1);
    let mut c = Client::connect(h.control_addr());
    c.hello(UUID_A, "fake-a");
    let w = c.welcome().expect("welcome");
    assert_eq!(
        (w.client_id, w.udp_port, w.server_sample_rate),
        (0, h.audio_addr().port(), FS)
    );
    assert_eq!(w.heartbeat_interval_ms, 1000);
    assert_ne!(w.session_id, 0);

    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let to = h.audio_addr();
    let done = AtomicBool::new(false);
    let mut log = Vec::new();
    let started = Instant::now();
    let (steady, driver, sent, monitor) = std::thread::scope(|s| {
        let monitor = s.spawn(|| monitor_stalls(&done));
        // The record covers the gate only: the first writes of a new WAV
        // file can take tens of ms (story 8e80f2).
        let wav = &wav;
        let reset = move || assert!(reset_wav_sink_delays(wav), "no WAV sink at {wav:?}");
        let (udp, w, done) = (&udp, &w, &done);
        let sender = s.spawn(move || send_tone_with(udp, to, w, done, None, reset));
        // Set on a panic too, so the scope ends.
        let end = SetOnDrop(done);
        let steady = match drive {
            Drive::Gate => gate(&h, &mut c, &mut log),
            Drive::Inject(stall) => {
                inject_and_wait(&h, &mut c, wav, stall, &mut log);
                None
            }
        };
        let driver = wav_sink_delays(wav);
        drop(end);
        (
            steady,
            driver,
            sender.join().unwrap(),
            monitor.join().unwrap(),
        )
    });
    let sent_ms = sent.ms;
    let (worst, pause) = (monitor.worst, sent.pauses.worst);
    let events = stall_events(&monitor.on_clock(started), &sent.pauses.on_clock(started));
    let (stalls, pauses) = (
        monitor.count_sum(BREAKING_STALL).0,
        sent.pauses.count_sum(BREAKING_STALL).0,
    );
    let record = format!(
        "{}; worst monitor overshoot {worst:?}; worst sender pause {pause:?}",
        driver_text(driver, start_ns)
    );
    eprintln!("attempt {name}: {record}");
    let took = started.elapsed();
    // What allows a retry, of a missed gate or an overrun.
    let evidence = host_stall_or_sender(worst, Some(pause), driver, start_ns);
    // A sample read after the tone's end, so the last second counts too,
    // with both parts: a part absent from one sample (SPEC §5.12) is waited
    // out; one that is present and wrong fails at once.
    let ended_ns = monotonic_ns();
    let mut after = Polled {
        h: &h,
        c: &mut c,
        limit: Duration::from_millis(3500),
        after_ns: ended_ns + 200_000_000,
    };
    let (last, slot) = until_parts(
        &mut after,
        0,
        |_| true,
        |_| true,
        |t| {
            if t.slot_state != SlotState::Active {
                return Err(format!("slot 0 is {:?}", t.slot_state));
            }
            if let Some(i) = t.ingest
                && let IngestVerdict::Fail(e) = ingest_verdict(&i, evidence.as_deref())
            {
                return Err(e);
            }
            match t.render {
                Some(r) if (r.pending_overflow, r.render_faults) != (0, 0) => Err(format!(
                    "pending_overflow {}, render_faults {}",
                    r.pending_overflow, r.render_faults
                )),
                _ => Ok(()),
            }
        },
    )
    .unwrap_or_else(|e| panic!("a sample after the tone: {e}"));
    eprintln!("{}", last.summary_line());
    assert_eq!(slot.slot_state, SlotState::Active);

    // Loopback loses and reorders nothing; with a host stall, the server
    // may have dropped a streak for space ([`common::ingest_verdict`]).
    let r = slot.render.expect("a render part");
    let counters = slot.ingest.expect("an ingest part");
    let overrun = match ingest_verdict(&counters, evidence.as_deref()) {
        IngestVerdict::Clean => false,
        IngestVerdict::StallOverrun => true,
        IngestVerdict::Fail(e) => panic!("{e}"),
    };
    assert_eq!((last.global.malformed, last.global.unknown_session), (0, 0));
    assert_eq!((r.pending_overflow, r.render_faults), (0, 0));

    // Client goodbye: the server closes without a goodbye of its own.
    c.send(&ControlMessage::Goodbye(Goodbye {
        reason: GoodbyeReason::Shutdown,
        session_id: Some(w.session_id),
        message: None,
    }));
    assert_eq!(c.until_eof(), None);
    // The single slot is free again: a new client gets client_id 0.
    let (mut c2, w2) = admitted(h.control_addr(), UUID_B, "fake-b");
    assert_eq!(w2.client_id, 0);
    assert_ne!(w2.session_id, w.session_id);

    stop_server(h);
    // The connection got `goodbye shutdown` before the close.
    let bye = c2.until_eof().expect("goodbye at shutdown");
    assert_eq!(bye.reason, GoodbyeReason::Shutdown);
    assert_eq!(bye.session_id, Some(w2.session_id));

    // ---- the whole run
    let x = read_wav(&wav).left;
    let levels = levels(&x);
    let first = levels.iter().position(|l| *l > LOUD).expect("a tone");
    let end = 1 + levels.iter().rposition(|l| *l > LOUD).expect("a tone");
    // The tone's end is an underrun too, after everything checked here
    // (unless the stream was already concealing: then the log has it).
    let count = |r: RenderSample| usize::try_from(r.underrun + r.rebuffers + r.restarts).unwrap();
    let seen = log.last().and_then(render).map_or(0, count);
    let breaks = count(r).saturating_sub(1).max(seen);
    let loud_ms = 10 * levels.iter().filter(|l| **l > LOUD).count();
    let span_ms = 10 * (end - first);
    // Every silence has a cause: a break that telemetry counted, or a stall
    // event of 20 ms or more that the monitor or the sender saw (a sender gap
    // of 50 ms restarts the timeline: `underrun` if the ring drained first,
    // else `restarts`; [`stall_events`]). And it is
    // no longer than its cause: 50 ms, or the worst stall, plus 30 ms, or
    // plus the priming to the target for each restart in Streaming or
    // re-buffer counted across the gap; a stall after an underrun counts
    // only the underrun and keeps the 30 ms ([`tone_gap_limit`], story
    // 7fd335).
    let gaps: Vec<u32> = levels[first..end]
        .split(|l| *l > LOUD)
        .filter(|g| !g.is_empty())
        .map(|g| 10 * g.len() as u32)
        .collect();
    let longest = gaps.iter().copied().max().unwrap_or(0);
    eprintln!("gaps (ms): {gaps:?}");
    // For the `STALLS` line and the gap message (story 5286d5): where the
    // longest gap starts, and the target and burst over the log.
    let at = levels[first..end]
        .split(|l| *l > LOUD)
        .scan(0, |pos, g| {
            let start = *pos;
            *pos += g.len() + 1;
            Some((10 * g.len() as u32, 10 * start as u32))
        })
        .find(|(len, _)| *len == longest)
        .map_or(0, |(_, start)| start);
    let target = log.iter().filter_map(render).fold(None, |acc, x| {
        let (lo, hi, b) = acc.unwrap_or((x.target_ms, x.target_ms, x.burst_ms));
        Some((lo.min(x.target_ms), hi.max(x.target_ms), b.max(x.burst_ms)))
    });
    // The render parts around the longest gap. WAV window i is the driver's
    // block i (both WIN frames from the file's start), and the driver's
    // schedule does not accumulate lateness, so block i was due (blocks - 1
    // - i) windows before the last block, whose start the stop record
    // stamps. The mapping is late by the last block's lateness and early by
    // block i's: each about the driver's worst wake plus its longest
    // callback and write (not a strict bound: several overrunning blocks in
    // a row, or the unrecorded lock wait, can exceed it). The error used
    // adds one 10 ms window (the level windows' granularity), and the
    // bracket keeps that far from the gap on both sides.
    let bracket = wav_sink_stop_delays(&wav)
        .and_then(|s| Some((s.last_block?, s.driver)))
        .filter(|_| longest > 0)
        .map(|(block, d)| {
            let blocks = x.len().div_ceil(WIN) as u64;
            let window_ns = WIN as u64 * 1_000_000_000 / u64::from(FS);
            let due = |i: usize| {
                block
                    .start_ns
                    .saturating_sub((blocks - 1 - i as u64) * window_ns)
            };
            let error = d.wake.duration
                + d.callback.duration
                + d.output.duration
                + Duration::from_millis(10);
            let error_ns = u64::try_from(error.as_nanos()).unwrap();
            let g0 = first + at as usize / 10;
            let (from, to) = (due(g0), due(g0 + longest as usize / 10));
            // (time, render part, read after the tone)
            let samples = || {
                log.iter()
                    .map(|s| (s, false))
                    .chain([(&last, true)])
                    .filter_map(|(s, post)| Some((s.at_ns, render(s)?, post)))
            };
            let near = |(t, render, post_tone): (u64, RenderSample, bool), edge: u64| GapSample {
                render,
                offset_s: (t as f64 - edge as f64) * 1e-9,
                post_tone,
            };
            let before = samples()
                .rfind(|s| s.0 < from.saturating_sub(error_ns))
                .map(|s| near(s, from));
            let after = samples()
                .find(|s| s.0 >= to + error_ns)
                .map(|s| near(s, to));
            (before, after, error)
        });
    let mut counts = ToneCounts {
        events,
        gaps: gaps.len(),
        breaks,
        longest: (longest, at),
        limit: Duration::ZERO,
        target,
        counters: (r.underrun, r.rebuffers, r.restarts),
        bracket,
    };
    // Story 7fd335: a restart across the gap's bracket adds the priming.
    let limit = tone_gap_limit(worst, pause, &counts.path());
    counts.limit = limit;
    print_stalls(name, &monitor, Some(&sent.pauses), driver, Some(counts));
    if overrun {
        // The WAV checks do not model the hole of an overrun: this attempt
        // is a miss (the verdict needed the evidence).
        let size = |o: &Overshoots| {
            let (n, sum) = o.count_sum(STALL);
            format!("{n} >= {STALL:?} sum {} ms", sum.as_millis())
        };
        let evidence = evidence.expect("an overrun verdict has evidence");
        // Not captured by libtest, so it shows in a passing run.
        let _ = writeln!(
            std::io::stderr(),
            "OVERRUN {name}: overrun {}, lost {}, timeline_reset {}; {evidence}; monitor {}, \
             sender {}; tone {sent_ms} ms sent, {loud_ms} ms loud, span {span_ms} ms, gaps \
             (ms) {gaps:?}",
            counters.overrun,
            counters.lost,
            counters.timeline_reset,
            size(&monitor),
            size(&sent.pauses)
        );
        return Err(ToneMiss {
            cause: MissCause::Overrun(Box::new(counters)),
            took,
            evidence: Some(evidence),
            record,
        });
    }
    assert!(
        loud_ms <= sent_ms as usize + 100,
        "{loud_ms} ms of tone for {sent_ms} ms sent"
    );
    // The tone spans the time sent: it is neither cut short nor stretched.
    assert!(
        (sent_ms as usize).abs_diff(span_ms) <= 100,
        "the tone spans {span_ms} ms for {sent_ms} ms sent"
    );
    assert!(
        Duration::from_millis(longest.into()) <= limit,
        "a gap of {longest} ms (limit {limit:?}) in {gaps:?}, worst host stall {worst:?}, \
         worst sender pause {pause:?}; {}",
        counts.gap_text()
    );
    assert!(
        gaps.len() <= breaks + events,
        "{} gaps {gaps:?} ms for {breaks} breaks and {events} stall events of {STALL:?} or \
         more (monitor and sender; {stalls} monitor overshoots and {pauses} sender pauses of \
         {BREAKING_STALL:?} or more)",
        gaps.len()
    );
    // The trim never passes the 2000 ppm acquisition clamp (TH-9), so
    // neither does the pitch, except where the tone resumes after a counted
    // underrun. Only windows with the tone throughout have a phase to
    // compare; a break inside one affects the steps into and out of it.
    let clamp = 2000e-6 * TONE_HZ * 0.01 + 0.001;
    let steps = phase_steps(&x[first * WIN..(end - 8) * WIN]);
    let full = levels[first..end - 8]
        .windows(2)
        .map(|l| l[0] > FULL && l[1] > FULL);
    let jumps = steps
        .iter()
        .zip(full)
        .filter(|(s, full)| *full && s.abs() > clamp)
        .count();
    assert!(
        jumps <= 2 * breaks,
        "{jumps} of {} phase steps outside the clamp, {breaks} breaks",
        steps.len()
    );

    // ---- the steady part
    eprintln!(
        "tone: {sent_ms} ms sent, {loud_ms} ms loud, {breaks} breaks, {jumps} jumps, \
         {} gaps, longest {longest} ms, {events} stall events, {stalls} stalls, worst \
         {worst:?}, {pauses} sender pauses, worst {pause:?}",
        gaps.len()
    );
    if let Drive::Inject(_) = drive {
        // No gate, so no steady part.
        return Ok(());
    }
    let Some(trim_ppm) = steady else {
        return Err(ToneMiss {
            cause: MissCause::Gate,
            took,
            evidence,
            record,
        });
    };
    // 3 s that end 1.3 s before the tone does: inside the gate pairs, and
    // inside what their meter readings (1 s late) covered.
    assert!(end > first + 430, "{} ms of tone", 10 * (end - first));
    let judged = end - 430..end - 130;
    let gaps: Vec<_> = judged.clone().filter(|i| levels[*i] <= LOUD).collect();
    assert!(
        gaps.is_empty(),
        "gaps in the steady tone: windows {gaps:?}, the tone ends at {end}"
    );
    let x = &x[judged.start * WIN..judged.end * WIN];
    let steps = phase_steps(x);
    let mean = steps.iter().sum::<f64>() / steps.len() as f64;
    let jump = steps.iter().map(|s| (s - mean).abs()).fold(0.0, f64::max);
    let pitch_ppm = mean / (TONE_HZ * 0.01) * 1e6;
    let level_db = 20.0 * (rms(x) * std::f64::consts::SQRT_2 / f64::from(AMP)).log10();
    eprintln!(
        "steady after {took:?}: pitch {pitch_ppm:+.2} ppm (trim {trim_ppm:+.2}), largest phase \
         jump {jump:.5} cycles, level {level_db:+.3} dB re input"
    );
    // One dropped or repeated frame is a jump of 0.0208 cycles; half a frame
    // of ratio error inside one block showed 0.005.
    assert!(jump <= 0.003, "phase jump of {jump:.4} cycles");
    assert!(pitch_ppm.abs() <= TRACKING_CLAMP_PPM, "{pitch_ppm} ppm");
    // Client and sink share a clock, so the pitch is the trim (within the
    // slew over the gate).
    assert!(
        (pitch_ppm - trim_ppm).abs() <= 30.0,
        "pitch {pitch_ppm:.1} ppm, trim {trim_ppm:.1} ppm"
    );
    assert!(level_db.abs() < 0.5, "level {level_db:.2} dB");
    Ok(())
}

/// [`Drive::Inject`]: waits (15 s) for the first sample with slot 0
/// streaming, injects one WAV driver stall of `stall`, and waits (15 s) for
/// a sample taken at least 500 ms after the stall could have ended that
/// shows slot 0 streaming with a fill. Pushes those samples to `log` and
/// prints the last one uncaptured (`INJECT` line).
fn inject_and_wait(
    h: &ServerHandle,
    c: &mut Client,
    wav: &Path,
    stall: Duration,
    log: &mut Vec<TelemetrySample>,
) {
    const LIMIT: Duration = Duration::from_secs(15);
    let streaming =
        |s: &TelemetrySample| render(s).is_some_and(|r| r.state == Some(StreamState::Streaming));
    poll_samples(h, c, LIMIT, |s| streaming(&s).then_some(()))
        .expect("slot 0 streams before the injection");
    let at_ns = monotonic_ns();
    assert!(inject_wav_sink_stall(wav, stall), "no WAV sink at {wav:?}");
    let after_ns = at_ns + u64::try_from((stall + Duration::from_millis(500)).as_nanos()).unwrap();
    let outcome = poll_samples(h, c, LIMIT, |s| {
        eprintln!("{}", s.summary_line());
        let done =
            s.at_ns > after_ns && streaming(&s) && render(&s).is_some_and(|r| r.fill_ms.is_some());
        let line = s.summary_line();
        log.push(s);
        done.then_some(line)
    })
    .unwrap_or_else(|| {
        panic!("no sample streaming with a fill within {LIMIT:?} of a {stall:?} stall")
    });
    let _ = writeln!(std::io::stderr(), "INJECT {stall:?}: {outcome}");
    // The stall was applied: the driver's record has a file write of it.
    let write = wav_sink_delays(wav).map(|d| d.output.duration);
    assert!(
        write.is_some_and(|w| w >= stall),
        "the injected {stall:?} stall is not in the WAV driver record: {write:?}"
    );
}

/// Story afbe54 (R3): a WAV driver stall longer than the slot ring (1.2 s,
/// less the fill) overruns it. The counters are one streak of datagrams
/// dropped for space; the driver's record (the file write) is the evidence;
/// the attempt is a miss with cause overrun, and the protocol and shutdown
/// checks of [`tone_session`] pass.
#[test]
fn an_injected_render_stall_overruns_the_ring_and_is_a_miss() {
    let t = Instant::now();
    let Err(miss) = tone_session("inject_1500", Drive::Inject(Duration::from_millis(1500))) else {
        panic!("a 1500 ms render stall passed as clean");
    };
    let took = t.elapsed();
    let MissCause::Overrun(c) = miss.cause else {
        panic!("a miss for {}, expected an overrun", miss.cause_text());
    };
    let evidence = miss.evidence.as_deref().unwrap_or_default();
    let _ = writeln!(
        std::io::stderr(),
        "inject 1500 ms: {c:?} in {took:?}; {evidence}; {}",
        miss.record
    );
    assert!(c.overrun > 0, "{c:?}");
    assert_eq!(c.lost, c.overrun, "{c:?}");
    assert!(c.timeline_reset >= 1, "{c:?}");
    assert_eq!(
        (c.wrong_epoch, c.late, c.duplicate, c.event_overflow),
        (0, 0, 0, 0),
        "{c:?}"
    );
    assert!(evidence.contains("file write"), "{evidence}");
}

/// Story afbe54 (R3): a WAV driver stall well inside the slot ring does not
/// overrun it: every ingest counter stays 0 and the attempt passes.
#[test]
fn an_injected_render_stall_inside_the_ring_does_not_overrun() {
    let t = Instant::now();
    if let Err(miss) = tone_session("inject_300", Drive::Inject(Duration::from_millis(300))) {
        panic!(
            "a 300 ms render stall: {}; {}",
            miss.cause_text(),
            miss.record
        );
    }
    let _ = writeln!(
        std::io::stderr(),
        "inject 300 ms: clean in {:?}",
        t.elapsed()
    );
}

/// Story afbe54 (R2): an overrun streak is a miss only with a host stall,
/// and only in the shape of one streak dropped for space.
#[test]
fn ingest_overrun_needs_a_stall() {
    let stall = Some("host stall: a 2 ms monitor sleep overran by 20ms");
    let run27 = IngestCounters {
        lost: 249,
        timeline_reset: 1,
        overrun: 249,
        ..IngestCounters::default()
    };
    assert_eq!(ingest_verdict(&run27, stall), IngestVerdict::StallOverrun);
    let IngestVerdict::Fail(e) = ingest_verdict(&run27, None) else {
        panic!("an overrun without a stall is not a failure");
    };
    assert!(e.contains(&evidence_bounds(true)), "{e}");
    let zero = IngestCounters::default();
    assert_eq!(ingest_verdict(&zero, stall), IngestVerdict::Clean);
    assert_eq!(ingest_verdict(&zero, None), IngestVerdict::Clean);
    let fails = [
        IngestCounters { lost: 250, ..run27 },
        IngestCounters { lost: 248, ..run27 },
        IngestCounters {
            lost: 1,
            ..IngestCounters::default()
        },
        IngestCounters {
            timeline_reset: 1,
            ..IngestCounters::default()
        },
        IngestCounters { late: 1, ..run27 },
        IngestCounters {
            duplicate: 1,
            ..run27
        },
        IngestCounters {
            wrong_epoch: 1,
            ..run27
        },
        IngestCounters {
            event_overflow: 1,
            ..run27
        },
        IngestCounters {
            timeline_reset: 250,
            ..run27
        },
    ];
    for c in fails {
        let IngestVerdict::Fail(e) = ingest_verdict(&c, stall) else {
            panic!("{c:?} with a stall is not a failure");
        };
        assert!(e.contains(&format!("{c:?}")), "{e}");
    }
}

/// A [`GapPath`] with `n` restarts, target `t` and burst `u` (ms).
fn restarted(n: u64, t: f64, u: f64) -> GapPath {
    GapPath {
        kind: if n == 0 {
            GapKind::Uncounted
        } else {
            GapKind::Restart(n)
        },
        n,
        target_ms: t,
        burst_ms: u,
    }
}

/// Story e00bda: the gap limit grows only with a stall that the monitor or
/// the sender saw; story 7fd335: or with a restart counted across the gap,
/// by the priming to the target.
#[test]
fn tone_gap_limit_needs_a_stall() {
    let ms = Duration::from_millis;
    let none = restarted(0, 0.0, 0.0);
    let z = Duration::ZERO;
    assert_eq!(tone_gap_limit(z, z, &none), ms(80));
    assert_eq!(tone_gap_limit(z, ms(9), &none), ms(80));
    assert_eq!(tone_gap_limit(ms(9), z, &none), ms(80));
    // The failure of story e00bda: a 930 ms gap, 214 ms on the monitor.
    assert_eq!(tone_gap_limit(ms(214), ms(930), &none), ms(960));
    // R2: without a restart the target and the burst change nothing, and
    // stalls below 50 ms leave the cause at 50 ms.
    let high = restarted(0, 73.0, 50.0);
    assert_eq!(tone_gap_limit(z, z, &high), ms(80));
    assert_eq!(tone_gap_limit(ms(49), ms(49), &high), ms(80));
    assert_eq!(tone_gap_limit(ms(49), ms(49), &none), ms(80));
    assert_eq!(tone_gap_limit(ms(214), ms(930), &high), ms(960));
    for kind in [GapKind::Chain(20), GapKind::Single, GapKind::Unknown] {
        let p = GapPath { kind, ..high };
        assert_eq!(tone_gap_limit(z, z, &p), ms(80), "{kind:?}");
    }
    // One restart at the idle target: 50 + 10 + 3 + 22 + 10 + 20 ms.
    let idle = restarted(1, 22.0, 3.0);
    assert_eq!(tone_gap_limit(z, z, &idle), ms(115));
    assert_eq!(tone_gap_limit(ms(49), ms(49), &idle), ms(115));
    // Batch run 241 of be2d1b: cause 69.7 ms, one restart, target 71.7 ms,
    // burst 48.0 ms: 229.4 ms. Its 130 ms gap passes; 250 ms would fail.
    let run241 = restarted(1, 71.7, 48.0);
    let limit = tone_gap_limit(Duration::from_micros(69_700), z, &run241);
    assert_eq!(limit, Duration::from_micros(229_400));
    assert!(ms(130) <= limit && ms(250) > limit);
    // A second restart adds 50 ms of debt and one more priming.
    let two = tone_gap_limit(z, z, &restarted(2, 22.0, 3.0));
    assert_eq!(two, ms(115) + ms(50) + ms(65));
    // No sample after the gap: n = 0.
    let after_none = common::gap_path(Some(&RenderSample::default()), None);
    assert_eq!(after_none.n, 0);
    assert_eq!(tone_gap_limit(z, z, &after_none), ms(80));
}

/// Story 7fd335: the gap's kind follows the counters of its bracket.
#[test]
fn gap_kind_follows_the_counters() {
    let s = |underrun, rebuffers, restarts, t, u| RenderSample {
        underrun,
        rebuffers,
        restarts,
        target_ms: t,
        burst_ms: u,
        ..RenderSample::default()
    };
    let kind =
        |b: Option<RenderSample>, a: Option<RenderSample>| common::gap_path(b.as_ref(), a.as_ref());
    let before = s(3, 1, 2, 57.0, 33.3);
    // Restart: 2 restarts and 1 re-buffer gained; T and U the larger.
    let p = kind(Some(before), Some(s(8, 2, 4, 73.5, 30.0)));
    assert_eq!(
        p,
        GapPath {
            kind: GapKind::Restart(3),
            n: 3,
            target_ms: 73.5,
            burst_ms: 33.3
        }
    );
    // A re-buffer alone is a restart too.
    assert_eq!(
        kind(Some(before), Some(s(4, 2, 2, 57.0, 33.3))).kind,
        GapKind::Restart(1)
    );
    // Chain: 2 or more underruns, nothing else.
    assert_eq!(
        kind(Some(before), Some(s(5, 1, 2, 57.0, 33.3))).kind,
        GapKind::Chain(2)
    );
    // Single, uncounted.
    assert_eq!(
        kind(Some(before), Some(s(4, 1, 2, 57.0, 33.3))).kind,
        GapKind::Single
    );
    let same = kind(Some(before), Some(before));
    assert_eq!((same.kind, same.n), (GapKind::Uncounted, 0));
    // No sample before: from 0, and T and U from the sample after.
    let p = kind(None, Some(s(1, 0, 0, 22.5, 2.7)));
    assert_eq!(
        (p.kind, p.n, p.target_ms, p.burst_ms),
        (GapKind::Single, 0, 22.5, 2.7)
    );
    let p = kind(None, Some(s(0, 0, 1, 22.5, 2.7)));
    assert_eq!((p.kind, p.n), (GapKind::Restart(1), 1));
    // No sample after: unknown, n = 0.
    assert_eq!(kind(Some(before), None), GapPath::UNKNOWN);
    assert_eq!(kind(None, None), GapPath::UNKNOWN);
}

/// One longest gap over its limit from be2d1b's two loaded batches (story
/// 7fd335's table): the gap and the old limit (ms), the `underrun` and
/// `restarts + rebuffers` gained, `(target_ms, burst_ms)` before the gap
/// (`None`: no sample) and after it, the kind, and the new limit (ms) as
/// the table prints it.
struct Be2d1bGap {
    run: &'static str,
    gap: u64,
    old: f64,
    u: u64,
    n: u64,
    before: Option<(f64, f64)>,
    after: (f64, f64),
    kind: GapKind,
    new: f64,
}

#[rustfmt::skip]
const BE2D1B_GAPS: [Be2d1bGap; 22] = {
    use GapKind::{Chain as C, Restart as R, Single as S};
    #[allow(clippy::too_many_arguments)]
    const fn g(
        run: &'static str, gap: u64, old: f64, u: u64, n: u64,
        before: Option<(f64, f64)>, after: (f64, f64), kind: GapKind, new: f64,
    ) -> Be2d1bGap {
        Be2d1bGap { run, gap, old, u, n, before, after, kind, new }
    }
    [
        g("batch 29", 110, 80.0, 10, 0, Some((61.8, 38.0)), (66.4, 42.7), C(10), 80.0),
        g("batch 129", 110, 83.1, 13, 0, Some((22.5, 2.8)), (63.9, 40.1), C(13), 83.1),
        g("batch 207", 1650, 80.0, 0, 1, Some((58.9, 35.2)), (58.9, 35.2), R(1), 184.1),
        g("batch 207 retry", 90, 80.0, 1, 0, None, (22.5, 2.7), S, 80.0),
        g("batch 213", 90, 80.0, 3, 0, None, (22.0, 2.7), C(3), 80.0),
        g("batch 220", 90, 80.8, 2, 0, None, (22.5, 2.7), C(2), 80.8),
        g("batch 241", 130, 99.7, 0, 1, Some((71.7, 48.0)), (71.7, 48.0), R(1), 229.4),
        g("batch 261", 120, 80.0, 6, 0, None, (56.5, 32.8), C(6), 80.0),
        g("batch 271", 100, 84.5, 20, 0, Some((57.7, 33.9)), (71.1, 47.4), C(20), 84.5),
        g("reg 9", 230, 101.7, 5, 2, Some((57.0, 33.3)), (73.5, 49.8), R(2), 448.3),
        g("reg 20 retry", 90, 80.0, 1, 0, None, (22.5, 2.6), S, 80.0),
        g("reg 25", 110, 99.6, 23, 1, Some((22.5, 2.7)), (69.8, 46.1), R(1), 225.5),
        g("reg 26", 100, 88.6, 4, 0, Some((57.6, 33.8)), (57.6, 33.8), C(4), 88.6),
        g("reg 66", 130, 91.4, 0, 3, Some((73.4, 49.7)), (73.6, 49.9), R(3), 651.9),
        g("reg 129", 110, 82.4, 9, 0, Some((61.3, 37.6)), (68.3, 44.5), C(9), 82.4),
        g("reg 141", 90, 80.0, 1, 0, None, (22.5, 2.7), S, 80.0),
        g("reg 155", 100, 97.6, 11, 3, Some((63.6, 39.8)), (73.1, 49.4), R(3), 655.1),
        g("reg 184", 140, 80.0, 18, 0, Some((63.8, 40.0)), (73.4, 49.7), C(18), 80.0),
        g("reg 215", 200, 101.3, 11, 2, Some((22.5, 2.7)), (72.2, 48.5), R(2), 442.7),
        g("reg 230", 170, 114.7, 0, 1, Some((59.4, 35.7)), (72.1, 48.4), R(1), 245.2),
        g("reg 233", 90, 86.3, 1, 1, Some((66.4, 42.7)), (70.7, 46.9), R(1), 213.9),
        g("reg 247", 110, 96.6, 17, 0, Some((57.3, 33.6)), (71.5, 47.8), C(17), 96.6),
    ]
};

/// Story 7fd335: be2d1b's 22 over-limit gaps through [`common::gap_path`]
/// and [`tone_gap_limit`]. The cause is the old limit less 30 ms (all were
/// `cause + 30 ms`). Eight of the nine restarts are within the new limit
/// (the smallest margin is reg 230's); batch run 207's first attempt is over
/// it (an `OVERRUN tone` miss, which the gap check never judges); the chains
/// and the singles keep their old limit and stay over it.
#[test]
fn be2d1b_gaps_against_the_limit() {
    let mut within = Vec::new();
    for r in &BE2D1B_GAPS {
        // The counters: from 0 before, `restarts` carries `n` after.
        let sample = |(t, u): (f64, f64), underrun, restarts| RenderSample {
            underrun,
            restarts,
            target_ms: t,
            burst_ms: u,
            ..RenderSample::default()
        };
        let before = r.before.map(|b| sample(b, 0, 0));
        let after = sample(r.after, r.u, r.n);
        let path = common::gap_path(before.as_ref(), Some(&after));
        assert_eq!(path.kind, r.kind, "{}", r.run);
        let cause = Duration::from_secs_f64((r.old - 30.0) / 1e3);
        let limit = tone_gap_limit(cause, Duration::ZERO, &path);
        let limit_ms = limit.as_secs_f64() * 1e3;
        assert!(
            (limit_ms - r.new).abs() < 0.06,
            "{}: limit {limit_ms:.2} ms, the table has {} ms",
            r.run,
            r.new
        );
        let gap = Duration::from_millis(r.gap);
        match r.kind {
            GapKind::Restart(_) if r.run == "batch 207" => {
                assert!(gap > limit, "{}", r.run);
            }
            GapKind::Restart(_) => {
                assert!(gap <= limit, "{}: {gap:?} over {limit:?}", r.run);
                within.push((limit_ms - r.gap as f64, r.run));
            }
            _ => {
                assert!((limit_ms - r.old).abs() < 0.06, "{}", r.run);
                assert!(gap > limit, "{}", r.run);
            }
        }
    }
    assert_eq!(within.len(), 8);
    let (margin, run) = within
        .iter()
        .copied()
        .fold((f64::INFINITY, ""), |a, b| if b.0 < a.0 { b } else { a });
    assert_eq!(run, "reg 230");
    assert!((margin - 75.2).abs() < 0.06, "{margin}");
}

/// Stories e00bda and 326842: a sender pause of [`SENDER_STALL`] (50 ms) is
/// evidence for the retry and says so; a shorter one is not (49 ms, and the
/// 20 ms that is evidence for the monitor), and the render callback still
/// never is.
#[test]
fn host_stall_names_the_sender() {
    use lanmixer_audio::mock::{DriverDelays, WorstDelay};
    let ms = Duration::from_millis;
    assert_eq!(SENDER_STALL, ms(50));
    let paused = host_stall_or_sender(Duration::ZERO, Some(ms(50)), None, 0);
    let paused = paused.expect("a 50 ms sender pause is evidence");
    assert!(paused.contains("sender"), "{paused}");
    assert_eq!(
        paused, "sender stall: the tone sender paused for 50ms",
        "only the sender is named"
    );
    assert_eq!(
        host_stall_or_sender(Duration::ZERO, Some(ms(49)), None, 0),
        None
    );
    assert_eq!(
        host_stall_or_sender(Duration::ZERO, Some(ms(20)), None, 0),
        None
    );
    let callback = DriverDelays {
        callback: WorstDelay {
            duration: ms(2000),
            at_ns: 17_000_000_000,
        },
        ..DriverDelays::default()
    };
    assert_eq!(
        host_stall_or_sender(ms(5), Some(ms(9)), Some(callback), 0),
        None
    );
    // No sender record is the rule of `host_stall`.
    assert_eq!(
        host_stall_or_sender(ms(20), None, None, 0),
        common::host_stall(ms(20), None, 0)
    );
}

/// Stories e00bda and 326842: the shutdown bound grows only by the
/// monitor's overshoots of [`STALL`] (20 ms) or more whose sleep began
/// before the call returned, summed and capped at
/// [`common::SHUTDOWN_ALLOWANCE_CAP`] (500 ms).
#[test]
fn shutdown_limit_needs_a_stall() {
    use common::shutdown_limit;
    let ms = Duration::from_millis;
    // Each overshoot ends 2 s into the monitor's record; the call returns
    // after 3 s.
    let seen = |over: &[u64]| Overshoots {
        start: None,
        worst: over.iter().copied().map(ms).max().unwrap_or_default(),
        breaking: over.iter().map(|o| (ms(2000), ms(*o))).collect(),
        ..Overshoots::default()
    };
    let returned = ms(3000);
    let limit = |over: &[u64]| shutdown_limit(&seen(over), returned);
    assert_eq!(
        shutdown_limit(&Overshoots::default(), returned),
        Duration::from_secs(1)
    );
    assert_eq!(limit(&[]), Duration::from_secs(1));
    // The per-sleep delay of a loaded host adds nothing, however often.
    assert_eq!(limit(&[19; 500]), Duration::from_secs(1));
    assert_eq!(limit(&[10, 15, 19]), Duration::from_secs(1));
    assert_eq!(limit(&[20, 30]), ms(1050));
    assert_eq!(limit(&[20, 19, 30]), ms(1050));
    // The cap.
    assert_eq!(limit(&[300, 500]), ms(1500));
    assert_eq!(limit(&[300, 500, 900]), ms(1500));
    // A sleep that began after the call returned (the restart test's
    // monitor runs on through the second `Server::start`) adds nothing; one
    // that spans the return adds the part of its sleep before it (this one
    // began 302 ms before it ended, at 3098 ms).
    let late = Overshoots {
        start: None,
        worst: ms(300),
        breaking: vec![(ms(2000), ms(30)), (ms(3400), ms(300))],
        ..Overshoots::default()
    };
    assert_eq!(shutdown_limit(&late, returned), ms(1030));
    assert_eq!(shutdown_limit(&late, ms(3097)), ms(1030));
    assert_eq!(shutdown_limit(&late, ms(3099)), ms(1031));
    assert_eq!(shutdown_limit(&late, ms(3200)), ms(1132));
    assert_eq!(shutdown_limit(&late, ms(3400)), ms(1330));
    assert_eq!(shutdown_limit(&late, ms(5000)), ms(1330));
}

/// Story f181a5: both monitors record their start, which the shutdown
/// verdict needs.
#[test]
fn monitor_record_has_a_start() {
    let stop = AtomicBool::new(true);
    assert!(common::overshoots(&stop).start.is_some());
    assert!(MonitorWatch::start().stop().start.is_some());
}

/// Story f181a5: the verdict puts `returned` on the record's clock; a
/// record without a start is an error, never a credit for everything.
#[test]
fn shutdown_verdict_uses_the_record_clock() {
    use common::shutdown_verdict;
    let ms = Duration::from_millis;
    let s = Instant::now();
    let record = |start| Overshoots {
        start,
        worst: ms(300),
        breaking: vec![(ms(3400), ms(300))],
        ..Overshoots::default()
    };
    let with = record(Some(s));
    // The sleep began at 3098 ms, after the return at 3000 ms: no credit.
    assert!(shutdown_verdict(ms(1200), s + ms(3000), &with).is_err());
    // It began 252 ms before the return at 3350 ms: limit 1252 ms.
    let used = shutdown_verdict(ms(1200), s + ms(3350), &with);
    assert!(matches!(used, Ok(Some(_))), "{used:?}");
    // Only the 252 ms before the return is credited, not the whole 300 ms.
    let over = shutdown_verdict(ms(1260), s + ms(3350), &with);
    let err = over.expect_err("1260 ms is over the 1252 ms limit");
    assert!(err.contains("limit 1.252s"), "{err}");
    assert_eq!(shutdown_verdict(ms(900), s + ms(3350), &with), Ok(None));
    let without = record(None);
    for took in [900, 1200] {
        let verdict = shutdown_verdict(ms(took), s + ms(3350), &without);
        let err = verdict.expect_err("a record without a start is an error");
        assert!(err.contains("no start"), "{err}");
    }
}

/// Story 11a734: the opt-in `SHUTDOWN RECORD` line names the test, the
/// time of the call and the phases.
#[test]
fn shutdown_record_line_text() {
    let line = common::shutdown_record_line(
        "some_test",
        Duration::from_millis(12),
        "phases: device stop 3ms",
    );
    assert_eq!(
        line,
        "SHUTDOWN RECORD some_test: shutdown took 12ms; phases: device stop 3ms"
    );
    assert_eq!(
        common::SHUTDOWN_RECORDS_VAR,
        "LANMIXER_TEST_SHUTDOWN_RECORDS"
    );
}

/// Story 3148b6: the `REOPEN` line names the test, the outcome and every
/// step of the record, with `none` for a part not seen. Story 123304: each
/// sample's render figures, the sender's pauses, the monitor's overshoots
/// and the mean host tick, with their `none` forms.
#[test]
fn reopen_line_names_the_test_and_the_steps() {
    let ms = Duration::from_millis;
    let stop = StopDelays {
        requested_ns: 1_000_000,
        join: ms(40),
        driver_exit: ms(30),
        last_block: None,
        lock: ms(1),
        flush: ms(2),
        close: ms(4),
        driver: Default::default(),
    };
    let render = RenderSample {
        underrun: 3,
        rebuffers: 1,
        restarts: 2,
        state: Some(StreamState::Concealing),
        fill_ms: Some(4.3),
        target_ms: 20.0,
        delta_ppm: -2000.0,
        burst_ms: 17.5,
        ..RenderSample::default()
    };
    let record = ReopenRecord {
        closed: Some(ms(10)),
        stop: Some((stop, ms(60))),
        requested: Some(ms(8)),
        reopened: Some((ms(1100), 98)),
        samples: Some(vec![
            ReopenSample {
                at: ms(900),
                state: "no render part".to_owned(),
                render: None,
            },
            ReopenSample {
                at: ms(1900),
                state: "Concealing".to_owned(),
                render: Some(render),
            },
            ReopenSample {
                at: ms(2900),
                state: "Priming".to_owned(),
                render: Some(RenderSample {
                    fill_ms: None,
                    ..render
                }),
            },
        ]),
        sender: Some(Pauses {
            breaking: 3,
            stalls: 1,
            worst: Some(Duration::from_micros(21_300)),
        }),
        monitor: Some(Pauses::default()),
        worst_gap: ms(7),
    };
    let line = reopen_line("t (f.rs:1)", "Streaming again after 1.9s", &record);
    // The stop ends at 8 + 40 + 1 + 2 + 4 = 55 ms; (1100 - 55) / 98 passes.
    assert_eq!(
        line,
        format!(
            "REOPEN t (f.rs:1): Streaming again after 1.9s; closed 10ms; stop ({stop}) requested 8ms \
             seen 60ms; reopened 1.1s, service passes 98 (after the stop 1.045s); mean host tick \
             10.7 ms; poller worst gap 7ms; sender pauses 3 >= 10ms, 1 >= 20ms, worst 21.3 ms; \
             monitor 0 >= 10ms, 0 >= 20ms, worst under 10ms; samples 900ms no render part (fill \
             none, target none, burst none, trim none, underrun none, rebuffers none, restarts \
             none), 1.9s Concealing (fill 4.3 ms, target 20.0 ms, burst 17.5 ms, trim -2000.0 \
             ppm, underrun 3, rebuffers 1, restarts 2), 2.9s Priming (fill none, target 20.0 ms, \
             burst 17.5 ms, trim -2000.0 ppm, underrun 3, rebuffers 1, restarts 2)"
        )
    );
    let empty = reopen_line("t", "reopened after 3s", &ReopenRecord::default());
    assert_eq!(
        empty,
        "REOPEN t: reopened after 3s; closed none; stop none; reopened none (after the stop \
         unknown); mean host tick none; poller worst gap 0ns"
    );
    // No service pass: no mean tick.
    let idle = ReopenRecord {
        reopened: Some((ms(1100), 0)),
        ..record.clone()
    };
    assert_eq!(idle.mean_tick(), None);
    assert_eq!(
        ReopenRecord::default().missing(),
        ["closed", "stop", "reopened"]
    );
    assert!(record.missing().is_empty());
}

/// Story 123304, R1: a sample counts only when it was stamped after the
/// [`ReopenWatch`]'s reopen stamp, and none counts before the stamp is set.
#[test]
fn a_sample_after_the_reopen_stamp_counts() {
    const S: u64 = 1_000_000_000;
    let loss = 500 * S;
    let reopen = loss + 1_033_000_000;
    assert!(after_reopen(reopen + 1, reopen));
    assert!(!after_reopen(reopen, reopen));
    assert!(!after_reopen(reopen - 1, reopen));
    assert!(!after_reopen(loss + 4 * S, 0));
    assert!(!after_reopen(u64::MAX, 0));
    // Regression run 173 of be2d1b: reopened at 1.033 s; the samples at
    // 0.998 s (Priming) and 2.000 s (Streaming), each read about 5 ms after
    // its stamp. The stamp the test sees is the poller's (0 until it reads
    // the reopen). The old rule stamped the reopen at the 2.000 s sample and
    // refused it, so that run failed; this one ends at it.
    let samples = [
        (loss + 998_000_000, StreamState::Priming),
        (loss + 2_000_000_000, StreamState::Streaming),
        (loss + 3_000_000_000, StreamState::Streaming),
    ];
    let seen = |read_ns: u64| if read_ns >= reopen { reopen } else { 0 };
    let back = samples.iter().find(|(at, state)| {
        after_reopen(*at, seen(at + 5_000_000)) && *state == StreamState::Streaming
    });
    assert_eq!(back.map(|(at, _)| at - loss), Some(2_000_000_000));
}

/// 123304 triage: the bursty table counts the samples that were stamped
/// after the reopen, not those after a fixed 2 s.
#[test]
fn not_streaming_counts_only_samples_after_the_reopen() {
    let r = 1_000_000_000;
    let samples = [
        (r - 1, "Priming"),
        (r, "Priming"),
        (r + 1, "Priming"),
        (r + 2, "Streaming"),
        (r + 3, "Concealing"),
    ];
    assert_eq!(not_streaming_after_reopen(samples.iter().copied(), r), 2);
    assert_eq!(not_streaming_after_reopen(samples.iter().copied(), 0), 0);
}

/// 123304 triage: [`Pauses::since`] keeps the entries that end at the
/// window's start or later; without a window the record's exact worst.
#[test]
fn pauses_since_keeps_the_entries_from_the_window() {
    let ms = Duration::from_millis;
    let s = Duration::from_secs;
    let t0 = Instant::now();
    // `worst` is below every listed entry, so the two sources of the worst
    // cannot be confused.
    let o = Overshoots {
        start: Some(t0),
        worst: ms(7),
        breaking: vec![(s(1), ms(12)), (s(3), ms(25)), (s(5), ms(11))],
        ..Overshoots::default()
    };
    // The entry before `from` is left out.
    let p = Pauses::since(&o, Some(t0 + s(2)));
    assert_eq!((p.breaking, p.stalls, p.worst), (2, 1, Some(ms(25))));
    // An entry that ends at `from` is kept.
    let p = Pauses::since(&o, Some(t0 + s(3)));
    assert_eq!((p.breaking, p.stalls, p.worst), (2, 1, Some(ms(25))));
    // Nothing left: no worst, and the line says so.
    let p = Pauses::since(&o, Some(t0 + s(6)));
    assert_eq!((p.breaking, p.stalls, p.worst), (0, 0, None));
    assert!(p.text().ends_with("worst under 10ms"), "{}", p.text());
    // The whole record: its exact worst.
    let p = Pauses::since(&o, None);
    assert_eq!((p.breaking, p.stalls, p.worst), (3, 1, Some(ms(7))));
}

/// 123304 triage: a reopen read before the end of the stop prints a
/// negative time and no host tick.
#[test]
fn a_reopen_before_the_stop_end_prints_a_negative_time_and_no_tick() {
    let ms = Duration::from_millis;
    let stop = StopDelays {
        requested_ns: 1_000_000,
        join: ms(30),
        driver_exit: ms(20),
        last_block: None,
        lock: ms(2),
        flush: ms(3),
        close: ms(5),
        driver: Default::default(),
    };
    let mut record = ReopenRecord {
        closed: Some(ms(5)),
        stop: Some((stop, ms(40))),
        requested: Some(ms(10)),
        reopened: Some((ms(30), 5)),
        ..ReopenRecord::default()
    };
    // The stop ends at 10 + 40 = 50 ms; the reopen was read at 30 ms.
    let line = reopen_line("t", "o", &record);
    assert!(line.contains("(after the stop -20ms)"), "{line}");
    assert!(line.contains("mean host tick none"), "{line}");
    assert_eq!(record.mean_tick(), None);
    record.reopened = Some((ms(90), 4));
    let line = reopen_line("t", "o", &record);
    assert!(line.contains("(after the stop 40ms)"), "{line}");
    assert!(line.contains("mean host tick 10.0 ms"), "{line}");
}

/// Story 2ef6aa: the label is the call site's `file:line`, with the thread's
/// name before it only when it has one other than "main".
// The calls and their `line!()` must stay on one line each.
#[rustfmt::skip]
#[test]
fn test_label_names_the_call_site() {
    // The label and the `file:line` of the call, both on one line.
    let label = |name: Option<&str>| {
        let mut b = std::thread::Builder::new();
        if let Some(n) = name {
            b = b.name(n.to_owned());
        }
        let (l, line) = b
            .spawn(|| (common::test_label(), line!()))
            .unwrap()
            .join()
            .unwrap();
        (l, format!("{}:{line}", file!()))
    };
    for name in [Some("main"), None] {
        let (l, at) = label(name);
        assert_eq!(l, at, "{name:?}");
        assert!(!l.contains("main") && !l.contains('?'), "{l}");
    }
    let (l, at) = label(Some("worker_x"));
    assert_eq!(l, format!("worker_x ({at})"));
    // Through a `#[track_caller]` helper: the allowance line of
    // `shutdown_verdict` (a 1.2 s shutdown with a monitor overshoot before
    // its return) names this call, not the helper.
    let ms = Duration::from_millis;
    let s = Instant::now();
    let during = Overshoots {
        start: Some(s),
        worst: ms(300),
        breaking: vec![(ms(3400), ms(300))],
        ..Overshoots::default()
    };
    let run = move || (common::shutdown_verdict(ms(1200), s + ms(3350), &during), line!());
    let (line, call) = std::thread::Builder::new().name("t".into()).spawn(run).unwrap().join().unwrap();
    let line = line.unwrap().expect("the allowance was used");
    assert!(
        line.starts_with(&format!("t ({}:{call}): shutdown took", file!())),
        "{line}"
    );
}

/// Story f181a5: `on_clock` shifts a record's entries by how far its start
/// is after the origin.
#[test]
fn on_clock_shifts_by_the_record_start() {
    let ms = Duration::from_millis;
    let o = Instant::now();
    let record = |start: Option<Instant>, end, len| Overshoots {
        start,
        breaking: vec![(ms(end), ms(len))],
        ..Overshoots::default()
    };
    // A stalls 975..1000 ms; B 468..490 ms in its own clock, which starts
    // 500 ms later: 968..990 ms on the origin's clock, an overlap.
    let a = record(Some(o), 1000, 25);
    let b = record(Some(o + ms(500)), 490, 22);
    assert_eq!(stall_events(&a.breaking, &b.breaking), 2);
    assert_eq!(b.on_clock(o), vec![(ms(990), ms(22))]);
    assert_eq!(stall_events(&a.on_clock(o), &b.on_clock(o)), 1);
    // The converse: they overlap raw (A 475..500, B 478..500) and not
    // after the shift (B is then 978..1000).
    let a = record(Some(o), 500, 25);
    let b = record(Some(o + ms(500)), 500, 22);
    assert_eq!(stall_events(&a.breaking, &b.breaking), 1);
    assert_eq!(stall_events(&a.on_clock(o), &b.on_clock(o)), 2);
    // No start: unshifted.
    let n = record(None, 490, 22);
    assert_eq!(n.on_clock(o), n.breaking);
    // An origin after the start: no shift.
    let late = o + ms(700);
    assert_eq!(b.on_clock(late), b.breaking);
}

/// Story f181a5: the `STALLS tone` line ends with the tone test's counts;
/// story 5286d5: then the longest gap, the target, the burst, the
/// counters and the render samples that bracket the gap.
#[test]
fn stalls_line_carries_the_tone_counts() {
    let ms = Duration::from_millis;
    let monitor = Overshoots {
        worst: ms(25),
        breaking: vec![(ms(1000), ms(25))],
        ..Overshoots::default()
    };
    let base = "STALLS tone: monitor 1 >= 10ms, 1 >= 20ms, worst 25.0 ms; no WAV driver record";
    assert_eq!(
        common::stalls_line("tone", &monitor, None, None, None),
        base
    );
    // Story 5286d5: the run 189 shape, no sample before the gap.
    let after = GapSample {
        render: RenderSample {
            underrun: 1,
            state: Some(StreamState::Streaming),
            fill_ms: Some(22.23),
            target_ms: 34.42,
            burst_ms: 10.67,
            delta_ppm: -2000.0,
            setpoint_ms: 24.46,
            ..RenderSample::default()
        },
        offset_s: 0.43,
        post_tone: false,
    };
    let counts = ToneCounts {
        events: 2,
        gaps: 3,
        breaks: 1,
        longest: (90, 1230),
        limit: Duration::from_micros(80_260),
        target: Some((22.04, 43.6, 19.87)),
        counters: (7, 0, 1),
        bracket: Some((None, Some(after), Duration::from_micros(12_460))),
    };
    let head = format!(
        "{base}; 2 stall events, 3 gaps, 1 breaks; longest gap 90 ms at 1230 ms (limit 80.3 \
         ms); target 22.0..43.6 ms, burst 19.9 ms; underrun 7, rebuffers 0, restarts 1"
    );
    let after_text = "[+0.4 s, Streaming, target 34.4 ms, burst 10.7 ms, fill 22.2 ms, delta \
                      -2000.0 ppm, setpoint 24.5 ms, underrun 1, rebuffers 0, restarts 0]";
    // Story 7fd335: the gap's kind, n, T and U follow the bracket.
    assert_eq!(
        common::stalls_line("tone", &monitor, None, None, Some(counts)),
        format!(
            "{head}; before the gap none, after it {after_text} (mapping error 12.5 ms); gap \
             kind single, n 0, T 34.4 ms, U 10.7 ms"
        )
    );
    // Both samples: one with the gate off and no fill, and the sample read
    // after the tone.
    let before = GapSample {
        render: RenderSample {
            state: None,
            fill_ms: None,
            ..after.render
        },
        offset_s: -1.24,
        post_tone: false,
    };
    let post = GapSample {
        render: RenderSample {
            state: Some(StreamState::Stalled),
            fill_ms: Some(1003.0),
            ..after.render
        },
        offset_s: 0.96,
        post_tone: true,
    };
    let both = ToneCounts {
        bracket: Some((Some(before), Some(post), ms(11))),
        ..counts
    };
    assert_eq!(
        common::stalls_line("tone", &monitor, None, None, Some(both)),
        format!(
            "{head}; before the gap [-1.2 s, gate off, target 34.4 ms, burst 10.7 ms, fill none, \
             delta -2000.0 ppm, setpoint 24.5 ms, underrun 1, rebuffers 0, restarts 0], after it \
             [+1.0 s, after the tone, Stalled, target 34.4 ms, burst 10.7 ms, fill 1003.0 ms, \
             delta -2000.0 ppm, setpoint 24.5 ms, underrun 1, rebuffers 0, restarts 0] (mapping \
             error 11.0 ms); gap kind uncounted, n 0, T 34.4 ms, U 10.7 ms"
        )
    );
    // A restart across the gap: the kind with n, and the larger T and U.
    let restart = GapSample {
        render: RenderSample {
            underrun: 6,
            restarts: 2,
            target_ms: 71.7,
            burst_ms: 48.0,
            ..post.render
        },
        ..post
    };
    let with_restart = ToneCounts {
        bracket: Some((Some(before), Some(restart), ms(11))),
        ..counts
    };
    let line = common::stalls_line("tone", &monitor, None, None, Some(with_restart));
    assert!(
        line.ends_with("(mapping error 11.0 ms); gap kind restart (2), n 2, T 71.7 ms, U 48.0 ms"),
        "{line}"
    );
    // A chain of underruns.
    let chain = GapSample {
        render: RenderSample {
            underrun: 4,
            ..post.render
        },
        ..post
    };
    let with_chain = ToneCounts {
        bracket: Some((Some(before), Some(chain), ms(11))),
        ..counts
    };
    let line = common::stalls_line("tone", &monitor, None, None, Some(with_chain));
    assert!(
        line.ends_with("; gap kind chain (3 underruns), n 0, T 34.4 ms, U 10.7 ms"),
        "{line}"
    );
    // A gap without the stop record.
    let unmapped = ToneCounts {
        bracket: None,
        ..counts
    };
    assert_eq!(
        common::stalls_line("tone", &monitor, None, None, Some(unmapped)),
        format!("{head}; no bracket (no stop record); gap kind unknown, n 0, T 0.0 ms, U 0.0 ms")
    );
    // No gap, and a log without a render part: no bracket.
    let none = ToneCounts {
        gaps: 0,
        longest: (0, 0),
        limit: ms(80),
        target: None,
        ..counts
    };
    assert_eq!(
        common::stalls_line("tone", &monitor, None, None, Some(none)),
        format!(
            "{base}; 2 stall events, 0 gaps, 1 breaks; longest gap 0 ms (limit 80.0 ms); no \
             render samples; underrun 7, rebuffers 0, restarts 1"
        )
    );
}

/// Story 326842: the gap count allows one gap per distinct stall event of
/// [`STALL`] (20 ms) or more of the monitor or the sender; overlapping ones
/// are one event.
#[test]
fn stall_events_count_overlaps_once() {
    let ms = Duration::from_millis;
    // (end, length) in ms.
    let list = |v: &[(u64, u64)]| -> Vec<(Duration, Duration)> {
        v.iter().map(|(end, len)| (ms(*end), ms(*len))).collect()
    };
    assert_eq!(stall_events(&[], &[]), 0);
    // The per-sleep delay of a loaded host is not an event.
    let short = list(&[(100, 19), (200, 10), (300, 15)]);
    assert_eq!(stall_events(&short, &short), 0);
    // A monitor overshoot and a sender pause that overlap: one event.
    let monitor = list(&[(1000, 25)]);
    let sender = list(&[(1010, 22)]);
    assert_eq!(stall_events(&monitor, &sender), 1);
    assert_eq!(stall_events(&sender, &monitor), 1);
    // Two that do not overlap: two events.
    let sender = list(&[(2000, 22)]);
    assert_eq!(stall_events(&monitor, &sender), 2);
    // Within one record too, and 19 ms entries still do not count.
    let both = list(&[(1000, 25), (1500, 19), (2000, 22)]);
    assert_eq!(stall_events(&both, &[]), 2);
    // A chain of overlaps is one event, though its ends do not overlap.
    let chain = list(&[(1000, 25), (1060, 45)]);
    assert_eq!(stall_events(&chain, &list(&[(1020, 30)])), 1);
}

/// Story d2a788: the monitor's mean period is the mean length of its
/// sleeps, and a record without sleeps has none.
#[test]
fn monitor_mean_period_is_the_mean_sleep() {
    let us = Duration::from_micros;
    let ms = Duration::from_millis;
    // The monitor's mean period is the mean sleep length.
    let o = Overshoots {
        sleeps: 4,
        slept: ms(70),
        ..Overshoots::default()
    };
    assert_eq!(o.mean_period(), Some(us(17_500)));
    assert_eq!(Overshoots::default().mean_period(), None);
}

/// Story 5fdf58: the retry's `::warning` annotation is written only under
/// GitHub Actions.
#[test]
fn retry_warning_only_under_github_actions() {
    assert_eq!(
        retry_warning("t", "why", true),
        Some("::warning title=t::why".to_owned())
    );
    assert_eq!(retry_warning("t", "why", false), None);
}

#[test]
fn malformed_and_unknown_session_datagrams_are_counted() {
    let (h, _) = start("drops", 2);
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    udp.send_to(&[0u8; 40], h.audio_addr()).unwrap();
    let header = Header {
        flags: 0,
        client_id: 1,
        channels: 1,
        session_id: 99,
        seq: 0,
        frame_index: 0,
        frame_count: 4,
        stream_epoch: 0,
    };
    let mut buf = [0u8; 64];
    let n = encode(&header, &[0.0; 4], &mut buf).unwrap();
    udp.send_to(&buf[..n], h.audio_addr()).unwrap();
    let s = wait_for(Duration::from_secs(3), || {
        h.telemetry()
            .filter(|s| s.global.malformed >= 1 && s.global.unknown_session >= 1)
    });
    let s = s.expect("drops counted");
    assert_eq!((s.global.malformed, s.global.unknown_session), (1, 1));
    assert_eq!(s.slots.len(), 2);
    assert!(s.slots.iter().all(|(_, t)| t.slot_state == SlotState::Free));
    stop_server(h);
}

/// The design value of the wake interval, a constant of this file and not
/// the server's `WAKE_INTERVAL` (story 498115): a check that imports the
/// server's constant cannot notice it changing.
const WAKE_DESIGN: Duration = Duration::from_millis(5);

/// The wake thread keeps an idle loop passing, and its stall poll running,
/// at least every [`IDLE_PERIOD`] (20 ms) on average over 1 s, without
/// spinning; no wake is counted.
///
/// The 2 ms monitor runs over the same window, and every run writes one
/// uncaptured `IDLE` line with the periods, the monitor's sleep count, mean
/// period and worst overshoot, and the limit (story d2a788). The monitor
/// feeds no limit: the wake thread runs at normal priority, like the
/// monitor, but on an all-core-loaded host the loop period exceeded the
/// monitor's mean period by up to 13 ms while the monitor ran on time, so
/// the monitor is not evidence of what slows the loop.
///
/// The wake thread is measured (story 498115): after the limit the line
/// gives, over the same window, the wakes sent and the send failures, the
/// wake thread's sleeps, their mean, the sleeps late by [`WAKE_DESIGN`] or
/// more, and the time outside the sleep; the worst overshoot and the worst
/// time outside are since the thread started. Wakes sent about equal to
/// the passes with a long mean sleep means the wakes left late; many more
/// wakes than passes means the receives returned late. The asserts on this
/// record hold on any host (a sleep never returns early, and one wake
/// follows each sleep); none of them is a timing limit.
#[track_caller]
fn check_idle_loop(h: ServerHandle) {
    std::thread::sleep(Duration::from_millis(100));
    let watch = MonitorWatch::start();
    let (s0, t0) = (h.stats(), Instant::now());
    std::thread::sleep(Duration::from_secs(1));
    let (s1, dt) = (h.stats(), t0.elapsed());
    let monitor = watch.stop();
    let passes = s1.network_passes - s0.network_passes;
    let polls = s1.network_polls - s0.network_polls;
    assert!(passes > 0 && polls > 0, "{passes} passes, {polls} polls");
    assert!(monitor.sleeps > 0, "the 2 ms monitor measured no sleep");
    let (w0, w1) = (s0.wake_timer, s1.wake_timer);
    let sent = s1.wakes_sent - s0.wakes_sent;
    let failed = s1.wake_send_failures - s0.wake_send_failures;
    let sleeps = w1.sleeps - w0.sleeps;
    assert!(
        sleeps > 0,
        "the wake thread completed no sleep: {w0:?}, {w1:?}"
    );
    let slept = w1.slept - w0.slept;
    let mean_sleep = slept / u32::try_from(sleeps).expect("sleeps in 1 s");
    let ms = |n: u64| dt.as_secs_f64() * 1000.0 / n as f64;
    let ms_of = |d: Duration| d.as_secs_f64() * 1e3;
    let mean = monitor.mean_period().unwrap_or_default();
    let limit_ms = IDLE_PERIOD.as_secs_f64() * 1e3;
    let test = common::test_label();
    let line = format!(
        "IDLE {test}: {passes} passes, {:.2} ms each; {polls} polls, {:.2} ms each; monitor {} \
         sleeps, mean period {:.2} ms, worst overshoot {:.2} ms; limit {limit_ms:.2} ms; \
         wakes {sent} sent, {failed} send failures; wake {sleeps} sleeps, mean sleep {:.2} ms, \
         {} late by {} ms or more, worst overshoot {:.2} ms since start; outside the sleep \
         {:.2} ms, worst {:.2} ms since start",
        ms(passes),
        ms(polls),
        monitor.sleeps,
        ms_of(mean),
        ms_of(monitor.worst),
        ms_of(mean_sleep),
        w1.late - w0.late,
        WAKE_DESIGN.as_millis(),
        ms_of(w1.worst_overshoot),
        ms_of(w1.outside - w0.outside),
        ms_of(w1.worst_outside),
    );
    // Not captured by libtest, so it shows in a passing run.
    let _ = writeln!(std::io::stderr(), "{line}");
    // A sleep never returns early, and each sleep is followed by one wake
    // (the two reads are not one snapshot, hence the 2).
    assert!(
        mean_sleep >= WAKE_DESIGN,
        "the wake thread's mean sleep is under {WAKE_DESIGN:?}; {line}"
    );
    assert!(
        (sent + failed).abs_diff(sleeps) <= 2,
        "wakes sent plus failures differ from the wake sleeps by more than 2; {line}"
    );
    let stalls = match monitor.text() {
        t if t.is_empty() => "no STALL".to_owned(),
        t => t,
    };
    assert!(
        ms(passes) <= limit_ms,
        "idle period {:.2} ms above the limit; {line}; {stalls}",
        ms(passes)
    );
    assert!(
        ms(polls) <= limit_ms,
        "idle poll period {:.2} ms above the limit; {line}; {stalls}",
        ms(polls)
    );
    // One pass per wake, and a wake is at least 5 ms after the last.
    assert!(ms(passes) >= 4.0, "the idle loop spins: {passes} passes");

    let at = wait_for(Duration::from_secs(3), || h.telemetry().map(|s| s.at_ns));
    let later = wait_for(Duration::from_secs(3), || {
        h.telemetry().filter(|s| Some(s.at_ns) > at)
    });
    let g = later.expect("a later 1 Hz sample").global;
    assert_eq!((g.malformed, g.unknown_session), (0, 0));
    assert_eq!(h.stats().recv_io_pending, 0);
    assert_eq!(h.stats().wake_send_failures, 0);
    stop_server(h);
}

#[test]
fn idle_network_loop_period_is_bounded() {
    check_idle_loop(start("idle", 1).0);
}

/// Bound to every interface, the wakes go through loopback. (Not on
/// Windows, whose firewall may ask about a wildcard bind.)
#[cfg(not(windows))]
#[test]
fn idle_network_loop_period_is_bounded_on_0_0_0_0() {
    let mut cfg = config(&scratch("idle_any").join("out.wav"), 1);
    cfg.network.bind_ip = Ipv4Addr::UNSPECIFIED;
    check_idle_loop(Server::start(&cfg).expect("server starts"));
}

/// No source of this crate sets a receive timeout (tests outside `src` may,
/// on their own sockets): on Windows an expiring
/// `SO_RCVTIMEO` can lose data (error 997, story eaf952).
#[test]
fn no_runtime_socket_has_a_receive_timeout() {
    fn scan(dir: &Path, seen: &mut usize) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                scan(&p, seen);
            } else if p.extension().is_some_and(|x| x == "rs") {
                *seen += 1;
                let src = std::fs::read_to_string(&p).unwrap();
                assert!(!src.contains("set_read_timeout"), "{}", p.display());
            }
        }
    }
    let mut seen = 0;
    scan(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut seen,
    );
    assert!(seen > 10, "{seen} files scanned");
}

/// Device loss: no device, 10 ms service passes, reopen after about 1 s.
/// The `REOPEN` line (story 3148b6, [`common::reopen_line`]) is in every
/// limit's message.
#[test]
fn device_loss_runs_service_passes_and_reopens_after_1_s() {
    const LIMIT: Duration = Duration::from_millis(2500);
    let (h, wav) = start("loss", 1);
    assert_eq!(h.stats().device_opens, 1);
    let (closed, reopened, took, record) = std::thread::scope(|s| {
        let watch = ReopenWatch::start(s, &h, &wav);
        let (t, t_ns) = (Instant::now(), monotonic_ns());
        h.report_device_lost();
        let closed = wait_for(Duration::from_millis(500), || {
            h.device_rate().is_none().then_some(())
        });
        let reopened = wait_for(Duration::from_secs(3), || h.device_rate());
        let took = t.elapsed();
        (closed, reopened, took, watch.finish(t, t_ns))
    });
    let line = reopen_line(&test_label(), &format!("reopened after {took:?}"), &record);
    print_reopen(&line, took, LIMIT);
    assert!(closed.is_some(), "not closed; {line}");
    let reopened = reopened.unwrap_or_else(|| panic!("not reopened; {line}"));
    assert_eq!(reopened, FS);
    assert!(
        took >= Duration::from_millis(900) && took < LIMIT,
        "reopen after {took:?}; {line}"
    );
    let st = h.stats();
    assert_eq!(st.device_opens, 2);
    // About 100 passes in 1 s at 10 ms (sleep granularity allows fewer).
    assert!(
        st.service_passes >= 30,
        "{} service passes",
        st.service_passes
    );
    assert_complete(&record, &line);
    stop_server(h);
}

/// Story 3148b6: fails naming each part missing from the record.
#[track_caller]
fn assert_complete(record: &ReopenRecord, line: &str) {
    let missing = record.missing();
    assert!(missing.is_empty(), "record lacks {missing:?}; {line}");
}

/// 06af49: a streaming session survives a device loss and the reopen. The
/// same session (client id and generation, no goodbye) is Streaming again
/// within 5 s of the loss, in a sample produced after the reopen (story
/// 123304: after the reopen stamp of the [`ReopenWatch`]).
#[test]
fn a_session_survives_device_loss_and_reopen() {
    const LIMIT: Duration = Duration::from_secs(5);
    let (h, wav) = start("loss_session", 1);
    let (mut c, w) = admitted(h.control_addr(), UUID_A, "loss-c");
    let run = device_loss_session(&h, &wav, &mut c, &w, None, LIMIT, false);
    let (generation, after, line) = (run.generation, run.after, &run.line);
    assert_eq!(
        run.back,
        Some(generation),
        "not Streaming again after {after:?}; {line}"
    );
    eprintln!("generation {generation} Streaming again {after:?} after the loss");
    assert!(after < LIMIT, "{after:?}; {line}");
    let st = h.stats();
    assert_eq!(st.device_opens, 2);
    assert!(st.service_passes > 0);
    // No goodbye reached the client: only pongs are waiting.
    c.stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    while let Some(m) = c.recv() {
        assert!(
            !matches!(m, ControlMessage::Goodbye(_)),
            "the session was ended: {m:?}"
        );
    }
    c.stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    goodbye(c, &w);
    assert_complete(&run.record, line);
    stop_server(h);
}

/// What [`device_loss_session`] saw.
struct LossRun {
    /// The session's generation while Streaming before the loss.
    generation: u32,
    /// The generation of the first Streaming sample produced after the
    /// reopen ([`after_reopen`]), if one came within the limit.
    back: Option<u32>,
    /// When that sample was read, from the `report_device_lost()` call.
    back_after: Option<Duration>,
    /// When the polling ended, from the call: at `back_after` when the run
    /// stops at the first Streaming sample, else at the limit.
    after: Duration,
    /// The record with the samples, the sender's pauses and the monitor.
    record: ReopenRecord,
    /// Its `REOPEN` line.
    line: String,
    /// The slot's render part in the last sample before the loss.
    before: Option<RenderSample>,
    /// The `at_ns` and render part of each sample of `record.samples`.
    stamped: Vec<(u64, Option<RenderSample>)>,
    /// The reopen stamp ([`ReopenWatch::reopen_ns`]) when the polling ended.
    reopen_ns: u64,
}

/// The sequence of [`a_session_survives_device_loss_and_reopen`] (story
/// 123304): sends the tone (with the network hold `hold` of
/// [`send_tone_with`]) for the admitted session `w`, waits until it is
/// Streaming, starts the 2 ms monitor and the [`ReopenWatch`], reports the
/// device lost and polls the samples for `limit`: until the first Streaming
/// sample produced after the reopen, or (with `whole`) for all of `limit`.
/// Builds and prints the `REOPEN` line ([`print_reopen`]).
#[track_caller]
fn device_loss_session(
    h: &ServerHandle,
    wav: &Path,
    c: &mut Client,
    w: &ServerWelcome,
    hold: Option<(Duration, Duration)>,
    limit: Duration,
    whole: bool,
) -> LossRun {
    let label = test_label();
    let to = h.audio_addr();
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let id = w.client_id;
    let done = AtomicBool::new(false);
    std::thread::scope(|s| {
        let sender = s.spawn(|| send_tone_with(&udp, to, w, &done, hold, || ()));
        let end = SetOnDrop(&done);
        let streaming = |s: &TelemetrySample| {
            let t = s.slot(id)?;
            (t.render?.state == Some(StreamState::Streaming)).then_some(t.generation)
        };
        let mut before = None;
        let generation = poll_samples(h, c, Duration::from_secs(10), |s| {
            before = s.slot(id).and_then(|t| t.render);
            streaming(&s)
        })
        .expect("streaming before the loss");
        let monitor = MonitorWatch::start();
        let watch = ReopenWatch::start(s, h, wav);
        let t = Instant::now();
        let t_ns = monotonic_ns();
        h.report_device_lost();
        let (mut samples, mut stamped) = (Vec::new(), Vec::new());
        let (mut back, mut back_after) = (None, None);
        poll_samples(h, c, limit, |s| {
            let reopen_ns = watch.reopen_ns();
            let render = s.slot(id).and_then(|t| t.render);
            if s.at_ns > t_ns {
                samples.push(ReopenSample {
                    at: t.elapsed(),
                    state: render_state(&s, id),
                    render,
                });
                stamped.push((s.at_ns, render));
            }
            if back.is_none()
                && let Some(g) = after_reopen(s.at_ns, reopen_ns)
                    .then(|| streaming(&s))
                    .flatten()
            {
                back = Some(g);
                back_after = Some(t.elapsed());
            }
            back.filter(|_| !whole)
        });
        let after = t.elapsed();
        let reopen_ns = watch.reopen_ns();
        let base = watch.finish(t, t_ns);
        drop(end);
        let sent = sender.join().unwrap();
        let monitor = monitor.stop();
        let record = ReopenRecord {
            samples: Some(samples),
            sender: Some(Pauses::since(&sent.pauses, Some(t))),
            monitor: Some(Pauses::since(&monitor, None)),
            ..base
        };
        let shown = if whole {
            back_after.unwrap_or(after)
        } else {
            after
        };
        let not = if back.is_some() { "" } else { "not " };
        let outcome = format!("{not}Streaming again after {shown:?}");
        let line = reopen_line(&label, &outcome, &record);
        print_reopen(&line, shown, limit);
        LossRun {
            generation,
            back,
            back_after,
            after,
            record,
            line,
            before,
            stamped,
            reopen_ns,
        }
    })
}

/// Story 123304, R3: the session test's sequence on an idle host with a
/// bursty sender, to see whether the sender alone gives Concealing in
/// consecutive samples after a reopen. Three cases of the tone sender's
/// network hold (none; 15 ms every 17 ms, the loaded sender's cadence; 40 ms
/// every 100 ms), five runs each, the device lost once the session is
/// Streaming and the samples polled for the session test's 5 s. Prints each
/// `REOPEN` line and a table: the time from the loss to the first Streaming
/// sample after the reopen, the samples stamped after the reopen that are not
/// Streaming, `underrun` and `restarts` before the loss and at the end, and
/// the largest `|delta_ppm|` after the reopen. It asserts only that each
/// record is complete. Run it alone on an idle host:
/// `cargo test -p lanmixer --test server_runtime -- --ignored --nocapture
/// manual_device_loss_with_a_bursty_sender`.
#[test]
#[ignore = "manual: run alone on an idle host (story 123304)"]
fn manual_device_loss_with_a_bursty_sender() {
    const LIMIT: Duration = Duration::from_secs(5);
    const RUNS: usize = 5;
    let ms = Duration::from_millis;
    let cases: [(&str, Option<(Duration, Duration)>); 3] = [
        ("no hold", None),
        ("15 ms every 17 ms", Some((ms(17), ms(15)))),
        ("40 ms every 100 ms", Some((ms(100), ms(40)))),
    ];
    let mut rows = Vec::new();
    let mut incomplete = Vec::new();
    for (case, hold) in cases {
        for n in 1..=RUNS {
            let (h, wav) = start("loss_bursty", 1);
            let (mut c, w) = admitted(h.control_addr(), UUID_A, "loss-bursty");
            let run = device_loss_session(&h, &wav, &mut c, &w, hold, LIMIT, true);
            eprintln!("{case} run {n}: {}", run.line);
            rows.push(format!("{case:<19} {n:>3}  {}", bursty_row(&run)));
            let missing = run.record.missing();
            if !missing.is_empty() {
                incomplete.push(format!("{case} run {n} lacks {missing:?}"));
            }
            goodbye(c, &w);
            stop_server(h);
        }
    }
    eprintln!(
        "BURSTY case                run  back after loss  not Streaming after the reopen  \
         underrun  restarts  max |delta_ppm|"
    );
    for r in &rows {
        eprintln!("BURSTY {r}");
    }
    assert!(incomplete.is_empty(), "{incomplete:?}");
}

/// One row of [`manual_device_loss_with_a_bursty_sender`]'s table.
fn bursty_row(run: &LossRun) -> String {
    let back = run
        .back_after
        .map_or("none".to_owned(), |d| format!("{:.3} s", d.as_secs_f64()));
    let samples = run.record.samples.as_deref().unwrap_or_default();
    // `stamped` and `samples` are index-parallel (`run_loss` pushes both).
    let not_streaming = not_streaming_after_reopen(
        run.stamped
            .iter()
            .zip(samples)
            .map(|((at, _), x)| (*at, x.state.as_str())),
        run.reopen_ns,
    );
    let last = run.stamped.iter().rev().find_map(|(_, r)| *r);
    let counter = |f: fn(&RenderSample) -> u64| {
        let v = |r: Option<RenderSample>| r.map_or("none".to_owned(), |r| f(&r).to_string());
        format!("{}->{}", v(run.before), v(last))
    };
    let trim = run
        .stamped
        .iter()
        .filter(|(at, _)| after_reopen(*at, run.reopen_ns))
        .filter_map(|(_, r)| r.map(|r| r.delta_ppm.abs()))
        .reduce(f64::max)
        .map_or("none".to_owned(), |d| format!("{d:.0}"));
    format!(
        "{back:>15}  {not_streaming:>30}  {:>8}  {:>8}  {trim:>15}",
        counter(|r| r.underrun),
        counter(|r| r.restarts)
    )
}

/// e89c32 R3: a streaming session follows a change of the default
/// endpoint. The test's [`DeviceSignal`] stands in for the device watch
/// (`output_device = "default"`); the WAV sink's ID is its path, so
/// "another default" makes the host leave it and open it again, once. The
/// same session (client id and generation, no goodbye) is Streaming again
/// within 5 s, in a sample read after the reopen.
#[test]
fn a_session_follows_a_default_change() {
    const LIMIT: Duration = Duration::from_secs(5);
    let wav = scratch("default_change").join("out.wav");
    let signal = Arc::new(DeviceSignal::new());
    let h = Server::start_with_device_signal(&config(&wav, 1), Arc::clone(&signal))
        .expect("server starts");
    assert_eq!(h.stats().device_watch, DeviceWatchState::Injected);
    let to = h.audio_addr();
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let (mut c, w) = admitted(h.control_addr(), UUID_A, "default-c");
    let id = w.client_id;
    let done = AtomicBool::new(false);
    let (generation, after, record, line) = std::thread::scope(|s| {
        let sender = s.spawn(|| send_tone(&udp, to, &w, &done));
        let end = SetOnDrop(&done);
        let streaming = |s: &TelemetrySample| {
            let t = s.slot(id)?;
            (t.render?.state == Some(StreamState::Streaming)).then_some(t.generation)
        };
        let generation = poll_samples(&h, &mut c, Duration::from_secs(10), |s| streaming(&s))
            .expect("streaming before the change");
        let watch = ReopenWatch::start(s, &h, &wav);
        let t = Instant::now();
        let t_ns = monotonic_ns();
        signal.notify(Some("another-endpoint".to_owned()));
        let mut samples = Vec::new();
        let back = poll_samples(&h, &mut c, LIMIT, |s| {
            if s.at_ns > t_ns {
                samples.push(ReopenSample {
                    at: t.elapsed(),
                    state: render_state(&s, id),
                    render: s.slot(id).and_then(|t| t.render),
                });
            }
            // The reopen stamp from the poller (story 123304).
            after_reopen(s.at_ns, watch.reopen_ns())
                .then(|| streaming(&s))
                .flatten()
        });
        let after = t.elapsed();
        let record = ReopenRecord {
            samples: Some(samples),
            ..watch.finish(t, t_ns)
        };
        drop(end);
        sender.join().unwrap();
        let not = if back.is_some() { "" } else { "not " };
        let outcome = format!("{not}Streaming again after {after:?}");
        let line = reopen_line(&test_label(), &outcome, &record);
        print_reopen(&line, after, LIMIT);
        assert_eq!(
            back,
            Some(generation),
            "not Streaming again after {after:?}; {line}"
        );
        (generation, after, record, line)
    });
    eprintln!("generation {generation} Streaming again {after:?} after the default change");
    assert!(after < LIMIT, "{after:?}; {line}");
    let st = h.stats();
    assert_eq!(st.device_opens, 2, "{st:?}");
    assert_eq!(st.last_reopen_trigger, Some(ReopenTrigger::Default));
    // No goodbye reached the client: only pongs are waiting.
    c.stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    while let Some(m) = c.recv() {
        assert!(
            !matches!(m, ControlMessage::Goodbye(_)),
            "the session was ended: {m:?}"
        );
    }
    c.stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    goodbye(c, &w);
    // The reopen follows within a host tick, faster than the watch's 5 ms
    // poll can see the closed device or the lost sink's stop record.
    assert!(record.reopened.is_some(), "not reopened; {line}");
    assert!(st.service_passes >= 1, "no pass without a device: {st:?}");
    // The open did not land on the reported default: it is not left again.
    assert_eq!(h.stats().device_opens, 2);
    stop_server(h);
}

/// The slot's render state in `s` for the `REOPEN` line's samples.
fn render_state(s: &TelemetrySample, id: u16) -> String {
    match s.slot(id).map(|t| t.render) {
        None => "no slot".to_owned(),
        Some(None) => "no render part".to_owned(),
        Some(Some(r)) => r.state.map_or("no state".to_owned(), |x| format!("{x:?}")),
    }
}

/// Datagrams over the 1500 B receive buffer count as `malformed` (§4.B.3)
/// and do not slow the loop (Windows reports them as `WSAEMSGSIZE`).
#[test]
fn oversized_datagrams_count_malformed_without_stalling() {
    let (h, _) = start("oversize", 1);
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    udp.send_to(&[0u8; 2000], h.audio_addr()).unwrap();
    let one = wait_for(Duration::from_secs(3), || {
        h.telemetry().filter(|s| s.global.malformed >= 1)
    });
    assert_eq!(one.expect("counted").global.malformed, 1);

    // A burst: every one is counted, promptly.
    // Small enough for a capped Linux receive buffer (rmem_max).
    const N: u64 = 40;
    let t = Instant::now();
    for _ in 0..N {
        udp.send_to(&[0u8; 2000], h.audio_addr()).unwrap();
    }
    let s = wait_for(Duration::from_secs(3), || {
        h.telemetry().filter(|s| s.global.malformed > N)
    });
    let took = t.elapsed();
    assert_eq!(s.expect("burst counted").global.malformed, 1 + N);
    eprintln!("{N} oversized datagrams counted by the next 1 Hz sample ({took:?})");
    stop_server(h);
}

/// Counting an oversized datagram costs the loop no sleep: a loop that naps
/// 1 ms for each makes at most one pass per ms, plus one per wake.
#[test]
fn oversized_datagrams_do_not_throttle_the_loop() {
    let (h, _) = start("throttle", 1);
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let (p0, t) = (h.stats().network_passes, Instant::now());
    loop {
        for _ in 0..200 {
            udp.send_to(&[0u8; 2000], h.audio_addr()).unwrap();
        }
        std::thread::sleep(Duration::from_millis(1));
        let passes = u128::from(h.stats().network_passes - p0);
        let ms = t.elapsed().as_millis();
        // Once is proof, so a busy host only delays it.
        if passes >= 2 * ms + 100 {
            eprintln!("{passes} passes in {ms} ms");
            break;
        }
        assert!(ms < 10_000, "only {passes} passes in {ms} ms");
    }
    stop_server(h);
}

/// A client that floods pings and never reads its pongs fills the out-buffer
/// and is closed at once (not after the 2 s send deadline); its slot frees.
#[test]
fn a_non_reading_ping_flooder_is_closed_and_its_slot_freed() {
    let (h, _) = start("flood", 1);
    let mut c = Client::connect(h.control_addr());
    c.hello(UUID_A, "flooder");
    let w = c.welcome().expect("welcome");
    let mut batch = Vec::new();
    for seq in 0..200u32 {
        let ping = ControlMessage::Ping(Ping {
            seq,
            client_monotonic_us: u64::from(seq),
            last_rtt_us: None,
        });
        batch.extend_from_slice(&encode_frame(&ping).unwrap());
    }
    c.stream
        .set_write_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let t = Instant::now();
    let mut sent = 0usize;
    let closed_after = loop {
        match c.stream.write(&batch) {
            Ok(n) => sent += n,
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => break t.elapsed(),
        }
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "never closed ({sent} B sent)"
        );
    };
    eprintln!("flooder closed after {sent} B in {closed_after:?}");
    // On Windows the kernel buffers are small, so a close before the 2 s send
    // deadline shows the overflow closed it. Linux buffers several MB first.
    if cfg!(windows) {
        assert!(
            closed_after < Duration::from_millis(1500),
            "closed after {closed_after:?}"
        );
    }
    let (_c2, w2) = admitted(h.control_addr(), UUID_B, "after-flood");
    assert_eq!(w2.client_id, w.client_id);
    stop_server(h);
}

/// A peer that keeps the connection open (and keeps sending) after its
/// goodbye is dropped about 1 s after the close starts.
#[test]
fn a_peer_that_never_closes_after_goodbye_is_dropped_in_about_1_s() {
    let (h, _) = start("linger", 1);
    let mut c = Client::connect(h.control_addr());
    c.hello(UUID_A, "linger");
    let w = c.welcome().expect("welcome");
    c.send(&ControlMessage::Goodbye(Goodbye {
        reason: GoodbyeReason::Shutdown,
        session_id: Some(w.session_id),
        message: None,
    }));
    let t = Instant::now();
    // The server half-closes at once (EOF here) but drains until we close.
    assert_eq!(c.recv(), None);
    let ping = encode_frame(&ControlMessage::Ping(Ping {
        seq: 0,
        client_monotonic_us: 0,
        last_rtt_us: None,
    }))
    .unwrap();
    let dropped_after = loop {
        if c.stream.write_all(&ping).is_err() {
            break t.elapsed();
        }
        assert!(t.elapsed() < Duration::from_secs(4), "never dropped");
        std::thread::sleep(Duration::from_millis(20));
    };
    eprintln!("lingering peer dropped after {dropped_after:?}");
    assert!(
        dropped_after >= Duration::from_millis(900) && dropped_after < Duration::from_millis(2000),
        "dropped after {dropped_after:?}"
    );
    stop_server(h);
}

// ------------------------------------------------------------ burst memory

/// The first sample with slot 0 at `generation` in Streaming, its render
/// part; pings keep the session alive.
fn first_streaming(h: &ServerHandle, c: &mut Client, generation: u32) -> RenderSample {
    poll_samples(h, c, Duration::from_secs(20), |s| {
        let t = s.slot(0)?;
        (t.generation == generation)
            .then_some(t.render)
            .flatten()
            .filter(|r| r.state == Some(StreamState::Streaming))
    })
    .unwrap_or_else(|| panic!("generation {generation} never streamed"))
}

/// Ends a session with a client goodbye and waits for the EOF.
fn goodbye(mut c: Client, w: &ServerWelcome) {
    c.send(&ControlMessage::Goodbye(Goodbye {
        reason: GoodbyeReason::Shutdown,
        session_id: Some(w.session_id),
        message: None,
    }));
    assert_eq!(c.until_eof(), None);
}

/// Session of `name` with a 35 ms hold every 400 ms (below the 50 ms stall
/// timer) until its telemetry shows a Streaming `burst_ms` of at least
/// 30 ms; ends it with a goodbye. Returns that `burst_ms` and the
/// session's generation.
fn raise_burst(h: &ServerHandle, udp: &UdpSocket, uuid: &str, name: &str) -> (f64, u32) {
    let to = h.audio_addr();
    let (mut c, w) = admitted(h.control_addr(), uuid, name);
    let done = AtomicBool::new(false);
    let raised = std::thread::scope(|s| {
        let sender = s.spawn(|| {
            send_tone_with(
                udp,
                to,
                &w,
                &done,
                Some((Duration::from_millis(400), Duration::from_millis(35))),
                || (),
            )
        });
        let end = SetOnDrop(&done);
        let raised = poll_samples(h, &mut c, Duration::from_secs(20), |s| {
            let r = render(&s)?;
            let generation = s.slot(0)?.generation;
            (r.state == Some(StreamState::Streaming) && r.burst_ms >= 30.0)
                .then_some((r.burst_ms, generation))
        });
        drop(end);
        sender.join().unwrap();
        raised
    });
    let (raised, generation) = raised.expect("the session shows a raised burst_ms");
    eprintln!("{name} (gen {generation}): burst_ms {raised:.3}");
    goodbye(c, &w);
    (raised, generation)
}

/// A fresh session of `name` (slot 0, a generation not in `seen`) sending
/// the tone without holds: its first Streaming render part. Ends it with a
/// goodbye and pushes its generation to `seen`.
fn first_reading(
    h: &ServerHandle,
    udp: &UdpSocket,
    uuid: &str,
    name: &str,
    seen: &mut Vec<u32>,
) -> RenderSample {
    let to = h.audio_addr();
    let (mut c, w) = admitted(h.control_addr(), uuid, name);
    let done = AtomicBool::new(false);
    let (r, generation) = std::thread::scope(|s| {
        let sender = s.spawn(|| send_tone(udp, to, &w, &done));
        let end = SetOnDrop(&done);
        let generation = poll_samples(h, &mut c, Duration::from_secs(5), |s| {
            s.slot(0)
                .filter(|t| t.slot_state == SlotState::Active && !seen.contains(&t.generation))
                .map(|t| t.generation)
        })
        .expect("the session is live");
        let r = first_streaming(h, &mut c, generation);
        drop(end);
        sender.join().unwrap();
        (r, generation)
    });
    seen.push(generation);
    eprintln!("{name}: first Streaming burst_ms {:.3}", r.burst_ms);
    goodbye(c, &w);
    r
}

/// Sessions with up to three fresh names: at least one is below `limit`
/// (not seeded). A host stall of `limit` or more in the first readings of
/// an unseeded session is possible on a busy machine, so a wrong seed must
/// show in every one of them (Gate 2 of PR #91).
fn others_are_not_seeded(h: &ServerHandle, udp: &UdpSocket, seen: &mut Vec<u32>, limit: f64) {
    let mut got = Vec::new();
    for name in ["other-d", "other-e", "other-f"] {
        let r = first_reading(h, udp, UUID_B, name, seen);
        got.push(r.burst_ms);
        if r.burst_ms < limit {
            return;
        }
    }
    panic!("other names were seeded: {got:?} >= {limit}");
}

/// c11f29 (SPEC §5.6.5): a session whose telemetry shows a raised
/// `burst_ms` ends; the next session with the same `client_name` shows a
/// `burst_ms` at least that large in its first Streaming reading (the
/// burst seed); a session with another name does not.
#[test]
fn burst_memory_seeds_the_next_session_with_the_same_name() {
    let (h, _wav) = start("burst_memory", 1);
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let (raised, gen1) = raise_burst(&h, &udp, UUID_A, "held-c");
    let mut seen = vec![gen1];
    let r2 = first_reading(&h, &udp, UUID_A, "held-c", &mut seen);
    assert!(
        r2.burst_ms >= raised,
        "session 2 burst_ms {} < session 1's {raised}",
        r2.burst_ms
    );
    others_are_not_seeded(&h, &udp, &mut seen, raised);
    assert_eq!(h.burst_load(), &LoadOutcome::Disabled);
    stop_server(h);
}

/// 9c2f1b: the burst memory goes through the state file. Server 1 raises
/// `held-c`'s entry and is shut down (within the 1 s bound, with the save);
/// the file holds it; server 2 over the same directory seeds a `held-c`
/// session with at least that value, and other names with none.
#[test]
fn burst_memory_survives_a_server_restart() {
    let dir = scratch("burst_restart");
    // Not yet there: the first save creates it.
    let state = dir.join("state");
    let file = state.join(BURST_STATE_FILE_NAME);
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();

    let h = start_with_state(&dir.join("1.wav"), StateDir::Path(state.clone()));
    assert_eq!(h.burst_load(), &LoadOutcome::Missing);
    let (raised, _) = raise_burst(&h, &udp, UUID_A, "held-c");
    stop_server(h);
    let text = std::fs::read_to_string(&file).expect("the state file exists");
    let saved = decode_state(&text).expect("the state file decodes");
    let held = saved.lookup("held-c").expect("held-c is saved");
    eprintln!("saved: held-c = {held} ns\n{text}");
    assert_eq!(saved.len(), 1);
    assert!(!state.join("burst-memory.toml.tmp").exists());

    let h = start_with_state(&dir.join("2.wav"), StateDir::Path(state.clone()));
    assert_eq!(h.burst_load(), &LoadOutcome::Loaded(1));
    let mut seen = Vec::new();
    let r = first_reading(&h, &udp, UUID_A, "held-c", &mut seen);
    assert!(
        r.burst_ms >= raised,
        "after the restart burst_ms {} < {raised} before it",
        r.burst_ms
    );
    others_are_not_seeded(&h, &udp, &mut seen, raised);
    stop_server(h);
    let saved = decode_state(&std::fs::read_to_string(&file).unwrap()).expect("decodes");
    assert!(saved.lookup("held-c").is_some() && saved.len() >= 2);
}

/// 9c2f1b: a state file that is not valid (garbage after valid entries, or
/// a valid file of 1 MiB) is ignored as a whole: the server starts, a
/// session of a name it lists gets no seed, and the shutdown save replaces
/// it with a file that decodes.
#[test]
fn a_corrupt_state_file_is_ignored_and_replaced() {
    let entries: String = ["held-a", "held-b", "held-c"]
        .iter()
        .map(|n| format!("[[entry]]\nname = \"{n}\"\nburst_ns = 50000000\n"))
        .collect();
    let valid = format!("version = 1\n{entries}");
    let garbage = format!("{valid}this is [[not toml\n");
    let mut huge = format!("{valid}#");
    huge.push_str(&"x".repeat((1 << 20) - huge.len() - 1));
    huge.push('\n');
    assert!(decode_state(&valid).is_ok() && decode_state(&huge).is_ok());
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    for (case, text) in [("garbage", garbage), ("1 MiB", huge)] {
        let dir = scratch(&format!("burst_corrupt_{}", case.replace(' ', "_")));
        let file = dir.join(BURST_STATE_FILE_NAME);
        std::fs::write(&file, &text).unwrap();
        let h = start_with_state(&dir.join("out.wav"), StateDir::Path(dir.clone()));
        assert!(
            matches!(h.burst_load(), LoadOutcome::Ignored(_)),
            "{case}: {:?}",
            h.burst_load()
        );
        // A seed would be the listed 50 ms; see `others_are_not_seeded`
        // for why up to three names are tried.
        let mut seen = Vec::new();
        let mut got = Vec::new();
        for name in ["held-a", "held-b", "held-c"] {
            let r = first_reading(&h, &udp, UUID_A, name, &mut seen);
            got.push(r.burst_ms);
            if r.burst_ms < 50.0 {
                break;
            }
        }
        assert!(got.iter().any(|b| *b < 50.0), "{case}: seeded: {got:?}");
        stop_server(h);
        let saved = decode_state(&std::fs::read_to_string(&file).unwrap())
            .unwrap_or_else(|e| panic!("{case}: the replaced file does not decode: {e}"));
        assert_eq!(saved.len(), got.len(), "{case}");
    }
}

/// 9c2f1b R1: the library entry points read and write no state file with
/// `state_dir = "none"` or `"default"`; the session still works.
#[test]
fn no_state_file_without_an_explicit_state_dir() {
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    for (case, state_dir) in [("none", StateDir::None), ("default", StateDir::Default)] {
        let dir = scratch(&format!("burst_no_state_{case}"));
        let h = start_with_state(&dir.join("out.wav"), state_dir);
        assert_eq!(h.burst_load(), &LoadOutcome::Disabled, "{case}");
        let mut seen = Vec::new();
        first_reading(&h, &udp, UUID_A, "held-c", &mut seen);
        stop_server(h);
        let files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(files, vec![std::ffi::OsString::from("out.wav")], "{case}");
    }
}
