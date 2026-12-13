#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, VecDeque};
use std::rc::Rc;

use lanmixer_dsp::ingest::pack_stalled_since;
use lanmixer_dsp::slot::{GateAction, NetSlots, RenderSlots, SlotTable};
use lanmixer_protocol::control::{Os, decode_payload};

use super::*;

// ----- harness ---------------------------------------------------------------

struct TestEnv {
    now: Rc<Cell<u32>>,
    rng: u64,
    scripted: Rc<RefCell<VecDeque<u32>>>,
    fs_out: u32,
}

impl SessionEnv for TestEnv {
    fn now_ms(&mut self) -> u32 {
        self.now.get()
    }
    fn random_u32(&mut self) -> u32 {
        if let Some(v) = self.scripted.borrow_mut().pop_front() {
            return v;
        }
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 32) as u32
    }
    fn server_sample_rate(&mut self) -> u32 {
        self.fs_out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Out {
    Msg(ConnId, ControlMessage),
    Close(ConnId),
}

struct Harness<H: HintSink = Arc<CaptureHints>> {
    mgr: SessionManager<TestEnv, H>,
    net: Rc<NetSlots>,
    render: RenderSlots,
    now: Rc<Cell<u32>>,
    scripted: Rc<RefCell<VecDeque<u32>>>,
}

fn config(defaults: &[(&str, StripParams)]) -> SessionConfig {
    SessionConfig {
        udp_port: 55_100,
        heartbeat_interval_ms: HEARTBEAT_INTERVAL_MS,
        client_defaults: defaults
            .iter()
            .map(|(n, p)| ((*n).to_owned(), *p))
            .collect(),
    }
}

fn harness_with<H: HintSink>(
    max_clients: usize,
    cfg: SessionConfig,
    hints: impl FnOnce(Rc<NetSlots>) -> H,
) -> Harness<H> {
    harness_loaded(max_clients, cfg, hints, BurstMemory::new())
}

/// [`harness_with`] over a manager built with `bursts` (a loaded table).
fn harness_loaded<H: HintSink>(
    max_clients: usize,
    cfg: SessionConfig,
    hints: impl FnOnce(Rc<NetSlots>) -> H,
    bursts: BurstMemory,
) -> Harness<H> {
    let (c, n, r) = SlotTable::new(max_clients).unwrap().split();
    let net = Rc::new(n);
    let now = Rc::new(Cell::new(1_000));
    let scripted = Rc::new(RefCell::new(VecDeque::new()));
    let env = TestEnv {
        now: now.clone(),
        rng: 0x9E37_79B9_7F4A_7C15,
        scripted: scripted.clone(),
        fs_out: 48_000,
    };
    let mgr = SessionManager::new(MixerState::new(c), cfg, env, hints(net.clone()))
        .with_burst_memory(bursts);
    Harness {
        mgr,
        net,
        render: r,
        now,
        scripted,
    }
}

fn harness(max_clients: usize) -> Harness {
    harness_with(max_clients, config(&[]), |_| Arc::new(CaptureHints::new()))
}

impl<H: HintSink> Harness<H> {
    fn now(&self) -> u32 {
        self.now.get()
    }
    fn set(&mut self, t: u32) {
        self.now.set(t);
    }
    fn advance(&mut self, ms: u32) {
        self.now.set(self.now.get().wrapping_add(ms));
    }
    fn poll_at(&mut self, t: u32) -> Vec<Out> {
        self.set(t);
        self.mgr.poll();
        self.take()
    }
    fn take(&mut self) -> Vec<Out> {
        self.mgr
            .drain_actions()
            .map(|a| match a {
                Action::Send { conn, frame } => {
                    let n = u32::from_be_bytes(frame[..4].try_into().unwrap()) as usize;
                    assert_eq!(n, frame.len() - 4);
                    Out::Msg(
                        conn,
                        decode_payload(&frame[4..]).expect("sent frame decodes"),
                    )
                }
                Action::Close { conn } => Out::Close(conn),
            })
            .collect()
    }
    fn send(&mut self, conn: ConnId, msg: &ControlMessage) -> Vec<Out> {
        self.mgr.on_bytes(conn, &encode_frame(msg).unwrap());
        self.take()
    }
    fn hello(&mut self, conn: ConnId, h: ClientHello) -> Vec<Out> {
        self.send(conn, &ControlMessage::ClientHello(h))
    }
    fn accept(&mut self) -> ConnId {
        self.mgr
            .accept(Ipv4Addr::new(10, 0, 10, 2))
            .expect("accepted")
    }
    /// Accept, hello, expect a welcome.
    fn connect(&mut self, h: ClientHello) -> (ConnId, ServerWelcome) {
        let c = self.accept();
        let out = self.hello(c, h);
        match out.as_slice() {
            [Out::Msg(id, ControlMessage::ServerWelcome(w))] if *id == c => (c, w.clone()),
            other => panic!("expected a welcome, got {other:?}"),
        }
    }
    /// The render thread acks every Releasing slot.
    fn ack_all(&mut self) {
        for i in 0..self.render.len() {
            let s = self.render.get_mut(i).unwrap();
            if let GateAction::Release(g) = s.gate() {
                assert!(s.ack(g));
            }
        }
    }
    fn state(&self, index: usize) -> (SlotState, u32) {
        let s = self.mgr.mixer().slots().status(index).unwrap();
        (s.state, s.generation)
    }
    fn stall(&self, index: usize, generation: u32, tag_ms: u32) {
        self.net
            .get(index)
            .unwrap()
            .shared()
            .stream()
            .stalled_since
            .store(
                pack_stalled_since(generation, tag_ms),
                std::sync::atomic::Ordering::Release,
            );
    }
}

fn uuid(n: u8) -> String {
    format!("6f1c2a9e-3b7d-4c55-9a0e-{n:012x}")
}

fn hello(n: u8, name: &str) -> ClientHello {
    ClientHello {
        protocol_version: 1,
        client_uuid: uuid(n),
        client_name: name.to_owned(),
        os: Os::Linux,
        sample_rate: 48_000,
        channels: 2,
        sample_format: "f32le".to_owned(),
        packet_duration_ms: 1,
        capture_block_frames: 480,
    }
}

fn raw(json: &str) -> Vec<u8> {
    let mut v = u32::try_from(json.len()).unwrap().to_be_bytes().to_vec();
    v.extend_from_slice(json.as_bytes());
    v
}

fn goodbye(
    conn: ConnId,
    reason: GoodbyeReason,
    session_id: Option<u32>,
    message: Option<&str>,
) -> Out {
    Out::Msg(
        conn,
        ControlMessage::Goodbye(Goodbye {
            reason,
            session_id,
            message: message.map(str::to_owned),
        }),
    )
}

fn ping(seq: u32) -> ControlMessage {
    ControlMessage::Ping(Ping {
        seq,
        client_monotonic_us: 77,
        last_rtt_us: None,
    })
}

fn pong(conn: ConnId, seq: u32) -> Out {
    Out::Msg(
        conn,
        ControlMessage::Pong(Pong {
            seq,
            client_monotonic_us: 77,
        }),
    )
}

/// The goodbye reason sent to `conn`, if any.
fn reason_of(out: &[Out], conn: ConnId) -> Option<GoodbyeReason> {
    out.iter().find_map(|o| match o {
        Out::Msg(c, ControlMessage::Goodbye(g)) if *c == conn => Some(g.reason),
        _ => None,
    })
}

// ----- happy path ------------------------------------------------------------

#[test]
fn hello_is_welcomed_and_activates_the_lowest_free_slot() {
    let mut h = harness(2);
    let (c, w) = h.connect(hello(1, "win-c"));
    assert_eq!(w.protocol_version, 1);
    assert_eq!(w.client_id, 0);
    assert_ne!(w.session_id, 0);
    assert_eq!(w.udp_port, 55_100);
    assert_eq!(w.server_sample_rate, 48_000);
    assert_eq!(w.heartbeat_interval_ms, 1_000);
    let s = h.mgr.mixer().slots().status(0).unwrap();
    assert_eq!(
        (
            s.state,
            s.generation,
            s.session_id,
            s.peer,
            s.fs_in,
            s.channels,
            s.epoch
        ),
        (
            SlotState::Active,
            1,
            w.session_id,
            Ipv4Addr::new(10, 0, 10, 2),
            48_000,
            2,
            0
        )
    );
    assert_eq!(h.mgr.phase(c), Some(ConnPhase::Session));
    let info = h.mgr.session(c).unwrap();
    assert_eq!((info.client_id, info.generation, info.epoch), (0, 1, 0));
    assert_eq!(h.mgr.hints().load(0), 480);

    let (_, w2) = h.connect(hello(2, "mac-b"));
    assert_eq!(w2.client_id, 1);
    assert_ne!(w2.session_id, w.session_id);
}

#[test]
fn frames_split_byte_by_byte_and_batched_are_handled() {
    let mut h = harness(1);
    let c = h.accept();
    let mut bytes = encode_frame(&ControlMessage::ClientHello(hello(1, "a"))).unwrap();
    bytes.extend(encode_frame(&ping(0)).unwrap());
    bytes.extend(encode_frame(&ping(1)).unwrap());
    let (first, rest) = bytes.split_at(bytes.len() - 3);
    for b in first {
        h.mgr.on_bytes(c, std::slice::from_ref(b));
    }
    h.mgr.on_bytes(c, rest);
    let out = h.take();
    assert!(matches!(
        out[0],
        Out::Msg(_, ControlMessage::ServerWelcome(_))
    ));
    assert_eq!(&out[1..], &[pong(c, 0), pong(c, 1)]);
}

#[test]
fn server_sample_rate_comes_from_the_environment() {
    let mut h = harness(1);
    h.mgr.env_mut().fs_out = 0;
    let (_, w) = h.connect(hello(1, "a"));
    assert_eq!(w.server_sample_rate, 0);
}

// ----- §4.A.5 validation order ----------------------------------------------

#[test]
fn version_mismatch_wins_over_every_other_field() {
    let mut h = harness(1);
    let c = h.accept();
    // Version 2, bad format, missing fields: still version_mismatch.
    h.mgr.on_bytes(
        c,
        &raw(r#"{"type":"client_hello","protocol_version":2,"sample_rate":1,"channels":9}"#),
    );
    assert_eq!(
        h.take(),
        vec![
            goodbye(
                c,
                GoodbyeReason::VersionMismatch,
                None,
                Some("server supports protocol_version 1")
            ),
            Out::Close(c)
        ]
    );
    // A malformed version is a protocol_error.
    let c = h.accept();
    h.mgr
        .on_bytes(c, &raw(r#"{"type":"client_hello","protocol_version":-1}"#));
    assert_eq!(reason_of(&h.take(), c), Some(GoodbyeReason::ProtocolError));
}

#[test]
fn bad_version_in_a_first_frame_other_than_hello_is_a_protocol_error() {
    // SPEC §4.A.5 step 1: the first frame must be a `client_hello`; only the
    // receiver of a hello reports `version_mismatch` (§4.A.2).
    let mut h = harness(1);
    let c = h.accept();
    h.mgr
        .on_bytes(c, &raw(r#"{"type":"server_welcome","protocol_version":2}"#));
    assert_eq!(
        h.take(),
        vec![
            goodbye(c, GoodbyeReason::ProtocolError, None, None),
            Out::Close(c)
        ]
    );
}

#[test]
fn bad_format_cases() {
    let cases: [fn(&mut ClientHello); 5] = [
        |x| x.sample_rate = 22_050,
        |x| x.channels = 3,
        |x| x.channels = 0,
        |x| x.sample_format = "s16le".to_owned(),
        |x| x.capture_block_frames = 0,
    ];
    for f in cases {
        let mut h = harness(1);
        let c = h.accept();
        let mut x = hello(1, "a");
        f(&mut x);
        assert_eq!(
            h.hello(c, x),
            vec![
                goodbye(c, GoodbyeReason::BadFormat, None, None),
                Out::Close(c)
            ]
        );
        assert_eq!(h.state(0).0, SlotState::Free);
    }
}

#[test]
fn bad_format_is_checked_before_replace() {
    let mut h = harness(1);
    let (old, _) = h.connect(hello(1, "a"));
    let c = h.accept();
    let mut x = hello(1, "a");
    x.capture_block_frames = 0;
    let out = h.hello(c, x);
    assert_eq!(
        out,
        vec![
            goodbye(c, GoodbyeReason::BadFormat, None, None),
            Out::Close(c)
        ]
    );
    // The old session is untouched.
    assert_eq!(h.mgr.phase(old), Some(ConnPhase::Session));
    assert_eq!(h.state(0), (SlotState::Active, 1));
}

#[test]
fn replace_is_checked_before_name_in_use_and_server_full() {
    // One slot, held by (uuid 1, "a"). A reconnect with uuid 1 must not be
    // refused as name_in_use (same name) or server_full (no Free slot).
    let mut h = harness(1);
    let (old, w) = h.connect(hello(1, "a"));
    let c = h.accept();
    let out = h.hello(c, hello(1, "a"));
    assert_eq!(
        out,
        vec![
            goodbye(old, GoodbyeReason::Replaced, Some(w.session_id), None),
            Out::Close(old)
        ]
    );
    assert_eq!(h.mgr.phase(c), Some(ConnPhase::Parked));
    assert_eq!(h.state(0), (SlotState::Releasing, 1));
}

#[test]
fn replace_is_checked_before_name_in_use() {
    // uuid 1 reconnects under the name uuid 2 holds: the uuid 1 session is
    // replaced first, and the name check runs after the park.
    let mut h = harness(2);
    h.render.set_device_open(true);
    let (old, w) = h.connect(hello(1, "a"));
    h.connect(hello(2, "b"));
    let c = h.accept();
    assert_eq!(
        h.hello(c, hello(1, "b")),
        vec![
            goodbye(old, GoodbyeReason::Replaced, Some(w.session_id), None),
            Out::Close(old)
        ]
    );
    h.ack_all();
    let t = h.now();
    assert_eq!(
        reason_of(&h.poll_at(t + 5), c),
        Some(GoodbyeReason::NameInUse)
    );
}

#[test]
fn name_in_use_is_checked_before_server_full() {
    let mut h = harness(1);
    h.connect(hello(1, "a"));
    let c = h.accept();
    assert_eq!(
        h.hello(c, hello(2, "a")),
        vec![
            goodbye(
                c,
                GoodbyeReason::NameInUse,
                None,
                Some("client_name is held by another client")
            ),
            Out::Close(c)
        ]
    );
    let c = h.accept();
    assert_eq!(
        h.hello(c, hello(2, "b")),
        vec![
            goodbye(
                c,
                GoodbyeReason::ServerFull,
                None,
                Some("1 of 1 slots in use")
            ),
            Out::Close(c)
        ]
    );
}

#[test]
fn name_in_use_needs_a_live_session() {
    let mut h = harness(2);
    let (c1, _) = h.connect(hello(1, "a"));
    h.send(
        c1,
        &ControlMessage::Goodbye(Goodbye {
            reason: GoodbyeReason::Shutdown,
            session_id: None,
            message: None,
        }),
    );
    // The old slot is Releasing, but its session is not live: "a" is free.
    let (_, w) = h.connect(hello(2, "a"));
    assert_eq!(w.client_id, 1);
}

// ----- parked admission (virtual time) ---------------------------------------

#[test]
fn reconnect_is_parked_and_gets_the_freed_slot_on_ack() {
    let mut h = harness(2);
    h.render.set_device_open(true);
    let (old, _) = h.connect(hello(1, "a"));
    let (other, _) = h.connect(hello(2, "b"));
    let t0 = h.now();
    let c = h.accept();
    let out = h.hello(c, hello(1, "a"));
    assert_eq!(reason_of(&out, old), Some(GoodbyeReason::Replaced));
    assert_eq!(h.mgr.phase(c), Some(ConnPhase::Parked));

    // While parked: other sessions are served, polls run, new
    // connections are handled.
    h.set(t0 + 20);
    assert_eq!(h.send(other, &ping(5)), vec![pong(other, 5)]);
    assert!(h.poll_at(t0 + 30).is_empty());
    let d = h.accept();
    assert_eq!(
        reason_of(&h.hello(d, hello(3, "c")), d),
        Some(GoodbyeReason::ServerFull)
    );
    assert_eq!(h.mgr.phase(c), Some(ConnPhase::Parked));

    // The render thread acks at t0 + 50; the next poll admits into slot 0.
    h.set(t0 + 50);
    h.ack_all();
    let out = h.poll_at(t0 + 55);
    match out.as_slice() {
        [Out::Msg(id, ControlMessage::ServerWelcome(w))] => {
            assert_eq!(*id, c);
            assert_eq!(w.client_id, 0);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(h.state(0), (SlotState::Active, 2));
    // Heartbeat runs from the welcome, not the hello.
    assert!(
        h.poll_at(t0 + 55 + 2_999)
            .iter()
            .all(|o| !matches!(o, Out::Close(x) if *x == c))
    );
}

#[test]
fn parked_admission_runs_the_checks_after_200_ms_without_ack() {
    let mut h = harness(1);
    h.render.set_device_open(true); // no valve
    h.connect(hello(1, "a"));
    let t0 = h.now();
    let c = h.accept();
    h.hello(c, hello(1, "a"));
    assert!(h.poll_at(t0 + 199).is_empty());
    assert_eq!(h.mgr.phase(c), Some(ConnPhase::Parked));
    assert_eq!(
        h.poll_at(t0 + 200),
        vec![
            goodbye(
                c,
                GoodbyeReason::ServerFull,
                None,
                Some("1 of 1 slots in use")
            ),
            Out::Close(c)
        ]
    );
}

#[test]
fn parked_admission_completes_through_the_safety_valve() {
    let mut h = harness(1); // device closed
    h.connect(hello(1, "a"));
    let t0 = h.now();
    let c = h.accept();
    h.hello(c, hello(1, "a"));
    assert!(h.poll_at(t0 + 99).is_empty());
    let out = h.poll_at(t0 + 100);
    assert!(matches!(out.as_slice(), [Out::Msg(id, ControlMessage::ServerWelcome(_))] if *id == c));
}

#[test]
fn a_second_reconnect_supersedes_the_parked_one() {
    let mut h = harness(1);
    h.render.set_device_open(true);
    h.connect(hello(1, "a"));
    let c1 = h.accept();
    h.hello(c1, hello(1, "a"));
    let c2 = h.accept();
    let out = h.hello(c2, hello(1, "a"));
    assert_eq!(
        out,
        vec![
            goodbye(c1, GoodbyeReason::Replaced, None, None),
            Out::Close(c1)
        ]
    );
    assert_eq!(h.mgr.phase(c2), Some(ConnPhase::Parked));
    h.ack_all();
    let t = h.now();
    assert!(
        matches!(h.poll_at(t + 5).as_slice(), [Out::Msg(id, ControlMessage::ServerWelcome(_))] if *id == c2)
    );
}

#[test]
fn a_frame_while_parked_is_a_protocol_error() {
    let mut h = harness(1);
    h.render.set_device_open(true);
    h.connect(hello(1, "a"));
    let c = h.accept();
    h.hello(c, hello(1, "a"));
    assert_eq!(
        h.send(c, &ping(0)),
        vec![
            goodbye(
                c,
                GoodbyeReason::ProtocolError,
                None,
                Some("unexpected message")
            ),
            Out::Close(c)
        ]
    );
}

// ----- deadlines and caps -----------------------------------------------------

#[test]
fn hello_deadline_is_2_s() {
    let mut h = harness(1);
    let t0 = h.now();
    let c = h.accept();
    assert!(h.poll_at(t0 + 1_999).is_empty());
    assert_eq!(
        h.poll_at(t0 + 2_000),
        vec![
            goodbye(c, GoodbyeReason::Timeout, None, Some("hello deadline")),
            Out::Close(c)
        ]
    );
}

#[test]
fn partial_frame_deadline_is_2_s_from_the_first_byte() {
    let mut h = harness(1);
    let (c, w) = h.connect(hello(1, "a"));
    let t0 = h.now();
    let f = encode_frame(&ping(0)).unwrap();
    h.mgr.on_bytes(c, &f[..2]); // first byte at t0
    h.set(t0 + 1_500);
    h.mgr.on_bytes(c, &f[2..5]); // more bytes do not restart the deadline
    assert!(h.poll_at(t0 + 1_999).is_empty());
    assert_eq!(
        h.poll_at(t0 + 2_000),
        vec![
            goodbye(
                c,
                GoodbyeReason::Timeout,
                Some(w.session_id),
                Some("partial-frame deadline")
            ),
            Out::Close(c)
        ]
    );
    assert_eq!(h.state(0).0, SlotState::Releasing);
}

#[test]
fn completing_a_frame_clears_the_partial_deadline() {
    let mut h = harness(1);
    let (c, _) = h.connect(hello(1, "a"));
    let t0 = h.now();
    let f = encode_frame(&ping(0)).unwrap();
    h.mgr.on_bytes(c, &f[..3]);
    h.set(t0 + 1_000);
    h.mgr.on_bytes(c, &f[3..]);
    h.take();
    assert!(h.poll_at(t0 + 2_500).is_empty());
}

#[test]
fn heartbeat_loss_is_3_intervals_without_a_frame() {
    let mut h = harness(1);
    let (c, w) = h.connect(hello(1, "a"));
    let t0 = h.now();
    h.set(t0 + 1_000);
    assert_eq!(h.send(c, &ping(0)), vec![pong(c, 0)]);
    assert!(h.poll_at(t0 + 3_999).is_empty());
    assert_eq!(
        h.poll_at(t0 + 4_000),
        vec![
            goodbye(
                c,
                GoodbyeReason::Timeout,
                Some(w.session_id),
                Some("heartbeat loss")
            ),
            Out::Close(c)
        ]
    );
    assert_eq!(h.state(0), (SlotState::Releasing, 1));
}

#[test]
fn heartbeat_interval_is_clamped_to_the_wire_range() {
    // 0 would time every session out at once (SPEC §4.A.3: 100-10000).
    let mut cfg = config(&[]);
    cfg.heartbeat_interval_ms = 0;
    let mut h = harness_with(1, cfg, |_| Arc::new(CaptureHints::new()));
    let (c, w) = h.connect(hello(1, "a"));
    assert_eq!(w.heartbeat_interval_ms, 100);
    let t0 = h.now();
    assert!(h.poll_at(t0 + 299).is_empty());
    assert_eq!(
        h.poll_at(t0 + 300),
        vec![
            goodbye(
                c,
                GoodbyeReason::Timeout,
                Some(w.session_id),
                Some("heartbeat loss")
            ),
            Out::Close(c)
        ]
    );

    let mut cfg = config(&[]);
    cfg.heartbeat_interval_ms = 20_000;
    let mut h = harness_with(1, cfg, |_| Arc::new(CaptureHints::new()));
    let (_, w) = h.connect(hello(1, "a"));
    assert_eq!(w.heartbeat_interval_ms, 10_000);
}

#[test]
fn at_most_4_connections_await_hello() {
    let mut h = harness(2);
    let ids: Vec<_> = (0..4).map(|_| h.accept()).collect();
    assert_eq!(h.mgr.accept(Ipv4Addr::LOCALHOST), None);
    assert_eq!(h.mgr.awaiting_hello(), 4);
    assert!(
        h.take().is_empty(),
        "the refused connection gets no goodbye"
    );
    // A hello moves one out of AwaitHello: room for one more.
    h.hello(ids[0], hello(1, "a"));
    assert!(h.mgr.accept(Ipv4Addr::LOCALHOST).is_some());
    assert_eq!(h.mgr.accept(Ipv4Addr::LOCALHOST), None);
    // A closed connection frees its place too.
    h.mgr.on_closed(ids[1]);
    assert!(h.mgr.accept(Ipv4Addr::LOCALHOST).is_some());
}

#[test]
fn parked_admissions_do_not_count_toward_the_await_hello_cap() {
    let mut h = harness(2);
    h.render.set_device_open(true); // no valve
    h.connect(hello(1, "a"));
    // The same client again on a new connection: parked, and with no ack
    // and no advance of the virtual time it stays parked.
    let parked = h.accept();
    h.hello(parked, hello(1, "a"));
    assert_eq!(h.mgr.phase(parked), Some(ConnPhase::Parked));
    // Four more connections fill AwaitHello; the parked one is not among them.
    for _ in 0..4 {
        assert!(h.mgr.accept(Ipv4Addr::LOCALHOST).is_some());
    }
    assert_eq!(h.mgr.awaiting_hello(), 4);
    assert_eq!(h.mgr.accept(Ipv4Addr::LOCALHOST), None);
    assert_eq!(h.mgr.phase(parked), Some(ConnPhase::Parked));
}

// ----- session messages --------------------------------------------------------

#[test]
fn ping_is_answered_with_pong() {
    let mut h = harness(1);
    let (c, _) = h.connect(hello(1, "a"));
    let p = ControlMessage::Ping(Ping {
        seq: u32::MAX,
        client_monotonic_us: u64::MAX,
        last_rtt_us: Some(5),
    });
    assert_eq!(
        h.send(c, &p),
        vec![Out::Msg(
            c,
            ControlMessage::Pong(Pong {
                seq: u32::MAX,
                client_monotonic_us: u64::MAX
            })
        )]
    );
}

fn fu(session_id: u32, epoch: u8, rate: u32, ch: u8) -> ControlMessage {
    ControlMessage::FormatUpdate(FormatUpdate {
        session_id,
        stream_epoch: epoch,
        sample_rate: rate,
        channels: ch,
    })
}

#[test]
fn format_update_is_validated_and_applied() {
    let mut h = harness(1);
    let (c, w) = h.connect(hello(1, "a"));
    assert!(h.send(c, &fu(w.session_id, 1, 44_100, 1)).is_empty());
    let s = h.mgr.mixer().slots().status(0).unwrap();
    assert_eq!(
        (s.fs_in, s.channels, s.epoch, s.generation),
        (44_100, 1, 1, 1)
    );
    assert_eq!(h.mgr.session(c).unwrap().epoch, 1);
    // Wraps 255 -> 0 like any other change.
    assert!(h.send(c, &fu(w.session_id, 0, 48_000, 2)).is_empty());
    assert_eq!(h.mgr.mixer().slots().status(0).unwrap().epoch, 0);
}

#[test]
fn format_update_refusals() {
    type Case = (fn(u32) -> ControlMessage, GoodbyeReason);
    let cases: [Case; 4] = [
        (
            |s| fu(s.wrapping_add(1).max(1), 1, 48_000, 2),
            GoodbyeReason::ProtocolError,
        ),
        (|s| fu(s, 0, 48_000, 2), GoodbyeReason::ProtocolError),
        (|s| fu(s, 1, 22_050, 2), GoodbyeReason::BadFormat),
        (|s| fu(s, 1, 48_000, 3), GoodbyeReason::BadFormat),
    ];
    for (msg, reason) in cases {
        let mut h = harness(1);
        let (c, w) = h.connect(hello(1, "a"));
        let out = h.send(c, &msg(w.session_id));
        assert_eq!(reason_of(&out, c), Some(reason));
        assert_eq!(out.last(), Some(&Out::Close(c)));
        assert_eq!(h.state(0), (SlotState::Releasing, 1));
        let s = h.mgr.mixer().slots().status(0).unwrap();
        assert_eq!((s.fs_in, s.epoch), (48_000, 0), "format not applied");
    }
}

#[test]
fn messages_invalid_in_session_are_protocol_errors() {
    let welcome = ControlMessage::ServerWelcome(ServerWelcome {
        protocol_version: 1,
        client_id: 0,
        session_id: 1,
        udp_port: 1,
        server_sample_rate: 0,
        heartbeat_interval_ms: 1_000,
    });
    let pong = ControlMessage::Pong(Pong {
        seq: 0,
        client_monotonic_us: 0,
    });
    for m in [ControlMessage::ClientHello(hello(1, "a")), welcome, pong] {
        let mut h = harness(1);
        let (c, w) = h.connect(hello(1, "a"));
        assert_eq!(
            h.send(c, &m),
            vec![
                goodbye(
                    c,
                    GoodbyeReason::ProtocolError,
                    Some(w.session_id),
                    Some("unexpected message")
                ),
                Out::Close(c)
            ]
        );
        assert_eq!(h.state(0).0, SlotState::Releasing);
    }
    // A second hello with another version is still a protocol_error.
    let mut h = harness(1);
    let (c, _) = h.connect(hello(1, "a"));
    h.mgr
        .on_bytes(c, &raw(r#"{"type":"client_hello","protocol_version":7}"#));
    assert_eq!(reason_of(&h.take(), c), Some(GoodbyeReason::ProtocolError));
}

#[test]
fn first_frame_must_be_a_hello() {
    let mut h = harness(1);
    let c = h.accept();
    assert_eq!(
        reason_of(&h.send(c, &ping(0)), c),
        Some(GoodbyeReason::ProtocolError)
    );
    let c = h.accept();
    h.mgr.on_bytes(c, &[0, 0, 0, 0]);
    assert_eq!(reason_of(&h.take(), c), Some(GoodbyeReason::ProtocolError));
    let c = h.accept();
    h.mgr.on_bytes(c, &[0, 0, 0x10, 0x01]);
    assert_eq!(reason_of(&h.take(), c), Some(GoodbyeReason::ProtocolError));
}

#[test]
fn client_goodbye_and_eof_release_without_reply() {
    let mut h = harness(2);
    let (c, _) = h.connect(hello(1, "a"));
    let out = h.send(
        c,
        &ControlMessage::Goodbye(Goodbye {
            reason: GoodbyeReason::Shutdown,
            session_id: None,
            message: None,
        }),
    );
    assert_eq!(out, vec![Out::Close(c)]);
    assert_eq!(h.state(0), (SlotState::Releasing, 1));
    assert_eq!(h.mgr.phase(c), None);

    let (c2, _) = h.connect(hello(2, "b"));
    h.mgr.on_closed(c2);
    assert!(h.take().is_empty());
    assert_eq!(h.state(1), (SlotState::Releasing, 1));
    // Calls naming a closed connection are ignored.
    h.mgr.on_bytes(c2, b"xyz");
    h.mgr.on_closed(c2);
    assert!(h.take().is_empty());
}

// ----- polls ----------------------------------------------------------------------

#[test]
fn stalled_slot_gets_goodbye_timeout() {
    let mut h = harness(2);
    let (c, w) = h.connect(hello(1, "a"));
    let (other, _) = h.connect(hello(2, "b"));
    let t0 = h.now();
    h.stall(0, 1, t0);
    // Keep heartbeats alive.
    h.set(t0 + 2_000);
    h.send(c, &ping(0));
    h.send(other, &ping(0));
    assert!(h.poll_at(t0 + 2_999).is_empty());
    assert_eq!(
        h.poll_at(t0 + 3_000),
        vec![
            goodbye(
                c,
                GoodbyeReason::Timeout,
                Some(w.session_id),
                Some("data-plane stall")
            ),
            Out::Close(c)
        ]
    );
    assert_eq!(h.state(0), (SlotState::Releasing, 1));
    assert_eq!(h.mgr.phase(other), Some(ConnPhase::Session));
}

#[test]
fn stall_tag_of_another_generation_is_ignored() {
    let mut h = harness(1);
    h.connect(hello(1, "a"));
    let t0 = h.now();
    h.stall(0, 7, t0);
    assert!(
        h.poll_at(t0 + 2_500)
            .iter()
            .all(|o| !matches!(o, Out::Close(_)))
    );
}

#[test]
fn every_poll_runs_the_release_poll() {
    let mut h = harness(1);
    h.render.set_device_open(true);
    let (c, _) = h.connect(hello(1, "a"));
    h.mgr.on_closed(c);
    assert_eq!(h.state(0).0, SlotState::Releasing);
    assert!(h.mgr.releases_pending());
    h.ack_all();
    let t = h.now();
    h.poll_at(t + 1);
    assert_eq!(h.state(0), (SlotState::Free, 1));
    assert!(!h.mgr.releases_pending());
    // The slot is reusable at once, with a new generation.
    let (_, w) = h.connect(hello(2, "b"));
    assert_eq!(w.client_id, 0);
    assert_eq!(h.state(0), (SlotState::Active, 2));
}

// ----- admission details ----------------------------------------------------------

#[test]
fn saved_strip_defaults_are_applied_at_admit() {
    let d = StripParams {
        gain_db: -3.0,
        pan: -1.0,
        muted: true,
    };
    let mut h = harness_with(2, config(&[("linux-d", d)]), |_| {
        Arc::new(CaptureHints::new())
    });
    h.connect(hello(1, "linux-d"));
    h.connect(hello(2, "win-c"));
    let s0 = h.mgr.mixer().slots().status(0).unwrap();
    let s1 = h.mgr.mixer().slots().status(1).unwrap();
    assert_eq!(s0.strip, d);
    assert_eq!(s1.strip, StripParams::default());
    // And the render side sees them for the new generation.
    let r = h.render.get_mut(0).unwrap();
    assert_eq!(r.gate(), GateAction::Bind(1));
    assert_eq!(r.strip(), Some(d));
}

#[test]
fn invalid_saved_defaults_fall_back_to_neutral() {
    let bad = StripParams {
        gain_db: f32::NAN,
        pan: 0.0,
        muted: true,
    };
    let mut h = harness_with(1, config(&[("a", bad)]), |_| Arc::new(CaptureHints::new()));
    h.connect(hello(1, "a"));
    assert_eq!(
        h.mgr.mixer().slots().status(0).unwrap().strip,
        StripParams::default()
    );
}

#[test]
fn session_config_from_server_config() {
    let toml = r#"
role = "server"
[network]
bind_ip = "127.0.0.1"
audio_port = 50000
[server]
output_backend = "wav"
[server.wav]
path = "x.wav"
[server.clients."linux-d"]
gain_db = -3.0
muted = true
pan = -0.5
"#;
    let cfg = crate::config::Config::parse(toml).unwrap();
    let s = SessionConfig::from_server(cfg.server.as_ref().unwrap());
    assert_eq!(s.udp_port, 50_000);
    assert_eq!(s.heartbeat_interval_ms, 1_000);
    assert_eq!(
        s.client_defaults.get("linux-d"),
        Some(&StripParams {
            gain_db: -3.0,
            pan: -0.5,
            muted: true
        })
    );
}

/// Records, at each hint store, the slot's state as the network thread
/// would see it.
struct OrderSink {
    net: Rc<NetSlots>,
    log: RefCell<Vec<(usize, u32, SlotState, u32)>>,
    seeds: RefCell<Vec<u32>>,
}

impl HintSink for OrderSink {
    fn store_hint(&self, index: usize, capture_block_frames: u32, burst_seed_ns: u32) {
        let snap = self.net.get(index).unwrap().snapshot();
        self.log
            .borrow_mut()
            .push((index, capture_block_frames, snap.state, snap.generation));
        self.seeds.borrow_mut().push(burst_seed_ns);
    }
}

#[test]
fn hint_is_stored_before_admit() {
    let mut h = harness_with(1, config(&[]), |net| OrderSink {
        net,
        log: RefCell::new(Vec::new()),
        seeds: RefCell::new(Vec::new()),
    });
    h.render.set_device_open(true);
    let mut x = hello(1, "a");
    x.capture_block_frames = 441;
    h.connect(x);
    assert_eq!(
        *h.mgr.hints().log.borrow(),
        vec![(0, 441, SlotState::Free, 0)],
        "stored while the slot was still Free"
    );
    // The reconnect path stores before the new activation too.
    let c = h.accept();
    let mut y = hello(1, "a");
    y.capture_block_frames = 96;
    h.hello(c, y);
    h.ack_all();
    let t = h.now();
    h.poll_at(t + 1);
    assert_eq!(h.mgr.hints().log.borrow()[1], (0, 96, SlotState::Free, 1));
    assert_eq!(h.state(0), (SlotState::Active, 2));
    assert_eq!(
        *h.mgr.hints().seeds.borrow(),
        vec![0, 0],
        "no burst memory yet"
    );
}

#[test]
fn capture_hints_store_and_load() {
    let hints = CaptureHints::new();
    hints.store_hint(3, 480, 23_500_000);
    hints.store_hint(MAX_CLIENTS, 1, 1); // ignored
    assert_eq!(
        (hints.load(3), hints.load(0), hints.load(MAX_CLIENTS)),
        (480, 0, 0)
    );
    assert_eq!(
        (
            hints.load_seed(3),
            hints.load_seed(0),
            hints.load_seed(MAX_CLIENTS)
        ),
        (23_500_000, 0, 0)
    );
}

#[test]
fn admission_seeds_from_the_burst_memory_by_name() {
    // c11f29 D8/D9: a name the burst memory holds gets its value as the
    // burst seed, stored with the hint before the admit; another name, or
    // an unknown one, gets none.
    let mut h = harness_with(2, config(&[]), |net| OrderSink {
        net,
        log: RefCell::new(Vec::new()),
        seeds: RefCell::new(Vec::new()),
    });
    h.render.set_device_open(true);
    h.mgr.bursts.update("win-c", 23_500_000, |_| false);
    h.connect(hello(1, "win-c"));
    h.connect(hello(2, "mac-b"));
    assert_eq!(*h.mgr.hints().seeds.borrow(), vec![23_500_000, 0]);
    assert_eq!(h.mgr.burst_memory().lookup("mac-b"), None);
}

#[test]
fn a_loaded_burst_memory_seeds_admission() {
    // 9c2f1b R5: a manager built with a loaded table seeds by name as
    // before.
    let loaded = crate::server::burst_memory::decode_state(
        "version = 1\n[[entry]]\nname = \"win-c\"\nburst_ns = 23500000\n",
    )
    .expect("decode");
    let mut h = harness_loaded(
        2,
        config(&[]),
        |net| OrderSink {
            net,
            log: RefCell::new(Vec::new()),
            seeds: RefCell::new(Vec::new()),
        },
        loaded,
    );
    h.render.set_device_open(true);
    h.connect(hello(1, "win-c"));
    h.connect(hello(2, "mac-b"));
    assert_eq!(*h.mgr.hints().seeds.borrow(), vec![23_500_000, 0]);
    let log = h.mgr.hints().log.borrow();
    assert_eq!((log[0].0, log[0].1), (0, 480), "with the hint");
}

#[test]
fn session_ids_skip_zero_and_ids_in_use() {
    let mut h = harness(3);
    h.scripted.borrow_mut().extend([0, 42]);
    let (_, w) = h.connect(hello(1, "a"));
    assert_eq!(w.session_id, 42);
    h.scripted.borrow_mut().extend([42, 0, 43]);
    let (_, w) = h.connect(hello(2, "b"));
    assert_eq!(w.session_id, 43);
    // An RNG that only yields unusable values refuses the hello.
    h.scripted
        .borrow_mut()
        .extend(std::iter::repeat_n(0, SESSION_ID_ATTEMPTS));
    let c = h.accept();
    assert_eq!(
        h.hello(c, hello(3, "c")),
        vec![
            goodbye(
                c,
                GoodbyeReason::ServerFull,
                None,
                Some("no session_id available")
            ),
            Out::Close(c)
        ]
    );
    assert_eq!(h.state(2).0, SlotState::Free);
}

#[test]
fn shutdown_says_goodbye_and_releases() {
    let mut h = harness(2);
    h.render.set_device_open(true);
    let (c, w) = h.connect(hello(1, "a"));
    let a = h.accept();
    h.mgr.shutdown();
    let out = h.take();
    assert!(out.contains(&goodbye(
        c,
        GoodbyeReason::Shutdown,
        Some(w.session_id),
        None
    )));
    assert!(out.contains(&goodbye(a, GoodbyeReason::Shutdown, None, None)));
    assert!(out.contains(&Out::Close(c)) && out.contains(&Out::Close(a)));
    assert_eq!(h.mgr.connection_count(), 0);
    assert!(h.mgr.releases_pending());
    assert_eq!(h.mgr.accept(Ipv4Addr::LOCALHOST), None);
    h.ack_all();
    let t = h.now();
    h.poll_at(t + 5);
    assert!(!h.mgr.releases_pending());
}

#[test]
fn clock_stepping_back_never_expires_a_deadline() {
    let mut h = harness(1);
    let t0 = h.now();
    h.accept();
    assert!(h.poll_at(t0 - 500).is_empty());
}

// ----- property-style: arbitrary input never panics -------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len() as u64) as usize]
    }
}

/// A random byte chunk: noise, a plausible frame (valid, truncated or
/// corrupted), or a raw frame header.
fn chunk(rng: &mut Rng, session_id: Option<u32>) -> Vec<u8> {
    match rng.below(12) {
        0 => (0..rng.below(64)).map(|_| rng.next() as u8).collect(),
        1 => {
            let n = *rng.pick(&[0u32, 1, 4, 4096, 4097, u32::MAX]);
            n.to_be_bytes().to_vec()
        }
        _ => {
            let sid = session_id
                .filter(|_| rng.below(4) != 0)
                .unwrap_or(rng.next() as u32 | 1);
            let kind = if session_id.is_some() && rng.below(2) == 0 {
                2
            } else {
                rng.below(7)
            };
            let msg = match kind {
                0 | 1 => {
                    let mut x = hello(rng.below(4) as u8, rng.pick(&["a", "b", "c"]));
                    x.sample_rate = *rng.pick(&[48_000, 44_100, 22_050]);
                    x.channels = *rng.pick(&[1, 2, 3]);
                    x.capture_block_frames = *rng.pick(&[0, 1, 480]);
                    if rng.below(8) == 0 {
                        x.sample_format = "s16le".to_owned();
                    }
                    ControlMessage::ClientHello(x)
                }
                2 => ping(rng.next() as u32),
                3 => fu(
                    sid,
                    rng.below(3) as u8,
                    *rng.pick(&[48_000, 96_000, 8_000]),
                    *rng.pick(&[1, 2, 5]),
                ),
                4 => ControlMessage::Goodbye(Goodbye {
                    reason: GoodbyeReason::Timeout,
                    session_id: Some(sid),
                    message: None,
                }),
                5 => ControlMessage::Pong(Pong {
                    seq: 1,
                    client_monotonic_us: 2,
                }),
                _ => {
                    return raw(rng.pick(&[
                        r#"{"type":"client_hello","protocol_version":3}"#,
                        r#"{"type":"nope"}"#,
                        r#"{"type":"ping","seq":1.5,"client_monotonic_us":1}"#,
                        r#"[1,2,3]"#,
                        r#"{"type":"ping","seq":1,"client_monotonic_us":1,"x":[[[[[[{}]]]]]]}"#,
                    ]));
                }
            };
            let mut f = encode_frame(&msg).unwrap();
            match rng.below(12) {
                0 => f.truncate(rng.below(f.len() as u64) as usize),
                1 => {
                    let i = rng.below(f.len() as u64) as usize;
                    f[i] ^= 1 << rng.below(8);
                }
                _ => {}
            }
            f
        }
    }
}

#[test]
fn arbitrary_byte_streams_never_panic_and_keep_invariants() {
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    let (mut welcomes, mut goodbyes, mut pongs) = (0u32, BTreeSet::new(), 0u32);
    let (mut most_parked, mut supersedes) = (0usize, 0usize);
    for _case in 0..150 {
        let max_clients = 1 + rng.below(3) as usize;
        let mut h = harness(max_clients);
        h.render.set_device_open(rng.below(2) == 0);
        let mut conns: Vec<ConnId> = Vec::new();
        let mut closed: BTreeSet<ConnId> = BTreeSet::new();
        for _step in 0..250 {
            match rng.below(12) {
                0 | 1 => {
                    if let Some(c) = h.mgr.accept(Ipv4Addr::from(rng.next() as u32)) {
                        assert!(!conns.contains(&c), "ConnId reused");
                        conns.push(c);
                    }
                }
                2..=6 if !conns.is_empty() => {
                    // Mostly open connections; sometimes a closed one.
                    let open: Vec<ConnId> = conns
                        .iter()
                        .copied()
                        .filter(|c| h.mgr.phase(*c).is_some())
                        .collect();
                    let c = if open.is_empty() || rng.below(10) == 0 {
                        *rng.pick(&conns)
                    } else {
                        *rng.pick(&open)
                    };
                    let sid = h.mgr.session(c).map(|s| s.session_id);
                    let bytes = chunk(&mut rng, sid);
                    // Deliver in random pieces.
                    let mut rest = bytes.as_slice();
                    while !rest.is_empty() {
                        let n = 1 + rng.below(rest.len() as u64) as usize;
                        h.mgr.on_bytes(c, &rest[..n]);
                        rest = &rest[n..];
                    }
                }
                7 if !conns.is_empty() => {
                    let c = *rng.pick(&conns);
                    h.mgr.on_closed(c);
                    closed.insert(c);
                }
                8 => h.ack_all(),
                9 => {
                    let i = rng.below(max_clients as u64) as usize;
                    let g = h.state(i).1;
                    let t = h.now().wrapping_sub(rng.below(4_000) as u32);
                    h.stall(i, g, t);
                }
                10 if rng.below(40) == 0 => h.mgr.shutdown(),
                // Directed: the hello of a live session repeated on new
                // connections. The first parks (replacing the session), the
                // second supersedes the parked one.
                11 if rng.below(8) == 0 => {
                    let live: Vec<ConnId> = conns
                        .iter()
                        .copied()
                        .filter(|c| h.mgr.session(*c).is_some())
                        .collect();
                    if !live.is_empty() {
                        let s = h.mgr.session(*rng.pick(&live)).unwrap();
                        let mut again = hello(0, &s.client_name);
                        again.client_uuid.clone_from(&s.client_uuid);
                        let mut pair = Vec::new();
                        for _ in 0..2 {
                            if let Some(c) = h.mgr.accept(Ipv4Addr::from(rng.next() as u32)) {
                                conns.push(c);
                                pair.push(c);
                                h.mgr.on_bytes(
                                    c,
                                    &encode_frame(&ControlMessage::ClientHello(again.clone()))
                                        .unwrap(),
                                );
                            }
                        }
                        // The second hello supersedes the first's parked
                        // connection: the first is gone, the second parked.
                        if let [first, second] = pair[..] {
                            assert_eq!(h.mgr.phase(first), None, "superseded parked connection");
                            assert_eq!(h.mgr.phase(second), Some(ConnPhase::Parked));
                            supersedes += 1;
                        }
                    }
                }
                _ => {
                    h.advance(rng.below(1_200) as u32);
                    h.mgr.poll();
                }
            }

            // No leak: every Active slot belongs to a connection's session,
            // and the parked and total connections stay bounded.
            let active = (0..max_clients)
                .filter(|&i| h.mgr.mixer().slots().status(i).unwrap().state == SlotState::Active)
                .count();
            let sessions = conns
                .iter()
                .filter(|c| h.mgr.session(**c).is_some())
                .count();
            assert_eq!(active, sessions, "Active slots against live sessions");
            let parked = conns
                .iter()
                .filter(|c| h.mgr.phase(**c) == Some(ConnPhase::Parked))
                .count();
            assert!(
                parked <= max_clients,
                "{parked} parked connections, max_clients {max_clients}"
            );
            most_parked = most_parked.max(parked);
            assert!(
                h.mgr.connection_count() <= MAX_AWAIT_HELLO + 2 * max_clients,
                "{} connections, max_clients {max_clients}",
                h.mgr.connection_count()
            );

            // Every sent frame decodes (checked in take); nothing is sent to
            // a connection after its Close.
            for o in h.take() {
                match o {
                    Out::Msg(c, m) => {
                        assert!(!closed.contains(&c), "frame after Close");
                        match m {
                            ControlMessage::ServerWelcome(_) => welcomes += 1,
                            ControlMessage::Pong(_) => pongs += 1,
                            ControlMessage::Goodbye(g) => {
                                goodbyes.insert(format!("{:?}", g.reason));
                            }
                            _ => {}
                        }
                    }
                    Out::Close(c) => {
                        assert!(closed.insert(c), "Close twice or after on_closed");
                    }
                }
            }
            for c in &closed {
                assert_eq!(h.mgr.phase(*c), None);
            }
            assert!(h.mgr.awaiting_hello() <= MAX_AWAIT_HELLO);
            let mut used = BTreeSet::new();
            for c in &conns {
                if let Some(s) = h.mgr.session(*c) {
                    let st = h
                        .mgr
                        .mixer()
                        .slots()
                        .status(usize::from(s.client_id))
                        .unwrap();
                    assert_eq!(
                        (st.state, st.generation, st.session_id),
                        (SlotState::Active, s.generation, s.session_id)
                    );
                    assert_ne!(s.session_id, 0);
                    assert!(used.insert(s.client_id), "two sessions on one slot");
                }
            }
        }
    }
    // The generator reaches the interesting states.
    assert!(
        welcomes > 100 && pongs > 100,
        "welcomes {welcomes}, pongs {pongs}"
    );
    assert_eq!(goodbyes.len(), 8, "every reason is sent: {goodbyes:?}");
    assert!(most_parked > 0, "no step saw a parked connection");
    assert!(
        supersedes > 0,
        "no directed step superseded a parked connection"
    );
}

#[test]
fn pure_noise_never_panics() {
    let mut rng = Rng(0xDEAD_BEEF_CAFE_F00D);
    let mut h = harness(2);
    for _ in 0..2_000 {
        let Some(c) = h.mgr.accept(Ipv4Addr::LOCALHOST) else {
            h.advance(2_000);
            h.mgr.poll();
            h.take();
            continue;
        };
        let len = rng.below(300) as usize;
        let bytes: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        h.mgr.on_bytes(c, &bytes);
        h.take();
    }
}
