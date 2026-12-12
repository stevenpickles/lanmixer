//! Story 7fd335: the silence of a timeline restart or re-buffer against
//! the tone test's priming bound (`tone_gap_limit` in
//! `crates/lanmixer/tests/server_runtime.rs`), on the real ingest and
//! `Mixer` path with network holds ([`Hold`]: the held datagrams are
//! released as one burst).
//!
//! Each case is one run of the 48 kHz + 100 ppm, 480/480 cell (seed 1)
//! with a 997 Hz tone on both channels. The judged holds start at
//! [`JUDGED_S`], after the first lock; some cases first raise the target
//! with one hold below 50 ms at [`RAISE_S`] (it re-buffers to a target of
//! about 72 ms). The output is measured in
//! 10 ms windows as the tone test measures its WAV (a window is loud above
//! `0.1 / (0.25/√2)` of the tone's full RMS); the silence is the longest
//! run of quiet windows between loud ones that starts in the judged span.
//! `n` is the `restarts + rebuffers` gained from the last block before the
//! first judged hold to the block that ends the silence (or 100 ms after
//! the last judged hold, if later), and `T` and `U`
//! are the larger `target_ms` and `burst_ms` of those two blocks, as the
//! tone test reads them from its bracketing samples.
//!
//! What the cases show (seed 1): `restarts` counts only a `Reset` that
//! takes effect in Streaming (SPEC §5.5.3). A hold longer than the fill
//! plus 50 ms ((i), (iii)) drains the ring first: the stream conceals,
//! stalls on 50 ms of debt and primes again on the restart `Reset`, which
//! counts one `underrun` and no restart (`n = 0`); its silence stays within
//! `cause + 30 ms` because the hold is the cause. Two 45 ms holds at the
//! idle fill ((ii)) underrun and re-buffer to the raised target (`n = 1`
//! from `rebuffers`). A hold of 50 ms or more but shorter than a raised
//! fill ((iv), (v)) ends the timeline while audio is still buffered: the
//! `Reset` reaches the stream in Streaming and counts `restarts`. A 52 ms
//! hold does not: the network thread checks the 50 ms timer on its 5 ms
//! poll, which can miss a 2 ms window, so those cases hold 58 ms.
//!
//! Case (vi) loses 58 ms of datagrams ([`DropWindow`]) instead of holding
//! them, so the sender resumes in real time with no backlog and Priming
//! must fill to `T` at the stream's rate. The gap between the neighbours
//! is 69.7 ms (the cause).
//! It counts one `underrun` and one restart (`n = 1`, `T` = 71.7 ms, `U` =
//! 48.0 ms) and measures 80 ms of silence against a bound of 229.5 ms:
//! within `cause + 30 ms` (99.7 ms), so it does not need the priming term
//! (story 95a11c, stopped there). Drops of 70 ms (79.9 ms of gap) and
//! 100 ms (119.7 ms) end in an `underrun` with no restart (`n = 0`) and
//! 90 and 130 ms of silence, `cause + 10 ms`; a second raising hold
//! changes none of the three rows.

use lanmixer_dsp::render::SlotTelemetry;

use crate::checks::{F_TH1, TONE_STRIP_DB, tone_amp};
use crate::harness::{self, DropWindow, Impair, PipeConfig, PipeTrace, Signal};
use crate::report;
use crate::scenarios::{self, Drift};
use crate::sim::Hold;

/// The raising hold, s (after the first lock of seed 1).
pub const RAISE_S: f64 = 20.0;
/// The raising hold's length, ms: below the 50 ms inter-arrival timer, so
/// it ends no timeline, and longer than the idle fill, so it underruns and
/// re-buffers to the raised target.
pub const RAISE_MS: f64 = 48.0;
/// Start of the judged holds, s.
pub const JUDGED_S: f64 = 30.0;
/// Run length, s.
const DURATION_S: f64 = 36.0;
/// The tone test's loud threshold over the full RMS of its tone (0.1 over
/// `0.25/√2`).
const LOUD_RATIO: f64 = 0.1 / (0.25 * std::f64::consts::FRAC_1_SQRT_2);
/// The priming term's block (`P`) and level window (`W`), ms.
const P_MS: f64 = 10.0;
const W_MS: f64 = 10.0;

/// One case.
#[derive(Debug, Clone, Copy)]
pub struct Case {
    pub name: &'static str,
    /// Raise the target first ([`RAISE_S`], [`RAISE_MS`]).
    pub raise: bool,
    /// The judged holds: (offset from [`JUDGED_S`], s; length, ms).
    pub holds: &'static [(f64, f64)],
    /// A window of lost datagrams from [`JUDGED_S`], ms: a sender that
    /// resumes in real time, with no backlog to release.
    pub drop_ms: Option<f64>,
    /// The counters the case gains, exactly (the run is deterministic):
    /// `underrun`, `restarts`, `rebuffers`.
    pub gained: (u64, u64, u64),
}

/// The cases of R4 (story 7fd335).
pub const CASES: [Case; 6] = [
    Case {
        name: "(i) one hold > fill + 50 ms",
        raise: false,
        holds: &[(0.0, 100.0)],
        drop_ms: None,
        gained: (1, 0, 0),
    },
    Case {
        name: "(ii) two holds < fill + 50 ms",
        raise: false,
        holds: &[(0.0, 45.0), (0.06, 45.0)],
        drop_ms: None,
        gained: (1, 0, 1),
    },
    Case {
        name: "(iii) (i) after a raise",
        raise: true,
        holds: &[(0.0, 150.0)],
        drop_ms: None,
        gained: (1, 0, 0),
    },
    Case {
        name: "(iv) one hold of 58 ms after a raise",
        raise: true,
        holds: &[(0.0, 58.0)],
        drop_ms: None,
        gained: (0, 1, 0),
    },
    Case {
        name: "(v) two holds of 58 ms after a raise",
        raise: true,
        holds: &[(0.0, 58.0), (0.3, 58.0)],
        drop_ms: None,
        gained: (0, 2, 0),
    },
    Case {
        name: "(vi) 58 ms lost after a raise, real-time sender",
        raise: true,
        holds: &[],
        drop_ms: Some(58.0),
        gained: (1, 1, 0),
    },
];

/// The run of `case`.
pub fn config(case: &Case) -> PipeConfig {
    let mut sim = scenarios::matrix_config(Drift::Plus100, 480, 480, 1);
    sim.duration_s = DURATION_S;
    let ns = |ms: f64| (ms * 1e6).round() as u64;
    if case.raise {
        sim.holds.push(Hold {
            at_s: RAISE_S,
            gap_ns: ns(RAISE_MS),
        });
    }
    for &(at, ms) in case.holds {
        sim.holds.push(Hold {
            at_s: JUDGED_S + at,
            gap_ns: ns(ms),
        });
    }
    PipeConfig {
        sim,
        impair: Impair::None,
        drop: case.drop_ms.map(|ms| DropWindow {
            from_ns: (JUDGED_S * 1e9) as u64,
            to_ns: (JUDGED_S * 1e9) as u64 + ns(ms),
        }),
        signal: Signal::Tones {
            l_hz: F_TH1,
            r_hz: F_TH1,
            amp: tone_amp(),
        },
        strip_gain_db: TONE_STRIP_DB,
        record: true,
    }
}

/// The tone test's bound (`tone_gap_limit`): `cause + 30 ms` for `n = 0`,
/// else `cause + (n − 1)·50 ms + n·(P + U + T + P + 2·W)`, never below
/// `cause + 30 ms`; ms.
///
/// The formula is written twice: `tone_gap_limit` in
/// `crates/lanmixer/tests/server_runtime.rs` is the other copy (its vectors
/// are in `tone_gap_limit_needs_a_stall`), and the test
/// `bound_ms_matches_the_tone_gap_limit_vectors` pins the two to the same
/// vectors.
pub fn bound_ms(cause_ms: f64, n: u64, t_ms: f64, u_ms: f64) -> f64 {
    let floor = cause_ms + 30.0;
    if n == 0 {
        return floor;
    }
    let n = n as f64;
    let priming = 2.0 * P_MS + u_ms + t_ms + 2.0 * W_MS;
    (cause_ms + (n - 1.0) * 50.0 + n * priming).max(floor)
}

/// What one case measured.
#[derive(Debug, Clone)]
pub struct Measured {
    pub name: &'static str,
    /// The judged holds as applied, ms (the gap between the datagrams
    /// around the drop window, for a case with one).
    pub holds_ms: Vec<f64>,
    /// The first lock came before the first judged hold.
    pub locked: bool,
    pub before: SlotTelemetry,
    pub after: SlotTelemetry,
    /// `restarts + rebuffers` gained.
    pub n: u64,
    pub t_ms: f64,
    pub u_ms: f64,
    /// Longest silence, ms, and its start (s).
    pub silence_ms: f64,
    pub at_s: f64,
    /// `max(50 ms, longest judged hold)`, ms.
    pub cause_ms: f64,
    pub bound_ms: f64,
}

/// Measures `pt`, the run of `case`.
pub fn measure(case: &Case, pt: &PipeTrace) -> Measured {
    let blocks = &pt.tr.blocks;
    let b = pt.tr.cfg.render as usize;
    assert_eq!(b, 480, "one 10 ms window per block");
    let judged_from = (JUDGED_S * 1e9) as u64;
    let applied: Vec<_> = pt
        .tr
        .holds
        .iter()
        .filter(|h| h.to_ns >= judged_from)
        .collect();
    assert_eq!(
        applied.len(),
        case.holds.len(),
        "{}: holds applied {:?}",
        case.name,
        pt.tr.holds
    );
    let mut holds_ms: Vec<f64> = applied
        .iter()
        .map(|h| (h.to_ns - h.from_ns) as f64 / 1e6)
        .collect();
    // Without a judged hold the span and the cause are the drop window's
    // neighbours: the last datagram before it and the first after it.
    let (from, to) = if let Some(h) = applied.first() {
        (h.from_ns, applied[applied.len() - 1].to_ns)
    } else {
        let span = pt
            .drop_applied
            .unwrap_or_else(|| panic!("{}: no hold and no drop window applied", case.name));
        holds_ms.push((span.1 - span.0) as f64 / 1e6);
        span
    };
    let levels: Vec<f64> = pt
        .out
        .chunks_exact(b)
        .map(|w| {
            let s: f64 = w.iter().map(|f| f64::from(f[0]).powi(2)).sum();
            (s / b as f64).sqrt()
        })
        .collect();
    let full = levels.iter().copied().fold(0.0, f64::max);
    let loud: Vec<bool> = levels.iter().map(|l| *l > LOUD_RATIO * full).collect();
    // Quiet runs between loud windows that start in [from − 50 ms, to + 1 s].
    let (lo, hi) = (from.saturating_sub(50_000_000), to + 1_000_000_000);
    let mut best: Option<(usize, usize)> = None;
    let mut i = 1;
    while i < loud.len() {
        if loud[i - 1] && !loud[i] {
            let start = i;
            while i < loud.len() && !loud[i] {
                i += 1;
            }
            let t = blocks[start].t_ns;
            if i < loud.len()
                && (lo..=hi).contains(&t)
                && best.is_none_or(|(s, e)| i - start > e - s)
            {
                best = Some((start, i));
            }
        } else {
            i += 1;
        }
    }
    // No quiet window: the silence is 0, and the counters are read 1 s
    // after the last hold.
    let (start, end) = best.unwrap_or_else(|| {
        let k = blocks
            .iter()
            .position(|x| x.t_ns >= hi)
            .unwrap_or(blocks.len() - 1);
        (k, k)
    });
    let k0 = blocks
        .iter()
        .rposition(|x| x.t_ns < from)
        .expect("a block before the hold");
    // The bracket ends with the silence, or 100 ms after the last judged
    // hold if later: a restart anywhere in it is credited to the silence,
    // as the tone test's 1 Hz bracket credits it.
    let k1 = blocks
        .iter()
        .position(|x| x.t_ns >= to + 100_000_000)
        .unwrap_or(blocks.len() - 1)
        .max(end);
    let (before, after) = (pt.tel[k0], pt.tel[k1]);
    let n = (after.restarts + after.rebuffers) - (before.restarts + before.rebuffers);
    let t_ms = before.target_ms.max(after.target_ms);
    let u_ms = before.burst_ms.max(after.burst_ms);
    let cause_ms = holds_ms.iter().copied().fold(50.0, f64::max);
    Measured {
        name: case.name,
        holds_ms,
        locked: blocks[k0].locked_once,
        before,
        after,
        n,
        t_ms,
        u_ms,
        silence_ms: 10.0 * (end - start) as f64,
        at_s: blocks[start].t_ns as f64 / 1e9,
        cause_ms,
        bound_ms: bound_ms(cause_ms, n, t_ms, u_ms),
    }
}

/// Runs and measures every case.
pub fn run_cases() -> Vec<Measured> {
    CASES
        .iter()
        .map(|c| measure(c, &harness::run(&config(c))))
        .collect()
}

/// The table: case, holds, counters gained, `n`, `T`, `U`, silence,
/// bound and margin.
pub fn table(ms: &[Measured], out: &mut String) {
    out.push_str("\n## Restart gap against the priming bound (story 7fd335)\n\n");
    let mut t = report::Table::new(&[
        "case",
        "holds ms",
        "fill before ms",
        "+underrun",
        "+restarts",
        "+rebuffers",
        "n",
        "T ms",
        "U ms",
        "silence ms",
        "at s",
        "cause ms",
        "bound ms",
        "margin ms",
    ]);
    for m in ms {
        let holds: Vec<String> = m.holds_ms.iter().map(|h| report::f(*h, 1)).collect();
        t.row(vec![
            m.name.into(),
            holds.join(" "),
            m.before.fill_ms.map_or("none".into(), |f| report::f(f, 1)),
            (m.after.underrun - m.before.underrun).to_string(),
            (m.after.restarts - m.before.restarts).to_string(),
            (m.after.rebuffers - m.before.rebuffers).to_string(),
            m.n.to_string(),
            report::f(m.t_ms, 1),
            report::f(m.u_ms, 1),
            report::f(m.silence_ms, 0),
            report::f(m.at_s, 3),
            report::f(m.cause_ms, 1),
            report::f(m.bound_ms, 1),
            report::f(m.bound_ms - m.silence_ms, 1),
        ]);
    }
    t.render(out);
}
