//! Helpers shared by the integration tests that run a real server.

// Each test binary compiles its own copy and uses a part of it.
#![allow(dead_code)]

pub mod parts;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Barrier};
use std::thread::{JoinHandle, Scope, ScopedJoinHandle};
use std::time::{Duration, Instant};

use lanmixer::server::runtime::{ServerHandle, ShutdownTimings};
use lanmixer_audio::mock::{DriverDelays, StopDelays, WorstDelay, wav_sink_stop_delays};
use lanmixer_audio::monotonic_ns;
use lanmixer_dsp::ingest::IngestCounters;
use lanmixer_dsp::telemetry::RenderSample;

pub const FS: u32 = 48_000;

pub fn scratch(name: &str) -> PathBuf {
    scratch_in("server_runtime", name)
}

/// A fresh empty directory `<prefix>_<name>` under the cargo target tmp dir.
pub fn scratch_in(prefix: &str, name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{prefix}_{name}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Polls `f` every 10 ms until it returns `Some` or `limit` passes.
pub fn wait_for<T>(limit: Duration, mut f: impl FnMut() -> Option<T>) -> Option<T> {
    let t = Instant::now();
    loop {
        if let Some(x) = f() {
            return Some(x);
        }
        if t.elapsed() >= limit {
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The size of a host stall as the 2 ms monitor ([`monitor_stalls`]) sees
/// it: an overshoot of this much or more is a discrete stall, not the
/// per-sleep delay of a loaded host (10 to 15 ms on an all-core-loaded
/// Windows host, story 326842). It is the monitor's kind of evidence for
/// the one retry of a miss (the rule of 9e8f77, and of afbe54 for an ingest
/// overrun; [`host_stall`]), the
/// only overshoots that the shutdown allowance credits ([`shutdown_limit`]),
/// and the size of the stall events that the tone test's gap count allows
/// for ([`stall_events`]). The tone sender and the WAV driver have their own
/// bounds ([`SENDER_STALL`], [`DRIVER_STALL`]).
pub const STALL: Duration = Duration::from_millis(20);

/// The tone sender's kind of evidence for the retry ([`host_stall_or_sender`]):
/// a pause of this much or more. Only 50 ms without audio ends a stream's
/// timeline and restarts it through Priming (SPEC §5.5.2); a shorter pause
/// costs at most one counted underrun, which does not keep the gate shut.
pub const SENDER_STALL: Duration = Duration::from_millis(50);

/// The WAV driver's kind of evidence for the retry ([`host_stall`]): one of
/// its own sleeps overrunning, or one file write taking, this much or more.
/// It is the render gap ([`lanmixer_dsp::clock::RENDER_GAP_NS`], SPEC
/// §5.6.2): a render interval below it changes nothing in the server, so a
/// shorter delay of the driver explains no missed gate (story 326842: 5 runs
/// with a 90 ms driver stall every 10 s all opened their gate).
pub const DRIVER_STALL: Duration = Duration::from_nanos(lanmixer_dsp::clock::RENDER_GAP_NS);

/// One WAV block (10 ms): the size of the overshoots and sender pauses that
/// the tests record and print (and count in the `STALLS` line,
/// [`stalls_line`]). It feeds no limit and no retry: on a loaded host most
/// sleeps end this late (story 326842).
pub const BREAKING_STALL: Duration = Duration::from_millis(10);

/// The 2 ms sleep of the monitor ([`overshoots`]).
const NAP: Duration = Duration::from_millis(2);

/// Samples host scheduling until `stop` with 2 ms sleeps, at the priority of
/// the WAV driver and of the sender; returns what it saw ([`Overshoots`])
/// and prints each overshoot of [`BREAKING_STALL`] or more (the ms since the
/// start at which it ended). It observes nothing of the server, so no
/// server defect can make it report a stall (short of one that hogs the
/// CPUs). By the same token it cannot see a stall of one server thread
/// alone, such as the WAV driver's blocked file write (story 8e80f2);
/// [`host_stall`] adds the driver's own record for that. Nor does it see a
/// pause of another test thread (the tone sender of `server_runtime.rs`
/// records its own), and a host that starves only the server's threads
/// shows in none of these records: such a run fails. Only its overshoots of
/// [`STALL`] or more are evidence of a stall; the shorter ones are recorded
/// for the `STALLS` line ([`stalls_line`]) and the log.
pub fn monitor_stalls(stop: &AtomicBool) -> Overshoots {
    let o = overshoots(stop);
    eprintln!("stalls: {}", o.text());
    o
}

/// What a 2 ms sleep monitor saw ([`overshoots`]), or the pauses of a
/// thread that measures its own sleeps the same way (the tone sender of
/// `server_runtime.rs`).
#[derive(Debug, Default, Clone)]
pub struct Overshoots {
    /// When the entries' clock starts: the times in [`Self::breaking`] are
    /// measured from here. `None` in a hand-made record.
    pub start: Option<Instant>,
    /// The worst overshoot of a 2 ms sleep.
    pub worst: Duration,
    /// Each overshoot of [`BREAKING_STALL`] or more: when it ended (since
    /// [`Self::start`]) and how long it was.
    pub breaking: Vec<(Duration, Duration)>,
    /// The number of 2 ms sleeps measured (the monitor's; 0 in a sender's
    /// or a hand-made record).
    pub sleeps: u32,
    /// The summed length of those sleeps, each from just before the sleep
    /// to just after it (nap plus overshoot).
    pub slept: Duration,
}

impl Overshoots {
    /// The mean length of the measured sleeps ([`Self::slept`] over
    /// [`Self::sleeps`]): the monitor's mean period. `None` with no sleep.
    pub fn mean_period(&self) -> Option<Duration> {
        (self.sleeps > 0).then(|| self.slept / self.sleeps)
    }

    /// The number and the sum of the overshoots of `min` or more.
    pub fn count_sum(&self, min: Duration) -> (usize, Duration) {
        let all = self.breaking.iter().filter(|(_, over)| *over >= min);
        all.fold((0, Duration::ZERO), |(n, sum), (_, over)| {
            (n + 1, sum + *over)
        })
    }

    /// The entries, (end, length), on a clock that starts at `origin`, which
    /// must not be after [`Self::start`]; a record without a start is taken
    /// to start at `origin`.
    pub fn on_clock(&self, origin: Instant) -> Vec<(Duration, Duration)> {
        let shift = self
            .start
            .map_or(Duration::ZERO, |s| s.saturating_duration_since(origin));
        self.breaking
            .iter()
            .map(|(at, over)| (*at + shift, *over))
            .collect()
    }

    /// "STALL at T over N" for each overshoot of [`BREAKING_STALL`] or more
    /// (ms).
    pub fn text(&self) -> String {
        let all: Vec<String> = self
            .breaking
            .iter()
            .map(|(at, over)| format!("STALL at {} over {}", at.as_millis(), over.as_millis()))
            .collect();
        all.join(", ")
    }

    /// "N >= 10ms, M >= 20ms, worst W" for the `STALLS` line.
    fn summary(&self) -> String {
        format!(
            "{} >= {BREAKING_STALL:?}, {} >= {STALL:?}, worst {:.1} ms",
            self.count_sum(BREAKING_STALL).0,
            self.count_sum(STALL).0,
            self.worst.as_secs_f64() * 1e3
        )
    }
}

/// The 2 ms sleep monitor of [`monitor_stalls`], without the print.
pub fn overshoots(stop: &AtomicBool) -> Overshoots {
    let start = Instant::now();
    let mut o = Overshoots {
        start: Some(start),
        ..Overshoots::default()
    };
    while !stop.load(Ordering::Acquire) {
        let t = Instant::now();
        std::thread::sleep(NAP);
        let took = t.elapsed();
        let over = took.saturating_sub(NAP);
        o.sleeps += 1;
        o.slept += took;
        o.worst = o.worst.max(over);
        if over >= BREAKING_STALL {
            o.breaking.push((start.elapsed(), over));
        }
    }
    o
}

/// The number of distinct stall events of [`STALL`] or more in two records
/// on one clock (each entry is (end, length); the stall is the interval
/// that ends at `end`): entries shorter than [`STALL`] are not counted, and
/// stalls whose intervals overlap, in either record, are one event. The tone
/// test's gap count allows one gap per event (`server_runtime.rs`,
/// `tone_session`): the monitor's overshoots and the tone sender's pauses.
pub fn stall_events(a: &[(Duration, Duration)], b: &[(Duration, Duration)]) -> usize {
    let mut all: Vec<(Duration, Duration)> = a
        .iter()
        .chain(b)
        .filter(|(_, len)| *len >= STALL)
        .map(|(end, len)| (end.saturating_sub(*len), *end))
        .collect();
    all.sort();
    let mut events = 0;
    let mut until: Option<Duration> = None;
    for (begin, end) in all {
        match until {
            Some(u) if begin <= u => until = Some(u.max(end)),
            _ => {
                events += 1;
                until = Some(end);
            }
        }
    }
    events
}

// ----------------------------------------------------------- idle loop

/// The bound on the mean idle network-loop period, passes and polls
/// (SPEC §4.D), on every host. The 2 ms monitor runs over the same window
/// and is printed with it, but feeds no limit: on an all-core-loaded host
/// the period exceeded the monitor's mean period by up to 13 ms while the
/// monitor's sleeps ran on time (story d2a788), so the monitor does not
/// see what slows the idle loop. The wake thread's own record of its sleeps
/// is printed with it (story 498115) and feeds no limit either.
pub const IDLE_PERIOD: Duration = Duration::from_millis(20);

// ------------------------------------------------------------ shutdown

/// The bound on `ServerHandle::shutdown` on a host that runs the test's
/// threads on time.
pub const SHUTDOWN_BOUND: Duration = Duration::from_secs(1);

/// The most that host stalls can add to [`SHUTDOWN_BOUND`]
/// ([`shutdown_limit`]): no shutdown limit is above 1.5 s, so one of 2 s
/// fails on every host.
pub const SHUTDOWN_ALLOWANCE_CAP: Duration = Duration::from_millis(500);

/// A passing shutdown at least this long writes one `SHUTDOWN SLOW` line
/// with its phase record ([`check_shutdown`], story 495628): a near miss
/// of [`SHUTDOWN_BOUND`], listed so the slow phase is seen before it fails.
pub const SHUTDOWN_SLOW: Duration = Duration::from_millis(500);

/// The part before `returned` (on the record's clock) of each of the 2 ms
/// monitor's overshoots of [`STALL`] or more: the credit of the shutdown
/// allowance. An entry `(at, over)` ended at `at` after a sleep that began
/// `over + NAP` earlier; the stall can lie anywhere in that sleep, so the
/// most of it that can have been before the return is `returned - begin`,
/// and never more than `over`. A sleep that began at or after `returned`
/// has no credit and is not listed.
fn credited(during: &Overshoots, returned: Duration) -> impl Iterator<Item = Duration> + '_ {
    during.breaking.iter().filter_map(move |(at, over)| {
        let begin = at.saturating_sub(*over + NAP);
        (*over >= STALL && begin < returned).then(|| (*over).min(returned - begin))
    })
}

/// The bound on one shutdown: [`SHUTDOWN_BOUND`] plus the sum of the 2 ms
/// monitor's overshoots of [`STALL`] or more, each counted for the part of
/// its sleep before the call returned (`returned`, on the record's clock;
/// [`credited`]), at most [`SHUTDOWN_ALLOWANCE_CAP`]. A stop sequence is a handful of waits (about
/// 0.3 s in all); the per-sleep delay of a loaded host (overshoots of 10 to
/// 15 ms) makes each of them late once and cannot use up the margin of the
/// 1 s bound, so only a discrete stall adds to it. Shorter overshoots add
/// nothing, so a host on which no stall is observed keeps exactly 1 s. The
/// sum, not the worst: a shutdown is a chain of waits on several threads
/// (story e00bda). Overshoots after the call (the restart test's monitor
/// also runs through the second `Server::start`) add nothing, and a sleep
/// that spans the return adds only its part before it (story
/// 326842).
pub fn shutdown_limit(during: &Overshoots, returned: Duration) -> Duration {
    let allowance: Duration = credited(during, returned).sum();
    SHUTDOWN_BOUND + allowance.min(SHUTDOWN_ALLOWANCE_CAP)
}

/// A 2 ms sleep monitor ([`overshoots`]) on its own thread, for the length
/// of one `ServerHandle::shutdown` call ([`check_shutdown`]) or of the idle
/// loop's 1 s window (`check_idle_loop` of `server_runtime.rs`).
pub struct MonitorWatch {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Overshoots>,
}

impl MonitorWatch {
    /// Starts the monitor and returns once it runs.
    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let running = Arc::new(Barrier::new(2));
        let thread = {
            let (stop, running) = (Arc::clone(&stop), Arc::clone(&running));
            std::thread::spawn(move || {
                running.wait();
                overshoots(&stop)
            })
        };
        running.wait();
        Self { stop, thread }
    }

    /// Stops the monitor and returns what it saw.
    pub fn stop(self) -> Overshoots {
        self.stop.store(true, Ordering::Release);
        self.thread.join().expect("the 2 ms monitor")
    }
}

/// Names the test in output lines: the thread name followed by the caller's
/// `file:line` in parentheses, or the `file:line` alone when the thread has
/// no name or is named "main" (libtest with `--test-threads=1`). The
/// location is the call site, so it names the test (or its helper) on any
/// thread when the helpers in between are `#[track_caller]`.
#[track_caller]
pub fn test_label() -> String {
    let at = std::panic::Location::caller();
    let at = format!("{}:{}", at.file(), at.line());
    match std::thread::current().name() {
        Some(name) if name != "main" => format!("{name} ({at})"),
        _ => at,
    }
}

/// The decision of [`check_shutdown`]: `Ok(None)` under [`SHUTDOWN_BOUND`],
/// `Ok(Some(line))` when the allowance of [`shutdown_limit`] was used (the
/// line to print), `Err(message)` over the limit. A record without a start
/// has no clock to put `returned` on, so it is an error whatever `took` is.
#[track_caller]
pub fn shutdown_verdict(
    took: Duration,
    returned: Instant,
    during: &Overshoots,
) -> Result<Option<String>, String> {
    let Some(start) = during.start else {
        return Err(format!(
            "shutdown took {took:?}: the monitor's record has no start, so the overshoots \n             cannot be placed against the return"
        ));
    };
    let on_clock = returned.saturating_duration_since(start);
    let limit = shutdown_limit(during, on_clock);
    let (n, sum, worst) = credited(during, on_clock).fold(
        (0, Duration::ZERO, Duration::ZERO),
        |(n, sum, worst), over| (n + 1, sum + over, worst.max(over)),
    );
    let credit = format!(
        "{n} monitor overshoots of {STALL:?} or more during the call credited (the part before \
         the return), sum {sum:?}, worst {worst:?}"
    );
    if took < limit {
        if took < SHUTDOWN_BOUND {
            return Ok(None);
        }
        let test = test_label();
        return Ok(Some(format!(
            "{test}: shutdown took {took:?} (limit {limit:?}); {credit}"
        )));
    }
    let (n10, sum10) = during.count_sum(BREAKING_STALL);
    Err(format!(
        "shutdown took {took:?} (limit {limit:?}: {SHUTDOWN_BOUND:?} plus at most \
         {SHUTDOWN_ALLOWANCE_CAP:?} of monitor overshoots of {STALL:?} or more, each for its \
         part before the call returned); {credit}; {n10} overshoots of {BREAKING_STALL:?} or \
         more, sum {sum10:?}, worst overshoot {:?}: {}",
        during.worst,
        during.text()
    ))
}

/// The phase record of a shutdown as one text: the server's phases
/// ([`ShutdownTimings`]) and the time of the call outside them (the host
/// loop seeing the stop, the host thread's exit and join).
pub fn phases_text(took: Duration, record: Option<&ShutdownTimings>) -> String {
    match record {
        Some(r) => format!(
            "phases: {r}; outside the record {:?}",
            took.saturating_sub(r.total)
        ),
        None => "phases: no record (the host never reached its shutdown sequence)".to_owned(),
    }
}

/// The environment variable that makes [`check_shutdown`] print every
/// shutdown's record (story 11a734). Tests only; unset, nothing changes.
pub const SHUTDOWN_RECORDS_VAR: &str = "LANMIXER_TEST_SHUTDOWN_RECORDS";

/// The `SHUTDOWN RECORD` line of one shutdown: the test, the time of the
/// call and its phases ([`phases_text`]).
pub fn shutdown_record_line(test: &str, took: Duration, phases: &str) -> String {
    format!("SHUTDOWN RECORD {test}: shutdown took {took:?}; {phases}")
}

/// Checks that a shutdown that took `took` and returned at `returned` kept
/// the bound of [`shutdown_limit`] for what the monitor saw `during` the
/// call ([`shutdown_verdict`]).
///
/// The evidence is the 2 ms monitor only: a test thread that observes
/// nothing of the server, so no server defect can lengthen the bound (short
/// of one that hogs the CPUs). It is not the server's own threads: a
/// shutdown that is slow while the monitor sees no stall of [`STALL`] fails,
/// however loaded the host is. A shutdown that took [`SHUTDOWN_BOUND`] or
/// more and passes writes one uncaptured line (and a `::warning` under
/// GitHub Actions) with the allowance it used; the failure message also
/// gives the overshoots of [`BREAKING_STALL`] or more, so a failure under a
/// per-sleep delay is recognisable. A record without a start fails.
///
/// The server's phase record (`record`, story 495628, [`phases_text`]) is
/// in the failure message and the allowance line, and a passing shutdown
/// of [`SHUTDOWN_SLOW`] or more writes one uncaptured `SHUTDOWN SLOW
/// <test>:` line (and a `::warning`) with the time, the phases and the
/// monitor's worst overshoot. The record feeds no limit. For the `wav`
/// backend the phases include the device stop's detail (story 11a734).
///
/// With [`SHUTDOWN_RECORDS_VAR`] set, every shutdown also writes one
/// uncaptured [`shutdown_record_line`] (story 11a734), after the call
/// returned, for batches that want the distribution of every phase.
#[track_caller]
pub fn check_shutdown(
    took: Duration,
    returned: Instant,
    during: &Overshoots,
    record: Option<&ShutdownTimings>,
) {
    let phases = phases_text(took, record);
    if std::env::var_os(SHUTDOWN_RECORDS_VAR).is_some() {
        let _ = writeln!(
            std::io::stderr(),
            "{}",
            shutdown_record_line(&test_label(), took, &phases)
        );
    }
    let verdict = shutdown_verdict(took, returned, during);
    let warn = |kind: &str, title: &str, line: &str| {
        // Not captured by libtest, so it shows in a passing run.
        let _ = writeln!(std::io::stderr(), "{kind} {line}");
        if std::env::var_os("GITHUB_ACTIONS").is_some() {
            let _ = writeln!(std::io::stderr(), "::warning title={title}::{line}");
        }
    };
    if verdict.is_ok() && took >= SHUTDOWN_SLOW {
        let test = test_label();
        let line = format!(
            "{test}: shutdown took {took:?}; {phases}; worst monitor overshoot {:?}",
            during.worst
        );
        warn("SHUTDOWN SLOW", "shutdown slow", &line);
    }
    match verdict {
        Ok(None) => {}
        Ok(Some(line)) => {
            warn(
                "SHUTDOWN ALLOWANCE",
                "shutdown allowance",
                &format!("{line}; {phases}"),
            );
        }
        Err(message) => panic!("{message}; {phases}"),
    }
}

/// Stops the server and checks the bound of [`check_shutdown`].
#[track_caller]
pub fn stop_server(h: ServerHandle) {
    let watch = MonitorWatch::start();
    let t = Instant::now();
    let (stopped, record) = h.shutdown_with_timings();
    let returned = Instant::now();
    let during = watch.stop();
    stopped.expect("clean shutdown");
    check_shutdown(returned - t, returned, &during, record.as_ref());
}

/// Sets the flag when dropped.
pub struct SetOnDrop<'a>(pub &'a AtomicBool);

impl Drop for SetOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

pub struct Wav {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

/// Parses the sink's 58-byte header and checks that it was finalized.
pub fn read_wav(path: &Path) -> Wav {
    let b = std::fs::read(path).unwrap();
    let u32_at = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    assert_eq!(&b[0..4], b"RIFF");
    assert_eq!(&b[50..54], b"data");
    let len = b.len();
    assert_eq!(u32_at(4) as usize, len - 8, "RIFF size finalized");
    let data = u32_at(54) as usize;
    assert_eq!(data, len - 58, "data size finalized");
    assert_eq!(u32_at(46) as usize, data / 8, "fact frame count");
    assert_eq!(u32_at(24), FS);
    let channel = |at: usize| {
        let frames = b[58..].as_chunks::<8>().0.iter();
        frames
            .map(|f| f32::from_le_bytes([f[at], f[at + 1], f[at + 2], f[at + 3]]))
            .collect()
    };
    Wav {
        left: channel(0),
        right: channel(4),
    }
}

/// 10 ms analysis windows.
pub const WIN: usize = (FS / 100) as usize;

pub fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

/// The RMS of each 10 ms window of `x`.
pub fn levels(x: &[f32]) -> Vec<f64> {
    x.as_chunks::<WIN>().0.iter().map(|w| rms(w)).collect()
}

/// `d` as "N ms, ending T s into the attempt" (`start_ns` is the attempt's
/// start on the `monotonic_ns` clock).
fn delay_text(d: WorstDelay, start_ns: u64) -> String {
    let at = d.at_ns.saturating_sub(start_ns) as f64 * 1e-9;
    format!(
        "{:.1} ms ending {at:.1} s in",
        d.duration.as_secs_f64() * 1e3
    )
}

/// The WAV driver's whole delay record, for the log: which part of its
/// thread's time was long, and when. The wait for the device lock before a
/// block fires is not part of the record (see `DriverDelays`).
pub fn driver_text(driver: Option<DriverDelays>, start_ns: u64) -> String {
    match driver {
        None => "no WAV driver record".to_owned(),
        Some(d) => format!(
            "WAV driver: worst wake-up overshoot {}, longest render callback {}, longest file write {}",
            delay_text(d.wake, start_ns),
            delay_text(d.callback, start_ns),
            delay_text(d.output, start_ns)
        ),
    }
}

/// The tone test's counts for the `STALLS` line ([`stalls_line`]): the
/// numbers of its gap-count assertion.
#[derive(Debug, Clone, Copy)]
pub struct ToneCounts {
    /// Distinct stall events ([`stall_events`]).
    pub events: usize,
    /// Gaps found in the WAV.
    pub gaps: usize,
    /// Breaks counted by the server in the tone (`underrun`, `rebuffers`
    /// and `restarts`, without the tone's end).
    pub breaks: usize,
    /// The longest gap and its start from the first loud window, in ms
    /// (story 5286d5).
    pub longest: (u32, u32),
    /// The gap limit in force (`tone_gap_limit`).
    pub limit: Duration,
    /// `target_ms` (min, max) and the largest `burst_ms` of the slot's
    /// render part over the attempt's telemetry log, if it had one.
    pub target: Option<(f64, f64, f64)>,
    /// The final `underrun`, `rebuffers` and `restarts`, from the sample
    /// read after the tone: they include the underrun at the tone's end.
    pub counters: (u64, u64, u64),
    /// The render parts that bracket the longest gap on the telemetry clock
    /// (`at_ns`): the last sample at least `error` before the gap and the
    /// first at least `error` after it (`None` where there is none), and
    /// the approximate error of the mapping from WAV time to that clock.
    /// `None` without a gap or a stop record.
    pub bracket: Option<(Option<GapSample>, Option<GapSample>, Duration)>,
}

/// One render sample of [`ToneCounts::bracket`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GapSample {
    /// The slot's render part.
    pub render: RenderSample,
    /// Its time from the gap's start (the sample before) or end (after), s.
    pub offset_s: f64,
    /// The sample read after the tone: its counters include the tone's end.
    pub post_tone: bool,
}

/// The path the longest gap took, named from the counters of the render
/// samples that bracket it (story 7fd335): see [`gap_path`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapKind {
    /// `restarts + rebuffers` rose by `n` (at least 1): a `Reset` reached
    /// the stream in Streaming, or it re-buffered from Concealing, and it
    /// primed to the applied target.
    Restart(u64),
    /// No restart or re-buffer, `underrun` rose by 2 or more (the count):
    /// a chain of underruns with too little tone between them. An underrun
    /// that stalls and primes again counts no restart, so it is here too.
    Chain(u64),
    /// No restart or re-buffer, `underrun` rose by 1. That includes a
    /// drained stream that stalled on 50 ms of debt and primed again on the
    /// restart `Reset` (SPEC §5.5.2 check 4; d89766).
    Single,
    /// No counter changed across the bracket.
    Uncounted,
    /// No sample after the gap.
    Unknown,
}

/// What [`gap_path`] read from a gap's bracket: its kind, `n` (the
/// `restarts + rebuffers` gained) and the larger `target_ms` (`T`) and
/// `burst_ms` (`U`) of the two samples.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GapPath {
    pub kind: GapKind,
    pub n: u64,
    pub target_ms: f64,
    pub burst_ms: f64,
}

impl GapPath {
    /// No bracket, or no sample after the gap.
    pub const UNKNOWN: Self = Self {
        kind: GapKind::Unknown,
        n: 0,
        target_ms: 0.0,
        burst_ms: 0.0,
    };

    /// The kind, `n`, `T` and `U`, for the `STALLS` line.
    pub fn text(&self) -> String {
        let kind = match self.kind {
            GapKind::Restart(n) => format!("restart ({n})"),
            GapKind::Chain(u) => format!("chain ({u} underruns)"),
            GapKind::Single => "single".to_owned(),
            GapKind::Uncounted => "uncounted".to_owned(),
            GapKind::Unknown => "unknown".to_owned(),
        };
        format!(
            "gap kind {kind}, n {}, T {:.1} ms, U {:.1} ms",
            self.n, self.target_ms, self.burst_ms
        )
    }
}

/// Names the longest gap's path from the render samples that bracket it
/// (story 7fd335). `n` is the `restarts + rebuffers` gained from `before`
/// (from 0 without one) to `after`; the kind is [`GapKind::Restart`] for
/// `n ≥ 1`, else [`GapKind::Chain`] for an `underrun` gain of 2 or more,
/// [`GapKind::Single`] for 1 and [`GapKind::Uncounted`] for none;
/// [`GapKind::Unknown`] (with `n = 0`) without `after`. `T` and `U` are
/// the larger `target_ms` and `burst_ms` of the samples present.
///
/// Known limit: telemetry is 1 Hz, so a counter that changed anywhere in
/// the bracket (up to about 2 s wide under load) is credited to the gap;
/// and a sample read after the tone counts the tone's end as one more
/// underrun.
pub fn gap_path(before: Option<&RenderSample>, after: Option<&RenderSample>) -> GapPath {
    let Some(a) = after else {
        return GapPath::UNKNOWN;
    };
    let zero = RenderSample::default();
    let b = before.unwrap_or(&zero);
    let n = (a.restarts + a.rebuffers).saturating_sub(b.restarts + b.rebuffers);
    let u = a.underrun.saturating_sub(b.underrun);
    let kind = match (n, u) {
        (1.., _) => GapKind::Restart(n),
        (0, 2..) => GapKind::Chain(u),
        (0, 1) => GapKind::Single,
        (0, 0) => GapKind::Uncounted,
    };
    let (t, burst) = before.map_or((a.target_ms, a.burst_ms), |b| {
        (b.target_ms.max(a.target_ms), b.burst_ms.max(a.burst_ms))
    });
    GapPath {
        kind,
        n,
        target_ms: t,
        burst_ms: burst,
    }
}

impl ToneCounts {
    /// [`gap_path`] of the bracket ([`GapPath::UNKNOWN`] without one).
    pub fn path(&self) -> GapPath {
        self.bracket.map_or(GapPath::UNKNOWN, |(before, after, _)| {
            gap_path(
                before.as_ref().map(|g| &g.render),
                after.as_ref().map(|g| &g.render),
            )
        })
    }

    /// The gap, target and counter figures, for the `STALLS` line and the
    /// gap assertion's message.
    pub fn gap_text(&self) -> String {
        let ms = |d: Duration| d.as_secs_f64() * 1e3;
        let (len, at) = self.longest;
        let at = if len == 0 {
            String::new()
        } else {
            format!(" at {at} ms")
        };
        let target = self
            .target
            .map_or("no render samples".to_owned(), |(lo, hi, b)| {
                format!("target {lo:.1}..{hi:.1} ms, burst {b:.1} ms")
            });
        let (u, rb, rs) = self.counters;
        let sample = |s: Option<GapSample>| {
            s.map_or("none".to_owned(), |g| {
                let r = g.render;
                let state = r.state.map_or("gate off".to_owned(), |s| format!("{s:?}"));
                let post = if g.post_tone { ", after the tone" } else { "" };
                let fill = r
                    .fill_ms
                    .map_or("none".to_owned(), |f| format!("{f:.1} ms"));
                format!(
                    "[{:+.1} s{post}, {state}, target {:.1} ms, burst {:.1} ms, fill {fill}, \
                     delta {:+.1} ppm, setpoint {:.1} ms, underrun {}, rebuffers {}, restarts {}]",
                    g.offset_s,
                    r.target_ms,
                    r.burst_ms,
                    r.delta_ppm,
                    r.setpoint_ms,
                    r.underrun,
                    r.rebuffers,
                    r.restarts
                )
            })
        };
        let bracket = match (len, self.bracket) {
            (0, _) => String::new(),
            (_, None) => format!("; no bracket (no stop record); {}", self.path().text()),
            (_, Some((before, after, error))) => format!(
                "; before the gap {}, after it {} (mapping error {:.1} ms); {}",
                sample(before),
                sample(after),
                ms(error),
                self.path().text()
            ),
        };
        format!(
            "longest gap {len} ms{at} (limit {:.1} ms); {target}; underrun {u}, rebuffers {rb}, \
             restarts {rs}{bracket}",
            ms(self.limit)
        )
    }
}

/// One line per attempt for the log of a passing run: "STALLS `name`:" and
/// the 2 ms monitor's count of overshoots of [`BREAKING_STALL`] or more, of
/// [`STALL`] or more and its worst; the same of the tone sender's pauses,
/// if there is a sender; and the WAV driver's worst wake-up overshoot and
/// longest file write. With the tone test's `counts` ([`ToneCounts`]) the
/// line ends with them. The lists of events stay in the captured output.
pub fn stalls_line(
    name: &str,
    monitor: &Overshoots,
    sender: Option<&Overshoots>,
    driver: Option<DriverDelays>,
    counts: Option<ToneCounts>,
) -> String {
    let counts = counts.map_or(String::new(), |c| {
        format!(
            "; {} stall events, {} gaps, {} breaks; {}",
            c.events,
            c.gaps,
            c.breaks,
            c.gap_text()
        )
    });
    let sender = sender.map_or(String::new(), |s| format!("; sender {}", s.summary()));
    let driver = driver.map_or("no WAV driver record".to_owned(), |d| {
        format!(
            "WAV driver worst wake {:.1} ms, worst write {:.1} ms",
            d.wake.duration.as_secs_f64() * 1e3,
            d.output.duration.as_secs_f64() * 1e3
        )
    });
    format!(
        "STALLS {name}: monitor {}{sender}; {driver}{counts}",
        monitor.summary()
    )
}

/// Writes [`stalls_line`] to stderr, not captured by libtest, so it shows
/// in a passing run (CI included).
pub fn print_stalls(
    name: &str,
    monitor: &Overshoots,
    sender: Option<&Overshoots>,
    driver: Option<DriverDelays>,
    counts: Option<ToneCounts>,
) {
    let _ = writeln!(
        std::io::stderr(),
        "{}",
        stalls_line(name, monitor, sender, driver, counts)
    );
}

/// The bounds of the retry evidence ([`host_stall_or_sender`]), for the
/// message of a miss (a missed gate or an ingest overrun) without it.
pub fn evidence_bounds(sender: bool) -> String {
    let sender = if sender {
        format!(", a tone sender pause of {SENDER_STALL:?}")
    } else {
        String::new()
    };
    format!(
        "a 2 ms monitor overshoot of {STALL:?}{sender} or a WAV driver sleep overrun or file \
         write of {DRIVER_STALL:?} or more"
    )
}

/// The evidence of a host stall during an attempt, if there was one: the
/// 2 ms monitor's worst overshoot ([`monitor_stalls`]) of [`STALL`] or
/// more, or the server's WAV driver thread waking [`DRIVER_STALL`] or more
/// late from one of its own sleeps or spending that long in one file write
/// (render side). Neither part is code under test: the monitor observes
/// nothing of the server, and the driver's sleep and write are the host's
/// scheduling and file I/O. The driver's render callback, which is the
/// server's code, is never evidence. A stall in the driver's unrecorded
/// window (the wait for the device lock, and the time from the due check to
/// the block's timestamp) gives no driver evidence; unless the monitor saw
/// the same stall, the attempt is not retried and fails: the conservative
/// side. A server defect can produce this evidence only by starving a whole
/// CPU (as before) or by slowing the disk; see story 8e80f2.
/// [`host_stall_or_sender`] adds a test sender's own record.
pub fn host_stall(
    monitor: Duration,
    driver: Option<DriverDelays>,
    start_ns: u64,
) -> Option<String> {
    host_stall_or_sender(monitor, None, driver, start_ns)
}

/// [`host_stall`] with one more kind of evidence: a pause of
/// [`SENDER_STALL`] or more of a test thread that sends audio to the
/// server, as that thread recorded it around its own sleeps (`sender`, the
/// worst pause; the tone sender of `server_runtime.rs`, story e00bda). Like
/// the monitor, the sender is test code that observes nothing of the
/// server's timing, so no server defect can lengthen its pauses short of
/// one that hogs the CPUs. With no sender record (`None`) it is
/// [`host_stall`]. Each kind has its own bound: [`STALL`] for the monitor,
/// [`SENDER_STALL`] for the sender, [`DRIVER_STALL`] for the WAV driver.
pub fn host_stall_or_sender(
    monitor: Duration,
    sender: Option<Duration>,
    driver: Option<DriverDelays>,
    start_ns: u64,
) -> Option<String> {
    let d = driver.unwrap_or_default();
    let render = |what: &str, w: WorstDelay| {
        (w.duration >= DRIVER_STALL).then(|| {
            format!(
                "render-side stall: a WAV driver {what} {}",
                delay_text(w, start_ns)
            )
        })
    };
    let sender = sender.unwrap_or_default();
    let all: Vec<String> = [
        render("file write took", d.output),
        render("sleep overran by", d.wake),
        (monitor >= STALL)
            .then(|| format!("host stall: a 2 ms monitor sleep overran by {monitor:?}")),
        (sender >= SENDER_STALL)
            .then(|| format!("sender stall: the tone sender paused for {sender:?}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!all.is_empty()).then(|| all.join("; "))
}

/// What the tone test's sample read after the tone makes of the slot's
/// ingest counters ([`ingest_verdict`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngestVerdict {
    /// Every counter is 0: loopback lost and reordered nothing.
    Clean,
    /// One or more streaks of datagrams the server dropped for space, and
    /// nothing else, with a measured host stall: the attempt is a miss.
    StallOverrun,
    /// Anything else; the message names the counters and the part of the
    /// rule that failed.
    Fail(String),
}

/// The rule for the ingest counters after the tone (story afbe54).
///
/// * [`IngestVerdict::Clean`]: all counters 0.
/// * [`IngestVerdict::StallOverrun`]: `overrun > 0`, `lost == overrun`,
///   `timeline_reset <= overrun`, `wrong_epoch`, `late`, `duplicate` and
///   `event_overflow` 0, and `evidence` present. The evidence is what a
///   missed gate accepts ([`host_stall_or_sender`], unchanged bounds); the
///   render callback never is.
/// * [`IngestVerdict::Fail`]: everything else, including that pattern
///   without evidence (the message then carries [`evidence_bounds`]).
///
/// Why: a datagram is dropped for `overrun` (SPEC §5.5.2 step 6) only once
/// the render side is about the slot ring's capacity (57,600 frames, 1.2 s
/// at 48 kHz, SPEC §5.3.1) less the fill behind the sender. The next
/// accepted datagram shows the streak as a gap in `seq`: it adds the streak
/// to `lost` and starts a timeline (steps 5 and 6). So one streak gives
/// `lost == overrun` and one `timeline_reset`. The failure of story afbe54
/// had exactly that (lost 249, overrun 249, timeline_reset 1, the other
/// four 0) in a 1.7 s host-wide episode that the test's own threads
/// measured (sender: 44 pauses of 20 ms or more, 1354 ms in all; monitor:
/// 16 overshoots, 674 ms, worst 242 ms). The evidence is far weaker than
/// the lag an overrun needs (20 ms against about 1.1 s); that is accepted
/// because it only buys the tone test's single retry, which must then pass
/// every check, as for a missed gate.
///
/// `lost == overrun` keeps "loopback loses and reorders nothing" in the
/// stalled case: every datagram counted lost is one the server dropped for
/// space. A streak still running when the tone ends has not yet been added
/// to `lost` (`lost < overrun`) and fails: the conservative side. A loss
/// without an overrun, a late, duplicate or wrong-epoch datagram, or an
/// event overflow fails even with a stall.
pub fn ingest_verdict(c: &IngestCounters, evidence: Option<&str>) -> IngestVerdict {
    if *c == IngestCounters::default() {
        return IngestVerdict::Clean;
    }
    let others = [
        ("wrong_epoch", c.wrong_epoch),
        ("late", c.late),
        ("duplicate", c.duplicate),
        ("event_overflow", c.event_overflow),
    ];
    let nonzero: Vec<String> = others
        .iter()
        .filter(|(_, n)| *n != 0)
        .map(|(k, n)| format!("{k} {n}"))
        .collect();
    let broken = if c.overrun == 0 {
        Some("overrun 0: not an overrun streak".to_owned())
    } else if !nonzero.is_empty() {
        Some(format!("{} not 0", nonzero.join(", ")))
    } else if c.lost != c.overrun {
        Some(format!("lost {} != overrun {}", c.lost, c.overrun))
    } else if c.timeline_reset > c.overrun {
        Some(format!(
            "timeline_reset {} > overrun {}",
            c.timeline_reset, c.overrun
        ))
    } else if evidence.is_none() {
        Some(format!(
            "an overrun with no host stall ({})",
            evidence_bounds(true)
        ))
    } else {
        None
    };
    match broken {
        None => IngestVerdict::StallOverrun,
        Some(why) => IngestVerdict::Fail(format!(
            "ingest counters {c:?}: {why} (expected all 0, or an overrun streak with \
             lost == overrun, timeline_reset <= overrun, the other four 0 and a host stall)"
        )),
    }
}

// ------------------------------------------------------------ device-loss reopen

/// The poll period of [`ReopenWatch`]: 10 ms or less, so the lost sink's
/// stop record is read before the reopen (at least `REOPEN_PERIOD` later)
/// replaces it.
const REOPEN_POLL: Duration = Duration::from_millis(5);

/// How long the [`ReopenWatch`] goes on looking for a part it has not seen
/// once it is told to stop (a failing run is late by at most this).
const REOPEN_GRACE: Duration = Duration::from_millis(100);

/// What one device loss and reopen did, as durations from the
/// `report_device_lost()` call (story 3148b6, [`ReopenWatch`]).
#[derive(Debug, Clone, Default)]
pub struct ReopenRecord {
    /// The first read of `device_rate() == None`.
    pub closed: Option<Duration>,
    /// The lost sink's stop record and when it was first seen.
    pub stop: Option<(StopDelays, Duration)>,
    /// The stop record's request (`requested_ns`) after the
    /// `report_device_lost()` call's `monotonic_ns()`: the server's own
    /// clock, not the poller's.
    pub requested: Option<Duration>,
    /// The first read of `stats().device_opens == 2`, and `service_passes`
    /// then.
    pub reopened: Option<(Duration, u64)>,
    /// Session test only: each telemetry sample after the request, when the
    /// test read it, the slot's render state and its render part.
    pub samples: Option<Vec<ReopenSample>>,
    /// Session test only: the tone sender's pauses from the request to the
    /// end ([`Pauses::since`]).
    pub sender: Option<Pauses>,
    /// Session test only: the 2 ms monitor's overshoots over the same
    /// window (the monitor starts just before the request).
    pub monitor: Option<Pauses>,
    /// The poller's longest time between the starts of two passes (it
    /// asks for [`REOPEN_POLL`]): how late any of its times can be.
    pub worst_gap: Duration,
}

impl ReopenRecord {
    /// The parts not recorded, by name; empty when the record is complete.
    pub fn missing(&self) -> Vec<&'static str> {
        [
            (self.closed.is_none(), "closed"),
            (self.stop.is_none(), "stop"),
            (self.reopened.is_none(), "reopened"),
        ]
        .into_iter()
        .filter_map(|(gone, name)| gone.then_some(name))
        .collect()
    }

    /// `reopened` less the end of the lost sink's stop (its request plus
    /// its steps): the reopen period plus the new file's open, late by at
    /// most the poller's gap. Signed text.
    fn after_stop(&self) -> Option<String> {
        Some(match self.after_stop_signed()? {
            Ok(d) => format!("{d:?}"),
            Err(d) => format!("-{d:?}"),
        })
    }

    /// [`Self::after_stop`] as a duration: `Ok` when the reopen came after
    /// the end of the stop, `Err` (by how much) when before.
    fn after_stop_signed(&self) -> Option<Result<Duration, Duration>> {
        let (Some(requested), Some((s, _)), Some((reopened, _))) =
            (self.requested, self.stop, self.reopened)
        else {
            return None;
        };
        let stop = requested + s.join + s.lock + s.flush + s.close;
        Some(reopened.checked_sub(stop).ok_or_else(|| stop - reopened))
    }

    /// The mean host tick while the device was away (story 123304): the
    /// time from the end of the stop to the reopen over the service passes
    /// then. `None` without both, with no pass, or with the reopen read
    /// before the end of the stop.
    pub fn mean_tick(&self) -> Option<Duration> {
        let after = self.after_stop_signed()?.ok()?;
        let passes = self.reopened?.1;
        (passes > 0).then(|| Duration::from_secs_f64(after.as_secs_f64() / passes as f64))
    }
}

/// One telemetry sample of the session test's [`ReopenRecord`]: when the
/// test read it (from the request), the slot's render state, and its render
/// part (`None` without a slot or a render part).
#[derive(Debug, Clone)]
pub struct ReopenSample {
    pub at: Duration,
    pub state: String,
    pub render: Option<RenderSample>,
}

impl ReopenSample {
    /// "T STATE (fill F, target T, burst B, trim D, underrun U, rebuffers R,
    /// restarts S)", each `none` where absent.
    fn text(&self) -> String {
        let none = || "none".to_owned();
        let r = self.render.as_ref();
        let ms = |f: Option<f64>| f.map_or_else(none, |x| format!("{x:.1} ms"));
        let n = |f: fn(&RenderSample) -> u64| r.map_or_else(none, |r| f(r).to_string());
        format!(
            "{:?} {} (fill {}, target {}, burst {}, trim {}, underrun {}, rebuffers {}, \
             restarts {})",
            self.at,
            self.state,
            ms(r.and_then(|r| r.fill_ms)),
            ms(r.map(|r| r.target_ms)),
            ms(r.map(|r| r.burst_ms)),
            r.map_or_else(none, |r| format!("{:.1} ppm", r.delta_ppm)),
            n(|r| r.underrun),
            n(|r| r.rebuffers),
            n(|r| r.restarts),
        )
    }
}

/// A summary of [`Overshoots`] over a window (story 123304): the count of
/// [`BREAKING_STALL`] or more, the count of [`STALL`] or more, and the worst
/// (`None`: under [`BREAKING_STALL`], the shorter ones are not listed).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pauses {
    pub breaking: usize,
    pub stalls: usize,
    pub worst: Option<Duration>,
}

impl Pauses {
    /// The entries of `o` that end at `from` or later; `None` takes the
    /// whole record, and then the worst is exact ([`Overshoots::worst`]).
    pub fn since(o: &Overshoots, from: Option<Instant>) -> Self {
        let origin = o.start.unwrap_or_else(Instant::now);
        let kept: Vec<Duration> = o
            .breaking
            .iter()
            .filter(|(end, _)| from.is_none_or(|f| origin + *end >= f))
            .map(|(_, over)| *over)
            .collect();
        let worst = match from {
            None => Some(o.worst),
            Some(_) => kept.iter().max().copied(),
        };
        Self {
            breaking: kept.len(),
            stalls: kept.iter().filter(|d| **d >= STALL).count(),
            worst,
        }
    }

    /// "N >= 10ms, M >= 20ms, worst W ms" or "..., worst under 10ms".
    pub fn text(&self) -> String {
        let worst = self.worst.map_or(format!("under {BREAKING_STALL:?}"), |w| {
            format!("{:.1} ms", w.as_secs_f64() * 1e3)
        });
        format!(
            "{} >= {BREAKING_STALL:?}, {} >= {STALL:?}, worst {worst}",
            self.breaking, self.stalls
        )
    }
}

/// Whether a telemetry sample stamped `at_ns` counts as produced after the
/// reopen (story 123304): `reopen_ns` is [`ReopenWatch::reopen_ns`], the
/// poller's `monotonic_ns()` at its first read of the reopen, 0 before. The
/// poller reads the reopen late by at most its worst gap, so a sample stamped
/// after it was produced after the reopen.
pub fn after_reopen(at_ns: u64, reopen_ns: u64) -> bool {
    reopen_ns != 0 && at_ns > reopen_ns
}

/// How many `(at_ns, state)` samples were produced after the reopen
/// ([`after_reopen`]) and are not "Streaming" (the column of
/// `manual_device_loss_with_a_bursty_sender`).
pub fn not_streaming_after_reopen<'a>(
    samples: impl Iterator<Item = (u64, &'a str)>,
    reopen_ns: u64,
) -> usize {
    samples
        .filter(|(at, state)| after_reopen(*at, reopen_ns) && *state != "Streaming")
        .count()
}

/// The `REOPEN` line of one device-loss test: `outcome` ("Streaming again
/// after 3s", "reopened after 1s") and every part of the record, or `none`.
pub fn reopen_line(test: &str, outcome: &str, r: &ReopenRecord) -> String {
    let opt = |d: Option<Duration>| d.map_or("none".to_owned(), |d| format!("{d:?}"));
    let stop = r.stop.map_or("none".to_owned(), |(s, seen)| {
        format!("({s}) requested {} seen {seen:?}", opt(r.requested))
    });
    let reopened = r.reopened.map_or("none".to_owned(), |(at, passes)| {
        format!("{at:?}, service passes {passes}")
    });
    let after = r.after_stop().unwrap_or_else(|| "unknown".to_owned());
    let tick = r.mean_tick().map_or("none".to_owned(), |d| {
        format!("{:.1} ms", d.as_secs_f64() * 1e3)
    });
    let sender = r
        .sender
        .map_or(String::new(), |p| format!("; sender pauses {}", p.text()));
    let monitor = r
        .monitor
        .map_or(String::new(), |p| format!("; monitor {}", p.text()));
    let samples = r.samples.as_ref().map_or(String::new(), |v| {
        let list: Vec<String> = v.iter().map(ReopenSample::text).collect();
        let list = if list.is_empty() {
            "none".to_owned()
        } else {
            list.join(", ")
        };
        format!("; samples {list}")
    });
    format!(
        "REOPEN {test}: {outcome}; closed {}; stop {stop}; reopened {reopened} (after the \
         stop {after}); mean host tick {tick}; poller worst gap {:?}{sender}{monitor}{samples}",
        opt(r.closed),
        r.worst_gap
    )
}

/// Writes `line` uncaptured (and a `::warning` under GitHub Actions) when
/// `took` is 4/5 of `limit` or more, and for every run with
/// [`SHUTDOWN_RECORDS_VAR`] set.
pub fn print_reopen(line: &str, took: Duration, limit: Duration) {
    let near = took >= limit * 4 / 5;
    if near || std::env::var_os(SHUTDOWN_RECORDS_VAR).is_some() {
        let _ = writeln!(std::io::stderr(), "{line}");
    }
    if near && std::env::var_os("GITHUB_ACTIONS").is_some() {
        let _ = writeln!(std::io::stderr(), "::warning title=reopen slow::{line}");
    }
}

/// Watches one device loss from a thread that polls every
/// [`REOPEN_POLL`] (story 3148b6): the close, the lost WAV sink's stop
/// record (read by path before the reopen replaces it) and the reopen. It
/// holds no lock of the server between reads. Start it before
/// `report_device_lost()`; dropping it stops the thread.
pub struct ReopenWatch<'s> {
    stop: Arc<AtomicBool>,
    /// `monotonic_ns()` at the first read of the reopen; 0 before.
    reopen_ns: Arc<AtomicU64>,
    thread: Option<ScopedJoinHandle<'s, Seen>>,
}

/// What the [`ReopenWatch`] thread saw: when it first read the close, the
/// stop record and the reopen; the stop record; `service_passes` at the
/// reopen; the longest time between the starts of two passes.
type Seen = ([Option<Instant>; 3], Option<StopDelays>, u64, Duration);

impl<'s> ReopenWatch<'s> {
    pub fn start<'e>(s: &'s Scope<'s, 'e>, h: &'e ServerHandle, wav: &'e Path) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let reopen_ns = Arc::new(AtomicU64::new(0));
        let stamp = Arc::clone(&reopen_ns);
        let thread = s.spawn(move || {
            let (mut at, mut record, mut passes, mut gap): Seen =
                ([None; 3], None, 0, Duration::ZERO);
            let (mut stopping, mut last): (Option<Instant>, Option<Instant>) = (None, None);
            loop {
                let now = Instant::now();
                if let Some(l) = last.replace(now) {
                    gap = gap.max(now - l);
                }
                if at[0].is_none() && h.device_rate().is_none() {
                    at[0] = Some(now);
                }
                if at[1].is_none()
                    && let Some(d) = wav_sink_stop_delays(wav)
                {
                    at[1] = Some(now);
                    record = Some(d);
                }
                if at[2].is_none() {
                    let st = h.stats();
                    if st.device_opens == 2 {
                        stamp.store(monotonic_ns(), Ordering::Release);
                        at[2] = Some(now);
                        passes = st.service_passes;
                    }
                }
                let done = at.iter().all(Option::is_some)
                    || (flag.load(Ordering::Acquire)
                        && now - *stopping.get_or_insert(now) >= REOPEN_GRACE);
                if done {
                    return (at, record, passes, gap);
                }
                std::thread::sleep(REOPEN_POLL);
            }
        });
        Self {
            stop,
            reopen_ns,
            thread: Some(thread),
        }
    }

    /// `monotonic_ns()` when the watch first read the reopen
    /// (`device_opens == 2`), 0 before: late by at most the poller's gap
    /// (story 123304, [`after_reopen`]).
    pub fn reopen_ns(&self) -> u64 {
        self.reopen_ns.load(Ordering::Acquire)
    }

    /// Stops the watch and returns the record, as durations from `t`; `t_ns`
    /// is `monotonic_ns()` at the same request, for the stop's own request
    /// time.
    pub fn finish(mut self, t: Instant, t_ns: u64) -> ReopenRecord {
        self.stop.store(true, Ordering::Release);
        let (at, stop, passes, worst_gap) = self
            .thread
            .take()
            .expect("running")
            .join()
            .expect("the reopen watch");
        let rel = |i: usize| at[i].map(|x| x.saturating_duration_since(t));
        ReopenRecord {
            closed: rel(0),
            stop: stop.zip(rel(1)),
            requested: stop.map(|s| Duration::from_nanos(s.requested_ns.saturating_sub(t_ns))),
            reopened: rel(2).map(|d| (d, passes)),
            samples: None,
            sender: None,
            monitor: None,
            worst_gap,
        }
    }
}

impl Drop for ReopenWatch<'_> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// The GitHub Actions warning annotation for a retry, when `github_actions`
/// is true (the `GITHUB_ACTIONS` variable is set), else `None`. The tests
/// print it beside their `RETRY` line so a retry shows in the job summary.
pub fn retry_warning(title: &str, why: &str, github_actions: bool) -> Option<String> {
    github_actions.then(|| format!("::warning title={title}::{why}"))
}
