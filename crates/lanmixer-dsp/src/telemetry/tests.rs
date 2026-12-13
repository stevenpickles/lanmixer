use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use lanmixer_testkit::no_alloc::assert_no_alloc;

use super::*;
use crate::channel::{ChannelStrip, StripParams};
use crate::slot::{
    ControlSlots, GateAction, METER_DISCARD_AFTER_REBIND, NetSlots, RenderSlots, SlotTable,
};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn table(n: usize) -> (ControlSlots, NetSlots, RenderSlots) {
    SlotTable::new(n).expect("valid").split()
}

fn admit(c: &mut ControlSlots, sid: u32) -> u32 {
    c.admit(sid, Ipv4Addr::LOCALHOST, 48_000, 2, StripParams::default())
        .expect("admit")
        .generation
}

/// Releases slot `i` at generation `g` and frees it through the render ack.
fn release_and_free(c: &mut ControlSlots, r: &mut RenderSlots, i: usize, g: u32) {
    c.release(i, g, 0).expect("release");
    let s = r.get_mut(i).expect("slot");
    assert_eq!(s.gate(), GateAction::Release(g));
    assert!(s.ack(g));
    assert!(c.poll_releases(0).contains(i));
}

fn counters(k: u64) -> IngestCounters {
    IngestCounters {
        wrong_epoch: k,
        lost: k + 1,
        late: k + 2,
        duplicate: k + 3,
        timeline_reset: k + 4,
        overrun: k + 5,
        event_overflow: k + 6,
    }
}

fn sample(k: u64) -> RenderSample {
    RenderSample {
        underrun: k,
        rebuffers: k + 1,
        reacquires: k + 2,
        pending_overflow: k + 3,
        render_faults: k + 4,
        restarts: k + 5,
        state: Some(StreamState::Streaming),
        fill_ms: Some(10.5),
        target_ms: 12.0,
        delta_ppm: -3.25,
        setpoint_ms: 11.5,
        burst_ms: 23.5,
        target_capped: false,
    }
}

/// `sample(k)` with the counters replaced by `c`.
fn with_counts(c: [u64; RENDER_COUNTERS]) -> RenderSample {
    let [
        underrun,
        rebuffers,
        reacquires,
        pending_overflow,
        render_faults,
        restarts,
    ] = c;
    RenderSample {
        underrun,
        rebuffers,
        reacquires,
        pending_overflow,
        render_faults,
        restarts,
        ..sample(0)
    }
}

// ---------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------

#[test]
fn cells_are_cache_line_isolated() {
    assert_eq!(std::mem::align_of::<IngestTelemetryCell>(), 128);
    assert_eq!(std::mem::align_of::<RenderTelemetryCell>(), 128);
    assert_eq!(std::mem::size_of::<IngestTelemetryCell>(), 128);
    assert_eq!(std::mem::size_of::<RenderTelemetryCell>(), 128);
}

#[test]
fn render_head_round_trips_every_state_and_flag() {
    let states = [
        None,
        Some(StreamState::Priming),
        Some(StreamState::Streaming),
        Some(StreamState::Concealing),
        Some(StreamState::Stalled),
        Some(StreamState::Idle),
    ];
    for state in states {
        for fill_ms in [None, Some(0.0), Some(-1.5), Some(42.25)] {
            for (gate_off, target_capped) in
                [(false, false), (true, false), (false, true), (true, true)]
            {
                let s = RenderSample {
                    state,
                    fill_ms,
                    target_capped,
                    ..sample(7)
                };
                let w = encode_render(0xDEAD_BEEF, gate_off, &s, &render_raw(&s));
                assert_eq!(w[0] as u32, 0xDEAD_BEEF);
                assert_eq!(w[0] >> 48, 0, "bits 63-48 unused");
                let d = decode_render(&w, 0xDEAD_BEEF).expect("tag matches");
                let want = RenderSample {
                    state: if gate_off { None } else { state },
                    ..s
                };
                assert_eq!(d, want);
                assert_eq!(decode_render(&w, 0xDEAD_BEEE), None, "tag differs");
            }
        }
    }
}

#[test]
fn restarts_is_the_last_counter_word() {
    // Word layout: head, underrun, rebuffers, reacquires, pending_overflow,
    // render_faults, restarts, then the gauges.
    let s = with_counts([1, 2, 3, 4, 5, 6]);
    let w = encode_render(3, false, &s, &render_raw(&s));
    assert_eq!(w[1..=RENDER_COUNTERS], [1, 2, 3, 4, 5, 6]);
    assert_eq!(w[RENDER_COUNTERS + 1], s.fill_ms.expect("fill").to_bits());
    let d = decode_render(&w, 3).expect("tag matches");
    assert_eq!(d.restarts, 6);
    assert_eq!(d, s);
}

#[test]
fn ingest_round_trips_and_checks_the_tag() {
    let c = counters(100);
    let w = encode_ingest(9, &ingest_raw(&c));
    assert_eq!(decode_ingest(&w, 9), Some(c));
    assert_eq!(decode_ingest(&w, 8), None);
    assert_eq!(decode_ingest(&w, 10), None);
}

// ---------------------------------------------------------------------------
// Seqlock
// ---------------------------------------------------------------------------

#[test]
fn injected_mid_write_state_reads_as_none_and_recovers() {
    let (mut c, mut n, mut r) = table(1);
    let g = admit(&mut c, 1);
    assert_eq!(r.get_mut(0).expect("slot").gate(), GateAction::Bind(g));
    n.get_mut(0)
        .expect("slot")
        .publish_telemetry(g, &counters(1));
    r.get_mut(0)
        .expect("slot")
        .publish_telemetry(false, &sample(1));
    let shared = n.get(0).expect("slot").shared();

    // A writer stuck mid-write (odd sequence, half the words new): the
    // reader gives up after exactly 1 + TELEMETRY_READ_RETRIES attempts,
    // without loading a word, for that part only.
    let ingest = &shared.ingest_telemetry().0;
    let s0 = ingest.seq.load(Ordering::Relaxed);
    ingest.seq.store(s0 + 1, Ordering::Relaxed);
    ingest.words[1].store(999, Ordering::Relaxed);
    let (mut attempts, mut loads) = (0, 0);
    let got = ingest.read_with(|| attempts += 1, |_| loads += 1);
    assert_eq!(
        (got, attempts, loads),
        (None, 1 + TELEMETRY_READ_RETRIES, 0)
    );
    assert_eq!(ingest.read(), None);
    let t = c.telemetry(0).expect("slot");
    assert_eq!(t.ingest, None);
    assert!(t.render.is_some());

    let render = &n.get(0).expect("slot").shared().render_telemetry().0;
    let s1 = render.seq.load(Ordering::Relaxed);
    render.seq.store(s1 + 1, Ordering::Relaxed);
    assert_eq!(c.telemetry(0).expect("slot").render, None);

    // The writers finish (even sequence): readable again.
    let shared = n.get(0).expect("slot").shared();
    shared
        .ingest_telemetry()
        .0
        .seq
        .store(s0 + 2, Ordering::Relaxed);
    shared
        .render_telemetry()
        .0
        .seq
        .store(s1 + 2, Ordering::Relaxed);
    let t = c.telemetry(0).expect("slot");
    assert_eq!(t.ingest.map(|i| i.wrong_epoch), Some(999));
    assert_eq!(t.render, Some(sample(1)));

    // And the next publish overwrites the injected word.
    n.get_mut(0)
        .expect("slot")
        .publish_telemetry(g, &counters(1));
    assert_eq!(c.telemetry(0).expect("slot").ingest, Some(counters(1)));
}

#[test]
fn reader_never_sees_a_write_in_progress() {
    // Deterministic: a read at every point inside a write must fail
    // (an even sequence during the stores would let it return a mix).
    let cell = SeqCell::<9>::default();
    cell.write(&[1; 9]);
    let mut probes = 0;
    cell.write_with(&[2; 9], |_| {
        assert_eq!(cell.read(), None, "read inside a write");
        probes += 1;
    });
    assert_eq!(probes, 9);
    assert_eq!(cell.read(), Some([2; 9]));
}

#[test]
fn a_write_during_a_read_forces_a_retry() {
    // Deterministic: a complete write lands between two word loads of the
    // first attempt; the re-check must reject that attempt and the retry
    // must return the new set, not a mix.
    let cell = SeqCell::<9>::default();
    cell.write(&[1; 9]);
    let mut first = true;
    let mut attempts = 0;
    let got = cell.read_with(
        || attempts += 1,
        |i| {
            if first && i == 4 {
                first = false;
                cell.write(&[2; 9]);
            }
        },
    );
    assert_eq!((got, attempts), (Some([2; 9]), 2));

    // A write in every attempt exhausts the retries: never a mixed set, and
    // exactly 1 + TELEMETRY_READ_RETRIES attempts.
    let mut k = 2;
    let (mut attempts, mut writes) = (0, 0);
    let got = cell.read_with(
        || attempts += 1,
        |i| {
            if i == 0 {
                writes += 1;
                k += 1;
                cell.write(&[k; 9]);
            }
        },
    );
    assert_eq!(got, None);
    assert_eq!((attempts, writes), (1 + TELEMETRY_READ_RETRIES, attempts));
}

#[test]
fn seqlock_two_threads_never_tear() {
    const WRITES: u64 = 200_000;
    // The writer goes on past WRITES until the reader has seen two distinct
    // nonzero values of `k` (so reader and writer certainly overlapped), but
    // for at most this many writes.
    const CAP: u64 = 50 * WRITES;
    let start = Instant::now();
    let (mut c, _n, r) = table(1);
    let g = admit(&mut c, 1);
    let mut slot = r.into_parts().0.into_vec().pop().expect("slot");
    assert_eq!(slot.gate(), GateAction::Bind(g));

    let done = Arc::new(AtomicBool::new(false));
    // The number of distinct nonzero `k` the reader has seen.
    let seen = Arc::new(AtomicU64::new(0));
    let writer = {
        let done = Arc::clone(&done);
        let seen = Arc::clone(&seen);
        std::thread::spawn(move || {
            let mut writes = 0;
            for k in 1..=CAP {
                writes = k;
                let x = k as f64;
                slot.publish_telemetry(
                    false,
                    &RenderSample {
                        underrun: k,
                        rebuffers: k,
                        reacquires: k,
                        pending_overflow: k,
                        render_faults: k,
                        restarts: k,
                        state: Some(if k % 2 == 0 {
                            StreamState::Streaming
                        } else {
                            StreamState::Concealing
                        }),
                        fill_ms: (k % 3 != 0).then_some(x),
                        target_ms: x,
                        delta_ppm: -x,
                        setpoint_ms: 2.0 * x,
                        burst_ms: 3.0 * x,
                        target_capped: k % 2 == 0,
                    },
                );
                if k >= WRITES && seen.load(Ordering::Acquire) >= 2 {
                    break;
                }
            }
            done.store(true, Ordering::Release);
            writes
        })
    };
    let (mut ok, mut misses, mut last) = (0u64, 0u64, 0u64);
    loop {
        let finished = done.load(Ordering::Acquire);
        match c.telemetry(0).expect("slot").render {
            Some(s) => {
                let k = s.underrun;
                let x = k as f64;
                assert_eq!(
                    (
                        s.rebuffers,
                        s.reacquires,
                        s.pending_overflow,
                        s.render_faults,
                        s.restarts
                    ),
                    (k, k, k, k, k),
                    "torn at {k}"
                );
                if k != 0 {
                    assert_eq!((s.target_ms, s.delta_ppm), (x, -x), "torn at {k}");
                    assert_eq!(
                        (s.setpoint_ms, s.burst_ms),
                        (2.0 * x, 3.0 * x),
                        "torn at {k}"
                    );
                    assert_eq!(s.target_capped, k % 2 == 0, "torn at {k}");
                    assert_eq!(s.fill_ms, (k % 3 != 0).then_some(x), "torn at {k}");
                    let want = if k % 2 == 0 {
                        StreamState::Streaming
                    } else {
                        StreamState::Concealing
                    };
                    assert_eq!(s.state, Some(want), "torn at {k}");
                }
                assert!(k >= last, "went backwards");
                if k != last && k != 0 {
                    seen.fetch_add(1, Ordering::Release);
                }
                last = k;
                ok += 1;
            }
            None => misses += 1,
        }
        if finished {
            break;
        }
    }
    let writes = writer.join().expect("writer");
    let end = c.telemetry(0).expect("slot").render.expect("render");
    assert_eq!(end.underrun, writes);
    let distinct = seen.load(Ordering::Acquire);
    assert!(
        distinct >= 2,
        "the reader saw {distinct} distinct nonzero values of k (reads {ok}, misses {misses}, \
         writes {writes}): reader and writer did not overlap"
    );
    eprintln!(
        "seqlock stress: {writes} writes, {ok} reads, {misses} misses, {distinct} distinct, {:?}",
        start.elapsed()
    );
}

// ---------------------------------------------------------------------------
// Generations and per-session counters
// ---------------------------------------------------------------------------

#[test]
fn a_never_used_slot_reports_no_parts() {
    // Generation 0 is never a session: the all-zero cells are a valid
    // generation-0 tag, but an absent part is never zero counts (§5.12).
    let (mut c, _n, _r) = table(1);
    let (_strip, reader) = ChannelStrip::new_metered(48_000);
    c.set_meter_reader(0, reader).expect("slot");
    let t = c.telemetry(0).expect("slot");
    assert_eq!((t.slot_state, t.generation), (SlotState::Free, 0));
    assert_eq!((t.ingest, t.render, t.meters), (None, None, None));
}

#[test]
fn parts_tagged_with_another_generation_read_as_none() {
    let (mut c, mut n, mut r) = table(2);
    // Never-used slot: generation 0, no parts (the all-zero cells are a
    // valid generation-0 tag, but generation 0 is never reported).
    let t = c.telemetry(1).expect("slot");
    assert_eq!((t.slot_state, t.generation), (SlotState::Free, 0));
    assert_eq!((t.ingest, t.render), (None, None));
    assert_eq!(c.telemetry(2), None, "out of range");

    let g = admit(&mut c, 1);
    // Admitted, but no writer has bound the new generation yet.
    let t = c.telemetry(0).expect("slot");
    assert_eq!((t.slot_state, t.generation), (SlotState::Active, g));
    assert_eq!((t.ingest, t.render), (None, None));

    // A stale tag (the previous generation) stays None.
    n.get_mut(0)
        .expect("slot")
        .publish_telemetry(g - 1, &counters(0));
    r.get_mut(0)
        .expect("slot")
        .publish_telemetry(true, &sample(0));
    let t = c.telemetry(0).expect("slot");
    assert_eq!((t.ingest, t.render), (None, None));

    // Bound: both parts appear.
    assert_eq!(r.get_mut(0).expect("slot").gate(), GateAction::Bind(g));
    n.get_mut(0)
        .expect("slot")
        .publish_telemetry(g, &counters(0));
    r.get_mut(0)
        .expect("slot")
        .publish_telemetry(false, &sample(0));
    let t = c.telemetry(0).expect("slot");
    assert!(t.ingest.is_some() && t.render.is_some());
}

#[test]
fn counters_are_per_session_across_two_generations() {
    let (mut c, mut n, mut r) = table(1);
    let g1 = admit(&mut c, 1);
    assert_eq!(r.get_mut(0).expect("slot").gate(), GateAction::Bind(g1));
    let ns = n.get_mut(0).expect("slot");
    ns.publish_telemetry(g1, &counters(0));
    ns.publish_telemetry(g1, &counters(10));
    let rs = r.get_mut(0).expect("slot");
    rs.publish_telemetry(false, &with_counts([0; 6]));
    rs.publish_telemetry(false, &with_counts([3, 1, 4, 1, 5, 9]));
    let t = c.telemetry(0).expect("slot");
    assert_eq!(t.ingest, Some(counters(10)), "first session from zero");
    assert_eq!(t.render, Some(with_counts([3, 1, 4, 1, 5, 9])));

    // Session 2 reuses the slot; the sources keep counting cumulatively.
    release_and_free(&mut c, &mut r, 0, g1);
    // Off blocks while Free keep the old tag and the old counts.
    r.get_mut(0)
        .expect("slot")
        .publish_telemetry(true, &with_counts([3, 1, 4, 1, 5, 9]));
    let g2 = admit(&mut c, 2);
    assert_ne!(g1, g2);
    let t = c.telemetry(0).expect("slot");
    assert_eq!((t.ingest, t.render), (None, None), "old tags");

    assert_eq!(r.get_mut(0).expect("slot").gate(), GateAction::Bind(g2));
    let ns = n.get_mut(0).expect("slot");
    ns.publish_telemetry(g2, &counters(10));
    r.get_mut(0)
        .expect("slot")
        .publish_telemetry(false, &with_counts([3, 1, 4, 1, 5, 9]));
    let t = c.telemetry(0).expect("slot");
    assert_eq!(
        t.ingest,
        Some(IngestCounters::default()),
        "zero at the first publish"
    );
    assert_eq!(t.render, Some(with_counts([0; 6])));

    n.get_mut(0)
        .expect("slot")
        .publish_telemetry(g2, &counters(12));
    r.get_mut(0)
        .expect("slot")
        .publish_telemetry(false, &with_counts([4, 1, 4, 1, 9, 11]));
    let t = c.telemetry(0).expect("slot");
    assert_eq!(
        t.ingest,
        Some(IngestCounters {
            wrong_epoch: 2,
            lost: 2,
            late: 2,
            duplicate: 2,
            timeline_reset: 2,
            overrun: 2,
            event_overflow: 2,
        })
    );
    assert_eq!(t.render, Some(with_counts([1, 0, 0, 0, 4, 2])));
}

#[test]
fn a_count_made_by_the_rebinding_call_belongs_to_the_new_session() {
    // The baseline is the previous publish's raw values, so a count made
    // by the very datagram (or block) that rebound the source is kept.
    let mut b = Baseline::<2>::new();
    assert_eq!(b.delta(1, &[5, 5]), [5, 5]);
    assert_eq!(b.delta(1, &[7, 5]), [7, 5]);
    assert_eq!(b.delta(2, &[8, 5]), [1, 0]);
    assert_eq!(b.delta(2, &[8, 9]), [1, 4]);
    // Back to an earlier generation number (a wrap) is still a change.
    assert_eq!(b.delta(1, &[8, 9]), [0, 0]);
}

#[test]
fn deltas_wrap_with_a_baseline_near_u64_max() {
    let mut b = Baseline::<3>::new();
    let near = u64::MAX - 2;
    assert_eq!(b.delta(1, &[near, u64::MAX, 0]), [near, u64::MAX, 0]);
    // Generation 2 latches the baseline near the top; the sources wrap.
    assert_eq!(b.delta(2, &[near, u64::MAX, 0]), [0, 0, 0]);
    assert_eq!(b.delta(2, &[near + 2, 3, 1]), [2, 4, 1]);
    assert_eq!(b.delta(2, &[4, 4, 1]), [7, 5, 1]);

    // End to end through the cells.
    let (mut c, mut n, _r) = table(1);
    let g1 = admit(&mut c, 1);
    let ns = n.get_mut(0).expect("slot");
    let high = IngestCounters {
        lost: u64::MAX - 1,
        ..IngestCounters::default()
    };
    ns.publish_telemetry(g1, &high);
    ns.publish_telemetry(g1 + 1, &high);
    ns.publish_telemetry(
        g1 + 1,
        &IngestCounters {
            lost: 3,
            ..IngestCounters::default()
        },
    );
    c.release(0, g1, 0).expect("release");
    let _ = c.poll_releases(200);
    let g2 = admit(&mut c, 2);
    assert_eq!(g2, g1 + 1);
    assert_eq!(
        c.telemetry(0).expect("slot").ingest.map(|i| i.lost),
        Some(5)
    );
}

// ---------------------------------------------------------------------------
// Globals and meters
// ---------------------------------------------------------------------------

#[test]
fn global_counters_and_limiter_max_since_last_read() {
    let (mut c, n, r) = table(1);
    let (_slots, mut drops) = n.into_parts();
    drops.count_malformed();
    drops.count(DropReason::Malformed);
    drops.count_unknown_session();
    drops.count(DropReason::UnknownSession);
    drops.count(DropReason::UnknownSession);
    for d in [
        DropReason::WrongEpoch,
        DropReason::Late,
        DropReason::Duplicate,
    ] {
        drops.count(d);
    }
    assert_eq!(c.global_telemetry().limiter_gr_db, 0.0);

    r.publish_limiter_gr(1.5);
    r.publish_limiter_gr(6.25);
    r.publish_limiter_gr(0.5);
    for ignored in [0.0, -3.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        r.publish_limiter_gr(ignored);
    }
    let g = c.global_telemetry();
    assert_eq!(
        g,
        GlobalTelemetry {
            malformed: 2,
            unknown_session: 3,
            limiter_gr_db: 6.25,
        }
    );
    // Cleared by the read; counters are cumulative.
    let g = c.global_telemetry();
    assert_eq!(
        (g.malformed, g.unknown_session, g.limiter_gr_db),
        (2, 3, 0.0)
    );

    let (_, dev) = r.into_parts();
    dev.publish_limiter_gr(0.01);
    assert_eq!(c.global_telemetry().limiter_gr_db, 0.01);
}

#[test]
fn drop_counters_wrap() {
    let words = Arc::new(GlobalTelemetryWords::default());
    words.malformed.store(u64::MAX, Ordering::Relaxed);
    let mut d = DropCounters::new(Arc::clone(&words));
    d.count_malformed();
    assert_eq!(words.take().malformed, 0);
}

#[test]
fn meters_follow_the_render_part() {
    let (mut c, _n, mut r) = table(1);
    let (mut strip, reader) = ChannelStrip::new_metered(48_000);
    c.set_meter_reader(0, reader).expect("slot");
    let (_, spare) = ChannelStrip::new_metered(48_000);
    assert!(c.set_meter_reader(1, spare).is_err());

    let g = admit(&mut c, 1);
    // First read arms the request; no render part yet.
    assert_eq!(c.telemetry(0).expect("slot").meters, None);
    let rs = r.get_mut(0).expect("slot");
    assert_eq!(rs.gate(), GateAction::Bind(g));
    strip.reset_to(StripParams::default());
    let mut process = || {
        let mut block = [[0.5f32, -0.25]; 64];
        strip.process(&mut block);
    };
    process();
    rs.publish_telemetry(false, &sample(0));
    // The first two readings after the generation changed (0 -> g) are
    // discarded, even with a render part.
    for _ in 0..2 {
        let t = c.telemetry(0).expect("slot");
        assert!(t.render.is_some());
        assert_eq!(t.meters, None);
        process();
    }
    let m = c.telemetry(0).expect("slot").meters.expect("answered");
    assert_eq!(m.peak, [0.5, 0.25]);
}

#[test]
fn meters_wait_for_the_render_part() {
    let (mut c, _n, mut r) = table(1);
    let (mut strip, reader) = ChannelStrip::new_metered(48_000);
    c.set_meter_reader(0, reader).expect("slot");
    let g = admit(&mut c, 1);
    strip.reset_to(StripParams::default());
    let mut process = || {
        let mut block = [[0.5f32, -0.25]; 64];
        strip.process(&mut block);
    };
    // The render side has not polled the gate and published nothing for the
    // generation. Read 1 arms the request; reads 2 and 3 are answered and
    // discarded after the rebind; read 4 is answered and past the discard,
    // so only the missing render part withholds it.
    for read in 1..=METER_DISCARD_AFTER_REBIND + 2 {
        if read > 1 {
            process();
        }
        let t = c.telemetry(0).expect("slot");
        assert_eq!(t.render, None, "read {read}");
        assert_eq!(t.meters, None, "read {read}");
    }
    // The gate binds and the render part is published.
    let rs = r.get_mut(0).expect("slot");
    assert_eq!(rs.gate(), GateAction::Bind(g));
    rs.publish_telemetry(false, &sample(0));
    process();
    let t = c.telemetry(0).expect("slot");
    assert!(t.render.is_some());
    let m = t.meters.expect("answered, with a render part");
    assert_eq!(m.peak, [0.5, 0.25]);
}

#[test]
fn the_first_two_meter_readings_after_a_rebind_are_discarded() {
    let (mut c, _n, mut r) = table(1);
    let (mut strip, reader) = ChannelStrip::new_metered(48_000);
    c.set_meter_reader(0, reader).expect("slot");
    strip.reset_to(StripParams::default());
    let mut process = |x: f32| {
        let mut block = [[x, -x]; 64];
        strip.process(&mut block);
    };

    // Session g1: arm a request, then a 0.5 block answers it and a 0.9
    // block starts the next window, still unread at the rebind.
    let g1 = admit(&mut c, 1);
    let rs = r.get_mut(0).expect("slot");
    assert_eq!(rs.gate(), GateAction::Bind(g1));
    rs.publish_telemetry(false, &sample(0));
    let _ = c.telemetry(0);
    process(0.5);
    process(0.9);
    release_and_free(&mut c, &mut r, 0, g1);

    // Session g2 on the same strip.
    let g2 = admit(&mut c, 2);
    let rs = r.get_mut(0).expect("slot");
    assert_eq!(rs.gate(), GateAction::Bind(g2));
    rs.publish_telemetry(false, &sample(0));
    // The first reading is g1's 0.5 window.
    let t = c.telemetry(0).expect("slot");
    assert!(t.render.is_some());
    assert_eq!(t.meters, None);
    // The second starts before the rebind: g1's 0.9 and g2's 0.1.
    process(0.1);
    assert_eq!(c.telemetry(0).expect("slot").meters, None);
    // The third is g2's alone.
    process(0.1);
    let m = c.telemetry(0).expect("slot").meters.expect("answered");
    assert_eq!(m.peak, [0.1, 0.1]);
}

#[test]
fn an_unanswered_meter_request_at_a_rebind_costs_one_clean_reading() {
    let (mut c, _n, mut r) = table(1);
    let (mut strip, reader) = ChannelStrip::new_metered(48_000);
    c.set_meter_reader(0, reader).expect("slot");
    strip.reset_to(StripParams::default());
    let mut process = |x: f32| {
        let mut block = [[x, -x]; 64];
        strip.process(&mut block);
    };

    // Session g1: request A is answered by the 0.5 block, the 0.9 block
    // starts the next window, and the read arms request B. No block follows,
    // so B is unanswered at the rebind (the device closed or the slot Off).
    let g1 = admit(&mut c, 1);
    let rs = r.get_mut(0).expect("slot");
    assert_eq!(rs.gate(), GateAction::Bind(g1));
    rs.publish_telemetry(false, &sample(0));
    let _ = c.telemetry(0);
    process(0.5);
    process(0.9);
    let _ = c.telemetry(0);
    release_and_free(&mut c, &mut r, 0, g1);

    // Session g2 on the same strip.
    let g2 = admit(&mut c, 2);
    let rs = r.get_mut(0).expect("slot");
    assert_eq!(rs.gate(), GateAction::Bind(g2));
    rs.publish_telemetry(false, &sample(0));
    // B is unanswered: nothing to read, and nothing is discarded yet.
    assert_eq!(c.telemetry(0).expect("slot").meters, None);
    // This reading held g1's 0.9 block, so the discard was needed.
    process(0.1);
    assert_eq!(c.telemetry(0).expect("slot").meters, None);
    // This one is g2's alone: one clean reading more than needed, because
    // the unanswered request was not counted. Harmless.
    process(0.1);
    assert_eq!(c.telemetry(0).expect("slot").meters, None);
    process(0.1);
    let m = c.telemetry(0).expect("slot").meters.expect("answered");
    assert_eq!(m.peak, [0.1, 0.1]);
}

// ---------------------------------------------------------------------------
// Real-time safety
// ---------------------------------------------------------------------------

#[test]
fn publish_and_read_paths_do_not_allocate() {
    let (mut c, n, r) = table(2);
    let g = admit(&mut c, 1);
    let g1 = admit(&mut c, 2);
    let (net, mut drops) = n.into_parts();
    let (render, dev) = r.into_parts();
    let mut net = net.into_vec();
    let mut render = render.into_vec();
    let ns = &mut net[0];
    let rs = &mut render[0];
    assert_eq!(rs.gate(), GateAction::Bind(g));

    assert_no_alloc(|| {
        for k in 0..100 {
            ns.publish_telemetry(g, &counters(k));
            ns.telemetry_mut().publish(g, &counters(k));
            rs.publish_telemetry(k % 2 == 0, &sample(k));
            rs.telemetry_mut().publish(g, false, &sample(k));
            dev.publish_limiter_gr(k as f32);
            drops.count(DropReason::Malformed);
            drops.count_unknown_session();
        }
    });
    // The control-side reads are allocation-free too.
    let t = assert_no_alloc(|| {
        let _ = c.global_telemetry();
        c.telemetry(0)
    });
    assert_eq!(t.and_then(|t| t.ingest), Some(counters(99)));

    // Publishers taken out with into_parts work the same.
    let ns = net.pop().expect("slot");
    let (_, _, _, mut ip) = ns.into_parts();
    assert_no_alloc(|| ip.publish(g1, &counters(1)));
    let mut rs = render.pop().expect("slot");
    assert_eq!(rs.gate(), GateAction::Bind(g1));
    let (_, _, _, gate, mut rp) = rs.into_parts();
    assert_no_alloc(|| rp.publish(gate.bound(), true, &sample(1)));
    let t = c.telemetry(1).expect("slot");
    assert_eq!(t.ingest, Some(counters(1)));
    assert_eq!(t.render.map(|r| r.state), Some(None));
}
