//! `SlotRenderer` stream scenarios end to end (6e253b): every scenario runs
//! encoded datagrams through ingest and the renderer, and asserts on the
//! output samples (phasor position and magnitude at the canonical position
//! of every output frame), on the applied gain levels (TH-14), on the
//! ring/ASRC probe and on `render_faults == 0`.

mod render_rig;

use std::sync::atomic::Ordering;

use lanmixer_dsp::clock::Mode;
use lanmixer_dsp::plc::{Cause, StreamState};
use render_rig::*;

const F48: u32 = 96;

/// The common end-of-scenario checks; returns the frames position-checked.
fn common(rig: &Rig) -> usize {
    rig.check_levels();
    rig.check_ring_probe();
    assert_eq!(rig.faults(), 0, "render_faults");
    let n = rig.check_phasor(0, 0.02);
    assert!(n > 0);
    n
}

fn find(rig: &Rig, from: usize, pred: impl Fn(&BlockRec) -> bool) -> Option<usize> {
    (from..rig.blocks.len()).find(|&i| pred(&rig.blocks[i]))
}

fn find_cause(rig: &Rig, from: usize, cause: Cause) -> usize {
    find(rig, from, |b| b.rep.cause == Some(cause))
        .unwrap_or_else(|| panic!("no {cause:?} block from {from}"))
}

/// `(global frame index, block index, k)` of every output frame.
fn frames(rig: &Rig) -> impl Iterator<Item = (usize, usize, usize)> + '_ {
    rig.blocks
        .iter()
        .enumerate()
        .flat_map(|(i, b)| (0..b.b).map(move |k| (b.start + k, i, k)))
}

fn all_silent(rig: &Rig, from: usize, to: usize) -> bool {
    rig.out[from..to].iter().all(|f| *f == [0.0, 0.0])
}

/// Start of the ring segment run of timeline `tl` (its `Reset.at`).
fn timeline_start(rig: &Rig, tl: u32) -> u64 {
    rig.segs
        .iter()
        .find(|s| s.timeline == tl)
        .map(|s| s.start)
        .expect("timeline")
}

#[test]
fn first_prime_is_silent_then_fades_in_aligned() {
    let mut rig = Rig::new(Config::default());
    assert!(rig.run_until(50, |r, _| r.cause == Some(Cause::Primed)));
    let j = rig.blocks.len() - 1;
    let blk = rig.blocks[j];
    // Silence before the Priming exit; telemetry while Priming.
    assert!(all_silent(&rig, 0, blk.start));
    assert_eq!(rig.blocks[j - 1].tel.state, Some(StreamState::Priming));
    // Aligned start (§5.6.3): the skip brings the fill to the target, so
    // the first PI update sees zero error.
    assert!(blk.rep.skip > 0.0, "{:?}", blk.rep);
    assert!(blk.e_f.abs() < 1e-9, "e_f {}", blk.e_f);
    let tel = blk.tel;
    assert_eq!(tel.state, Some(StreamState::Streaming));
    assert!(
        (tel.fill_ms.unwrap() - tel.target_ms).abs() < 1e-9,
        "{tel:?}"
    );
    assert!(tel.target_ms > 0.0 && tel.delta_ppm.abs() < 1e-3);
    // A new timeline: the ASRC is reset at the render position.
    assert_eq!(blk.rep.asrc_reset, Some(blk.rep.r));
    // 2 ms fade-in from the first frame.
    for (k, &l) in rig.block_levels(j).iter().enumerate() {
        assert_eq!(l, (k as u32 + 1).min(F48), "k {k}");
    }
    // The first frame plays the frame at R: its window is half history
    // zeros, so check the phase there loosely, then everything strictly.
    let o = rig.block_out(j)[0];
    let want = (blk.rep.r as f64 + blk.rep.phi).rem_euclid(PD as f64);
    assert!(mod_diff(decode_phasor(o), want).abs() < 0.5);
    rig.run_ms(500);
    common(&rig);
    assert_eq!(breaks(&rig), (0, 0, 0));
}

/// Loses three datagrams after `warm` ms and checks the gap envelope
/// against the interpolation windows.
fn gap_scenario(cfg: Config, warm: u64) -> Rig {
    let mut rig = Rig::new(cfg);
    rig.run_ms(warm);
    rig.lose_next = 3;
    rig.run_ms(200);
    common(&rig);
    // Every frame whose window holds a gap frame is silent.
    let mut first_hit = None;
    let mut clean_after = None;
    for (g, i, k) in frames(&rig) {
        let blk = &rig.blocks[i];
        if k >= blk.rep.render_frames as usize {
            continue;
        }
        let (lo, hi) = rig.window(blk, k);
        if rig.window_has_gap(lo, hi) {
            assert_eq!(rig.levels[g], 0, "gap window with gain at frame {g}");
            first_hit.get_or_insert(g);
        } else if first_hit.is_some() && clean_after.is_none() {
            clean_after = Some(g);
        }
    }
    let fa = first_hit.expect("the gap reached the output");
    let c = clean_after.expect("output resumed after the gap");
    let f = rig.blocks.last().unwrap().rep.fade_len as usize;
    // Fade-out reaching 0 one frame before the first affected frame.
    assert_eq!(rig.levels[fa - 1], 0);
    for d in 1..=f {
        assert_eq!(rig.levels[fa - 1 - d], d as u32, "fade-out {d} before");
    }
    // Fade-in from the first frame whose window is wholly after the gap.
    for d in 0..f {
        assert_eq!(rig.levels[c + d], d as u32 + 1, "fade-in {d}");
    }
    // Silence across the gap.
    assert!(all_silent(&rig, fa - 1, c));
    rig
}

#[test]
fn gap_is_silent_with_fades_on_both_sides_h32() {
    let rig = gap_scenario(Config::default(), 400);
    assert_eq!(rig.blocks[0].rep.fade_len, F48);
}

#[test]
fn gap_is_silent_with_fades_on_both_sides_h35() {
    // 48 → 44.1 kHz: H = 35.
    let rig = gap_scenario(
        Config {
            fs_out: 44_100,
            b: 441,
            ..Config::default()
        },
        400,
    );
    assert_eq!(rig.blocks.last().unwrap().rep.h, 35);
}

#[test]
fn gap_is_silent_with_fades_on_both_sides_h64() {
    // 96 → 48 kHz: H = 64.
    let rig = gap_scenario(
        Config {
            fs_in: 96_000,
            fc: 96,
            ..Config::default()
        },
        400,
    );
    assert_eq!(rig.blocks.last().unwrap().rep.h, 64);
}

#[test]
fn gap_with_short_blocks() {
    // B = 48 < F: the fades span several blocks.
    let rig = gap_scenario(
        Config {
            b: 48,
            ..Config::default()
        },
        400,
    );
    assert_eq!(rig.blocks[3].b, 48);
}

/// Checks the play-out fade that reaches 0 at `at` (§5.5.3): the first
/// silent frame of the Streaming run from `from_block` is the first frame
/// with `P_k ≥ at`, within one frame (the fade is latched in output frames
/// when the event is drained, so a later `ρ` change can move `R` by a
/// fraction of a frame), with a full ramp before it. Returns its index.
fn check_playout(rig: &Rig, at: u64, from_block: usize) -> usize {
    let mut zero = None;
    let mut reach = None;
    for (g, i, k) in frames(rig) {
        if i < from_block {
            continue;
        }
        let blk = &rig.blocks[i];
        if blk.rep.before == StreamState::Streaming
            && reach.is_none()
            && rig.pos_floor(blk, k) >= at
        {
            reach = Some(g);
        }
        if zero.is_none() && rig.levels[g] == 0 && g > blk.start.max(rig.blocks[from_block].start) {
            zero = Some(g);
        }
    }
    let z = zero.expect("fade reached 0");
    let r = reach.expect("position reached at");
    // Never late; at most one frame early (latched rounding).
    assert!(z <= r && r - z <= 1, "zero at {z}, P reaches at at {r}");
    let f = rig.blocks[from_block].rep.fade_len as usize;
    for d in 1..=f {
        assert_eq!(rig.levels[z - d], d as u32, "play-out fade {d} before");
    }
    z
}

#[test]
fn end_of_stream_plays_out_to_at_then_idle() {
    let mut rig = Rig::new(Config::default());
    rig.run_ms(400);
    rig.eos_next(true);
    rig.run_ms(200);
    common(&rig);
    let j = find_cause(&rig, 0, Cause::EndOfStream);
    let blk = rig.blocks[j];
    assert_eq!(blk.rep.before, StreamState::Streaming);
    assert_eq!(blk.rep.after, StreamState::Idle);
    let at = rig.segs.last().map(|s| s.start + s.len).unwrap();
    assert_eq!(blk.rep.zero_from, Some(at));
    let z = check_playout(&rig, at, j - 2);
    // Idle: silence from the zero on, and the state is reported.
    assert!(all_silent(&rig, z, rig.out.len()));
    assert_eq!(rig.ren.telemetry().state, Some(StreamState::Idle));
    // The ring was drained up to `at` (minus the kept history).
    assert!(rig.ren.read_index() + u64::from(rig.h()) > at);
}

#[test]
fn same_generation_reset_plays_out_then_reprimes() {
    let mut rig = Rig::new(Config::default());
    rig.run_ms(1500);
    assert!(rig.ren.clock().locked_once());
    rig.reset_stream_next();
    rig.run_ms(300);
    common(&rig);
    let j = find(&rig, 0, |b| {
        b.rep.cause == Some(Cause::Reset) && b.rep.before == StreamState::Streaming
    })
    .expect("play-out block");
    let at = timeline_start(&rig, 2);
    assert_eq!(rig.blocks[j].rep.zero_from, Some(at));
    assert_eq!(rig.blocks[j].rep.after, StreamState::Priming);
    let z = check_playout(&rig, at, j - 2);
    let p = find_cause(&rig, j + 1, Cause::Primed);
    let pb = rig.blocks[p];
    assert!(all_silent(&rig, z, pb.start));
    // Re-prime in the same session: the ASRC starts the new timeline from
    // zeros at or after `at`, and the loop resumes in tracking.
    assert!(pb.rep.asrc_reset.is_some_and(|r| r >= at));
    assert_eq!(pb.mode, Mode::Tracking);
    for k in 0..F48 as usize {
        assert_eq!(rig.levels[pb.start + k], k as u32 + 1);
    }
    assert_eq!(rig.ren.telemetry().reacquires, 0);
    assert_eq!(breaks(&rig), (0, 0, 1));
}

#[test]
fn new_session_releases_fades_parks_and_never_plays_old_audio() {
    // c2fa21: a session ends with a release (fade from the current level,
    // park), then the renderer is bound to the next generation and drains
    // until that generation's Reset. The old foreign-Reset fade of the
    // core is no longer reachable through the renderer.
    let mut rig = Rig::new(Config::default());
    rig.run_ms(1500);
    let before = rig.blocks.len();
    rig.new_session();
    assert!(rig.ren.is_parked() || rig.ren.expected_generation() == Some(2));
    rig.run_ms(300);
    common(&rig);
    let at = timeline_start(&rig, 2);
    // The release block fades from full level by 1/F per frame, reaches 0
    // inside the block (B = 480 > F) and the renderer parks after it.
    let blk = rig.blocks[before];
    assert_eq!(rig.levels[blk.start - 1], F48);
    for k in 0..=F48 as usize {
        assert_eq!(
            rig.levels[blk.start + k],
            F48 - k as u32,
            "release frame {k}"
        );
    }
    assert_eq!(blk.rep.after, StreamState::Idle);
    assert!(rig.blocks[before + 1].gen_start.is_none(), "parked");
    let j = find(&rig, before, |b| b.rep.rebind.is_some()).unwrap();
    assert!(
        rig.blocks[j]
            .rep
            .rebind
            .is_some_and(|r| r.new_session && r.generation == 2)
    );
    let p = find_cause(&rig, j, Cause::Primed);
    let pb = rig.blocks[p];
    // Silence until the new session primes; nothing of the old session
    // after the fade: the ASRC was reset at or after `at`, and every later
    // window starts there.
    assert!(all_silent(&rig, blk.start + F48 as usize, pb.start));
    assert!(pb.rep.asrc_reset.is_some_and(|r| r >= at));
    for b in &rig.blocks[p..] {
        assert!(b.zero_below >= at && b.rep.r >= at);
    }
    // New session: acquisition from δ = 0, ρ = ρ_nom.
    assert_eq!(pb.mode, Mode::Acquisition);
    assert_eq!(pb.rep.rho, 1.0);
}

#[test]
fn low_watermark_conceals_then_resumes_on_the_timeline() {
    let mut rig = Rig::new(Config::default());
    rig.run_ms(400);
    assert!(!rig.ren.clock().locked_once());
    rig.stall_ms(40);
    rig.run_ms(400);
    common(&rig);
    let jw = find_cause(&rig, 0, Cause::LowWatermark);
    let jr = find_cause(&rig, jw, Cause::Resumed);
    assert_eq!(rig.blocks[jw].rep.after, StreamState::Concealing);
    assert!(
        rig.blocks[jw + 1..jr]
            .iter()
            .all(|b| b.rep.before == StreamState::Concealing && b.rep.render_frames == 0)
    );
    let t = rig.ren.telemetry();
    assert_eq!((t.underrun, t.rebuffers, t.restarts), (1, 0, 0));
    // The read position resumes where continuous playback would be: the
    // watermark block's start plus ρ·B for every block since (the debt).
    let w = rig.blocks[jw];
    let mut p = w.rep.r as f64 + w.rep.phi;
    for b in &rig.blocks[jw..jr] {
        p += b.rep.rho * b.b as f64;
    }
    let r = rig.blocks[jr];
    assert!(
        (r.rep.r as f64 + r.rep.phi - p).abs() < 1e-6,
        "{p} vs {:?}",
        r.rep
    );
    // Fade-in after the resume, and the phasor at the canonical positions
    // after it (checked by `common`) shows the content of that index.
    for k in 0..F48 as usize {
        assert_eq!(rig.levels[r.start + k], k as u32 + 1);
    }
    let checked = rig.check_phasor(jr, 0.02);
    assert!(checked > 10_000, "{checked}");
}

#[test]
fn debt_limit_stalls_requests_restart_and_the_next_reset_primes() {
    let mut rig = Rig::new(Config::default());
    rig.run_ms(400);
    rig.stall_ms(200);
    assert!(rig.run_until(100, |r, _| r.cause == Some(Cause::DebtLimit)));
    let j = rig.blocks.len() - 1;
    assert_eq!(rig.blocks[j].rep.after, StreamState::Stalled);
    assert_eq!(rig.stream.restart_request.load(Ordering::Acquire), 1);
    rig.run_ms(400);
    common(&rig);
    // The next accepted datagram took the request and started a timeline.
    assert_eq!(rig.stream.restart_request.load(Ordering::Acquire), 0);
    let tl = rig.segs.last().unwrap().timeline;
    let at = timeline_start(&rig, tl);
    let p = find_cause(&rig, j, Cause::Primed);
    let pb = rig.blocks[p];
    assert!(all_silent(&rig, rig.blocks[j].start, pb.start));
    assert!(pb.rep.asrc_reset.is_some_and(|r| r >= at));
    assert_eq!(breaks(&rig), (1, 0, 0));
    assert_eq!(rig.ren.telemetry().state, Some(StreamState::Streaming));
}

#[test]
fn rebuffer_from_concealing_keeps_r_and_resumes_in_tracking() {
    let mut rig = Rig::new(Config::default());
    rig.run_ms(1500);
    assert!(rig.ren.clock().locked_once());
    rig.stall_ms(30);
    rig.run_ms(500);
    common(&rig);
    let j = find_cause(&rig, 0, Cause::LowWatermark);
    let k = find(&rig, j, |b| {
        b.rep.cause.is_some() && b.rep.before == StreamState::Concealing
    })
    .unwrap();
    let kb = rig.blocks[k];
    // Concealing → Priming on the rise (maybe straight on to Streaming).
    assert!(
        matches!(kb.rep.cause, Some(Cause::Rebuffer | Cause::Primed)),
        "{:?}",
        kb.rep
    );
    assert_eq!(
        kb.rep.r,
        rig.blocks[k - 1].rep.r,
        "no discard on a re-buffer"
    );
    let t = rig.ren.telemetry();
    assert_eq!((t.underrun, t.rebuffers, t.reacquires), (1, 1, 0));
    assert_eq!(t.restarts, 0);
    let p = find_cause(&rig, k, Cause::Primed);
    assert_eq!(rig.blocks[p].mode, Mode::Tracking);
}

#[test]
fn rebuffer_from_streaming_fades_keeps_r_and_resumes_in_tracking() {
    let mut rig = Rig::new(Config::default());
    rig.run_ms(1500);
    assert!(rig.ren.clock().locked_once());
    rig.burst_override = Some((10_000_000, 1_000_000));
    // c11f29: a rise in Streaming no longer re-buffers through the
    // clock; the PLC path is requested through the test hook.
    rig.ren.request_rebuffer();
    assert!(rig.run_until(10, |r, _| r.cause == Some(Cause::Rebuffer)));
    let j = rig.blocks.len() - 1;
    let jb = rig.blocks[j];
    assert_eq!(jb.rep.before, StreamState::Streaming);
    for k in 0..=F48 as usize {
        assert_eq!(rig.levels[jb.start + k], F48 - k as u32);
    }
    let (r_kept, _) = rig.ren.position();
    rig.run_ms(300);
    common(&rig);
    assert_eq!(rig.blocks[j + 1].rep.r, r_kept, "R kept in Priming");
    let p = find_cause(&rig, j, Cause::Primed);
    assert_eq!(rig.blocks[p].mode, Mode::Tracking);
    let t = rig.ren.telemetry();
    assert_eq!((t.underrun, t.rebuffers, t.reacquires), (0, 1, 0));
    assert_eq!(t.restarts, 0);
}

#[test]
fn final_segment_after_a_rebuffer_plays_the_tail() {
    let mut rig = Rig::new(Config::default());
    rig.run_ms(1500);
    rig.burst_override = Some((10_000_000, 1_000_000));
    // c11f29: a rise in Streaming no longer re-buffers through the
    // clock; the PLC path is requested through the test hook.
    rig.ren.request_rebuffer();
    assert!(rig.run_until(10, |r, _| r.cause == Some(Cause::Rebuffer)));
    let j = rig.blocks.len() - 1;
    let (r_kept, phi_kept) = rig.ren.position();
    let frozen = (rig.blocks[j].delta, rig.blocks[j].mode, rig.blocks[j].e_f);
    rig.eos_next(true);
    rig.run_ms(200);
    common(&rig);
    let s = find_cause(&rig, j, Cause::FinalSegment);
    let sb = rig.blocks[s];
    let at = rig.segs.last().map(|g| g.start + g.len).unwrap();
    // No skip: the tail starts at the kept R with a fade-in.
    assert_eq!(sb.rep.skip, 0.0);
    assert_eq!((sb.rep.r, sb.rep.phi), (r_kept, phi_kept));
    assert_eq!(sb.rep.zero_from, Some(at));
    for k in 0..F48 as usize {
        assert_eq!(rig.levels[sb.start + k], k as u32 + 1);
    }
    // The loop stays frozen through the segment.
    let e = find_cause(&rig, s, Cause::EndOfStream);
    for b in &rig.blocks[j..=e] {
        assert_eq!((b.delta, b.mode, b.e_f), frozen);
    }
    // The tail R..at is audible: positions run from R to the zero at `at`.
    check_playout(&rig, at, s);
    assert!(at > r_kept + 500, "a tail of {} frames", at - r_kept);
    assert_eq!(rig.ren.telemetry().state, Some(StreamState::Idle));
}

fn reopen_scenario(fs_out: u32, b: usize, downtime_ms: u64) -> Rig {
    let mut rig = Rig::new(Config::default());
    rig.run_ms(1500);
    assert!(rig.ren.clock().locked_once());
    let j = rig.blocks.len();
    rig.idle_ms(downtime_ms);
    rig.reopen(fs_out, b);
    rig.run_ms(400);
    common(&rig);
    let first = rig.blocks[j];
    assert!(first.reopened);
    assert_eq!(first.rep.before, StreamState::Priming);
    let nom = 48_000.0 / f64::from(fs_out);
    assert_eq!(
        first.rep.rho, nom,
        "ρ_nom on the first block after a reopen"
    );
    assert_eq!(
        first.rep.fade_len,
        ((u64::from(fs_out) * 2 + 500) / 1000) as u32
    );
    let p = find_cause(&rig, j, Cause::Primed);
    let pb = rig.blocks[p];
    assert!(pb.rep.asrc_reset.is_some());
    assert_eq!(pb.mode, Mode::Acquisition);
    // The reset's raise to the ring index (`R + H + 1` after Streaming)
    // is folded into the skip (Gate 2 N3). With a backlog above the
    // raise, the first PI update sees zero error; without one, the ring
    // cannot go back and the error is at most the raise.
    if downtime_ms > 0 {
        assert!(pb.rep.skip > 0.0, "{:?}", pb.rep);
        assert!(pb.e_f.abs() < 1e-9, "e_f {} after reopen", pb.e_f);
    } else {
        // `e_f` is in ms of the input stream (48 kHz here, so 48 frames per
        // ms); module docs of `render.rs`: first error in `[-(H + 1), 0]`
        // frames. Measured: -31 frames with H = 32 (the Primed block is in
        // Acquisition, so `e_f` is the raw error).
        let raise_ms = f64::from(pb.rep.h + 1) / 48.0;
        assert!(pb.e_f <= 1e-9 && pb.e_f >= -raise_ms, "e_f {}", pb.e_f);
    }
    for b in &rig.blocks[j..=p] {
        assert_eq!(b.rep.rho, nom);
    }
    assert!(all_silent(&rig, first.start, pb.start));
    let t = rig.ren.telemetry();
    assert_eq!((t.underrun, t.rebuffers, t.restarts), (0, 0, 0));
    rig
}

#[test]
fn device_reopen_at_the_same_rate_reprimes() {
    let rig = reopen_scenario(48_000, 480, 0);
    assert_eq!(rig.blocks.last().unwrap().rep.h, 32);
    let rig = reopen_scenario(48_000, 480, 40);
    assert_eq!(rig.blocks.last().unwrap().rep.h, 32);
}

#[test]
fn device_reopen_at_another_rate_reprimes() {
    let rig = reopen_scenario(44_100, 441, 40);
    let last = rig.blocks.last().unwrap();
    assert_eq!((last.rep.h, last.rep.fade_len), (35, 88));
    assert!((last.rep.rho - 48_000.0 / 44_100.0).abs() < 48_000.0 / 44_100.0 * 2e-3);
}

#[test]
fn format_change_48_to_96_renders_at_the_new_ratio() {
    let mut rig = Rig::new(Config::default());
    rig.run_ms(1500);
    rig.format_change(96_000);
    rig.fc = 96;
    // A 1 kHz quadrature tone at the new rate.
    rig.signal = Box::new(|c| {
        let th = std::f64::consts::TAU * 1000.0 * (c % 96_000) as f64 / 96_000.0;
        [th.cos() as f32, th.sin() as f32]
    });
    rig.run_ms(300);
    rig.check_levels();
    rig.check_ring_probe();
    assert_eq!(rig.faults(), 0);
    let p = find(&rig, 0, |b| {
        b.rep.cause == Some(Cause::Primed) && b.rep.h == 64
    })
    .expect("first Streaming block at 96 kHz");
    let pb = rig.blocks[p];
    let delta_prev = rig.blocks[p - 1].delta;
    assert_eq!(pb.rep.rho, 2.0 * (1.0 + delta_prev));
    assert!((pb.rep.rho - 2.0).abs() < 2.0 * 2e-3);
    assert!(pb.rep.asrc_reset.is_some());
    // Pitch: the mean phase advance per output frame after the fade-in is
    // 2π·1 kHz/48 kHz.
    let out = rig.block_out(p);
    let mut adv = 0.0;
    let n = 200;
    for k in 200..200 + n {
        let a = f64::from(out[k][1]).atan2(f64::from(out[k][0]));
        let b = f64::from(out[k + 1][1]).atan2(f64::from(out[k + 1][0]));
        adv += (b - a).rem_euclid(std::f64::consts::TAU);
    }
    let hz = adv / n as f64 / std::f64::consts::TAU * 48_000.0;
    assert!((hz - 1000.0).abs() < 2.0, "{hz} Hz");
}

#[test]
fn primed_exit_with_a_final_segment_pending_takes_no_skip() {
    // After a re-buffer, an EOS is drained in the block whose snapshot is
    // still below its `at` (ingest had not stored W yet) while the Priming
    // exit is due: the plan is `Primed` with `zero_from`, latched from the
    // position before any skip, so no skip applies (§5.6.3).
    let mut rig = Rig::new(Config::default());
    rig.run_ms(1500);
    rig.burst_override = Some((10_000_000, 1_000_000));
    // c11f29: a rise in Streaming no longer re-buffers through the
    // clock; the PLC path is requested through the test hook.
    rig.ren.request_rebuffer();
    assert!(rig.run_until(10, |r, _| r.cause == Some(Cause::Rebuffer)));
    let mut primed = None;
    for _ in 0..20 {
        let t = rig.now();
        rig.send_until(t);
        rig.deliver_until(t);
        let w_old = rig.stream.load_write_index();
        let (r, _) = rig.ren.position();
        let target = rig.ren.clock().target_frames().max(611);
        if w_old - r >= target + 48 {
            rig.eos_next(true);
            rig.send_until(t + MS);
            rig.deliver_until(t + MS);
            rig.stream.write_index.store(w_old, Ordering::Release);
        }
        rig.shared.publish_burst(10_000_000, 1_000_000);
        let rep = rig.render_block(t);
        if rep.cause == Some(Cause::Primed) {
            primed = Some((rep, w_old));
            break;
        }
    }
    let (rep, w_old) = primed.expect("Priming exit");
    let at = rig.segs.last().map(|g| g.start + g.len).unwrap();
    assert!(rep.w == w_old && w_old < at);
    assert_eq!(rep.zero_from, Some(at));
    assert_eq!(rep.skip, 0.0, "no skip with a final segment pending");
    let j = rig.blocks.len() - 1;
    rig.burst_override = None;
    rig.run_ms(200);
    rig.check_levels();
    rig.check_ring_probe();
    assert_eq!(rig.faults(), 0);
    check_playout(&rig, at, j);
    assert_eq!(rig.ren.telemetry().state, Some(StreamState::Idle));
}

#[test]
fn target_fall_after_lock_ramps_the_setpoint_without_reacquire() {
    // A large observed burst before the lock holds the target up; once the
    // burst word drops, the target falls after the 20 s hold (§5.6.4). The
    // loop stays in tracking and the setpoint follows the target at
    // 0.05 ms/s (§5.6.3; c11f29 D5): no re-acquire.
    let mut rig = Rig::new(Config::default());
    rig.burst_override = Some((15_000_000, 15_000_000));
    rig.run_ms(2000);
    assert!(rig.ren.clock().locked_once());
    let high = rig.ren.telemetry().target_ms;
    rig.burst_override = Some((1_000_000, 1_000_000));
    rig.run_ms(22_000);
    let t = rig.ren.telemetry();
    assert!(t.target_ms < high - 5.0, "{high} -> {}", t.target_ms);
    assert_eq!(
        (t.reacquires, t.rebuffers, t.underrun, t.restarts),
        (0, 0, 0, 0),
        "{t:?}"
    );
    assert_eq!(rig.ren.clock().mode(), Mode::Tracking);
    // The setpoint is still well above the new target and falling.
    assert!(t.setpoint_ms > t.target_ms + 5.0, "{t:?}");
    rig.run_ms(1000);
    let u = rig.ren.telemetry();
    assert!(
        u.setpoint_ms < t.setpoint_ms && t.setpoint_ms - u.setpoint_ms <= 0.0501,
        "{t:?} {u:?}"
    );
    rig.check_levels();
    rig.check_ring_probe();
    assert_eq!(rig.faults(), 0);
}

// ---------------------------------------------------- timeline restarts (2161ad)

/// `(underrun, rebuffers, restarts)` of the renderer.
fn breaks(rig: &Rig) -> (u64, u64, u64) {
    let t = rig.ren.telemetry();
    (t.underrun, t.rebuffers, t.restarts)
}

/// A host stall of `ms` that freezes the sender and the render thread
/// together (clients and server in one process, the 0e1b25 runs): no
/// datagram is sent and no block is rendered, then the network thread's
/// poll pass runs before the sender's next datagram.
fn freeze_ms(rig: &mut Rig, ms: u64) {
    rig.t_block += ms as f64 * 1e6;
    let t = rig.now();
    rig.deliver_until(t);
    rig.t_send = rig.t_send.max(t as f64);
}

/// The sender sends nothing for `ms`; the renderer keeps running.
fn sender_gap_ms(rig: &mut Rig, ms: u64) {
    let t = rig.now() as f64;
    rig.t_send = rig.t_send.max(t) + ms as f64 * 1e6;
}

/// Checks the restart of a stream that still had audio buffered: one
/// Streaming → Priming block with cause `Reset` at or after block `from`,
/// the only block that counted `restarts`, then level 0 until the next
/// Priming exit, at least `min_ms` of it. Returns the index of that block.
fn check_restart_dip(rig: &Rig, from: usize, min_ms: usize) -> usize {
    let j = find(rig, from, |b| {
        b.rep.cause == Some(Cause::Reset) && b.rep.before == StreamState::Streaming
    })
    .expect("a Streaming → Priming block with cause Reset");
    let jb = rig.blocks[j];
    assert_eq!(jb.rep.after, StreamState::Priming);
    assert!(jb.rep.rebind.is_some_and(|r| !r.new_session));
    let p = find_cause(rig, j + 1, Cause::Primed);
    let start = jb.start + jb.rep.render_frames as usize;
    let end = rig.blocks[p].start;
    let zeros = rig.levels[start..end].iter().filter(|&&l| l == 0).count();
    assert_eq!(zeros, end - start, "silent until the Priming exit");
    eprintln!("restart dip: {zeros} frames of level 0 after block {j}");
    assert!(zeros >= 48 * min_ms, "{zeros} frames of level 0");
    // Exactly one block counted it.
    let counted: Vec<usize> = (1..rig.blocks.len())
        .filter(|&i| rig.blocks[i].tel.restarts != rig.blocks[i - 1].tel.restarts)
        .collect();
    assert_eq!(counted, [j]);
    j
}

#[test]
fn sender_gap_with_audio_left_counts_one_restart() {
    // (a) A host stall freezes the sender and the renderer for 70 ms: the
    // 50 ms rule fires, and the next datagram restarts the timeline while
    // the ring still holds the target fill.
    for ms in [60, 70, 100] {
        let mut rig = Rig::new(Config::default());
        rig.run_ms(1500);
        assert_eq!(breaks(&rig), (0, 0, 0));
        let from = rig.blocks.len();
        freeze_ms(&mut rig, ms);
        rig.run_ms(400);
        common(&rig);
        check_restart_dip(&rig, from, 10);
        assert_eq!(breaks(&rig), (0, 0, 1), "freeze {ms} ms");
        assert_eq!(rig.ing.counters().timeline_reset, 0);
        assert_eq!(rig.ren.telemetry().state, Some(StreamState::Streaming));
    }
    // (b) A fill above the gap: a 100 ms target and a 60 ms sender gap.
    let mut rig = Rig::new(Config {
        target_latency_ms: Some(100.0),
        ..Config::default()
    });
    rig.run_ms(1500);
    assert!(rig.ren.telemetry().target_ms >= 99.0);
    let from = rig.blocks.len();
    sender_gap_ms(&mut rig, 60);
    rig.run_ms(600);
    common(&rig);
    check_restart_dip(&rig, from, 10);
    assert_eq!(breaks(&rig), (0, 0, 1));
    assert_eq!(rig.ing.counters().timeline_reset, 0);
}

#[test]
fn sender_gap_after_drain_counts_one_underrun() {
    // At the normal fill the ring drains before the restart arrives: the
    // break is the entry into Concealing, and the Reset that follows (in
    // Concealing, or in Stalled after a 200 ms gap) adds nothing.
    for ms in [60, 200] {
        let mut rig = Rig::new(Config::default());
        rig.run_ms(1500);
        let from = rig.blocks.len();
        sender_gap_ms(&mut rig, ms);
        rig.run_ms(600);
        common(&rig);
        assert_eq!(breaks(&rig), (1, 0, 0), "gap {ms} ms");
        let j = find(&rig, from, |b| b.rep.rebind.is_some()).expect("the restart");
        let before = rig.blocks[j].rep.before;
        if ms == 200 {
            assert!(
                rig.blocks[from..j]
                    .iter()
                    .any(|b| b.rep.after == StreamState::Stalled)
            );
        }
        assert!(
            matches!(before, StreamState::Concealing | StreamState::Stalled),
            "gap {ms} ms: {before:?}"
        );
        assert_eq!(rig.ing.counters().timeline_reset, 0);
        assert_eq!(rig.ren.telemetry().state, Some(StreamState::Streaming));
    }
}

#[test]
fn reset_stream_in_streaming_counts_one_restart() {
    let mut rig = Rig::new(Config::default());
    rig.run_ms(1500);
    let from = rig.blocks.len();
    rig.reset_stream_next();
    rig.run_ms(300);
    common(&rig);
    check_restart_dip(&rig, from, 0);
    assert_eq!(breaks(&rig), (0, 0, 1));
    assert_eq!(rig.ing.counters().timeline_reset, 0);
}

#[test]
fn forced_timeline_start_in_streaming_counts_restart_and_timeline_reset() {
    // A frame-index jump past the gap limit G forces a start (§5.4 step
    // 5): ingest counts the cause, the renderer the break.
    let mut rig = Rig::new(Config::default());
    rig.run_ms(1500);
    let from = rig.blocks.len();
    rig.fi = rig.fi.wrapping_add(10_000);
    rig.run_ms(300);
    rig.check_levels();
    rig.check_ring_probe();
    assert_eq!(rig.faults(), 0);
    check_restart_dip(&rig, from, 0);
    let t = rig.ren.telemetry();
    assert_eq!((t.restarts, t.underrun, t.rebuffers), (1, 0, 0));
    assert_eq!(rig.ing.counters().timeline_reset, 1);
}

#[test]
fn session_start_eos_and_new_session_count_no_restart() {
    let mut rig = Rig::new(Config::default());
    // First prime.
    assert!(rig.run_until(50, |r, _| r.cause == Some(Cause::Primed)));
    rig.run_ms(400);
    // EndOfStream, then a new timeline from Idle.
    rig.eos_next(true);
    rig.run_ms(200);
    assert_eq!(rig.ren.telemetry().state, Some(StreamState::Idle));
    rig.sending = true;
    rig.t_send = rig.t_send.max(rig.now() as f64);
    let from = rig.blocks.len();
    rig.run_ms(400);
    let j = find(&rig, from, |b| b.rep.rebind.is_some()).expect("new timeline");
    assert_eq!(rig.blocks[j].rep.before, StreamState::Idle);
    assert_eq!(rig.ren.telemetry().state, Some(StreamState::Streaming));
    // A new session.
    rig.new_session();
    rig.run_ms(400);
    common(&rig);
    assert_eq!(rig.ren.telemetry().state, Some(StreamState::Streaming));
    // No block of either session counted a restart. (The release block
    // may count an underrun: ingest drops the old session's datagrams
    // while the renderer fades out.)
    assert!(rig.blocks.iter().all(|b| b.tel.restarts == 0));
    assert_eq!(rig.ren.telemetry().rebuffers, 0);
}

#[test]
fn final_segment_reset_counts_rebuffer_and_restart() {
    let mut rig = Rig::new(Config::default());
    rig.run_ms(1500);
    rig.burst_override = Some((10_000_000, 1_000_000));
    rig.ren.request_rebuffer();
    assert!(rig.run_until(10, |r, _| r.cause == Some(Cause::Rebuffer)));
    let j = rig.blocks.len() - 1;
    rig.reset_stream_next();
    rig.run_ms(300);
    common(&rig);
    let s = find_cause(&rig, j, Cause::FinalSegment);
    let e = find(&rig, s, |b| b.rep.cause == Some(Cause::Reset)).expect("end of the segment");
    assert_eq!(rig.blocks[e].rep.before, StreamState::Streaming);
    assert_eq!(rig.blocks[e].tel.restarts, 1);
    assert_eq!(rig.blocks[e - 1].tel.restarts, 0);
    let t = rig.ren.telemetry();
    assert_eq!((t.underrun, t.rebuffers, t.restarts), (0, 1, 1));
}

/// Silences (runs of level 0) after the first Priming exit.
fn silences(rig: &Rig) -> usize {
    let p = find_cause(rig, 0, Cause::Primed);
    let from = rig.blocks[p].start + 1;
    let l = &rig.levels[from..];
    (1..l.len()).filter(|&i| l[i] == 0 && l[i - 1] > 0).count()
}

#[test]
fn late_burst_with_a_reset_below_the_debt_counts_one_underrun() {
    // Gate 2 round 1, finding 1: datagrams held for 45 to 80 ms arrive as a
    // late burst after the 50 ms rule fired. In Concealing, the Reset
    // (`at ≤ R + debt`) arrives with enough audio to cover the debt; the
    // resume ends at frame 0 and the Reset is applied with nothing
    // rendered. One silence, counted once as the underrun.
    let mut rig = Rig::new(Config::default());
    rig.run_ms(1500);
    rig.stall_ms(55);
    rig.run_ms(700);
    common(&rig);
    assert_eq!(breaks(&rig), (1, 0, 0));
    assert_eq!(silences(&rig), 1);
    // It took that path: a resume from Concealing whose Reset was applied
    // with 0 frames rendered.
    let j = find(&rig, 0, |b| b.rep.rebind.is_some_and(|r| !r.new_session)).expect("the Reset");
    let jb = rig.blocks[j].rep;
    assert_eq!(jb.before, StreamState::Concealing);
    assert!(jb.refill_history && jb.render_frames == 0, "{jb:?}");
    // The sweep: holds across the range, at the default target and at 30
    // and 40 ms. No hold counts a restart, and a single silence never
    // carries a restart on top of its underrun. (The short holds re-buffer
    // from Concealing: underrun and rebuffers in one silence, the existing
    // re-buffer path of story 0ceaa0.)
    for target in [None, Some(30.0), Some(40.0)] {
        for ms in (30..=90).step_by(5) {
            let mut rig = Rig::new(Config {
                target_latency_ms: target,
                ..Config::default()
            });
            rig.run_ms(1500);
            rig.stall_ms(ms);
            rig.run_ms(700);
            rig.check_levels();
            assert_eq!(rig.faults(), 0);
            let (u, rb, rs) = breaks(&rig);
            let n = silences(&rig);
            eprintln!("target {target:?} hold {ms} ms: ({u}, {rb}, {rs}), {n} silences");
            assert_eq!(rs, 0, "target {target:?} hold {ms} ms");
            assert!(
                u <= 1 && n <= 1,
                "target {target:?} hold {ms} ms: {u} underruns, {n} silences"
            );
            assert_eq!(u as usize, n, "target {target:?} hold {ms} ms");
        }
    }
}
