//! The underrun chain after a fill-bound re-prime on a wrong fill reading
//! (story 10ae96; a71b96 loaded-batch runs 2 and 124).
//!
//! Every run is 48 kHz +100 ppm with capture 48 (the tone sender's 1 ms
//! datagrams) and render 480 (the WAV sink), 60 s long, the first
//! disturbance at [`STALL_AT_S`]. R1 drives the render side with short
//! stalls caught up 100 µs apart (`StallPattern::CatchUp` /
//! `CatchUpPause`) and the sender with network holds (`sim::Hold`), in the
//! delay patterns of the two records and around `RENDER_GAP_NS`; it asks
//! whether any of them leaves the DLL fill reading above the ring when the
//! fill bound re-primes. R2 starts from a known estimator error, the
//! §5.6.2 limit G2 of story 3c5627 (a 0.4 s stall caught up at 9400 µs
//! with a 45 ms pause after 26 overdue blocks), and measures the
//! consequence alone. R2 is printed, not asserted.
//!
//! Counted per run (story 10ae96 R1), with `t_rb` the first re-buffered
//! block at or after 30 s (or the end of the last catch-up):
//! `u_pre` underruns from 30 s to `t_rb`; `u_chain` underruns in
//! `(t_rb, t_rb + 10 s]`; the re-buffers from 30 s with their cause
//! (`F` fill bound, `R` refill) and the time from the first to the
//! second; `yhat`, the largest `|Ŷ − Y|` from `POINT_AGAIN_S` after the
//! last catch-up ends and the time from that end to its last block above
//! `FILL_BOUND_MS`; `read_err`, the DLL fill minus the ring fill
//! `W − (R + φ)`, as the minimum over each 0.1 s of Streaming blocks (the
//! minimum removes the arrival sawtooth): its largest magnitude after the
//! last catch-up ends, and its value at the first Primed block after
//! `t_rb`; `clip`, at each Primed block after a re-buffer, `fill −
//! target`, `avail − W_low` and whether the skip was clipped to the
//! second; `ring`, `W − (R + φ) − W_low` at the first Streaming block
//! after that Primed block.

use std::fmt::Write as _;

use lanmixer_dsp::clock::{FILL_BOUND_HOLD_S, FILL_BOUND_MS};
use lanmixer_dsp::plc::{Cause, StreamState};

use crate::render_stall::{POINT_AGAIN_S, STALL_AT_S, YHAT_BOUND_MS};
use crate::report::{Table, f};
use crate::scenarios::{Drift, matrix_config};
use crate::sim::{Config, FS_OUT, Hold, Reading, RenderStall, StallPattern, Trace};

/// Length of a run, s.
pub const DURATION_S: f64 = 60.0;
/// Capture block: the tone sender's 1 ms datagrams.
pub const CAPTURE: u32 = 48;
/// Render block: the WAV sink's 10 ms.
pub const RENDER: u32 = 480;
/// The window after `t_rb` in which `u_chain` is counted, s.
pub const CHAIN_S: f64 = 10.0;
/// Healthy: at most this many underruns in the chain window.
pub const HEALTHY_U_CHAIN: usize = 2;
/// Healthy: the `read_err` after the last catch-up ends stays within
/// this of the run's own mean over 10 to 30 s (`Chain::read_err_dev_ms`;
/// the mean is +0.44 to +0.50 ms at 1 ms datagrams, so an absolute bound
/// would fail undisturbed runs), ms.
pub const HEALTHY_READ_ERR_MS: f64 = 1.0;
/// Reproduced: at least this many underruns in the chain window.
pub const REPRODUCED_U_CHAIN: usize = 20;
/// R1 cells that are printed, not asserted (they fail a healthy bound in
/// some seed of the full set).
pub const PRINTED: &[&str] = &[];
/// The overdue-block spacing of every R1 catch-up, ns.
const FAST_NS: u64 = 100_000;
/// Bin of the `read_err` minimum, ns.
const READ_BIN_NS: u64 = 100_000_000;

/// One cell.
#[derive(Debug, Clone)]
pub struct Case {
    pub name: String,
    pub stalls: Vec<RenderStall>,
    pub holds: Vec<Hold>,
    /// R2: printed, never asserted.
    pub r2: bool,
}

fn ms_ns(ms: f64) -> u64 {
    (ms * 1e6).round() as u64
}

fn catch_up(at_s: f64, len_ms: f64) -> RenderStall {
    RenderStall {
        at_s,
        len_s: len_ms / 1000.0,
        pattern: StallPattern::CatchUp {
            spacing_ns: FAST_NS,
        },
    }
}

fn paused(at_s: f64, len_ms: f64, pause_ms: f64, after_blocks: u64) -> RenderStall {
    RenderStall {
        at_s,
        len_s: len_ms / 1000.0,
        pattern: StallPattern::CatchUpPause {
            spacing_ns: FAST_NS,
            pause_ns: ms_ns(pause_ms),
            after_blocks,
            second: None,
        },
    }
}

fn hold(at_s: f64, gap_ms: f64) -> Hold {
    Hold {
        at_s,
        gap_ns: ms_ns(gap_ms),
    }
}

/// Base: one 50 ms stall caught up back to back, one 16 ms hold at
/// `hold_off_s` from the stall start (`None`: no hold).
fn base(hold_off_s: Option<f64>) -> Case {
    let h = hold_off_s.map_or_else(|| "no hold".to_string(), |o| format!("16ms hold {o:+.1}s"));
    Case {
        name: format!("base 50ms stall, {h}"),
        stalls: vec![catch_up(STALL_AT_S, 50.0)],
        holds: hold_off_s
            .map(|o| vec![hold(STALL_AT_S + o, 16.0)])
            .unwrap_or_default(),
        r2: false,
    }
}

/// The base cell of the default run: the hold at the stall start.
pub fn reference() -> Case {
    base(Some(0.0))
}

/// The 29 R1 cells.
pub fn r1_cases() -> Vec<Case> {
    let mut out: Vec<Case> = [None, Some(-0.2), Some(0.0), Some(0.3)]
        .into_iter()
        .map(base)
        .collect();
    // `Timing::wake` holds back the first block due at or after the stall
    // start until the stall ends, so a stall of `len` gives a block gap of
    // `len` to `len + T_block` (10 ms here): 99 and 100 ms are not a pair
    // on either side of `RENDER_GAP_NS` (both can give 100 ms or more);
    // 30 and 60 ms never reach it, 115 ms always does.
    for len in [30.0, 60.0, 99.0, 100.0, 115.0] {
        out.push(Case {
            name: format!("sweep {len:.0}ms stall, 16ms hold +0.0s"),
            stalls: vec![catch_up(STALL_AT_S, len)],
            holds: vec![hold(STALL_AT_S, 16.0)],
            r2: false,
        });
    }
    // Run 2: 44 ms, then 49 ms starting 82 ms after the first ends.
    out.push(Case {
        name: "run 2: 44ms, 49ms 82ms later, 16ms hold".into(),
        stalls: vec![
            catch_up(STALL_AT_S, 44.0),
            catch_up(STALL_AT_S + 0.044 + 0.082, 49.0),
        ],
        holds: vec![hold(STALL_AT_S, 16.0)],
        r2: false,
    });
    // Run 124: 37 ms; 0.74 s later 57 ms with a 27 ms pause after one
    // overdue block; holds of 12, 16, 12, 12 ms 0.2 s apart.
    out.push(Case {
        name: "run 124: 37ms, 57ms+27ms pause 0.74s later, 4 holds".into(),
        stalls: vec![
            catch_up(STALL_AT_S, 37.0),
            paused(STALL_AT_S + 0.74, 57.0, 27.0, 1),
        ],
        holds: [12.0, 16.0, 12.0, 12.0]
            .iter()
            .enumerate()
            .map(|(i, &g)| hold(STALL_AT_S + 0.2 * i as f64, g))
            .collect(),
        r2: false,
    });
    // The driver's unrecorded window: short pauses in a fast catch-up
    // after a render gap.
    for len in [100.0, 115.0] {
        for pause in [27.0, 45.0, 49.0] {
            for after in [1, 2, 5] {
                out.push(Case {
                    name: format!("gap {len:.0}ms, {pause:.0}ms pause after {after}, 16ms hold"),
                    stalls: vec![paused(STALL_AT_S, len, pause, after)],
                    holds: vec![hold(STALL_AT_S, 16.0)],
                    r2: false,
                });
            }
        }
    }
    out
}

/// R2: the 3c5627 limit G2 (SPEC §5.6.2): a 0.4 s stall, overdue blocks
/// 9400 µs apart, a 45 ms pause after 26; and the same after a 16 ms
/// network hold at 20 s, which raises the target to about 40 ms as in the
/// records (run 2: target 39.8 ms, `W_low` about 12.7 ms), so that the
/// ring at `W_low` is more than `FILL_BOUND_MS` below the target.
pub fn r2_cases() -> Vec<Case> {
    let g2 = r2_case();
    let mut held = g2.clone();
    held.name = "R2 G2 after a 16ms hold at 20s".into();
    held.holds = vec![hold(20.0, 16.0)];
    vec![g2, held]
}

fn r2_case() -> Case {
    Case {
        name: "R2 G2: 400ms stall, 9400us, 45ms pause after 26".into(),
        stalls: vec![RenderStall {
            at_s: STALL_AT_S,
            len_s: 0.4,
            pattern: StallPattern::CatchUpPause {
                spacing_ns: 9_400_000,
                pause_ns: ms_ns(45.0),
                after_blocks: 26,
                second: None,
            },
        }],
        holds: Vec::new(),
        r2: true,
    }
}

/// The config of `case` for `seed` (its name seeds the RNG).
pub fn config(case: &Case, seed: u64) -> Config {
    let mut cfg = matrix_config(Drift::Plus100, CAPTURE, RENDER, seed);
    cfg.name = format!("rebuffer chain {}", case.name);
    cfg.duration_s = DURATION_S;
    cfg.render_stalls.clone_from(&case.stalls);
    cfg.holds.clone_from(&case.holds);
    cfg
}

/// A re-buffer from 30 s on.
#[derive(Debug, Clone, Copy)]
pub struct Rebuffer {
    pub t_s: f64,
    /// Requested by the fill bound (else the refill).
    pub fill_bound: bool,
    /// The first Primed block after it (before the next re-buffer).
    pub primed: Option<Clip>,
    /// Underruns in the 10 s after it.
    pub u_10s: usize,
}

/// A Primed block after `t_rb`.
#[derive(Debug, Clone, Copy)]
pub struct Clip {
    /// `fill − target`, ms.
    pub excess_ms: f64,
    /// `avail − W_low`, ms.
    pub room_ms: f64,
    /// The skip was limited by `W_low`.
    pub clipped: bool,
    /// `W − (R + φ) − W_low` at the first Streaming block after it, ms.
    pub ring_ms: Option<f64>,
    /// The DLL fill minus the ring fill at it, ms.
    pub read_err_ms: Option<f64>,
}

/// What one run measured.
#[derive(Debug, Clone)]
pub struct Chain {
    pub seed: u64,
    pub locked_at_30: bool,
    pub u_pre: usize,
    pub u_chain: usize,
    pub rbs: Vec<Rebuffer>,
    /// Time from the first re-buffer to the second, s.
    pub rb_gap_s: Option<f64>,
    /// Largest `|Ŷ − Y|` from `POINT_AGAIN_S` after the last catch-up, ms.
    pub yhat_ms: f64,
    /// From the last catch-up end to the last block with `|Ŷ − Y|` above
    /// `FILL_BOUND_MS`, s (0: never above).
    pub yhat_over_s: f64,
    /// The `read_err` of largest magnitude after the last catch-up, ms.
    pub read_err_ms: f64,
    /// The mean `read_err` over 10 to 30 s (before any disturbance), ms:
    /// the reading's own offset from the ring in an undisturbed run.
    pub read_err_base_ms: f64,
    /// The `read_err` after the last catch-up minus `read_err_base_ms`,
    /// the one of largest magnitude, ms: what the healthy bound judges.
    pub read_err_dev_ms: f64,
    /// The Primed blocks after `t_rb`.
    pub clips: Vec<Clip>,
    /// The end of the last catch-up, s.
    pub t_end_s: f64,
    /// Underruns after the end of the last catch-up.
    pub u_after_end: usize,
    /// The last underrun of the run, s from the end of the last catch-up.
    pub last_ur_s: Option<f64>,
    /// Concealing → Stalled on the debt limit from 30 s (each one restarts
    /// the timeline and re-primes; not counted in `restarts`).
    pub debt_limits: usize,
    /// The breaks by phase: [catch-up (30 s to its end), end of the
    /// catch-up to the first fill-bound re-buffer after it, from that
    /// re-buffer on].
    pub phases: [Phase; 3],
    /// The last Primed block with a clipped skip, s from the end of the
    /// last catch-up.
    pub last_clip_s: Option<f64>,
    /// How the break of the last underrun ended, and what the loop saw.
    pub last_break: Option<LastBreak>,
    /// Catch-ups seen (`Trace::catch_up_ends`) and stalls configured.
    pub catch_ups: (usize, usize),
    /// Holds applied and holds configured.
    pub holds: (usize, usize),
}

/// The breaks of one phase of a run.
#[derive(Debug, Clone, Copy, Default)]
pub struct Phase {
    pub underruns: usize,
    /// Concealing → Stalled on the debt limit (then a restart and a Primed
    /// block).
    pub debt_limits: usize,
    /// Concealing → Streaming, the debt covered (no skip).
    pub resumes: usize,
    /// Primed blocks whose skip was clipped to `W_low`.
    pub clipped: usize,
}

/// The last break of a run (the one its last underrun started).
#[derive(Debug, Clone, Copy)]
pub struct LastBreak {
    /// "resumed", "primed" (skip not clipped), "primed clipped", or
    /// "open" (still silent at the end of the run).
    pub ended_by: &'static str,
    /// `e_f` at the underrun, ms.
    pub e_f_ms: f64,
    /// The DLL fill minus the ring fill at the underrun, ms.
    pub read_err_ms: Option<f64>,
    /// Mean `W − (R + φ) − W_low` over the Streaming blocks 1 to 3 s after
    /// the underrun, ms.
    pub ring_after_ms: Option<f64>,
}

impl Chain {
    pub fn fill_bound_rebuffers(&self) -> usize {
        self.rbs.iter().filter(|r| r.fill_bound).count()
    }

    /// The healthy bounds of story 10ae96 R3 (with the lock at 30 s).
    pub fn failures(&self) -> Vec<String> {
        let mut v = Vec::new();
        if !self.locked_at_30 {
            v.push("not locked at 30 s".to_string());
        }
        // Not vacuous: every stall was seen and caught up, every hold
        // applied.
        if self.catch_ups.0 != self.catch_ups.1 {
            v.push(format!(
                "{} catch-up ends for {} stalls",
                self.catch_ups.0, self.catch_ups.1
            ));
        }
        if self.holds.0 != self.holds.1 {
            v.push(format!(
                "{} holds applied of {}",
                self.holds.0, self.holds.1
            ));
        }
        if self.u_chain > HEALTHY_U_CHAIN {
            v.push(format!("u_chain {} > {HEALTHY_U_CHAIN}", self.u_chain));
        }
        if self.yhat_ms.is_nan() || self.yhat_ms > YHAT_BOUND_MS {
            v.push(format!("yhat {:.4} ms > {YHAT_BOUND_MS}", self.yhat_ms));
        }
        if self.fill_bound_rebuffers() > 0 {
            v.push(format!(
                "{} fill-bound re-prime(s)",
                self.fill_bound_rebuffers()
            ));
        }
        if self.read_err_dev_ms.is_nan() || self.read_err_dev_ms.abs() > HEALTHY_READ_ERR_MS {
            v.push(format!(
                "read_err {:.3} ms from its base beyond +-{HEALTHY_READ_ERR_MS}",
                self.read_err_dev_ms
            ));
        }
        v
    }

    pub fn healthy(&self) -> bool {
        self.failures().is_empty()
    }

    /// Story 10ae96 R3 "reproduced": `u_chain ≥ 20` after a fill-bound
    /// re-prime whose skip was clipped with a reading error of
    /// `FILL_BOUND_MS` or more at the Primed block.
    pub fn reproduced(&self) -> bool {
        self.rbs.iter().any(|r| {
            r.fill_bound
                && r.u_10s >= REPRODUCED_U_CHAIN
                && r.primed
                    .is_some_and(|c| c.clipped && c.read_err_ms.is_some_and(|e| e >= FILL_BOUND_MS))
        })
    }

    pub fn verdict(&self) -> &'static str {
        if self.reproduced() {
            "REPRODUCED"
        } else if self.healthy() {
            "healthy"
        } else {
            "finding"
        }
    }
}

fn secs(ns: u64) -> f64 {
    ns as f64 / 1e9
}

fn ns(s: f64) -> u64 {
    (s * 1e9).round() as u64
}

/// The minimum of `fill − ring` over each 0.1 s of blocks that start in
/// Streaming within `[from_ns, to_ns)`, input frames, in time order.
fn read_err_bins(tr: &Trace, rd: &[Reading], from_ns: u64, to_ns: u64) -> Vec<f64> {
    let mut out: Vec<(u64, f64)> = Vec::new();
    for (b, r) in tr.blocks.iter().zip(rd) {
        if b.t_ns < from_ns || b.t_ns >= to_ns || b.before != StreamState::Streaming {
            continue;
        }
        let Some(fill) = r.fill_frames else { continue };
        let e = fill - r.ring_frames;
        let bin = b.t_ns / READ_BIN_NS;
        match out.last_mut() {
            Some((k, m)) if *k == bin => *m = m.min(e),
            _ => out.push((bin, e)),
        }
    }
    out.into_iter().map(|(_, e)| e).collect()
}

/// The value of largest magnitude (NaN for none).
fn largest(v: &[f64]) -> f64 {
    v.iter().copied().fold(f64::NAN, |a, x| {
        if a.is_nan() || x.abs() > a.abs() {
            x
        } else {
            a
        }
    })
}

/// Measures one run ([`crate::sim::run_with_readings`]).
pub fn measure((tr, rd): &(Trace, Vec<Reading>)) -> Chain {
    let fs_in = f64::from(tr.cfg.fs_in);
    let to_ms = |frames: f64| frames / fs_in * 1000.0;
    let at = ns(STALL_AT_S);
    let blocks = &tr.blocks;
    let locked_at_30 = blocks
        .iter()
        .rev()
        .find(|b| b.t_ns < at)
        .is_some_and(|b| b.locked_once);
    // The end of the last catch-up (the first block not held back).
    let t_end = tr
        .catch_up_ends
        .last()
        .and_then(|&j| usize::try_from(j).ok())
        .and_then(|j| blocks.get(j))
        .map_or(at, |b| b.t_ns);
    let rb_idx: Vec<usize> = (0..blocks.len())
        .filter(|&i| blocks[i].t_ns >= at && blocks[i].rebuffered)
        .collect();
    let underruns = |from: u64, to: u64| {
        blocks
            .iter()
            .filter(|b| b.underrun && b.t_ns > from && b.t_ns <= to)
            .count()
    };
    // A Primed block: the skip's inputs and what followed.
    let clip_at = |i: usize| -> Option<Clip> {
        let p = rd[i].prime?;
        let ring_ms = blocks[i + 1..]
            .iter()
            .find(|b| b.before == StreamState::Streaming)
            .and_then(|b| b.raw_above_wlow)
            .map(to_ms);
        Some(Clip {
            excess_ms: to_ms(p.excess),
            room_ms: to_ms(p.room),
            clipped: p.excess > 0.0 && p.skip < p.excess,
            ring_ms,
            read_err_ms: rd[i].fill_frames.map(|f| to_ms(f - rd[i].ring_frames)),
        })
    };
    let rbs: Vec<Rebuffer> = rb_idx
        .iter()
        .enumerate()
        .map(|(k, &i)| {
            let next = rb_idx.get(k + 1).copied().unwrap_or(blocks.len());
            Rebuffer {
                t_s: secs(blocks[i].t_ns),
                // The hold alone: the spacing is not checked, so a refill
                // in a block whose hold is also full counts as a fill-bound
                // re-prime. That errs toward failing a healthy cell.
                fill_bound: rd[i].fill_bound_hold_s >= FILL_BOUND_HOLD_S,
                primed: (i + 1..next)
                    .find(|&j| blocks[j].cause == Some(Cause::Primed))
                    .and_then(clip_at),
                u_10s: underruns(blocks[i].t_ns, blocks[i].t_ns + ns(CHAIN_S)),
            }
        })
        .collect();
    let t_rb = rb_idx.first().map_or(t_end, |&i| blocks[i].t_ns);
    let u_pre = blocks
        .iter()
        .filter(|b| b.underrun && b.t_ns >= at && b.t_ns < t_rb)
        .count();
    let u_chain = underruns(t_rb, t_rb + ns(CHAIN_S));
    let rb_gap_s = (rbs.len() >= 2).then(|| rbs[1].t_s - rbs[0].t_s);
    let u_after_end = underruns(t_end, u64::MAX);
    let last_ur_s = blocks
        .iter()
        .rev()
        .find(|b| b.underrun && b.t_ns >= at)
        .map(|b| secs(b.t_ns) - secs(t_end));
    let debt_limits = blocks
        .iter()
        .filter(|b| b.t_ns >= at && b.cause == Some(Cause::DebtLimit))
        .count();

    // yhat.
    let yhat_from = t_end + ns(POINT_AGAIN_S);
    let yhat_of = |b: &crate::sim::Blk| b.yhat_err.map(|y| y / f64::from(FS_OUT) * 1000.0);
    let yhat_ms = blocks
        .iter()
        .filter(|b| b.t_ns > yhat_from)
        .map(|b| yhat_of(b).map_or(f64::INFINITY, f64::abs))
        .fold(0.0, f64::max);
    let yhat_over_s = blocks
        .iter()
        .rev()
        .filter(|b| b.t_ns >= t_end)
        .find(|b| yhat_of(b).is_some_and(|y| y.abs() > FILL_BOUND_MS))
        .map_or(0.0, |b| secs(b.t_ns) - secs(t_end));

    // read_err.
    let after = read_err_bins(tr, rd, t_end, u64::MAX);
    let read_err_ms = to_ms(largest(&after));
    let base = read_err_bins(tr, rd, ns(10.0), at);
    let read_err_base_ms = to_ms(base.iter().sum::<f64>() / base.len() as f64);
    let dev: Vec<f64> = after.iter().map(|&e| to_ms(e) - read_err_base_ms).collect();
    let read_err_dev_ms = largest(&dev);

    // The Primed blocks after t_rb (only after a re-buffer).
    let clips: Vec<Clip> = if rb_idx.is_empty() {
        Vec::new()
    } else {
        (0..blocks.len())
            .filter(|&i| blocks[i].t_ns > t_rb && blocks[i].cause == Some(Cause::Primed))
            .filter_map(clip_at)
            .collect()
    };

    // The breaks by phase.
    let t_fb = rb_idx
        .iter()
        .find(|&&i| blocks[i].t_ns >= t_end && rd[i].fill_bound_hold_s >= FILL_BOUND_HOLD_S)
        .map_or(u64::MAX, |&i| blocks[i].t_ns);
    let mut phases = [Phase::default(); 3];
    let mut last_clip = None;
    for (i, b) in blocks.iter().enumerate().filter(|(_, b)| b.t_ns >= at) {
        let ph = &mut phases[if b.t_ns < t_end {
            0
        } else if b.t_ns < t_fb {
            1
        } else {
            2
        }];
        ph.underruns += usize::from(b.underrun);
        match b.cause {
            Some(Cause::DebtLimit) => ph.debt_limits += 1,
            Some(Cause::Resumed) => ph.resumes += 1,
            Some(Cause::Primed)
                if rd[i]
                    .prime
                    .is_some_and(|p| p.excess > 0.0 && p.skip < p.excess) =>
            {
                ph.clipped += 1;
                last_clip = Some(secs(b.t_ns) - secs(t_end));
            }
            _ => {}
        }
    }
    let last_break = blocks
        .iter()
        .rposition(|b| b.underrun && b.t_ns >= at)
        .map(|i| {
            let end = blocks[i + 1..]
                .iter()
                .enumerate()
                .find(|(_, b)| b.after == StreamState::Streaming)
                .map(|(k, b)| (i + 1 + k, b.cause));
            let ended_by = match end {
                None => "open",
                Some((_, Some(Cause::Resumed))) => "resumed",
                Some((k, Some(Cause::Primed)))
                    if rd[k]
                        .prime
                        .is_some_and(|p| p.excess > 0.0 && p.skip < p.excess) =>
                {
                    "primed clipped"
                }
                Some((_, Some(Cause::Primed))) => "primed",
                Some(_) => "other",
            };
            let (t0, t1) = (blocks[i].t_ns + ns(1.0), blocks[i].t_ns + ns(3.0));
            let ring: Vec<f64> = blocks
                .iter()
                .filter(|b| b.t_ns >= t0 && b.t_ns < t1)
                .filter_map(|b| b.raw_above_wlow)
                .collect();
            LastBreak {
                ended_by,
                e_f_ms: blocks[i].e_f_ms,
                read_err_ms: rd[i].fill_frames.map(|f| to_ms(f - rd[i].ring_frames)),
                ring_after_ms: (!ring.is_empty())
                    .then(|| to_ms(ring.iter().sum::<f64>() / ring.len() as f64)),
            }
        });

    Chain {
        seed: tr.cfg.seed,
        phases,
        last_clip_s: last_clip,
        last_break,
        catch_ups: (tr.catch_up_ends.len(), tr.cfg.render_stalls.len()),
        holds: (tr.holds.len(), tr.cfg.holds.len()),
        locked_at_30,
        u_pre,
        u_chain,
        rbs,
        rb_gap_s,
        yhat_ms,
        yhat_over_s,
        read_err_ms,
        read_err_base_ms,
        read_err_dev_ms,
        clips,
        t_end_s: secs(t_end),
        u_after_end,
        last_ur_s,
        debt_limits,
    }
}

fn opt(x: Option<f64>, p: usize) -> String {
    x.map_or_else(|| "-".to_string(), |v| f(v, p))
}

fn rb_text(c: &Chain) -> String {
    if c.rbs.is_empty() {
        return "0".into();
    }
    let causes: Vec<&str> = c
        .rbs
        .iter()
        .map(|r| if r.fill_bound { "F" } else { "R" })
        .collect();
    format!("{} {}", c.rbs.len(), causes.join(""))
}

fn clip_text(c: &Chain) -> String {
    c.clips.first().map_or_else(
        || "-".to_string(),
        |k| {
            format!(
                "{}/{}/{}",
                f(k.excess_ms, 1),
                f(k.room_ms, 1),
                if k.clipped { "y" } else { "n" }
            )
        },
    )
}

/// The R1 columns of one run.
fn row(case: &str, c: &Chain) -> Vec<String> {
    let first = c.clips.first();
    vec![
        case.to_string(),
        c.seed.to_string(),
        if c.locked_at_30 { "y" } else { "n" }.into(),
        c.u_pre.to_string(),
        c.u_chain.to_string(),
        rb_text(c),
        opt(c.rb_gap_s, 2),
        f(c.yhat_ms, 4),
        f(c.yhat_over_s, 2),
        f(c.read_err_ms, 3),
        f(c.read_err_base_ms, 3),
        f(c.read_err_dev_ms, 3),
        opt(first.and_then(|k| k.read_err_ms), 2),
        clip_text(c),
        opt(first.and_then(|k| k.ring_ms), 2),
        c.verdict().into(),
    ]
}

const HEAD: [&str; 16] = [
    "case",
    "seed",
    "lk30",
    "u_pre",
    "u_chain",
    "rb",
    "rb_gap s",
    "yhat ms",
    "yhat>10 s",
    "read_err ms",
    "base ms",
    "dev ms",
    "read_err@P ms",
    "clip f-T/av-Wl/clip ms",
    "ring ms",
    "verdict",
];

/// The per-run table of `runs`.
pub fn table(runs: &[(&Case, &[Chain])], out: &mut String) {
    let mut t = Table::new(&HEAD);
    for (case, cs) in runs {
        for c in *cs {
            t.row(row(&case.name, c));
        }
    }
    t.render(out);
}

/// One summary row per cell: counts of healthy, finding and reproduced
/// seeds, and the worst value of each column over the seeds.
pub fn summary(all: &[(Case, Vec<Chain>)], out: &mut String) {
    let mut t = Table::new(&[
        "case",
        "seeds",
        "healthy",
        "finding",
        "repro",
        "u_pre max",
        "u_chain max",
        "F rb",
        "R rb",
        "yhat max ms",
        "|read_err| max ms",
        "base range ms",
        "|dev| max ms",
    ]);
    for (case, cs) in all {
        let healthy = cs.iter().filter(|c| c.healthy()).count();
        let repro = cs.iter().filter(|c| c.reproduced()).count();
        let worst_abs = |g: fn(&Chain) -> f64| cs.iter().map(|c| g(c).abs()).fold(0.0, f64::max);
        t.row(vec![
            case.name.clone(),
            cs.len().to_string(),
            healthy.to_string(),
            (cs.len() - healthy - repro).to_string(),
            repro.to_string(),
            cs.iter().map(|c| c.u_pre).max().unwrap_or(0).to_string(),
            cs.iter().map(|c| c.u_chain).max().unwrap_or(0).to_string(),
            cs.iter()
                .map(Chain::fill_bound_rebuffers)
                .sum::<usize>()
                .to_string(),
            cs.iter()
                .map(|c| c.rbs.len() - c.fill_bound_rebuffers())
                .sum::<usize>()
                .to_string(),
            f(worst_abs(|c| c.yhat_ms), 4),
            f(worst_abs(|c| c.read_err_ms), 3),
            format!(
                "{}..{}",
                f(
                    cs.iter()
                        .map(|c| c.read_err_base_ms)
                        .fold(f64::INFINITY, f64::min),
                    3
                ),
                f(
                    cs.iter()
                        .map(|c| c.read_err_base_ms)
                        .fold(f64::NEG_INFINITY, f64::max),
                    3
                )
            ),
            f(worst_abs(|c| c.read_err_dev_ms), 3),
        ]);
    }
    t.render(out);
}

/// R2's four answers per run, one row per re-buffer from 30 s: was the
/// skip of its Primed block clipped to `W_low` (`fill − target` against
/// `avail − W_low`), the reading error there, the ring above `W_low` at
/// the next Streaming block, and the underruns in the 10 s after it; and
/// per run, the underruns after the end of the catch-up, their rate up to
/// the last one, and the debt-limit restarts.
pub fn r2_answers(name: &str, cs: &[Chain], out: &mut String) {
    let mut t = Table::new(&[
        "seed",
        "rb",
        "cause",
        "t - end s",
        "primed f-T/av-Wl/clip ms",
        "read_err@P ms",
        "ring ms",
        "u 10 s after",
        "u after end",
        "last UR - end s",
        "UR/s after end",
        "debt-limit restarts",
    ]);
    for c in cs {
        let rate = c
            .last_ur_s
            .filter(|&l| l > 0.0)
            .map(|l| c.u_after_end as f64 / l);
        for (k, r) in c.rbs.iter().enumerate() {
            let first = k == 0;
            t.row(vec![
                c.seed.to_string(),
                (k + 1).to_string(),
                if r.fill_bound { "fill bound" } else { "refill" }.into(),
                f(r.t_s - c.t_end_s, 2),
                r.primed.map_or_else(
                    || "-".to_string(),
                    |p| {
                        format!(
                            "{}/{}/{}",
                            f(p.excess_ms, 1),
                            f(p.room_ms, 1),
                            if p.clipped { "y" } else { "n" }
                        )
                    },
                ),
                opt(r.primed.and_then(|p| p.read_err_ms), 2),
                opt(r.primed.and_then(|p| p.ring_ms), 2),
                r.u_10s.to_string(),
                if first {
                    c.u_after_end.to_string()
                } else {
                    String::new()
                },
                if first {
                    opt(c.last_ur_s, 2)
                } else {
                    String::new()
                },
                if first { opt(rate, 1) } else { String::new() },
                if first {
                    c.debt_limits.to_string()
                } else {
                    String::new()
                },
            ]);
        }
    }
    let _ = writeln!(out, "{name}: the consequence of a known estimator error");
    t.render(out);
}

/// R2 by phase: per run, the underruns, debt-limit restarts, resumes and
/// clipped Primed blocks of the catch-up, of the time from its end to the
/// first fill-bound re-buffer after it, and from that re-buffer on; the
/// last clipped Primed block and the last underrun (s from the end of the
/// catch-up); and how the last break ended, with `e_f` and the reading
/// error at its underrun and the ring above `W_low` 1 to 3 s after it.
pub fn r2_phases(name: &str, cs: &[Chain], out: &mut String) {
    let mut t = Table::new(&[
        "seed",
        "catch-up UR/DL/res/clip",
        "end..FB UR/DL/res/clip",
        "after FB UR/DL/res/clip",
        "last clip - end s",
        "last UR - end s",
        "last break ended by",
        "e_f there ms",
        "read_err there ms",
        "ring +1..3 s ms",
    ]);
    let ph = |p: &Phase| {
        format!(
            "{}/{}/{}/{}",
            p.underruns, p.debt_limits, p.resumes, p.clipped
        )
    };
    for c in cs {
        let lb = c.last_break;
        t.row(vec![
            c.seed.to_string(),
            ph(&c.phases[0]),
            ph(&c.phases[1]),
            ph(&c.phases[2]),
            opt(c.last_clip_s, 2),
            opt(c.last_ur_s, 2),
            lb.map_or("-", |l| l.ended_by).to_string(),
            opt(lb.map(|l| l.e_f_ms), 2),
            opt(lb.and_then(|l| l.read_err_ms), 2),
            opt(lb.and_then(|l| l.ring_after_ms), 2),
        ]);
    }
    let _ = writeln!(
        out,
        "{name}: breaks by phase (UR underruns, DL debt-limit restarts, res resumes, clip clipped Primed blocks; FB the first fill-bound re-buffer after the catch-up)"
    );
    t.render(out);
}
