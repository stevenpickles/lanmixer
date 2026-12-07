//! Server control-session manager (SPEC §4.A.5, §4.A.6, §5.3.4), sans-I/O.
//!
//! [`SessionManager`] is the server's per-connection state machine over the
//! control-thread slot bundle ([`ControlSlots`](lanmixer_dsp::slot::ControlSlots), wrapped in [`MixerState`]).
//! It owns no sockets and starts no threads. The runtime (the control
//! thread) feeds it events and executes the [`Action`]s it queues:
//!
//! | Runtime event | Call |
//! | :--- | :--- |
//! | A TCP connection was accepted | [`SessionManager::accept`]; `None` means close it at once, without a `goodbye` (AwaitHello cap, §4.A.6) |
//! | Bytes were read | [`SessionManager::on_bytes`] |
//! | EOF, a read or write error, or the 2 s send deadline expired | [`SessionManager::on_closed`]; the runtime has dropped (or now drops) the socket |
//! | Control tick (every 5 ms, at most every 100 ms) | [`SessionManager::poll`]: the 3 s stall poll, the render-ack poll with its safety valve, the hello, partial-frame and heartbeat deadlines, and parked admissions |
//! | Stop requested | [`SessionManager::shutdown`], then [`SessionManager::poll`] until [`SessionManager::releases_pending`] is false or 200 ms pass |
//!
//! After each call the runtime drains [`SessionManager::drain_actions`]:
//! [`Action::Send`] appends an encoded frame to that connection's
//! out-buffer, and [`Action::Close`] means "flush what is queued, shut the
//! write half down and close within 1 s" (§4.A.3, `goodbye`). After a
//! `Close` the manager has forgotten the connection: further calls naming it
//! are ignored.
//!
//! Time and randomness are injected through [`SessionEnv`]: `now_ms` is the
//! monotonic ms clock since server start, wrapping `u32`, the same clock as
//! the `stalled_since` tags and [`ControlSlots`](lanmixer_dsp::slot::ControlSlots); `random_u32` is the source
//! of `session_id` (the OS CSPRNG in the runtime, §4.A.4). The per-slot
//! `capture_block_frames` hint word (Gate 1 decision 4) and the burst seed
//! (c11f29 D9, from the [`BurstMemory`]) go to a [`HintSink`], normally
//! [`CaptureHints`]; they are stored with `Release` *before* the slot is
//! admitted, so the network thread, which loads them when its snapshot
//! shows a new generation, sees the new session's values.
//!
//! Burst memory (SPEC §5.6.5, c11f29 D8): the manager keeps the last
//! `observed_burst` of every client name it has seen
//! ([`SessionManager::note_telemetry`], about once a second, and at
//! session end). A reading counts only once the session's render part has
//! been in Streaming or Concealing: before the first datagram of a
//! generation the burst word can still hold the previous session's value.
//! The manager starts with the table loaded from the state file
//! ([`SessionManager::with_burst_memory`]), and the control thread saves
//! it (story 9c2f1b), so the memory outlives a server restart.
//!
//! Interpretations that the SPEC now states (§3.2, §4.A.4-§4.A.6):
//!
//! * The AwaitHello cap (4) counts only connections that have not yet sent
//!   a frame. A parked admission (after `replaced`) does not count
//!   (§4.A.6).
//! * A `client_hello` whose `client_uuid` matches a *parked* connection
//!   supersedes it: the parked connection gets `goodbye replaced` (without a
//!   `session_id`, as it never had a welcome) and the newcomer parks on the
//!   same slot with its own 200 ms deadline. At most one connection per UUID
//!   is therefore parked (§4.A.5).
//! * A complete frame from a parked connection (before its welcome) is a
//!   `protocol_error` (§4.A.5).
//! * If the saved strip defaults fail the admission backstop (which a loaded
//!   config never does, §3.2), the session is admitted with the neutral
//!   strip and a warning is logged (§3.2).
//! * `session_id` generation skips 0 and ids of slots that are not Free;
//!   if every draw fails the hello is refused with `server_full` (§4.A.4).
//!
//! Interpretation where SPEC is silent:
//!
//! * `session_id` generation draws at most [`SESSION_ID_ATTEMPTS`] (16)
//!   values (§4.A.4 says the draws are bounded, not how many).

#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use lanmixer_dsp::channel::StripParams;
use lanmixer_dsp::ingest::SlotState;
use lanmixer_dsp::slot::{AdmitError, MAX_CLIENTS, validate_strip};
use lanmixer_protocol::control::{
    ClientHello, ControlMessage, FormatUpdate, FrameDecoder, Goodbye, GoodbyeReason,
    PROTOCOL_VERSION, Ping, Pong, ProtocolError, ServerWelcome, Versioned, encode_frame,
};
use tracing::{debug, info, warn};

use super::burst_memory::{BurstMemory, burst_ms_to_ns};
use super::mixer_state::MixerState;
use super::telemetry::TelemetrySample;
use crate::config::ServerConfig;
use lanmixer_dsp::plc::StreamState;
use lanmixer_dsp::telemetry::RenderSample;

/// Hello deadline from accept (§4.A.5, §4.A.6), ms.
pub const HELLO_DEADLINE_MS: u32 = 2_000;
/// Partial-frame deadline from a frame's first byte (§4.A.6), ms.
pub const PARTIAL_FRAME_DEADLINE_MS: u32 = 2_000;
/// Connections allowed in AwaitHello at once (§4.A.6).
pub const MAX_AWAIT_HELLO: usize = 4;
/// Longest deferral of a same-UUID reconnect's admission (§4.A.5), ms.
pub const REPLACE_PARK_MS: u32 = 200;
/// The `heartbeat_interval_ms` the server sends (§4.A.3).
pub const HEARTBEAT_INTERVAL_MS: u32 = 1_000;
/// Smallest valid `heartbeat_interval_ms` (§4.A.3).
pub const HEARTBEAT_INTERVAL_MIN_MS: u32 = 100;
/// Largest valid `heartbeat_interval_ms` (§4.A.3).
pub const HEARTBEAT_INTERVAL_MAX_MS: u32 = 10_000;
/// Heartbeat loss after this many intervals without a frame (§4.A.6).
pub const HEARTBEAT_LOSS_INTERVALS: u32 = 3;
/// `session_id` draws per admission before giving up.
pub const SESSION_ID_ATTEMPTS: usize = 16;
/// Client stream rates (§4.C).
pub const STREAM_RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

const VERSION_MESSAGE: &str = "server supports protocol_version 1";

/// Injected time and randomness.
pub trait SessionEnv {
    /// Monotonic ms since server start, wrapping `u32` (the
    /// `stalled_since` clock).
    fn now_ms(&mut self) -> u32;
    /// A uniformly random `u32` from the OS CSPRNG (§4.A.4). 0 and
    /// collisions are rejected by the caller.
    fn random_u32(&mut self) -> u32;
    /// The current output rate `fs_out`, or 0 when no output device is open
    /// (`server_welcome.server_sample_rate`).
    fn server_sample_rate(&mut self) -> u32;
}

/// Receiver of the per-slot `capture_block_frames` hint (Gate 1
/// decision 4) and burst seed (c11f29 D9). Called on the control thread
/// before `admit`.
pub trait HintSink {
    /// Stores slot `index`'s hint word and burst seed (ns, 0 for none)
    /// with `Release` ordering.
    fn store_hint(&self, index: usize, capture_block_frames: u32, burst_seed_ns: u32);
}

/// The runtime-level hint array: per slot, one `AtomicU32` holding the
/// session's `capture_block_frames` and one holding its burst seed, ns. The
/// control thread stores (Release) before `admit`; the network thread loads
/// (Acquire) when a snapshot shows a new generation and passes the values
/// to `ArrivalClock::set_capture_block_frames` and
/// `ArrivalClock::set_burst_seed`.
#[derive(Debug, Default)]
pub struct CaptureHints {
    words: [AtomicU32; MAX_CLIENTS],
    seeds: [AtomicU32; MAX_CLIENTS],
}

impl CaptureHints {
    /// All words 0.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads slot `index`'s hint (`Acquire`); 0 for an index out of range.
    #[must_use]
    pub fn load(&self, index: usize) -> u32 {
        self.words
            .get(index)
            .map_or(0, |w| w.load(Ordering::Acquire))
    }

    /// Loads slot `index`'s burst seed, ns (`Acquire`); 0 for none or an
    /// index out of range.
    #[must_use]
    pub fn load_seed(&self, index: usize) -> u32 {
        self.seeds
            .get(index)
            .map_or(0, |w| w.load(Ordering::Acquire))
    }
}

impl HintSink for CaptureHints {
    fn store_hint(&self, index: usize, capture_block_frames: u32, burst_seed_ns: u32) {
        if let Some(w) = self.seeds.get(index) {
            w.store(burst_seed_ns, Ordering::Release);
        }
        if let Some(w) = self.words.get(index) {
            w.store(capture_block_frames, Ordering::Release);
        }
    }
}

impl<T: HintSink + ?Sized> HintSink for Arc<T> {
    fn store_hint(&self, index: usize, capture_block_frames: u32, burst_seed_ns: u32) {
        (**self).store_hint(index, capture_block_frames, burst_seed_ns);
    }
}

impl<T: HintSink + ?Sized> HintSink for &T {
    fn store_hint(&self, index: usize, capture_block_frames: u32, burst_seed_ns: u32) {
        (**self).store_hint(index, capture_block_frames, burst_seed_ns);
    }
}

/// Session-manager settings.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionConfig {
    /// `server_welcome.udp_port` (`network.audio_port`).
    pub udp_port: u16,
    /// `server_welcome.heartbeat_interval_ms`; heartbeat loss is
    /// [`HEARTBEAT_LOSS_INTERVALS`] times this. [`SessionManager::new`]
    /// clamps it to [`HEARTBEAT_INTERVAL_MIN_MS`]..=[`HEARTBEAT_INTERVAL_MAX_MS`]
    /// (§4.A.3); 0 would time every session out at once.
    pub heartbeat_interval_ms: u32,
    /// Saved strip defaults by `client_name` (`server.clients.<name>`).
    pub client_defaults: BTreeMap<String, StripParams>,
}

impl SessionConfig {
    /// From the validated server config: the audio port, a 1000 ms
    /// heartbeat and the saved strip defaults.
    #[must_use]
    pub fn from_server(cfg: &ServerConfig) -> Self {
        let client_defaults = cfg
            .clients
            .iter()
            .map(|(name, d)| {
                #[allow(clippy::cast_possible_truncation)]
                let p = StripParams {
                    gain_db: d.gain_db as f32,
                    pan: d.pan as f32,
                    muted: d.muted,
                };
                (name.clone(), p)
            })
            .collect();
        Self {
            udp_port: cfg.audio_port,
            heartbeat_interval_ms: HEARTBEAT_INTERVAL_MS,
            client_defaults,
        }
    }
}

/// Opaque connection handle, assigned by [`SessionManager::accept`]. Never
/// reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ConnId(u64);

impl ConnId {
    /// The raw value (for logging and runtime maps).
    #[must_use]
    pub fn get(self) -> u64 {
        self.0
    }
}

/// Work for the runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Queue `frame` (a complete length-prefixed frame) on `conn`.
    Send {
        /// Target connection.
        conn: ConnId,
        /// Encoded frame.
        frame: Vec<u8>,
    },
    /// Flush `conn`'s queued frames, shut its write half and close it within
    /// 1 s. The manager has forgotten the connection.
    Close {
        /// Target connection.
        conn: ConnId,
    },
}

/// The control-side view of a live session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    /// Slot index (`client_id`).
    pub client_id: u16,
    /// Slot generation of this session.
    pub generation: u32,
    /// `session_id`.
    pub session_id: u32,
    /// Current stream epoch.
    pub epoch: u8,
    /// `client_uuid`.
    pub client_uuid: String,
    /// `client_name`.
    pub client_name: String,
}

/// The phase of one connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnPhase {
    /// Waiting for `client_hello`.
    AwaitHello,
    /// Hello accepted; admission deferred until the replaced slot frees.
    Parked,
    /// Welcome sent; the session is live.
    Session,
}

#[derive(Debug)]
struct Parked {
    hello: ClientHello,
    since_ms: u32,
    slot: usize,
    generation: u32,
}

#[derive(Debug)]
enum Phase {
    AwaitHello,
    Parked(Box<Parked>),
    Session(SessionInfo),
}

struct Conn {
    peer: Ipv4Addr,
    decoder: FrameDecoder,
    phase: Phase,
    accepted_ms: u32,
    partial_since: Option<u32>,
    last_frame_ms: u32,
}

impl std::fmt::Debug for Conn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Conn")
            .field("peer", &self.peer)
            .field("mid_frame", &self.decoder.is_mid_frame())
            .field("phase", &self.phase)
            .field("accepted_ms", &self.accepted_ms)
            .field("partial_since", &self.partial_since)
            .field("last_frame_ms", &self.last_frame_ms)
            .finish()
    }
}

/// Whether a connection survives a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    Keep,
    Closed,
}

/// `(now - since) >= limit` on the wrapping ms clock, compared as signed
/// (SPEC §5.3.4), so a clock that steps back never expires a deadline.
fn elapsed_at_least(now: u32, since: u32, limit: u32) -> bool {
    i64::from(now.wrapping_sub(since) as i32) >= i64::from(limit)
}

fn supported_format(sample_rate: u32, channels: u8) -> bool {
    STREAM_RATES.contains(&sample_rate) && matches!(channels, 1 | 2)
}

/// The hello's format is in §4.C and `capture_block_frames >= 1`;
/// otherwise the hello is refused with `bad_format`.
fn hello_format_ok(h: &ClientHello) -> bool {
    supported_format(h.sample_rate, h.channels)
        && h.sample_format == "f32le"
        && h.capture_block_frames >= 1
}

/// The server control-session state machine; see the module docs.
#[derive(Debug)]
pub struct SessionManager<E, H = Arc<CaptureHints>> {
    mixer: MixerState,
    config: SessionConfig,
    env: E,
    hints: H,
    conns: BTreeMap<ConnId, Conn>,
    next_conn: u64,
    actions: Vec<Action>,
    shutting_down: bool,
    bursts: BurstMemory,
    /// Per slot: the generation whose render part has been seen in
    /// Streaming or Concealing, so its `burst_ms` belongs to it.
    burst_valid: [u32; MAX_CLIENTS],
}

impl<E: SessionEnv, H: HintSink> SessionManager<E, H> {
    /// A manager over `mixer` (which owns the control slot bundle).
    /// `config.heartbeat_interval_ms` is clamped to the §4.A.3 range.
    #[must_use]
    pub fn new(mixer: MixerState, mut config: SessionConfig, env: E, hints: H) -> Self {
        config.heartbeat_interval_ms = config
            .heartbeat_interval_ms
            .clamp(HEARTBEAT_INTERVAL_MIN_MS, HEARTBEAT_INTERVAL_MAX_MS);
        Self {
            mixer,
            config,
            env,
            hints,
            conns: BTreeMap::new(),
            next_conn: 0,
            actions: Vec::new(),
            shutting_down: false,
            bursts: BurstMemory::new(),
            burst_valid: [0; MAX_CLIENTS],
        }
    }

    /// This manager with `memory` as its burst memory (the table loaded
    /// from the state file at startup, SPEC §5.6.5).
    #[must_use]
    pub fn with_burst_memory(mut self, memory: BurstMemory) -> Self {
        self.bursts = memory;
        self
    }

    /// The burst memory (SPEC §5.6.5).
    #[must_use]
    pub fn burst_memory(&self) -> &BurstMemory {
        &self.bursts
    }

    /// Updates the burst memory from a telemetry sample (the control
    /// thread's 1 Hz reading): for every live session whose render part is
    /// in `sample`, tagged with its generation, and has been in Streaming
    /// or Concealing, its name's entry takes the part's `burst_ms`.
    pub fn note_telemetry(&mut self, sample: &TelemetrySample) {
        let live: Vec<(u16, u32, String)> = self
            .conns
            .values()
            .filter_map(|c| match &c.phase {
                Phase::Session(s) => Some((s.client_id, s.generation, s.client_name.clone())),
                _ => None,
            })
            .collect();
        for (id, generation, name) in live {
            let render = sample
                .slot(id)
                .filter(|t| t.generation == generation)
                .and_then(|t| t.render);
            self.remember(usize::from(id), generation, &name, render);
        }
    }

    /// Updates `name`'s burst memory entry from `render`, a render part of
    /// slot `index` tagged with `generation`, once that generation has
    /// streamed. The reading includes the session's own burst seed until the
    /// seed leaves the 600 s window (SPEC §5.6.5).
    fn remember(
        &mut self,
        index: usize,
        generation: u32,
        name: &str,
        render: Option<RenderSample>,
    ) {
        let Some(r) = render else {
            return;
        };
        let Some(valid) = self.burst_valid.get_mut(index) else {
            return;
        };
        if matches!(
            r.state,
            Some(StreamState::Streaming | StreamState::Concealing)
        ) {
            *valid = generation;
        }
        if *valid != generation {
            return;
        }
        let names: Vec<String> = self
            .conns
            .values()
            .filter_map(|c| match &c.phase {
                Phase::Session(s) => Some(s.client_name.clone()),
                _ => None,
            })
            .collect();
        let _ = self.bursts.update(name, burst_ms_to_ns(r.burst_ms), |n| {
            names.iter().any(|x| x == n)
        });
    }

    /// The session `s` ends: its last render part goes into the burst
    /// memory. Call it before the slot is released (or right after a stall
    /// release; the generation is unchanged until the slot is admitted
    /// again).
    fn remember_at_end(&mut self, s: &SessionInfo) {
        let index = usize::from(s.client_id);
        let render = self.mixer.slots().render_telemetry(index).filter(|_| {
            self.mixer
                .slots()
                .status(index)
                .is_some_and(|st| st.generation == s.generation)
        });
        self.remember(index, s.generation, &s.client_name, render);
    }

    /// The mixer (for the control API and the 1 Hz telemetry summary).
    #[must_use]
    pub fn mixer(&self) -> &MixerState {
        &self.mixer
    }

    /// The mixer, mutably. Do not admit or release slots through it: the
    /// manager owns the session lifecycle.
    pub fn mixer_mut(&mut self) -> &mut MixerState {
        &mut self.mixer
    }

    /// The injected environment.
    pub fn env_mut(&mut self) -> &mut E {
        &mut self.env
    }

    /// The hint sink.
    #[must_use]
    pub fn hints(&self) -> &H {
        &self.hints
    }

    /// The queued actions, oldest first.
    pub fn drain_actions(&mut self) -> std::vec::Drain<'_, Action> {
        self.actions.drain(..)
    }

    /// Number of open connections the manager tracks.
    #[must_use]
    pub fn connection_count(&self) -> usize {
        self.conns.len()
    }

    /// Number of connections in AwaitHello (the capped phase).
    #[must_use]
    pub fn awaiting_hello(&self) -> usize {
        self.conns
            .values()
            .filter(|c| matches!(c.phase, Phase::AwaitHello))
            .count()
    }

    /// The phase of `conn`, or `None` if it is unknown or closed.
    #[must_use]
    pub fn phase(&self, conn: ConnId) -> Option<ConnPhase> {
        self.conns.get(&conn).map(|c| match c.phase {
            Phase::AwaitHello => ConnPhase::AwaitHello,
            Phase::Parked(_) => ConnPhase::Parked,
            Phase::Session(_) => ConnPhase::Session,
        })
    }

    /// The live session on `conn`, if any.
    #[must_use]
    pub fn session(&self, conn: ConnId) -> Option<&SessionInfo> {
        match self.conns.get(&conn).map(|c| &c.phase) {
            Some(Phase::Session(s)) => Some(s),
            _ => None,
        }
    }

    /// True while some slot is Releasing (waiting for the render ack or
    /// the safety valve).
    #[must_use]
    pub fn releases_pending(&self) -> bool {
        let slots = self.mixer.slots();
        (0..slots.len()).any(|i| {
            slots
                .status(i)
                .is_some_and(|s| s.state == SlotState::Releasing)
        })
    }

    /// True after [`shutdown`](Self::shutdown).
    #[must_use]
    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down
    }

    /// Registers an accepted connection from `peer`. Returns `None` when
    /// [`MAX_AWAIT_HELLO`] connections are already in AwaitHello, or after
    /// shutdown: the runtime then closes the socket at once, without a
    /// `goodbye` (§4.A.6).
    pub fn accept(&mut self, peer: Ipv4Addr) -> Option<ConnId> {
        if self.shutting_down || self.awaiting_hello() >= MAX_AWAIT_HELLO {
            debug!(%peer, "control connection refused: AwaitHello cap or shutdown");
            return None;
        }
        let now = self.env.now_ms();
        let id = ConnId(self.next_conn);
        self.next_conn = self.next_conn.wrapping_add(1);
        self.conns.insert(
            id,
            Conn {
                peer,
                decoder: FrameDecoder::new(),
                phase: Phase::AwaitHello,
                accepted_ms: now,
                partial_since: None,
                last_frame_ms: now,
            },
        );
        debug!(conn = id.0, %peer, "control connection accepted");
        Some(id)
    }

    /// Bytes read from `conn`. Any byte sequence is accepted without
    /// panicking; a violation ends the connection with a `goodbye`.
    pub fn on_bytes(&mut self, conn: ConnId, bytes: &[u8]) {
        let Some(mut c) = self.conns.remove(&conn) else {
            return;
        };
        let now = self.env.now_ms();
        if self.feed(conn, &mut c, bytes, now) == Flow::Keep {
            self.conns.insert(conn, c);
        }
    }

    /// `conn` is gone: EOF, an I/O error, or the send deadline expired. The
    /// session's slot (if any) is released. No action is queued; the
    /// runtime drops the socket.
    pub fn on_closed(&mut self, conn: ConnId) {
        let Some(c) = self.conns.remove(&conn) else {
            return;
        };
        let now = self.env.now_ms();
        if let Phase::Session(s) = &c.phase {
            info!(
                conn = conn.0,
                client_id = s.client_id,
                "control connection closed"
            );
            self.release(s, now);
        } else {
            debug!(conn = conn.0, "control connection closed before welcome");
        }
    }

    /// The periodic pass. Call every control tick (5 ms, at most 100 ms
    /// apart): it runs the 3 s stall poll and the render-ack poll each
    /// time, then the connection deadlines and the parked admissions.
    pub fn poll(&mut self) {
        // 3 s data-plane stall: the slot words are loaded before `now_ms`
        // is sampled (§5.3.4), so the time comes from inside the poll.
        let mut now = 0;
        let env = &mut self.env;
        let stalled = self.mixer.slots_mut().poll_stalls(|| {
            now = env.now_ms();
            now
        });
        for index in stalled.iter() {
            let found = self.conns.iter().find_map(|(id, c)| match &c.phase {
                Phase::Session(s) if usize::from(s.client_id) == index => Some((*id, s.session_id)),
                _ => None,
            });
            if let Some((id, session_id)) = found {
                info!(
                    conn = id.0,
                    client_id = index,
                    "data-plane stall: releasing"
                );
                if let Some(Conn {
                    phase: Phase::Session(s),
                    ..
                }) = self.conns.remove(&id)
                {
                    self.remember_at_end(&s);
                }
                self.goodbye(
                    id,
                    GoodbyeReason::Timeout,
                    Some(session_id),
                    Some("data-plane stall"),
                );
                self.actions.push(Action::Close { conn: id });
            }
        }

        // Connection deadlines.
        let hb_loss = self
            .config
            .heartbeat_interval_ms
            .saturating_mul(HEARTBEAT_LOSS_INTERVALS);
        let expired: Vec<(ConnId, &'static str)> = self
            .conns
            .iter()
            .filter_map(|(id, c)| {
                let why = if c
                    .partial_since
                    .is_some_and(|t| elapsed_at_least(now, t, PARTIAL_FRAME_DEADLINE_MS))
                {
                    Some("partial-frame deadline")
                } else {
                    match c.phase {
                        Phase::AwaitHello
                            if elapsed_at_least(now, c.accepted_ms, HELLO_DEADLINE_MS) =>
                        {
                            Some("hello deadline")
                        }
                        Phase::Session(_) if elapsed_at_least(now, c.last_frame_ms, hb_loss) => {
                            Some("heartbeat loss")
                        }
                        _ => None,
                    }
                };
                why.map(|w| (*id, w))
            })
            .collect();
        for (id, why) in expired {
            if let Some(c) = self.conns.remove(&id) {
                info!(conn = id.0, reason = why, "control timeout");
                self.end(id, &c, Some(GoodbyeReason::Timeout), Some(why), now);
            }
        }

        // Render acks and the safety valve.
        let freed = self.mixer.slots_mut().poll_releases(now);
        if !freed.is_empty() {
            debug!(freed = freed.len(), "slots freed");
        }

        // Parked admissions whose slot freed or whose 200 ms passed.
        let ready: Vec<ConnId> = self
            .conns
            .iter()
            .filter_map(|(id, c)| match &c.phase {
                Phase::Parked(p) => {
                    let waiting = self.mixer.slots().status(p.slot).is_some_and(|s| {
                        s.state == SlotState::Releasing && s.generation == p.generation
                    });
                    (!waiting || elapsed_at_least(now, p.since_ms, REPLACE_PARK_MS)).then_some(*id)
                }
                _ => None,
            })
            .collect();
        for id in ready {
            let Some(mut c) = self.conns.remove(&id) else {
                continue;
            };
            let phase = std::mem::replace(&mut c.phase, Phase::AwaitHello);
            let flow = match phase {
                Phase::Parked(p) => self.admit_checks(id, &mut c, p.hello, now),
                other => {
                    c.phase = other;
                    Flow::Keep
                }
            };
            if flow == Flow::Keep {
                self.conns.insert(id, c);
            }
        }
    }

    /// Normal shutdown: every connection gets `goodbye shutdown` and is
    /// closed, every session's slot is released, and later accepts are
    /// refused. Keep calling [`poll`](Self::poll) until
    /// [`releases_pending`](Self::releases_pending) is false (or 200 ms,
    /// decision 9).
    pub fn shutdown(&mut self) {
        self.shutting_down = true;
        let now = self.env.now_ms();
        let conns = std::mem::take(&mut self.conns);
        for (id, c) in conns {
            self.end(id, &c, Some(GoodbyeReason::Shutdown), None, now);
        }
    }

    // ----- internals -------------------------------------------------------

    fn feed(&mut self, id: ConnId, c: &mut Conn, bytes: &[u8], now: u32) -> Flow {
        let mut input = bytes;
        loop {
            let r = c.decoder.decode(&mut input);
            if c.decoder.is_mid_frame() {
                c.partial_since.get_or_insert(now);
            } else {
                c.partial_since = None;
            }
            match r {
                Ok(None) => return Flow::Keep,
                Ok(Some(msg)) => {
                    c.last_frame_ms = now;
                    if self.on_message(id, c, msg, now) == Flow::Closed {
                        return Flow::Closed;
                    }
                }
                Err(e) => {
                    // Only a hello's version is a mismatch (SPEC §4.A.2);
                    // any other first frame is a protocol_error (§4.A.5).
                    let reason = match (&c.phase, &e) {
                        (
                            Phase::AwaitHello,
                            ProtocolError::VersionMismatch {
                                message: Versioned::ClientHello,
                                ..
                            },
                        ) => GoodbyeReason::VersionMismatch,
                        _ => GoodbyeReason::ProtocolError,
                    };
                    let msg = (reason == GoodbyeReason::VersionMismatch).then_some(VERSION_MESSAGE);
                    if matches!(c.phase, Phase::Session(_)) {
                        info!(conn = id.0, error = %e, "control protocol violation");
                    } else {
                        // Pre-welcome refusals are cheap to provoke: debug only.
                        debug!(conn = id.0, error = %e, "control protocol violation");
                    }
                    self.end(id, c, Some(reason), msg, now);
                    return Flow::Closed;
                }
            }
        }
    }

    fn on_message(&mut self, id: ConnId, c: &mut Conn, msg: ControlMessage, now: u32) -> Flow {
        match (&mut c.phase, msg) {
            (Phase::AwaitHello, ControlMessage::ClientHello(h)) => self.on_hello(id, c, h, now),
            (Phase::Session(_), ControlMessage::Ping(p)) => {
                let pong = ControlMessage::Pong(Pong {
                    seq: p.seq,
                    client_monotonic_us: p.client_monotonic_us,
                });
                self.send(id, &pong);
                Flow::Keep
            }
            (Phase::Session(_), ControlMessage::FormatUpdate(f)) => {
                self.on_format_update(id, c, &f, now)
            }
            (Phase::Session(s), ControlMessage::Goodbye(g)) => {
                info!(conn = id.0, client_id = s.client_id, reason = ?g.reason, "client goodbye");
                self.end(id, c, None, None, now);
                Flow::Closed
            }
            (phase, other) => {
                if matches!(phase, Phase::Session(_)) {
                    info!(
                        conn = id.0,
                        message = message_name(&other),
                        "message invalid in this state"
                    );
                } else {
                    debug!(
                        conn = id.0,
                        message = message_name(&other),
                        "message invalid in this state"
                    );
                }
                self.end(
                    id,
                    c,
                    Some(GoodbyeReason::ProtocolError),
                    Some("unexpected message"),
                    now,
                );
                Flow::Closed
            }
        }
    }

    /// §4.A.5 step 2, up to the replace check; the rest is
    /// [`admit_checks`](Self::admit_checks).
    fn on_hello(&mut self, id: ConnId, c: &mut Conn, hello: ClientHello, now: u32) -> Flow {
        // (1) protocol_version: decoded first by the frame decoder; a
        // decoded hello always carries version 1.
        if hello.protocol_version != PROTOCOL_VERSION {
            self.end(
                id,
                c,
                Some(GoodbyeReason::VersionMismatch),
                Some(VERSION_MESSAGE),
                now,
            );
            return Flow::Closed;
        }
        // (2) format.
        if !hello_format_ok(&hello) {
            debug!(conn = id.0, "hello refused: bad_format");
            self.end(id, c, Some(GoodbyeReason::BadFormat), None, now);
            return Flow::Closed;
        }
        // (3) same client_uuid: replace the live session (or supersede a
        // parked reconnect) and park. Each newcomer replaces every holder of
        // the UUID, so there is at most one; a live session's slot is the
        // one to wait for.
        let holders: Vec<(ConnId, bool, usize, u32)> = self
            .conns
            .iter()
            .filter_map(|(oid, oc)| match &oc.phase {
                Phase::Session(s) if s.client_uuid == hello.client_uuid => {
                    Some((*oid, true, usize::from(s.client_id), s.generation))
                }
                Phase::Parked(p) if p.hello.client_uuid == hello.client_uuid => {
                    Some((*oid, false, p.slot, p.generation))
                }
                _ => None,
            })
            .collect();
        let mut target = None;
        for (old, live, slot, generation) in holders {
            if target.is_none() || live {
                target = Some((slot, generation));
            }
            if let Some(oc) = self.conns.remove(&old) {
                // A live session ending is news; superseding a parked
                // reconnect is cheap to provoke, so debug only.
                if live {
                    info!(
                        conn = old.0,
                        new_conn = id.0,
                        "replaced by same client_uuid"
                    );
                } else {
                    debug!(
                        conn = old.0,
                        new_conn = id.0,
                        "parked reconnect superseded by same client_uuid"
                    );
                }
                self.end(old, &oc, Some(GoodbyeReason::Replaced), None, now);
            }
        }
        if let Some((slot, generation)) = target {
            c.phase = Phase::Parked(Box::new(Parked {
                hello,
                since_ms: now,
                slot,
                generation,
            }));
            return Flow::Keep;
        }
        self.admit_checks(id, c, hello, now)
    }

    /// §4.A.5 step 2 after the replace check, then step 3 (activate).
    fn admit_checks(&mut self, id: ConnId, c: &mut Conn, hello: ClientHello, now: u32) -> Flow {
        // (4) name held by a live session with a different UUID.
        let name_taken = self.conns.values().any(|oc| {
            matches!(&oc.phase, Phase::Session(s)
                if s.client_name == hello.client_name && s.client_uuid != hello.client_uuid)
        });
        if name_taken {
            debug!(conn = id.0, "hello refused: name_in_use");
            self.end(
                id,
                c,
                Some(GoodbyeReason::NameInUse),
                Some("client_name is held by another client"),
                now,
            );
            return Flow::Closed;
        }
        // (5) a Free slot: admit takes the lowest-index one, so it is known
        // before the admit and its hint can be stored first.
        let slots = self.mixer.slots();
        let total = slots.len();
        let free =
            (0..total).find(|&i| slots.status(i).is_some_and(|s| s.state == SlotState::Free));
        let Some(index) = free else {
            return self.refuse_full(id, c, total, now);
        };
        let Some(session_id) = self.new_session_id() else {
            warn!(conn = id.0, "no usable session_id from the RNG");
            self.end(
                id,
                c,
                Some(GoodbyeReason::ServerFull),
                Some("no session_id available"),
                now,
            );
            return Flow::Closed;
        };

        // Activate (§4.A.5 step 3, §5.3.4). Hint and burst seed first
        // (decision 4; c11f29 D9).
        let seed = self.bursts.lookup(&hello.client_name).unwrap_or(0);
        self.hints
            .store_hint(index, hello.capture_block_frames, seed);
        let defaults = self
            .config
            .client_defaults
            .get(&hello.client_name)
            .copied()
            .unwrap_or_default();
        let strip = if validate_strip(defaults).is_ok() {
            defaults
        } else {
            warn!(client = %hello.client_name, "saved strip defaults invalid; using neutral strip");
            StripParams::default()
        };
        let admitted = self.mixer.slots_mut().admit(
            session_id,
            c.peer,
            hello.sample_rate,
            hello.channels,
            strip,
        );
        let admitted = match admitted {
            Ok(a) => a,
            Err(e) => {
                // Unreachable with a single writer; refuse rather than panic.
                warn!(conn = id.0, error = %e, "admit failed");
                return match e {
                    AdmitError::Full => self.refuse_full(id, c, total, now),
                    _ => {
                        self.end(id, c, Some(GoodbyeReason::ServerFull), None, now);
                        Flow::Closed
                    }
                };
            }
        };
        if admitted.index != index {
            // Cannot happen (admit takes the lowest Free slot); keep the
            // hint right for the slot actually used.
            warn!(
                predicted = index,
                actual = admitted.index,
                "admit chose another slot"
            );
            self.hints
                .store_hint(admitted.index, hello.capture_block_frames, seed);
        }
        let client_id = u16::try_from(admitted.index).unwrap_or(u16::MAX);
        let session = SessionInfo {
            client_id,
            generation: admitted.generation,
            session_id,
            epoch: 0,
            client_uuid: hello.client_uuid,
            client_name: hello.client_name,
        };
        if seed > 0 {
            debug!(
                client_id,
                seed_ns = seed,
                "burst seed from the burst memory"
            );
        }
        let welcome = ControlMessage::ServerWelcome(ServerWelcome {
            protocol_version: PROTOCOL_VERSION,
            client_id,
            session_id,
            udp_port: self.config.udp_port,
            server_sample_rate: self.env.server_sample_rate(),
            heartbeat_interval_ms: self.config.heartbeat_interval_ms,
        });
        info!(
            conn = id.0,
            client_id,
            generation = admitted.generation,
            client = %session.client_name,
            "session admitted"
        );
        c.phase = Phase::Session(session);
        c.last_frame_ms = now;
        if !self.send(id, &welcome) {
            self.end(id, c, None, None, now);
            return Flow::Closed;
        }
        Flow::Keep
    }

    fn refuse_full(&mut self, id: ConnId, c: &Conn, total: usize, now: u32) -> Flow {
        debug!(conn = id.0, "hello refused: server_full");
        let msg = format!("{total} of {total} slots in use");
        self.end(id, c, Some(GoodbyeReason::ServerFull), Some(&msg), now);
        Flow::Closed
    }

    fn on_format_update(&mut self, id: ConnId, c: &mut Conn, f: &FormatUpdate, now: u32) -> Flow {
        let Phase::Session(s) = &c.phase else {
            return Flow::Keep;
        };
        let (index, generation) = (usize::from(s.client_id), s.generation);
        let refusal = if f.session_id != s.session_id {
            Some((
                GoodbyeReason::ProtocolError,
                "format_update session_id mismatch",
            ))
        } else if f.stream_epoch == s.epoch {
            Some((
                GoodbyeReason::ProtocolError,
                "format_update epoch unchanged",
            ))
        } else if !supported_format(f.sample_rate, f.channels) {
            Some((GoodbyeReason::BadFormat, "unsupported format"))
        } else {
            None
        };
        if let Some((reason, msg)) = refusal {
            info!(conn = id.0, reason = msg, "format_update refused");
            self.end(id, c, Some(reason), Some(msg), now);
            return Flow::Closed;
        }
        match self.mixer.slots_mut().format_update(
            index,
            generation,
            f.sample_rate,
            f.channels,
            f.stream_epoch,
        ) {
            Ok(()) => {
                if let Phase::Session(s) = &mut c.phase {
                    s.epoch = f.stream_epoch;
                }
                info!(
                    conn = id.0,
                    client_id = index,
                    fs_in = f.sample_rate,
                    channels = f.channels,
                    epoch = f.stream_epoch,
                    "format_update accepted"
                );
                Flow::Keep
            }
            Err(e) => {
                warn!(conn = id.0, error = %e, "format_update on a slot that is not live");
                self.end(id, c, Some(GoodbyeReason::ProtocolError), None, now);
                Flow::Closed
            }
        }
    }

    /// A nonzero `session_id` not used by any slot that is not Free.
    fn new_session_id(&mut self) -> Option<u32> {
        for _ in 0..SESSION_ID_ATTEMPTS {
            let r = self.env.random_u32();
            if r == 0 {
                continue;
            }
            let slots = self.mixer.slots();
            let used = (0..slots.len()).any(|i| {
                slots
                    .status(i)
                    .is_some_and(|s| s.state != SlotState::Free && s.session_id == r)
            });
            if !used {
                return Some(r);
            }
        }
        None
    }

    /// Ends connection `id` (already removed from the map): optional
    /// `goodbye`, release of its session's slot, then `Close`.
    fn end(
        &mut self,
        id: ConnId,
        c: &Conn,
        reason: Option<GoodbyeReason>,
        message: Option<&str>,
        now: u32,
    ) {
        let session_id = match &c.phase {
            Phase::Session(s) => Some(s.session_id),
            _ => None,
        };
        if let Some(reason) = reason {
            self.goodbye(id, reason, session_id, message);
        }
        if let Phase::Session(s) = &c.phase {
            self.release(s, now);
        }
        self.actions.push(Action::Close { conn: id });
    }

    fn release(&mut self, s: &SessionInfo, now: u32) {
        self.remember_at_end(s);
        if let Err(e) = self
            .mixer
            .slots_mut()
            .release(usize::from(s.client_id), s.generation, now)
        {
            // Already Releasing (a stall release) or stale: nothing to do.
            debug!(client_id = s.client_id, error = %e, "release skipped");
        }
    }

    fn goodbye(
        &mut self,
        id: ConnId,
        reason: GoodbyeReason,
        session_id: Option<u32>,
        message: Option<&str>,
    ) {
        let msg = ControlMessage::Goodbye(Goodbye {
            reason,
            session_id,
            message: message.map(str::to_owned),
        });
        self.send(id, &msg);
    }

    fn send(&mut self, id: ConnId, msg: &ControlMessage) -> bool {
        match encode_frame(msg) {
            Ok(frame) => {
                self.actions.push(Action::Send { conn: id, frame });
                true
            }
            Err(e) => {
                warn!(conn = id.0, error = %e, "control frame not encodable");
                false
            }
        }
    }
}

fn message_name(m: &ControlMessage) -> &'static str {
    match m {
        ControlMessage::ClientHello(_) => "client_hello",
        ControlMessage::ServerWelcome(_) => "server_welcome",
        ControlMessage::FormatUpdate(_) => "format_update",
        ControlMessage::Ping(Ping { .. }) => "ping",
        ControlMessage::Pong(_) => "pong",
        ControlMessage::Goodbye(_) => "goodbye",
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
