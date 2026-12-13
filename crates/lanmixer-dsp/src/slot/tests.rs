use std::collections::VecDeque;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use lanmixer_testkit::no_alloc::assert_no_alloc;

use super::*;
use crate::ingest::pack_stalled_since;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn small(n: usize) -> (ControlSlots, NetSlots, RenderSlots) {
    SlotTable::with_capacities(n, 4, 4).expect("valid").split()
}

/// Session id encoding a slot generation (nonzero).
fn sid(g: u32) -> u32 {
    0x4000_0000 | g
}

fn peer(g: u32) -> Ipv4Addr {
    Ipv4Addr::from(0x0A00_0000 | g)
}

/// Strip parameters encoding a generation (exact in the cell's 0.01 dB
/// quantisation); `k` selects one of two values per generation.
fn strip_for(g: u32, k: u32) -> StripParams {
    StripParams {
        gain_db: -((g % 50) as f32) - 0.25 * k as f32,
        pan: if g.is_multiple_of(2) { -1.0 } else { 1.0 },
        muted: k == 1,
    }
}

fn admit(c: &mut ControlSlots, g_hint: u32) -> Admitted {
    assert_no_alloc(|| c.admit(sid(g_hint), peer(g_hint), 48_000, 2, StripParams::default()))
        .expect("admit")
}

fn gate(r: &mut RenderSlots, i: usize) -> GateAction {
    let s = r.get_mut(i).expect("slot");
    assert_no_alloc(|| s.gate())
}

fn ack(r: &mut RenderSlots, i: usize, g: u32) -> bool {
    let s = r.get_mut(i).expect("slot");
    assert_no_alloc(|| s.ack(g))
}

fn strip(r: &mut RenderSlots, i: usize) -> Option<StripParams> {
    let s = r.get_mut(i).expect("slot");
    assert_no_alloc(|| s.strip())
}

fn snap(n: &NetSlots, i: usize) -> SlotSnapshot {
    let s = n.get(i).expect("slot");
    assert_no_alloc(|| s.snapshot())
}

fn state(c: &ControlSlots, i: usize) -> (SlotState, u32) {
    let s = c.status(i).expect("slot");
    (s.state, s.generation)
}

// ---------------------------------------------------------------------------
// Allocation and bundles
// ---------------------------------------------------------------------------

#[test]
fn table_allocates_full_size_slots_and_bundles_are_send() {
    fn is_send<T: Send>() {}
    is_send::<ControlSlots>();
    is_send::<NetSlots>();
    is_send::<RenderSlots>();
    is_send::<NetSlot>();
    is_send::<RenderSlot>();
    is_send::<RenderDevice>();

    let t = SlotTable::new(3).expect("valid");
    assert_eq!(t.len(), 3);
    let (c, n, r) = t.split();
    assert_eq!((c.len(), n.len(), r.len()), (3, 3, 3));
    let (slots, _dev) = r.into_parts();
    for s in slots.into_vec() {
        let (fc, ec, _shared, g, _tm) = s.into_parts();
        assert_eq!(fc.capacity(), SLOT_RING_FRAMES);
        assert!(ec.is_empty());
        assert_eq!(g, RenderGate::default());
    }
    for s in n.into_parts().0.into_vec() {
        let (fp, ep, shared, _tm) = s.into_parts();
        assert_eq!(fp.capacity(), SLOT_RING_FRAMES);
        assert_eq!(ep.free(), SLOT_EVENT_CAPACITY);
        assert_eq!(shared.load_state(), (SlotState::Free, 0));
        assert_eq!(shared.load_render_ack(), 0);
    }

    assert_eq!(SlotTable::new(0).err(), Some(InvalidMaxClients(0)));
    assert_eq!(SlotTable::new(17).err(), Some(InvalidMaxClients(17)));
    assert!(SlotTable::new(16).is_ok());
}

#[test]
fn nothing_allocates_after_startup() {
    let (mut c, n, mut r) = small(2);
    r.set_device_open(true);
    assert_no_alloc(|| {
        for round in 0..3u32 {
            let a = c
                .admit(sid(round + 1), peer(1), 48_000, 2, StripParams::default())
                .expect("admit");
            c.format_update(a.index, a.generation, 44_100, 1, 1)
                .expect("fmt");
            c.set_strip(a.index, a.generation, strip_for(1, 0))
                .expect("strip");
            let _ = n.get(a.index).expect("slot").snapshot();
            let rs = r.get_mut(a.index).expect("slot");
            assert_eq!(rs.gate(), GateAction::Bind(a.generation));
            assert!(rs.strip().is_some());
            c.release(a.index, a.generation, 0).expect("release");
            assert_eq!(rs.gate(), GateAction::Release(a.generation));
            assert!(rs.ack(a.generation));
            assert!(c.poll_releases(1).contains(a.index));
            assert!(c.poll_stalls(|| 5).is_empty());
        }
    });
}

// ---------------------------------------------------------------------------
// Free -> Active
// ---------------------------------------------------------------------------

#[test]
fn activation_plan_follows_spec_order() {
    let shared = Arc::new(SlotShared::default());
    let mut slot = ControlSlot::new(Arc::clone(&shared));
    let p = strip_for(3, 1);
    let plan = slot.activate_plan(7, peer(9), 96_000, 1, p);
    assert_eq!(
        plan,
        [
            Store::StalledSince(0),
            Store::RestartRequest(0),
            Store::Session(pack_session(7, peer(9))),
            Store::Format(pack_format(96_000, 1, 0)),
            Store::Strip(StripCommand {
                generation: 1,
                params: p
            }),
            Store::StateGen(pack_state_gen(SlotState::Active, 1)),
        ]
    );
}

#[test]
fn admit_clears_and_publishes_words() {
    let (mut c, n, mut r) = small(1);
    let sh = n.get(0).expect("slot").shared();
    sh.stream()
        .stalled_since
        .store(pack_stalled_since(0, 5), Ordering::Release);
    sh.stream().request_restart(9);
    let p = strip_for(4, 0);
    let a = c.admit(77, peer(5), 88_200, 1, p).expect("admit");
    assert_eq!(
        a,
        Admitted {
            index: 0,
            generation: 1
        }
    );
    assert_eq!(sh.stream().load_stalled_since(), 0);
    assert_eq!(sh.stream().restart_request.load(Ordering::Acquire), 0);
    assert_eq!(
        snap(&n, 0),
        SlotSnapshot {
            state: SlotState::Active,
            generation: 1,
            session_id: 77,
            peer_ip: peer(5),
            fs_in: 88_200,
            channels: 1,
            epoch: 0,
        }
    );
    assert_eq!(gate(&mut r, 0), GateAction::Bind(1));
    assert_eq!(strip(&mut r, 0), Some(p));
    let st = c.status(0).expect("slot");
    assert_eq!(
        (st.state, st.generation, st.strip),
        (SlotState::Active, 1, p)
    );
}

#[test]
fn generation_increments_per_activation_and_wraps_past_zero() {
    assert_eq!(next_generation(0), 1);
    assert_eq!(next_generation(41), 42);
    assert_eq!(next_generation(u32::MAX), 1);

    let (mut c, n, _r) = small(1);
    for expect in 1..=3 {
        let a = c
            .admit(sid(expect), peer(1), 48_000, 2, StripParams::default())
            .expect("admit");
        assert_eq!(a.generation, expect);
        c.release(0, a.generation, 0).expect("release");
        assert!(c.poll_releases(RELEASE_VALVE_MS).contains(0));
    }

    // Wrap: the next activation after u32::MAX is 1, never 0.
    c.slots[0].generation = u32::MAX - 1;
    let a = admit(&mut c, 1);
    assert_eq!(a.generation, u32::MAX);
    assert_eq!(snap(&n, 0).generation, u32::MAX);
    c.release(0, u32::MAX, 0).expect("release");
    assert!(c.poll_releases(RELEASE_VALVE_MS).contains(0));
    let a = admit(&mut c, 2);
    assert_eq!(a.generation, 1);
    assert_eq!(snap(&n, 0).state, SlotState::Active);
    assert_eq!(snap(&n, 0).generation, 1);
}

#[test]
fn admission_takes_lowest_free_slot_and_skips_releasing() {
    for max in [1usize, 16] {
        let (mut c, _n, _r) = small(max);
        for i in 0..max {
            let a = admit(&mut c, i as u32 + 1);
            assert_eq!(a.index, i);
        }
        assert_eq!(
            c.admit(999, peer(1), 48_000, 2, StripParams::default()),
            Err(AdmitError::Full)
        );
        // Releasing slots are never admitted.
        let g0 = state(&c, 0).1;
        c.release(0, g0, 0).expect("release");
        assert_eq!(
            c.admit(999, peer(1), 48_000, 2, StripParams::default()),
            Err(AdmitError::Full)
        );
        // Freed: admitted again, at the lowest index.
        assert!(c.poll_releases(RELEASE_VALVE_MS).contains(0));
        assert_eq!(admit(&mut c, 500).index, 0);
        if max > 2 {
            let g1 = state(&c, 1).1;
            let g2 = state(&c, 2).1;
            c.release(2, g2, 0).expect("release");
            c.release(1, g1, 0).expect("release");
            c.poll_releases(RELEASE_VALVE_MS);
            assert_eq!(admit(&mut c, 600).index, 1);
            assert_eq!(admit(&mut c, 601).index, 2);
        }
    }
}

#[test]
fn admission_rejects_bad_session_and_strip() {
    let (mut c, _n, _r) = small(2);
    let d = StripParams::default();
    assert_eq!(
        c.admit(0, peer(1), 48_000, 2, d),
        Err(AdmitError::InvalidSession)
    );
    c.admit(5, peer(1), 48_000, 2, d).expect("admit");
    assert_eq!(
        c.admit(5, peer(2), 48_000, 2, d),
        Err(AdmitError::SessionInUse)
    );
    let bad = StripParams {
        gain_db: f32::NAN,
        ..d
    };
    assert!(matches!(
        c.admit(6, peer(2), 48_000, 2, bad),
        Err(AdmitError::Strip(StripError::GainOutOfRange(_)))
    ));
    let bad = StripParams { pan: 2.0, ..d };
    assert_eq!(
        c.admit(6, peer(2), 48_000, 2, bad),
        Err(AdmitError::Strip(StripError::PanOutOfRange(2.0)))
    );
    assert_eq!(state(&c, 1), (SlotState::Free, 0));
}

// ---------------------------------------------------------------------------
// Format update and release
// ---------------------------------------------------------------------------

#[test]
fn format_update_stores_only_the_format_word() {
    let (mut c, n, _r) = small(1);
    let a = admit(&mut c, 1);
    let before = snap(&n, 0);
    c.format_update(0, a.generation, 44_100, 1, 1).expect("fmt");
    let after = snap(&n, 0);
    assert_eq!(
        after,
        SlotSnapshot {
            fs_in: 44_100,
            channels: 1,
            epoch: 1,
            ..before
        }
    );
    assert_eq!(state(&c, 0), (SlotState::Active, a.generation));

    let fmt = |c: &mut ControlSlots, g| c.format_update(0, g, 96_000, 2, 2);
    assert_eq!(
        fmt(&mut c, a.generation + 1),
        Err(SlotError::StaleGeneration)
    );
    assert_eq!(
        c.format_update(1, a.generation, 96_000, 2, 2),
        Err(SlotError::NoSuchSlot)
    );
    c.release(0, a.generation, 0).expect("release");
    assert_eq!(fmt(&mut c, a.generation), Err(SlotError::NotActive));
    c.poll_releases(RELEASE_VALVE_MS);
    assert_eq!(fmt(&mut c, a.generation), Err(SlotError::NotActive));
    // The rejected updates stored nothing.
    let sh = n.get(0).expect("slot").shared();
    assert_eq!(unpack_format(sh.load(Word::Format)), (44_100, 1, 1));
}

#[test]
fn release_rules() {
    let (mut c, n, mut r) = small(1);
    let a = admit(&mut c, 1);
    assert_eq!(
        c.release(0, a.generation + 1, 0),
        Err(SlotError::StaleGeneration)
    );
    c.release(0, a.generation, 10).expect("release");
    assert_eq!(state(&c, 0), (SlotState::Releasing, a.generation));
    assert_eq!(snap(&n, 0).state, SlotState::Releasing);
    assert_eq!(c.release(0, a.generation, 10), Err(SlotError::NotActive));
    // Not freed by the ack path without an ack.
    assert!(c.poll_releases(11).is_empty());
    assert_eq!(gate(&mut r, 0), GateAction::Release(a.generation));
    assert!(ack(&mut r, 0, a.generation));
    assert_eq!(c.poll_releases(12).len(), 1);
    assert_eq!(state(&c, 0), (SlotState::Free, a.generation));
    assert_eq!(snap(&n, 0).state, SlotState::Free);
}

#[test]
fn ack_path_frees_only_on_the_matching_generation() {
    let (mut c, _n, mut r) = small(1);
    r.set_device_open(true);
    // Cycle 1: acked.
    let a1 = admit(&mut c, 1);
    c.release(0, a1.generation, 0).expect("release");
    assert_eq!(gate(&mut r, 0), GateAction::Release(a1.generation));
    assert!(ack(&mut r, 0, a1.generation));
    assert!(c.poll_releases(1).contains(0));
    // Cycle 2: render_ack still holds generation 1, which must not free
    // generation 2, however long it waits with the device open.
    let a2 = admit(&mut c, 2);
    c.release(0, a2.generation, 0).expect("release");
    for now in [1, 99, 100, 5_000, 1_000_000] {
        assert!(c.poll_releases(now).is_empty(), "freed at {now}");
    }
    assert_eq!(state(&c, 0), (SlotState::Releasing, a2.generation));
    assert_eq!(gate(&mut r, 0), GateAction::Release(a2.generation));
    assert!(ack(&mut r, 0, a2.generation));
    assert!(c.poll_releases(1_000_001).contains(0));
}

#[test]
fn valve_frees_after_100_ms_only_without_a_device() {
    for t0 in [0u32, u32::MAX - 50] {
        let (mut c, _n, r) = small(1);
        let a = admit(&mut c, 1);
        c.release(0, a.generation, t0).expect("release");
        // 99 ms boundary, device closed.
        assert!(c.poll_releases(t0.wrapping_add(99)).is_empty());
        // Device open: never, however late.
        r.set_device_open(true);
        assert!(c.poll_releases(t0.wrapping_add(100)).is_empty());
        assert!(c.poll_releases(t0.wrapping_add(60_000)).is_empty());
        // Device closed again: the valve applies.
        r.set_device_open(false);
        assert!(c.poll_releases(t0.wrapping_add(100)).contains(0));
        assert_eq!(state(&c, 0), (SlotState::Free, a.generation));
    }
}

// ---------------------------------------------------------------------------
// Stall poll
// ---------------------------------------------------------------------------

#[test]
fn stall_poll_threshold_and_foreign_tags() {
    let (mut c, n, _r) = small(2);
    let a0 = admit(&mut c, 1);
    let a1 = admit(&mut c, 2);
    let w = |i: usize| &n.get(i).expect("slot").shared().stream().stalled_since;
    // Slot 0 tagged with its generation at t = 1000; slot 1 with a foreign
    // generation.
    w(0).store(pack_stalled_since(a0.generation, 1_000), Ordering::Release);
    w(1).store(pack_stalled_since(a1.generation + 1, 0), Ordering::Release);
    assert!(c.poll_stalls(|| 3_999).is_empty());
    let rel = c.poll_stalls(|| 4_000);
    assert_eq!(rel.iter().collect::<Vec<_>>(), vec![0]);
    assert_eq!(state(&c, 0), (SlotState::Releasing, a0.generation));
    assert_eq!(state(&c, 1), (SlotState::Active, a1.generation));
    // Releasing slots are not polled again; the release time is the poll's
    // now: the valve opens at 4100.
    assert!(c.poll_stalls(|| 100_000).is_empty());
    assert!(c.poll_releases(4_099).is_empty());
    assert!(c.poll_releases(4_100).contains(0));
    // Zero word: never.
    w(1).store(0, Ordering::Release);
    assert!(c.poll_stalls(|| u32::MAX).is_empty());
}

#[test]
fn stall_poll_loads_words_before_sampling_now() {
    let (mut c, n, _r) = small(1);
    let a = admit(&mut c, 1);
    let sh = n.get(0).expect("slot").shared();
    sh.stream()
        .stalled_since
        .store(pack_stalled_since(a.generation, 0), Ordering::Release);
    // The network thread clears the word (a datagram arrives) between the
    // load and the clock sample. The poll judges the word it loaded first,
    // with the later time.
    let rel = c.poll_stalls(|| {
        sh.stream().stalled_since.store(0, Ordering::Release);
        3_000
    });
    assert!(rel.contains(0));
}

// ---------------------------------------------------------------------------
// Snapshot, gate and strip
// ---------------------------------------------------------------------------

#[test]
fn snapshot_detects_a_changed_state_gen() {
    let shared = SlotShared::default();
    let mut c = ControlSlot::new(Arc::new(SlotShared::default()));
    for s in c.activate_plan(5, peer(5), 48_000, 2, StripParams::default()) {
        shared.apply(s);
    }
    // Plain read.
    let s = assert_no_alloc(|| shared.snapshot());
    assert_eq!(
        (s.state, s.generation, s.session_id),
        (SlotState::Active, 1, 5)
    );
    // The second state_gen load returns a different word.
    let mut n = 0;
    let s = assert_no_alloc(|| {
        snapshot_with(|w| {
            n += 1;
            if n == 4 {
                pack_state_gen(SlotState::Releasing, 1)
            } else {
                shared.load(w)
            }
        })
    });
    assert_eq!(s, DROP_SNAPSHOT);
    assert_eq!(n, 4);
}

#[test]
fn gate_binds_once_then_runs_and_releases() {
    let (mut c, _n, mut r) = small(1);
    assert_eq!(gate(&mut r, 0), GateAction::Off);
    assert!(!ack(&mut r, 0, 1));
    let a = admit(&mut c, 1);
    let g = a.generation;
    assert_eq!(gate(&mut r, 0), GateAction::Bind(g));
    assert_eq!(gate(&mut r, 0), GateAction::Run(g));
    assert_eq!(gate(&mut r, 0), GateAction::Run(g));
    // Ack for a generation not reported as Release: refused, no store.
    assert!(!ack(&mut r, 0, g));
    assert_eq!(r.get_mut(0).expect("slot").shared().load_render_ack(), 0);
    c.release(0, g, 0).expect("release");
    assert_eq!(gate(&mut r, 0), GateAction::Release(g));
    assert_eq!(gate(&mut r, 0), GateAction::Release(g));
    assert!(!ack(&mut r, 0, g + 1));
    assert!(ack(&mut r, 0, g));
    assert!(ack(&mut r, 0, g), "idempotent");
    assert_eq!(r.get_mut(0).expect("slot").shared().load_render_ack(), g);
    assert_eq!(gate(&mut r, 0), GateAction::Off);
    c.poll_releases(1);
    assert_eq!(gate(&mut r, 0), GateAction::Off);
    let a2 = admit(&mut c, 2);
    assert_eq!(gate(&mut r, 0), GateAction::Bind(a2.generation));
    assert_eq!(gate(&mut r, 0), GateAction::Run(a2.generation));
}

#[test]
fn gate_rebinds_when_a_generation_is_skipped() {
    // Device closed: the valve frees the slot without the render thread
    // ever seeing Releasing.
    let (mut c, _n, mut r) = small(1);
    let a1 = admit(&mut c, 1);
    assert_eq!(gate(&mut r, 0), GateAction::Bind(a1.generation));
    c.release(0, a1.generation, 0).expect("release");
    assert!(c.poll_releases(RELEASE_VALVE_MS).contains(0));
    let a2 = admit(&mut c, 2);
    assert_eq!(gate(&mut r, 0), GateAction::Bind(a2.generation));
    assert_eq!(gate(&mut r, 0), GateAction::Run(a2.generation));
    // A generation never reported as Release cannot be acked.
    assert!(!ack(&mut r, 0, a1.generation));
}

#[test]
fn strip_validation_and_generation_tags() {
    let (mut c, _n, mut r) = small(1);
    let d = StripParams::default();
    // Not Active.
    assert_eq!(
        c.set_strip(0, 1, d),
        Err(StripError::Slot(SlotError::NotActive))
    );
    let a = admit(&mut c, 1);
    let g = a.generation;
    for bad in [f32::NAN, f32::INFINITY, -60.01, 12.01] {
        assert!(matches!(
            c.set_strip(0, g, StripParams { gain_db: bad, ..d }),
            Err(StripError::GainOutOfRange(_))
        ));
    }
    for bad in [f32::NAN, f32::NEG_INFINITY, -1.01, 1.01] {
        assert!(matches!(
            c.set_strip(0, g, StripParams { pan: bad, ..d }),
            Err(StripError::PanOutOfRange(_))
        ));
    }
    assert_eq!(
        c.set_strip(0, g + 1, d),
        Err(StripError::Slot(SlotError::StaleGeneration))
    );
    assert_eq!(
        c.set_strip(1, g, d),
        Err(StripError::Slot(SlotError::NoSuchSlot))
    );
    // Nothing published so far beyond the defaults; render not bound yet.
    assert_eq!(strip(&mut r, 0), None);
    assert_eq!(gate(&mut r, 0), GateAction::Bind(g));
    assert_eq!(strip(&mut r, 0), Some(d));
    for edge in [
        StripParams {
            gain_db: -60.0,
            pan: -1.0,
            muted: true,
        },
        StripParams {
            gain_db: 12.0,
            pan: 1.0,
            muted: false,
        },
    ] {
        c.set_strip(0, g, edge).expect("edge");
        assert_eq!(strip(&mut r, 0), Some(edge));
        assert_eq!(c.status(0).expect("slot").strip, edge);
    }
    // A command tagged with another generation is ignored.
    let stale = StripCommand {
        generation: g + 1,
        params: strip_for(1, 1),
    };
    c.slots[0].shared.apply(Store::Strip(stale));
    assert_eq!(strip(&mut r, 0), None);
    // Release, free and re-admit: the gate still bound to g ignores the new
    // generation's command until it binds.
    c.release(0, g, 0).expect("release");
    assert_eq!(gate(&mut r, 0), GateAction::Release(g));
    assert!(ack(&mut r, 0, g));
    c.poll_releases(1);
    let p2 = strip_for(2, 0);
    let a2 = c.admit(sid(2), peer(2), 48_000, 2, p2).expect("admit");
    assert_eq!(strip(&mut r, 0), None);
    assert_eq!(gate(&mut r, 0), GateAction::Bind(a2.generation));
    assert_eq!(strip(&mut r, 0), Some(p2));
}

// ---------------------------------------------------------------------------
// Deterministic interleavings
// ---------------------------------------------------------------------------

/// Format published for generation `g` at epoch `e` (encodes both).
fn fmt_for(g: u32, e: u8) -> (u32, u8, u8) {
    (48_000 + 1_000 * u32::from(e) + g, 2 - (e & 1), e)
}

/// Control program for one connect, format update, strip change, release,
/// free and reconnect cycle, as a queue of single-store steps. The free
/// step is a poll that may need repeating.
#[derive(Debug)]
struct ControlProgram {
    slot: ControlSlot,
    stores: VecDeque<Store>,
    phase: u8,
    device_open: bool,
    /// Generations whose Free store was applied.
    freed: Vec<u32>,
}

impl ControlProgram {
    fn new(shared: Arc<SlotShared>, device_open: bool) -> Self {
        Self {
            slot: ControlSlot::new(shared),
            // Pre-sized: steps run inside no-alloc scopes.
            stores: VecDeque::with_capacity(8),
            phase: 0,
            device_open,
            freed: Vec::with_capacity(4),
        }
    }

    fn admit_stores(&mut self) {
        let g = next_generation(self.slot.generation);
        let (fs, ch, _) = fmt_for(g, 0);
        let plan = self
            .slot
            .activate_plan(sid(g), peer(g), fs, ch, strip_for(g, 0));
        self.stores.extend(plan);
    }

    /// Executes one atomic step. Returns false once the program is done.
    fn step(&mut self) -> bool {
        loop {
            if let Some(s) = self.stores.pop_front() {
                self.slot.shared.apply(s);
                return true;
            }
            let g = self.slot.generation;
            match self.phase {
                0 => self.admit_stores(),
                1 => {
                    let (fs, ch, e) = fmt_for(g, 1);
                    let s = self.slot.format_plan(g, fs, ch, e).expect("format");
                    self.stores.push_back(s);
                }
                2 => {
                    let s = self.slot.strip_plan(g, strip_for(g, 1)).expect("strip");
                    self.stores.push_back(s);
                }
                3 => {
                    let s = self.slot.release_plan(g, 0).expect("release");
                    self.stores.push_back(s);
                }
                4 => {
                    // One poll is one step, successful or not.
                    if let Some(s) = self.slot.free_plan(self.device_open, RELEASE_VALVE_MS) {
                        self.slot.shared.apply(s);
                        self.freed.push(g);
                        self.phase += 1;
                    }
                    return true;
                }
                5 => self.admit_stores(),
                6 => {
                    let s = self.slot.strip_plan(g, strip_for(g, 1)).expect("strip");
                    self.stores.push_back(s);
                }
                _ => return false,
            }
            self.phase += 1;
        }
    }
}

/// Number of single-store steps of [`ControlProgram`] with one successful
/// free poll: 6 + 1 + 1 + 1 + 1 + 6 + 1.
const CONTROL_STEPS: usize = 17;

/// All nondecreasing `k`-tuples over `0..=n`.
fn cuts(n: usize, k: usize) -> Vec<Vec<usize>> {
    fn rec(n: usize, k: usize, lo: usize, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if cur.len() == k {
            out.push(cur.clone());
            return;
        }
        for v in lo..=n {
            cur.push(v);
            rec(n, k, v, cur, out);
            cur.pop();
        }
    }
    let mut out = Vec::new();
    rec(n, k, 0, &mut Vec::new(), &mut out);
    out
}

fn check_snapshot(s: &SlotSnapshot) {
    if s.state != SlotState::Active {
        return;
    }
    let g = s.generation;
    assert!(g == 1 || g == 2, "{s:?}");
    assert_eq!(s.session_id, sid(g), "{s:?}");
    assert_eq!(s.peer_ip, peer(g), "{s:?}");
    let f = (s.fs_in, s.channels, s.epoch);
    assert!(f == fmt_for(g, 0) || f == fmt_for(g, 1), "{s:?}");
}

/// Every ordering of the control steps against one snapshot's loads. The
/// slot is freed by the valve (no render thread), so the control program is
/// a fixed sequence of 17 stores; the snapshot's up to four loads can each
/// fall anywhere in it.
#[test]
fn interleavings_control_vs_snapshot() {
    let all = cuts(CONTROL_STEPS, 4);
    assert_eq!(all.len(), 5985); // multisets of 4 from 0..=17: C(21, 4)
    let mut dropped = 0usize;
    let mut active = 0usize;
    for cut in &all {
        let shared = Arc::new(SlotShared::default());
        let mut prog = ControlProgram::new(Arc::clone(&shared), false);
        let mut done = 0usize;
        let mut k = 0usize;
        let s = assert_no_alloc(|| {
            snapshot_with(|w| {
                let target = cut.get(k).copied().unwrap_or(CONTROL_STEPS);
                while done < target {
                    assert!(prog.step());
                    done += 1;
                }
                k += 1;
                shared.load(w)
            })
        });
        while prog.step() {
            done += 1;
            // The free poll repeats until the valve frees the slot; a valve
            // that never does must fail here, not hang.
            assert!(
                done < CONTROL_STEPS + 8,
                "the control program did not finish: {done} steps, phase {}, freed {:?}",
                prog.phase,
                prog.freed
            );
        }
        assert_eq!(done, CONTROL_STEPS);
        assert_eq!(prog.freed, vec![1]);
        check_snapshot(&s);
        if s == DROP_SNAPSHOT {
            dropped += 1;
        }
        if s.state == SlotState::Active {
            active += 1;
        }
    }
    // The re-read must have mattered in some orderings, and the snapshot
    // must have succeeded in others.
    assert!(dropped > 0 && active > 0, "{dropped} {active}");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RenderStep {
    Poll,
    Strip,
    Ack(u32),
}

/// Render-side model: gate polls, a strip load after every Bind or Run,
/// and an ack after every Release.
#[derive(Debug)]
struct RenderProgram {
    gate: RenderGate,
    next: RenderStep,
    binds: Vec<u32>,
    released: Vec<u32>,
    acked: Vec<u32>,
    /// The valve path (device closed): a slot can be freed and re-admitted
    /// between a poll and the strip load after it, so the load may be
    /// `None`.
    valve: bool,
    /// The bound generation of each strip load that returned `None`.
    no_strip: Vec<u32>,
    /// The action of the last poll and the bound generation and result of
    /// the last strip load (valve mode), for the end-of-run checks.
    last_poll: Option<GateAction>,
    last_load: Option<(u32, Option<StripParams>)>,
}

impl RenderProgram {
    /// Device open: only the render ack frees the slot, so the bound
    /// generation's strip is always there.
    fn new() -> Self {
        Self {
            gate: RenderGate::default(),
            next: RenderStep::Poll,
            binds: Vec::new(),
            released: Vec::new(),
            acked: Vec::new(),
            valve: false,
            no_strip: Vec::new(),
            last_poll: None,
            last_load: None,
        }
    }

    /// Device closed: the valve frees the slot without an ack.
    fn new_valve() -> Self {
        Self {
            valve: true,
            ..Self::new()
        }
    }

    fn poll(&mut self, shared: &SlotShared) -> GateAction {
        let action = assert_no_alloc(|| self.gate.poll(shared));
        self.last_poll = Some(action);
        action
    }

    fn step(&mut self, shared: &SlotShared) {
        match self.next {
            RenderStep::Poll => match self.poll(shared) {
                GateAction::Bind(g) => {
                    assert!(!self.binds.contains(&g), "second Bind({g})");
                    self.binds.push(g);
                    self.next = RenderStep::Strip;
                }
                GateAction::Run(g) => {
                    assert_eq!(self.binds.last(), Some(&g), "Run({g}) before Bind");
                    self.next = RenderStep::Strip;
                }
                GateAction::Release(g) => {
                    if !self.released.contains(&g) {
                        self.released.push(g);
                    }
                    self.next = RenderStep::Ack(g);
                }
                GateAction::Off => {}
            },
            RenderStep::Strip => {
                let g = self.gate.bound();
                let p = assert_no_alloc(|| self.gate.strip(shared));
                if self.valve {
                    // The slot may have been freed by the valve and
                    // re-admitted since the poll: no strip, or the bound
                    // generation's, never another generation's.
                    match p {
                        Some(p) => {
                            assert!(p == strip_for(g, 0) || p == strip_for(g, 1), "{g} {p:?}");
                        }
                        None => self.no_strip.push(g),
                    }
                    self.last_load = Some((g, p));
                } else {
                    // With the device open (no valve) the strip cell is
                    // stored before the state_gen that the gate saw, and
                    // the slot cannot be reused before this thread acks, so
                    // the bound generation's command is there.
                    let p = p.unwrap_or_else(|| panic!("no strip for {g}"));
                    assert!(p == strip_for(g, 0) || p == strip_for(g, 1), "{g} {p:?}");
                }
                self.next = RenderStep::Poll;
            }
            RenderStep::Ack(g) => {
                assert!(self.released.contains(&g));
                assert!(!assert_no_alloc(|| self
                    .gate
                    .ack(shared, g.wrapping_add(7))));
                assert!(assert_no_alloc(|| self.gate.ack(shared, g)));
                self.acked.push(g);
                self.next = RenderStep::Poll;
            }
        }
    }
}

/// One control step; with the device open, a step that frees a generation
/// must come after that generation's ack.
fn step_checked(ctl: &mut ControlProgram, ren: &RenderProgram) {
    let before = ctl.freed.len();
    ctl.step();
    if ctl.freed.len() > before {
        let g = *ctl.freed.last().expect("just freed");
        assert!(
            ren.acked.contains(&g),
            "freed {g} before its ack (acked {:?})",
            ren.acked
        );
    }
}

/// Every ordering of the control program (device open, so only the render
/// ack frees the slot) against six render steps.
#[test]
fn interleavings_control_vs_render_gate() {
    const SLACK: usize = 2; // failed free polls allowed
    const NC: usize = CONTROL_STEPS + SLACK;
    const NR: usize = 6;
    // Positions of the render steps among NC + NR steps.
    let all = cuts(NC, NR);
    assert_eq!(all.len(), 177_100); // multisets of 6 from 0..=19: C(25, 6)
    let mut completed = 0usize;
    let mut rebinds = 0usize;
    for cut in &all {
        let shared = Arc::new(SlotShared::default());
        let mut ctl = ControlProgram::new(Arc::clone(&shared), true);
        let mut ren = RenderProgram::new();
        let mut done = 0usize;
        for &target in cut {
            while done < target {
                step_checked(&mut ctl, &ren);
                done += 1;
            }
            ren.step(&shared);
        }
        while done < NC {
            step_checked(&mut ctl, &ren);
            done += 1;
        }
        // Free only after the matching ack (also checked at the freeing
        // step, by `step_checked`).
        for g in &ctl.freed {
            assert!(ren.acked.contains(g), "freed {g} without ack");
        }
        // Acks only for generations seen Releasing.
        for g in &ren.acked {
            assert!(ren.released.contains(g));
        }
        if ctl.phase > 6 {
            completed += 1;
        }
        if ren.binds.len() == 2 {
            rebinds += 1;
        }
    }
    assert!(completed > 0 && rebinds > 0, "{completed} {rebinds}");
}

/// Every ordering of the control program with the device closed (the first
/// free poll frees by the valve: no slack, no failed poll) against six
/// render steps. A strip load may then find the slot re-admitted since the
/// poll and return `None`, and the free may come before any ack.
#[test]
fn interleavings_control_vs_render_gate_device_closed() {
    const NR: usize = 6;
    let all = cuts(CONTROL_STEPS, NR);
    assert_eq!(all.len(), 100_947); // multisets of 6 from 0..=17: C(23, 6)
    let mut no_strip_at_1 = 0usize;
    let mut freed_before_any_ack = 0usize;
    for cut in &all {
        let shared = Arc::new(SlotShared::default());
        let mut ctl = ControlProgram::new(Arc::clone(&shared), false);
        let mut ren = RenderProgram::new_valve();
        let mut done = 0usize;
        let mut step_ctl = |ctl: &mut ControlProgram, ren: &RenderProgram| {
            let before = ctl.freed.len();
            ctl.step();
            if ctl.freed.len() > before && ren.acked.is_empty() {
                freed_before_any_ack += 1;
            }
        };
        for &target in cut {
            while done < target {
                step_ctl(&mut ctl, &ren);
                done += 1;
            }
            ren.step(&shared);
        }
        while done < CONTROL_STEPS {
            step_ctl(&mut ctl, &ren);
            done += 1;
        }
        // Acks only for generations seen Releasing.
        for g in &ren.acked {
            assert!(ren.released.contains(g));
        }
        if ren.no_strip.contains(&1) {
            no_strip_at_1 += 1;
        }
        // Quiescence: the control program is done, and within four more
        // render steps (a pending ack or strip load, a poll, a strip load)
        // the render side binds or runs generation 2 and loads its strip.
        assert!(ctl.phase > 6, "{cut:?}: control phase {}", ctl.phase);
        assert_eq!(ctl.freed, vec![1], "{cut:?}");
        let mut polled = false;
        let mut loaded = None;
        for _ in 0..4 {
            let was = ren.next;
            ren.step(&shared);
            match (was, ren.last_poll) {
                (RenderStep::Poll, Some(GateAction::Bind(2) | GateAction::Run(2))) => polled = true,
                (RenderStep::Strip, _) if polled => {
                    loaded = ren.last_load;
                    break;
                }
                _ => {}
            }
        }
        assert_eq!(
            loaded,
            Some((2, Some(strip_for(2, 1)))),
            "{cut:?}: no quiescent strip load of generation 2"
        );
    }
    // The valve path was exercised: a load after a free and re-admission,
    // and a free before any ack.
    assert!(no_strip_at_1 > 0, "no strip load returned None at gen 1");
    assert!(freed_before_any_ack > 0, "no ordering freed before an ack");
}
