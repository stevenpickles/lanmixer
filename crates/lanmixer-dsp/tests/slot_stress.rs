//! Three-thread stress test of the slot lifecycle (story 891428): a control
//! thread runs connect / format / strip / release cycles, a network thread
//! takes snapshots, and a render thread drives the gates, strip loads and
//! acks. Every value the control thread publishes encodes the generation it
//! belongs to, so the readers can check that they never mix generations.

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use lanmixer_dsp::channel::StripParams;
use lanmixer_dsp::ingest::{SlotSnapshot, SlotState};
use lanmixer_dsp::slot::{GateAction, SlotTable, next_generation};
use lanmixer_testkit::no_alloc::assert_no_alloc;

const SLOTS: usize = 4;
const CYCLES: u64 = 10_000;
/// A single release must reach Free within this time.
const RELEASE_DEADLINE: Duration = Duration::from_secs(5);
/// Whole-test guard.
const TEST_DEADLINE: Duration = Duration::from_secs(120);

fn session_for(index: usize, g: u32) -> u32 {
    ((index as u32 + 1) << 24) | (g & 0x00FF_FFFF)
}

fn peer_for(g: u32) -> Ipv4Addr {
    Ipv4Addr::from(g)
}

/// Format for generation `g` at epoch `e`: `fs_in = g`, channels from `e`.
fn format_for(g: u32, e: u8) -> (u32, u8) {
    (g, 1 + (e & 1))
}

/// Strip values for generation `g`, variant `k` (0 or 1). In centi-dB the
/// gain is `-2 * (g % 3000) - k`; mute is `k == 1`.
fn strip_for(g: u32, k: u32) -> StripParams {
    StripParams {
        gain_db: -((g % 3000) as f32) / 50.0 - 0.01 * k as f32,
        pan: 0.0,
        muted: k == 1,
    }
}

fn strip_matches(g: u32, p: &StripParams) -> bool {
    let centi = (p.gain_db * 100.0).round() as i64;
    let base = -2 * i64::from(g % 3000);
    p.pan == 0.0 && ((centi == base && !p.muted) || (centi == base - 1 && p.muted))
}

/// A strip load in any gate state: a `Some` is the bound generation's
/// command, never another generation's (`bound` 0 has no command).
fn check_strip(index: usize, bound: u32, p: Option<StripParams>) {
    if let Some(p) = p {
        assert!(
            bound != 0 && strip_matches(bound, &p),
            "slot {index} bound {bound}: {p:?}"
        );
    }
}

fn check_snapshot(index: usize, s: &SlotSnapshot) {
    if s.state != SlotState::Active {
        return;
    }
    let g = s.generation;
    assert_ne!(g, 0);
    assert_eq!(s.session_id, session_for(index, g), "slot {index}: {s:?}");
    assert_eq!(s.peer_ip, peer_for(g), "slot {index}: {s:?}");
    assert_eq!(
        (s.fs_in, s.channels),
        format_for(g, s.epoch),
        "slot {index}: {s:?}"
    );
}

/// Small deterministic PRNG (xorshift).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
}

#[derive(Debug, Clone, Copy)]
enum Phase {
    Free,
    Active { g: u32, epoch: u8, ops_left: u32 },
    Releasing { g: u32, since: Instant },
}

#[test]
fn three_thread_lifecycle_stress() {
    let start = Instant::now();
    let (mut control, net, mut render) = SlotTable::new(SLOTS).expect("table").split();
    // The device is open throughout: only the render ack frees a slot.
    render.set_device_open(true);
    let stop = Arc::new(AtomicBool::new(false));
    let snapshots_active = Arc::new(AtomicU64::new(0));

    let net_thread = {
        let stop = Arc::clone(&stop);
        let seen = Arc::clone(&snapshots_active);
        thread::spawn(move || {
            let mut active = 0u64;
            while !stop.load(Ordering::Acquire) {
                for i in 0..SLOTS {
                    let slot = net.get(i).expect("slot");
                    let s = assert_no_alloc(|| slot.snapshot());
                    check_snapshot(i, &s);
                    if s.state == SlotState::Active {
                        active += 1;
                    }
                }
                thread::yield_now();
            }
            seen.store(active, Ordering::Release);
        })
    };

    let render_thread = {
        let stop = Arc::clone(&stop);
        thread::spawn(move || {
            let mut bound = [0u32; SLOTS];
            let mut released = [0u32; SLOTS];
            let mut hold = [0u32; SLOTS];
            let mut acks = 0u64;
            let mut binds = 0u64;
            let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
            while !stop.load(Ordering::Acquire) {
                for (i, slot) in render.iter_mut().enumerate() {
                    let action = assert_no_alloc(|| slot.gate());
                    match action {
                        GateAction::Off => {
                            // The control thread may already have stored
                            // the next generation's strip, ahead of its
                            // state_gen: the tag check must give None.
                            let p = assert_no_alloc(|| slot.strip());
                            check_strip(i, bound[i], p);
                        }
                        GateAction::Bind(g) => {
                            assert!(g > bound[i], "slot {i}: Bind({g}) after {}", bound[i]);
                            bound[i] = g;
                            binds += 1;
                            // With the device open (no valve): published
                            // before state_gen and not reusable before this
                            // thread acks, so it must be there.
                            let p = assert_no_alloc(|| slot.strip());
                            let p = p.unwrap_or_else(|| panic!("slot {i}: no strip at Bind({g})"));
                            assert!(strip_matches(g, &p), "slot {i} g {g}: {p:?}");
                        }
                        GateAction::Run(g) => {
                            assert_eq!(bound[i], g, "slot {i}: Run({g}) before Bind");
                            let p = assert_no_alloc(|| slot.strip());
                            check_strip(i, bound[i], p);
                        }
                        GateAction::Release(g) => {
                            if released[i] != g {
                                released[i] = g;
                                hold[i] = rng.next() % 4;
                            }
                            let p = assert_no_alloc(|| slot.strip());
                            check_strip(i, bound[i], p);
                            // An ack for any other generation is refused.
                            assert!(!assert_no_alloc(|| slot.ack(g.wrapping_add(1))));
                            if hold[i] == 0 {
                                assert_eq!(released[i], g);
                                assert!(assert_no_alloc(|| slot.ack(g)));
                                acks += 1;
                            } else {
                                hold[i] -= 1;
                            }
                        }
                    }
                }
                thread::yield_now();
            }
            (acks, binds)
        })
    };

    let mut phase = [Phase::Free; SLOTS];
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    let mut completed = 0u64;
    let mut admits = 0u64;
    let mut formats = 0u64;
    let mut strips = 0u64;
    while completed < CYCLES {
        assert!(start.elapsed() < TEST_DEADLINE, "stress test deadline");
        // Admit into every Free slot; admission takes the lowest index.
        while let Some(i) = phase.iter().position(|p| matches!(p, Phase::Free)) {
            let st = control.status(i).expect("slot");
            assert_eq!(st.state, SlotState::Free);
            let g = next_generation(st.generation);
            let (fs, ch) = format_for(g, 0);
            let a = control
                .admit(
                    session_for(i, g),
                    peer_for(g),
                    fs,
                    ch,
                    strip_for(g, rng.next() % 2),
                )
                .expect("admit");
            assert_eq!((a.index, a.generation), (i, g));
            admits += 1;
            phase[i] = Phase::Active {
                g,
                epoch: 0,
                ops_left: rng.next() % 6,
            };
        }
        for (i, p) in phase.iter_mut().enumerate() {
            match *p {
                Phase::Active { g, epoch, ops_left } if ops_left > 0 => {
                    if rng.next().is_multiple_of(2) {
                        let e = epoch.wrapping_add(1);
                        let (fs, ch) = format_for(g, e);
                        control.format_update(i, g, fs, ch, e).expect("format");
                        formats += 1;
                        *p = Phase::Active {
                            g,
                            epoch: e,
                            ops_left: ops_left - 1,
                        };
                    } else {
                        control
                            .set_strip(i, g, strip_for(g, rng.next() % 2))
                            .expect("strip");
                        strips += 1;
                        *p = Phase::Active {
                            g,
                            epoch,
                            ops_left: ops_left - 1,
                        };
                    }
                }
                Phase::Active { g, .. } => {
                    control.release(i, g, 0).expect("release");
                    *p = Phase::Releasing {
                        g,
                        since: Instant::now(),
                    };
                }
                Phase::Releasing { g, since } => {
                    assert!(
                        since.elapsed() < RELEASE_DEADLINE,
                        "slot {i}: release of {g} never reached Free"
                    );
                }
                Phase::Free => {}
            }
        }
        let freed = control.poll_releases(start.elapsed().as_millis() as u32);
        for i in freed.iter() {
            let Phase::Releasing { g, .. } = phase[i] else {
                panic!("slot {i} freed while not releasing");
            };
            let st = control.status(i).expect("slot");
            assert_eq!((st.state, st.generation), (SlotState::Free, g));
            phase[i] = Phase::Free;
            completed += 1;
        }
        thread::yield_now();
    }
    // Every release reaches Free: drain the ones still in flight.
    let drain_start = Instant::now();
    while phase.iter().any(|p| matches!(p, Phase::Releasing { .. })) {
        assert!(
            drain_start.elapsed() < RELEASE_DEADLINE,
            "release never reached Free"
        );
        for i in control.poll_releases(0).iter() {
            phase[i] = Phase::Free;
            completed += 1;
        }
        thread::yield_now();
    }

    stop.store(true, Ordering::Release);
    net_thread.join().expect("network thread");
    let (acks, binds) = render_thread.join().expect("render thread");
    let snaps = snapshots_active.load(Ordering::Acquire);
    let elapsed = start.elapsed();
    println!(
        "slot stress: {completed} cycles ({admits} admits, {formats} format updates, \
         {strips} strip sets), {acks} acks, {binds} binds, {snaps} active snapshots, \
         {elapsed:?}"
    );
    assert!(completed >= CYCLES);
    // Every completed cycle was freed by exactly one render ack.
    assert_eq!(acks, completed);
    assert!(binds > 0 && snaps > 0);
}
