//! `SlotRenderer` sessions (c2fa21): the release fade (TH-14), bind, park
//! and the drain filter's hold / drop of a foreign `Reset`, end to end on
//! the 6e253b rig, asserting on output samples and applied levels.

mod render_rig;

use lanmixer_dsp::ingest::IngestEvent;
use lanmixer_dsp::plc::{Cause, StreamState};
use render_rig::*;

const F48: u32 = 96;

/// DC 1.0 on both channels, B = 48 < F.
fn dc_rig() -> Rig {
    let mut rig = Rig::new(Config {
        b: 48,
        ..Config::default()
    });
    rig.signal = Box::new(|_| [1.0, 1.0]);
    rig
}

/// Releases now and runs until the renderer parks; returns the index of
/// the first release block. Checks the release envelope on the output:
/// the applied levels fall from the level before the release by at most
/// 1/F per frame to 0, the output equals level/F on DC, and everything
/// after the zero frame is silent.
fn release_and_check(rig: &mut Rig) -> usize {
    let first = rig.blocks.len();
    let before = *rig.levels.last().unwrap();
    rig.ren.release();
    let mut n = 0;
    while !rig.ren.is_parked() {
        rig.step();
        n += 1;
        assert!(n <= 4, "a release parks within F frames");
    }
    let start = rig.blocks[first].start;
    let mut prev = before;
    let mut zero = None;
    for k in start..rig.out.len() {
        let l = rig.levels[k];
        assert!(
            l <= prev && prev - l <= 1,
            "release step {prev} -> {l} at {k}"
        );
        let o = rig.out[k];
        let g = f64::from(l) / f64::from(F48);
        assert!(
            (f64::from(o[0]) - g).abs() < 2e-3,
            "out {o:?} vs gain {g} at {k}"
        );
        if l == 0 {
            zero.get_or_insert(k);
            assert_eq!(o, [0.0, 0.0]);
        }
        prev = l;
    }
    let zero = zero.expect("reaches 0");
    // From the current level; sooner if another envelope (a falling gap
    // fade) is lower.
    assert!(zero - start <= before as usize, "from the current level");
    // Parked at the end of the block holding the zero frame.
    let last = rig.blocks.last().unwrap();
    assert!(last.start <= zero && zero < last.start + last.b);
    assert_eq!(last.rep.after, StreamState::Idle);
    rig.check_levels();
    assert_eq!(rig.faults(), 0);
    first
}

#[test]
fn release_during_a_fade_in_steps_at_most_one_over_f() {
    let mut rig = dc_rig();
    assert!(rig.run_until(100, |r, _| r.cause == Some(Cause::Primed)));
    // Mid fade-in: level 48 of 96 after the first 48-frame block.
    assert_eq!(*rig.levels.last().unwrap(), 48);
    release_and_check(&mut rig);
    // Parked: silent from now on, whatever arrives.
    rig.run_ms(50);
    assert!(
        rig.out[rig.out.len() - 2400..]
            .iter()
            .all(|f| *f == [0.0, 0.0])
    );
}

#[test]
fn release_across_a_gap_ramp_steps_at_most_one_over_f() {
    for rising in [false, true] {
        let mut rig = dc_rig();
        rig.run_ms(400);
        rig.lose_next = 1;
        // Stop at a block that ends inside the gap's fade-out (falling)
        // or its fade-in (rising).
        let found = rig.run_until(200, |_, rig| {
            let l = &rig.levels[rig.levels.len() - 2..];
            l[1] > 0 && l[1] < F48 && (l[1] > l[0]) == rising && l[1] != l[0]
        });
        assert!(found, "rising {rising}");
        release_and_check(&mut rig);
    }
}

#[test]
fn release_before_the_reset_or_while_parked_parks_at_once() {
    let mut rig = Rig::new(Config::default());
    rig.sending = false;
    rig.run_ms(10);
    assert!(!rig.ren.is_synced());
    rig.ren.release();
    assert!(rig.ren.is_parked() && !rig.ren.is_releasing());
    rig.ren.release();
    assert!(rig.ren.is_parked());
}

#[test]
fn bind_while_streaming_is_a_cut_and_never_plays_the_old_session() {
    // The valve path with the renderer still in Streaming: Bind(g + 1)
    // with no release. Nothing of the old session may follow.
    let mut rig = Rig::new(Config::default());
    rig.run_ms(1000);
    assert_eq!(rig.ren.plc().state(), StreamState::Streaming);
    let bind = rig.blocks.len();
    rig.next_generation(true);
    rig.run_ms(500);
    let at = rig.segs.iter().find(|s| s.timeline == 2).unwrap().start;
    let p = (bind..rig.blocks.len())
        .find(|&i| rig.blocks[i].rep.cause == Some(Cause::Primed))
        .expect("primes");
    let pb = rig.blocks[p];
    assert!(
        rig.out[rig.blocks[bind].start..pb.start]
            .iter()
            .all(|f| *f == [0.0, 0.0]),
        "silent from the bind until the new session primes"
    );
    assert!(rig.blocks[bind].rep.draining || rig.blocks[bind].rep.rebind.is_some());
    assert_eq!(pb.rep.r, at + pb.rep.skip.floor() as u64);
    for b in &rig.blocks[p..] {
        assert!(b.zero_below >= at && b.rep.r >= at);
    }
    rig.check_phasor(p, 0.02);
    assert_eq!(rig.faults(), 0);
}

#[test]
fn foreign_reset_of_the_live_generation_is_held_until_its_bind() {
    // The race: the renderer expects g = 1 (streaming) when it pops
    // Reset{2} and the live state_gen generation is already 2.
    let mut rig = Rig::new(Config::default());
    rig.run_ms(1000);
    let race = rig.blocks.len();
    rig.next_generation(false);
    rig.run_ms(60);
    let held = rig.ren.held_reset().expect("held");
    let IngestEvent::Reset { at, generation, .. } = held else {
        panic!("{held:?}");
    };
    assert_eq!(generation, 2);
    assert!(rig.ren.is_parked());
    // Parked and silent from the block that popped it; the ring never
    // skips past its at, although frames after it arrived.
    let pop = (race..rig.blocks.len())
        .find(|&i| rig.blocks[i].rep.draining)
        .unwrap();
    assert!(
        rig.out[rig.blocks[pop].start..]
            .iter()
            .all(|f| *f == [0.0, 0.0])
    );
    for b in &rig.blocks[pop..] {
        assert!(b.read_index <= at, "skipped past the held Reset");
    }
    assert!(rig.ing.write_index() > at + 2000);
    // The gate's Bind(2): the held Reset is delivered and the session
    // primes from at (plus its own skip).
    let bind = rig.blocks.len();
    rig.ren.bind(2);
    assert!(rig.ren.is_synced() && rig.ren.held_reset().is_none());
    rig.run_ms(500);
    let rb = rig.blocks[bind];
    assert!(
        rb.rep
            .rebind
            .is_some_and(|r| r.generation == 2 && r.new_session)
    );
    let p = (bind..rig.blocks.len())
        .find(|&i| rig.blocks[i].rep.cause == Some(Cause::Primed))
        .expect("primes");
    let pb = rig.blocks[p];
    assert_eq!(pb.rep.r, at + pb.rep.skip.floor() as u64, "{:?}", pb.rep);
    rig.check_phasor(p, 0.02);
    // TH-14 from the bind on (the hold itself was a documented cut).
    for w in rig.levels[rb.start..].windows(2) {
        assert!(w[0].abs_diff(w[1]) <= 1, "{w:?}");
    }
    assert_eq!(rig.faults(), 0);
}

#[test]
fn foreign_reset_of_another_generation_is_dropped() {
    // Reset{2} while the renderer expects 1 and the live generation is 3:
    // stale, dropped. The renderer keeps its binding.
    let mut rig = Rig::new(Config::default());
    rig.run_ms(1000);
    rig.live_override = Some(3);
    let from = rig.blocks.len();
    rig.next_generation(false);
    rig.run_ms(100);
    assert!(rig.ren.held_reset().is_none());
    assert_eq!(rig.ren.expected_generation(), Some(1));
    assert_eq!(rig.ren.plc().generation(), Some(1));
    assert!(
        rig.blocks[from..]
            .iter()
            .all(|b| b.rep.rebind.is_none() && !b.rep.draining)
    );
}

#[test]
fn a_parked_renderer_drops_everything_but_a_live_reset() {
    // Parked with the live generation elsewhere: every event is dropped,
    // every block silent, the ring skipped to W.
    let mut rig = Rig::new(Config::default());
    rig.ren.park();
    rig.live_override = Some(99);
    rig.run_ms(300);
    assert!(rig.ren.is_parked() && rig.ren.held_reset().is_none());
    assert!(
        rig.blocks
            .iter()
            .all(|b| b.rep.draining && b.rep.rebind.is_none())
    );
    assert!(rig.out.iter().all(|f| *f == [0.0, 0.0]));
    assert_eq!(rig.ren.read_index(), rig.ing.write_index(), "ring skipped");
    assert_eq!(rig.ren.plc().pending_events(), 0);
    // Parked with the live generation equal to a Reset's: the Reset is
    // held for the bind, and the ring stays at its at.
    let mut rig = Rig::new(Config::default());
    rig.ren.park();
    rig.run_ms(300);
    assert!(rig.ren.is_parked());
    let Some(IngestEvent::Reset {
        at, generation: 1, ..
    }) = rig.ren.held_reset()
    else {
        panic!("held");
    };
    assert_eq!(rig.ren.read_index(), at);
    assert!(rig.out.iter().all(|f| *f == [0.0, 0.0]));
}
