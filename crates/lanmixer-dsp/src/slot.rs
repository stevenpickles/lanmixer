//! Pre-allocated client slots with a generation-counter lifecycle state
//! machine (SPEC §5.3).
//!
//! [`SlotTable::new`] allocates every slot once, at startup: a
//! [`SLOT_RING_FRAMES`]-frame ring, a [`SLOT_EVENT_CAPACITY`]-entry event
//! queue and one [`SlotShared`] block of atomic words per slot. The table is
//! then [split](SlotTable::split) into three bundles, one per thread:
//!
//! * [`ControlSlots`] (control thread): the pure, sans-I/O lifecycle state
//!   machine. Admit, format update, release, the render-ack poll with the
//!   100 ms safety valve, the 3 s stall poll and validated strip publishes.
//!   It owns the per-slot generation counters and a shadow of the strip
//!   parameters, so it never reads back what it wrote. It is also the
//!   telemetry reader ([`ControlSlots::telemetry`],
//!   [`ControlSlots::global_telemetry`]).
//! * [`NetSlots`] (network receive thread): per slot the producing halves of
//!   the ring and the event queue, and the consistent [`SlotSnapshot`]
//!   loader ([`NetSlot::snapshot`]) that ingest takes on every call; the
//!   per-slot [`IngestTelemetryPublisher`] and the table-global
//!   [`DropCounters`].
//! * [`RenderSlots`] (render thread): per slot the consuming halves, the
//!   lifecycle gate ([`RenderSlot::gate`], [`RenderSlot::ack`]) and the
//!   generation-checked strip accessor ([`RenderSlot::strip`]) and the
//!   per-slot [`RenderTelemetryPublisher`]; plus the table-global
//!   `device_open` flag and limiter gain reduction word.
//!
//! Nothing allocates after [`SlotTable::new`]: a connect, disconnect, reset
//! or format change is only atomic-word traffic. Nothing is reclaimed per
//! session either. The bundles live until shutdown.
//!
//! # Word layout (SPEC §5.3.2)
//!
//! | Word | Bits | Writer | Readers |
//! | :--- | :--- | :--- | :--- |
//! | `state_gen: AtomicU64` | 39-32 state (Free = 0, Active = 1, Releasing = 2), 31-0 generation | control | network, render |
//! | `session: AtomicU64` | 63-32 `session_id`, 31-0 peer IPv4 (big-endian octets as a `u32`) | control | network |
//! | `format: AtomicU64` | 63-32 `fs_in`, 15-8 channels, 7-0 epoch | control | network |
//! | `render_ack: AtomicU32` | last generation whose release the render thread finished; 0 = none | render | control |
//! | strip cell ([`StripCommandCell`]) | generation-tagged gain, pan, mute (see [`crate::channel`]) | control | render |
//! | [`StreamShared`] | `W`, `stalled_since`, `restart_request` (see [`crate::ingest`]) | see there | see there |
//! | [`ClockShared`] | arrival DLL seqlock and burst word (see [`crate::clock`]) | network | render |
//! | `device_open: AtomicBool` (one per table) | the render thread has an output device open | render | control |
//! | [`IngestTelemetryCell`] (128-byte aligned seqlock) | head (31-0 generation), 7 ingest counters (see [`crate::telemetry`]) | network | control |
//! | [`RenderTelemetryCell`] (128-byte aligned seqlock) | head (31-0 generation, 39-32 stream state, 47-40 flags), 5 counters, 3 `f64` gauges | render | control |
//! | `malformed`, `unknown_session: AtomicU64` (one per table) | global drop counters | network | control |
//! | `limiter_gr: AtomicU32` (one per table) | `f32` bits of the largest bus gain reduction since the last read | render (`fetch_max`) | control (`swap(0)`) |
//!
//! Every Active generation is `>= 1`: the control thread increments the
//! per-slot generation on every transition into Active and a wrap skips 0.
//! `render_ack` starts at 0, so it never matches an Active generation.
//!
//! # Orderings
//!
//! Every control-word store is `Release` and every load is `Acquire`. The
//! control words need no seqlock: each word has exactly one writer, and
//! the only multi-word reader of them is the network snapshot, which is
//! made consistent by the double read of `state_gen`. The two telemetry
//! cells are seqlocks (the [`ClockShared`] pattern, see
//! [`crate::telemetry`]): the writer never loops, and the reader returns
//! `None` for a cell after
//! [`TELEMETRY_READ_RETRIES`](crate::telemetry::TELEMETRY_READ_RETRIES)
//! retries or when its generation tag differs from the slot's. That bound
//! is the control thread's own; the render thread's clock reader keeps
//! [`SEQLOCK_RETRIES`](crate::clock::SEQLOCK_RETRIES) (SPEC §5.6.2).
//!
//! * **Free -> Active** ([`ControlSlots::admit`]), in this order (SPEC
//!   §5.3.4): (1) `stalled_since = 0` and `restart_request = 0`; (2)
//!   `session`, then `format` with epoch 0; (3) the strip cell, tagged with
//!   the new generation; (4) `state_gen = (Active, g)`. A reader that loads
//!   `(Active, g)` therefore sees the cleared and new words.
//! * **Format update**: only the `format` word; the generation is unchanged.
//! * **Release**: `state_gen = (Releasing, g)`. The network thread drops
//!   every datagram for the slot from then on.
//! * **Releasing -> Free** ([`ControlSlots::poll_releases`]):
//!   `state_gen = (Free, g)` once `render_ack == g`, or once at least
//!   100 ms have passed and `device_open` is false. Never while the device
//!   is open without an ack.
//! * **Stall poll** ([`ControlSlots::poll_stalls`]): every `stalled_since`
//!   word is loaded *before* `now_ms` is sampled; the release predicate is
//!   [`stall_release_due`] (generation tag equal to the slot's, age
//!   `>= 3000 ms`).
//! * **Network snapshot** ([`NetSlot::snapshot`]): load `state_gen`,
//!   `session`, `format`, then `state_gen` again. If the two `state_gen`
//!   values differ the snapshot is non-Active (the datagram is dropped);
//!   there is no retry loop. Because a new `session` or `format` is stored
//!   before the `state_gen` that publishes it, a `session` or `format` from
//!   a later activation forces the second `state_gen` load to differ.
//! * **Render gate** ([`RenderSlot::gate`]): one `state_gen` load per
//!   block. [`GateAction::Bind`] comes exactly once per generation and
//!   before any [`GateAction::Run`] of it; Active(g) -> Active(g') with no
//!   Releasing seen yields `Bind(g')`. [`RenderSlot::ack`] stores
//!   `render_ack = g` only for a generation the gate reported as
//!   [`GateAction::Release`], and is idempotent.
//!
//! # Single-writer rules
//!
//! * [`ControlSlots`] is the only writer of `state_gen`, `session`, `format`
//!   and the strip cell, and the only writer that zeroes `stalled_since` and
//!   `restart_request`. Its methods take `&mut self` and it is not `Clone`.
//!   Any other thread (a control API, say) goes through the control thread.
//! * The render bundle is the only writer of `render_ack` and
//!   `device_open`.
//! * The network bundle writes only [`StreamShared`] and [`ClockShared`]
//!   words, as described in [`crate::ingest`] and [`crate::clock`], its
//!   slot's [`IngestTelemetryCell`] (through the slot's one
//!   [`IngestTelemetryPublisher`]) and the global drop counters (through
//!   the table's one [`DropCounters`]).
//! * The render bundle is also the only writer of each slot's
//!   [`RenderTelemetryCell`] (through the slot's one
//!   [`RenderTelemetryPublisher`]) and of `limiter_gr`.
//! * Publishers and [`DropCounters`] are created only by
//!   [`SlotTable::new`], are not `Clone` and publish through `&mut self`,
//!   so each cell has one writer by type. The reader is [`ControlSlots`]
//!   only (its telemetry methods take `&mut self`; `global_telemetry`
//!   clears the limiter word).
//!
//! # Contract for the render side (c2fa21)
//!
//! * Per block, per slot, call [`RenderSlot::gate`] once:
//!   * [`GateAction::Off`]: render silence and read nothing.
//!   * [`GateAction::Bind`]`(g)`: a new session. Rebind the renderer to `g`
//!     (Idle-equivalent until its first `Reset`) and jump the strip to
//!     [`RenderSlot::strip`] with `ChannelStrip::reset_to` (no ramp from
//!     the previous client).
//!   * [`GateAction::Run`]`(g)`: render; apply [`RenderSlot::strip`] with
//!     `ChannelStrip::set_params` (ramped) when it changed.
//!   * [`GateAction::Release`]`(g)`: fade out over 2 ms if audible, stop
//!     reading, then call [`RenderSlot::ack`]`(g)`. Repeated every block
//!     until acked; `Off` afterwards.
//! * Store [`RenderSlots::set_device_open`] when the output device opens or
//!   is lost (default: closed).
//! * Telemetry: per block, per slot, after the gate, rebind and park
//!   handling, call [`RenderSlot::publish_telemetry`] (or the publisher from
//!   `into_parts`, tagged with [`RenderGate::bound`]) with `gate_off` set
//!   for an `Off` block; once per block, after the bus, call
//!   [`RenderSlots::publish_limiter_gr`] (or [`RenderDevice`]'s) with
//!   `MasterBus::gain_reduction_db`.
//!
//! # Contract for the network side (9e8f77)
//!
//! * After every `SlotIngest::on_datagram` for a slot, and after every
//!   `SlotIngest::poll` (it can rebind), call
//!   [`NetSlot::publish_telemetry`] (or the publisher from `into_parts`)
//!   with `bound_generation()` and `counters()`.
//! * Count a decode failure or [`DropReason::Malformed`](crate::ingest::DropReason::Malformed)
//!   with [`DropCounters::count_malformed`], and an out-of-range
//!   `client_id` or [`DropReason::UnknownSession`](crate::ingest::DropReason::UnknownSession)
//!   with [`DropCounters::count_unknown_session`] ([`DropCounters::count`]
//!   takes any [`DropReason`](crate::ingest::DropReason)).
//! * The render bundle (or the parts from `into_parts`) is dropped only at
//!   shutdown and **off the render thread**: return it from the render
//!   thread's join handle, or drop it in whoever calls the playback stop.
//!   Dropping it frees the rings.

use std::fmt;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::channel::{
    GAIN_DB_MAX, GAIN_DB_MIN, MeterReader, StripCommand, StripCommandCell, StripParams,
};
use crate::clock::ClockShared;
use crate::ingest::{
    IngestCounters, IngestEvent, SlotSnapshot, SlotState, StreamShared, stall_release_due,
};
use crate::ringbuf::{
    EventConsumer, EventProducer, FrameConsumer, FrameProducer, SLOT_EVENT_CAPACITY,
    SLOT_RING_FRAMES, event_queue, frame_ring,
};
use crate::telemetry::{
    DropCounters, GlobalTelemetry, GlobalTelemetryWords, IngestTelemetryCell,
    IngestTelemetryPublisher, RenderSample, RenderTelemetryCell, RenderTelemetryPublisher,
    SlotTelemetrySnapshot,
};

/// Largest supported `max_clients` (SPEC §3.3: 1-16).
pub const MAX_CLIENTS: usize = 16;

/// Meter readings discarded after a slot's generation changes (SPEC
/// §5.12). Meter windows are not generation-tagged, so the first window
/// after a rebind can hold the previous session's audio. A reading lags its
/// request by one read, so the second reading's window also starts before
/// the rebind; the third is the first one wholly inside the new session.
pub const METER_DISCARD_AFTER_REBIND: u8 = 2;

/// Time after a release at which the safety valve may free a slot whose
/// render thread has no device open (SPEC §5.3.4), in ms.
pub const RELEASE_VALVE_MS: u32 = 100;

// ---------------------------------------------------------------------------
// Word packing
// ---------------------------------------------------------------------------

const STATE_FREE: u64 = 0;
const STATE_ACTIVE: u64 = 1;
const STATE_RELEASING: u64 = 2;

/// Packs a `state_gen` word: state in bits 39-32, generation in bits 31-0.
#[must_use]
pub const fn pack_state_gen(state: SlotState, generation: u32) -> u64 {
    let s = match state {
        SlotState::Free => STATE_FREE,
        SlotState::Active => STATE_ACTIVE,
        SlotState::Releasing => STATE_RELEASING,
    };
    (s << 32) | generation as u64
}

/// Unpacks a `state_gen` word into `(state, generation)`. An unknown state
/// byte (never written) reads as Free.
#[must_use]
pub const fn unpack_state_gen(word: u64) -> (SlotState, u32) {
    let state = match (word >> 32) & 0xFF {
        STATE_ACTIVE => SlotState::Active,
        STATE_RELEASING => SlotState::Releasing,
        _ => SlotState::Free,
    };
    (state, word as u32)
}

/// Packs a `session` word: `session_id` in bits 63-32, the peer IPv4
/// address in bits 31-0.
#[must_use]
pub fn pack_session(session_id: u32, peer: Ipv4Addr) -> u64 {
    (u64::from(session_id) << 32) | u64::from(u32::from(peer))
}

/// Unpacks a `session` word into `(session_id, peer)`.
#[must_use]
pub fn unpack_session(word: u64) -> (u32, Ipv4Addr) {
    ((word >> 32) as u32, Ipv4Addr::from(word as u32))
}

/// Packs a `format` word: `fs_in` in bits 63-32, channels in bits 15-8,
/// epoch in bits 7-0.
#[must_use]
pub const fn pack_format(fs_in: u32, channels: u8, epoch: u8) -> u64 {
    ((fs_in as u64) << 32) | ((channels as u64) << 8) | epoch as u64
}

/// Unpacks a `format` word into `(fs_in, channels, epoch)`.
#[must_use]
pub const fn unpack_format(word: u64) -> (u32, u8, u8) {
    ((word >> 32) as u32, (word >> 8) as u8, word as u8)
}

/// The next Active generation after `g`: `g + 1`, wrapping and skipping 0.
#[must_use]
pub const fn next_generation(g: u32) -> u32 {
    match g.wrapping_add(1) {
        0 => 1,
        n => n,
    }
}

/// The snapshot returned for an inconsistent read: non-Active, so the
/// datagram is dropped and the stall poll skips the slot.
const DROP_SNAPSHOT: SlotSnapshot = SlotSnapshot {
    state: SlotState::Free,
    generation: 0,
    session_id: 0,
    peer_ip: Ipv4Addr::UNSPECIFIED,
    fs_in: 0,
    channels: 0,
    epoch: 0,
};

/// A word the network snapshot loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Word {
    StateGen,
    Session,
    Format,
}

/// One control-thread store. Control operations are planned as a fixed
/// sequence of these and then applied in order, so the order is data that
/// the interleaving tests can step through one store at a time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Store {
    StalledSince(u64),
    RestartRequest(u32),
    Session(u64),
    Format(u64),
    Strip(StripCommand),
    StateGen(u64),
}

/// The SPEC §5.4 snapshot sequence over an abstract `Acquire` loader:
/// `state_gen`, `session`, `format`, `state_gen` again. A non-Active first
/// read returns at once (the other words are then irrelevant); a changed
/// second read returns the non-Active drop snapshot. No loop.
pub(crate) fn snapshot_with(mut load: impl FnMut(Word) -> u64) -> SlotSnapshot {
    let first = load(Word::StateGen);
    let (state, generation) = unpack_state_gen(first);
    if state != SlotState::Active {
        return SlotSnapshot {
            state,
            generation,
            ..DROP_SNAPSHOT
        };
    }
    let session = load(Word::Session);
    let format = load(Word::Format);
    if load(Word::StateGen) != first {
        return DROP_SNAPSHOT;
    }
    let (session_id, peer_ip) = unpack_session(session);
    let (fs_in, channels, epoch) = unpack_format(format);
    SlotSnapshot {
        state,
        generation,
        session_id,
        peer_ip,
        fs_in,
        channels,
        epoch,
    }
}

// ---------------------------------------------------------------------------
// Shared words
// ---------------------------------------------------------------------------

/// The per-slot shared words (SPEC §5.3.2). One per slot, behind an [`Arc`]
/// held by each of the three bundles. The control words are private: they
/// are written only through [`ControlSlots`] and [`RenderSlot::ack`]; the
/// telemetry cells only through the slot's two publishers.
#[derive(Debug, Default)]
pub struct SlotShared {
    state_gen: AtomicU64,
    session: AtomicU64,
    format: AtomicU64,
    render_ack: AtomicU32,
    strip: StripCommandCell,
    stream: StreamShared,
    clock: ClockShared,
    ingest_telemetry: IngestTelemetryCell,
    render_telemetry: RenderTelemetryCell,
}

impl SlotShared {
    /// Ingest's shared words (`W`, `stalled_since`, `restart_request`).
    #[must_use]
    pub fn stream(&self) -> &StreamShared {
        &self.stream
    }

    /// Clock recovery's shared words.
    #[must_use]
    pub fn clock(&self) -> &ClockShared {
        &self.clock
    }

    /// Loads `state_gen` (`Acquire`) as `(state, generation)`.
    #[must_use]
    pub fn load_state(&self) -> (SlotState, u32) {
        unpack_state_gen(self.state_gen.load(Ordering::Acquire))
    }

    /// Loads `render_ack` (`Acquire`).
    #[must_use]
    pub fn load_render_ack(&self) -> u32 {
        self.render_ack.load(Ordering::Acquire)
    }

    /// The consistent network-side snapshot (see the module docs).
    #[must_use]
    pub fn snapshot(&self) -> SlotSnapshot {
        snapshot_with(|w| self.load(w))
    }

    pub(crate) fn load(&self, w: Word) -> u64 {
        match w {
            Word::StateGen => self.state_gen.load(Ordering::Acquire),
            Word::Session => self.session.load(Ordering::Acquire),
            Word::Format => self.format.load(Ordering::Acquire),
        }
    }

    pub(crate) fn apply(&self, s: Store) {
        match s {
            Store::StalledSince(v) => self.stream.stalled_since.store(v, Ordering::Release),
            Store::RestartRequest(v) => self.stream.restart_request.store(v, Ordering::Release),
            Store::Session(v) => self.session.store(v, Ordering::Release),
            Store::Format(v) => self.format.store(v, Ordering::Release),
            Store::Strip(cmd) => self.strip.publish(&cmd),
            Store::StateGen(v) => self.state_gen.store(v, Ordering::Release),
        }
    }

    pub(crate) fn ingest_telemetry(&self) -> &IngestTelemetryCell {
        &self.ingest_telemetry
    }

    pub(crate) fn render_telemetry(&self) -> &RenderTelemetryCell {
        &self.render_telemetry
    }

    fn load_strip(&self) -> StripCommand {
        self.strip.load()
    }

    fn store_render_ack(&self, g: u32) {
        self.render_ack.store(g, Ordering::Release);
    }
}

/// Table-global words.
#[derive(Debug, Default)]
struct TableShared {
    device_open: AtomicBool,
}

// ---------------------------------------------------------------------------
// Errors and small types
// ---------------------------------------------------------------------------

/// [`SlotTable::new`] was given a `max_clients` outside `1..=16`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidMaxClients(pub usize);

impl fmt::Display for InvalidMaxClients {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "max_clients must be 1-{MAX_CLIENTS}, got {}", self.0)
    }
}

impl std::error::Error for InvalidMaxClients {}

/// Why a control operation on an existing slot was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotError {
    /// The index is not below `max_clients`.
    NoSuchSlot,
    /// The slot is not Active.
    NotActive,
    /// The slot is Active with a different generation.
    StaleGeneration,
}

impl fmt::Display for SlotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoSuchSlot => "no such slot",
            Self::NotActive => "slot is not active",
            Self::StaleGeneration => "slot generation has changed",
        })
    }
}

impl std::error::Error for SlotError {}

/// Why strip parameters were rejected.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StripError {
    /// Gain is non-finite or outside -60..=+12 dB.
    GainOutOfRange(f32),
    /// Pan is non-finite or outside -1..=1.
    PanOutOfRange(f32),
    /// The slot rejected the publish.
    Slot(SlotError),
}

impl fmt::Display for StripError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GainOutOfRange(g) => {
                write!(f, "gain {g} dB is outside {GAIN_DB_MIN}..={GAIN_DB_MAX} dB")
            }
            Self::PanOutOfRange(p) => write!(f, "pan {p} is outside -1..=1"),
            Self::Slot(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for StripError {}

/// Why an admission was refused.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AdmitError {
    /// No slot is Free (every slot is Active or Releasing): `server_full`.
    Full,
    /// `session_id` is 0, which is never valid (SPEC §4.A.4).
    InvalidSession,
    /// `session_id` is already used by a slot that is not Free.
    SessionInUse,
    /// The default strip parameters are invalid.
    Strip(StripError),
}

impl fmt::Display for AdmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Full => f.write_str("no free slot"),
            Self::InvalidSession => f.write_str("session_id 0 is invalid"),
            Self::SessionInUse => f.write_str("session_id is already in use"),
            Self::Strip(e) => write!(f, "invalid strip defaults: {e}"),
        }
    }
}

impl std::error::Error for AdmitError {}

/// Checks strip parameters: gain finite and within -60..=+12 dB, pan finite
/// and within -1..=1.
///
/// # Errors
///
/// [`StripError::GainOutOfRange`] or [`StripError::PanOutOfRange`].
pub fn validate_strip(p: StripParams) -> Result<(), StripError> {
    if !(p.gain_db.is_finite() && (GAIN_DB_MIN..=GAIN_DB_MAX).contains(&p.gain_db)) {
        return Err(StripError::GainOutOfRange(p.gain_db));
    }
    if !(p.pan.is_finite() && (-1.0..=1.0).contains(&p.pan)) {
        return Err(StripError::PanOutOfRange(p.pan));
    }
    Ok(())
}

/// A successful admission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Admitted {
    /// Slot index, sent to the client as `client_id`.
    pub index: usize,
    /// The new Active generation (`>= 1`).
    pub generation: u32,
}

/// A set of slot indices (at most [`MAX_CLIENTS`]), as a bit mask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SlotSet(u32);

impl SlotSet {
    /// True if `index` is in the set.
    #[must_use]
    pub const fn contains(self, index: usize) -> bool {
        index < 32 && self.0 & (1 << index) != 0
    }

    /// True if the set is empty.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Number of slots in the set.
    #[must_use]
    pub const fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    /// The indices in ascending order.
    pub fn iter(self) -> impl Iterator<Item = usize> {
        (0..32).filter(move |&i| self.contains(i))
    }

    fn insert(&mut self, index: usize) {
        if index < 32 {
            self.0 |= 1 << index;
        }
    }
}

/// Control-side view of one slot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlotStatus {
    /// Lifecycle state.
    pub state: SlotState,
    /// Current (or last, when Free) generation; 0 for a never-used slot.
    pub generation: u32,
    /// Session id (meaningful while not Free).
    pub session_id: u32,
    /// Session peer address.
    pub peer: Ipv4Addr,
    /// Stream rate, Hz.
    pub fs_in: u32,
    /// Stream channel count.
    pub channels: u8,
    /// Stream epoch.
    pub epoch: u8,
    /// Last strip parameters published for this generation.
    pub strip: StripParams,
}

// ---------------------------------------------------------------------------
// Table and bundles
// ---------------------------------------------------------------------------

/// All slots, allocated once at startup. [`split`](Self::split) hands out
/// the three per-thread bundles.
#[derive(Debug)]
pub struct SlotTable {
    control: ControlSlots,
    net: NetSlots,
    render: RenderSlots,
}

impl SlotTable {
    /// Allocates `max_clients` slots, each with a [`SLOT_RING_FRAMES`]-frame
    /// ring, a [`SLOT_EVENT_CAPACITY`]-entry event queue and its shared
    /// words. Nothing allocates afterwards.
    ///
    /// # Errors
    ///
    /// [`InvalidMaxClients`] unless `1 <= max_clients <= 16`.
    pub fn new(max_clients: usize) -> Result<Self, InvalidMaxClients> {
        Self::with_capacities(max_clients, SLOT_RING_FRAMES, SLOT_EVENT_CAPACITY)
    }

    pub(crate) fn with_capacities(
        max_clients: usize,
        ring_frames: usize,
        events: usize,
    ) -> Result<Self, InvalidMaxClients> {
        if !(1..=MAX_CLIENTS).contains(&max_clients) {
            return Err(InvalidMaxClients(max_clients));
        }
        let table = Arc::new(TableShared::default());
        let telemetry = Arc::new(GlobalTelemetryWords::default());
        let mut control = Vec::with_capacity(max_clients);
        let mut net = Vec::with_capacity(max_clients);
        let mut render = Vec::with_capacity(max_clients);
        for _ in 0..max_clients {
            let shared = Arc::new(SlotShared::default());
            let (fp, fc) = frame_ring(ring_frames);
            let (ep, ec) = event_queue::<IngestEvent>(events);
            control.push(ControlSlot::new(Arc::clone(&shared)));
            net.push(NetSlot {
                frames: fp,
                events: ep,
                shared: Arc::clone(&shared),
                telemetry: IngestTelemetryPublisher::new(Arc::clone(&shared)),
            });
            render.push(RenderSlot {
                frames: fc,
                events: ec,
                shared: Arc::clone(&shared),
                gate: RenderGate::default(),
                telemetry: RenderTelemetryPublisher::new(shared),
            });
        }
        Ok(Self {
            control: ControlSlots {
                slots: control.into_boxed_slice(),
                table: Arc::clone(&table),
                telemetry: Arc::clone(&telemetry),
            },
            net: NetSlots {
                slots: net.into_boxed_slice(),
                drops: DropCounters::new(Arc::clone(&telemetry)),
            },
            render: RenderSlots {
                slots: render.into_boxed_slice(),
                device: RenderDevice { table, telemetry },
            },
        })
    }

    /// Number of slots (`max_clients`).
    #[must_use]
    pub fn len(&self) -> usize {
        self.control.len()
    }

    /// Always false: a table has at least one slot.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        false
    }

    /// Splits into the control, network and render bundles.
    #[must_use]
    pub fn split(self) -> (ControlSlots, NetSlots, RenderSlots) {
        (self.control, self.net, self.render)
    }
}

// ----- control -------------------------------------------------------------

#[derive(Debug)]
struct ControlSlot {
    shared: Arc<SlotShared>,
    state: SlotState,
    generation: u32,
    session_id: u32,
    peer: Ipv4Addr,
    fs_in: u32,
    channels: u8,
    epoch: u8,
    strip: StripParams,
    released_at_ms: u32,
    meters: Option<MeterReader>,
    /// The generation `meter_discard` was armed for.
    meter_generation: u32,
    /// Meter readings still to discard in `meter_generation`.
    meter_discard: u8,
}

impl ControlSlot {
    fn new(shared: Arc<SlotShared>) -> Self {
        Self {
            shared,
            state: SlotState::Free,
            generation: 0,
            session_id: 0,
            peer: Ipv4Addr::UNSPECIFIED,
            fs_in: 0,
            channels: 0,
            epoch: 0,
            strip: StripParams::default(),
            released_at_ms: 0,
            meters: None,
            meter_generation: 0,
            meter_discard: 0,
        }
    }

    fn check(&self, generation: u32) -> Result<(), SlotError> {
        if self.state != SlotState::Active {
            Err(SlotError::NotActive)
        } else if self.generation != generation {
            Err(SlotError::StaleGeneration)
        } else {
            Ok(())
        }
    }

    /// Free -> Active: updates the control-side record and returns the
    /// stores in SPEC §5.3.4 order. The caller has checked that the slot is
    /// Free and validated the arguments.
    fn activate_plan(
        &mut self,
        session_id: u32,
        peer: Ipv4Addr,
        fs_in: u32,
        channels: u8,
        strip: StripParams,
    ) -> [Store; 6] {
        let g = next_generation(self.generation);
        self.state = SlotState::Active;
        self.generation = g;
        self.session_id = session_id;
        self.peer = peer;
        self.fs_in = fs_in;
        self.channels = channels;
        self.epoch = 0;
        self.strip = strip;
        [
            Store::StalledSince(0),
            Store::RestartRequest(0),
            Store::Session(pack_session(session_id, peer)),
            Store::Format(pack_format(fs_in, channels, 0)),
            Store::Strip(StripCommand {
                generation: g,
                params: strip,
            }),
            Store::StateGen(pack_state_gen(SlotState::Active, g)),
        ]
    }

    fn format_plan(
        &mut self,
        generation: u32,
        fs_in: u32,
        channels: u8,
        epoch: u8,
    ) -> Result<Store, SlotError> {
        self.check(generation)?;
        self.fs_in = fs_in;
        self.channels = channels;
        self.epoch = epoch;
        Ok(Store::Format(pack_format(fs_in, channels, epoch)))
    }

    fn strip_plan(&mut self, generation: u32, p: StripParams) -> Result<Store, StripError> {
        validate_strip(p)?;
        self.check(generation).map_err(StripError::Slot)?;
        self.strip = p;
        Ok(Store::Strip(StripCommand {
            generation,
            params: p,
        }))
    }

    fn release_plan(&mut self, generation: u32, now_ms: u32) -> Result<Store, SlotError> {
        self.check(generation)?;
        self.state = SlotState::Releasing;
        self.released_at_ms = now_ms;
        Ok(Store::StateGen(pack_state_gen(
            SlotState::Releasing,
            generation,
        )))
    }

    /// Releasing -> Free if the render thread acked this generation, or if
    /// the valve applies (>= 100 ms and no device open).
    fn free_plan(&mut self, device_open: bool, now_ms: u32) -> Option<Store> {
        if self.state != SlotState::Releasing {
            return None;
        }
        let acked = self.shared.load_render_ack() == self.generation;
        let elapsed = now_ms.wrapping_sub(self.released_at_ms) as i32;
        let valve = !device_open && elapsed >= RELEASE_VALVE_MS as i32;
        if acked || valve {
            self.state = SlotState::Free;
            Some(Store::StateGen(pack_state_gen(
                SlotState::Free,
                self.generation,
            )))
        } else {
            None
        }
    }

    fn status(&self) -> SlotStatus {
        SlotStatus {
            state: self.state,
            generation: self.generation,
            session_id: self.session_id,
            peer: self.peer,
            fs_in: self.fs_in,
            channels: self.channels,
            epoch: self.epoch,
            strip: self.strip,
        }
    }
}

/// Control-thread bundle: the lifecycle state machine (see the module
/// docs). Sans-I/O: time comes in as `now_ms` (monotonic ms since server
/// start, wrapping u32, the same clock as the `stalled_since` tags).
#[derive(Debug)]
pub struct ControlSlots {
    slots: Box<[ControlSlot]>,
    table: Arc<TableShared>,
    telemetry: Arc<GlobalTelemetryWords>,
}

impl ControlSlots {
    /// Number of slots.
    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Always false: a table has at least one slot.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// The control-side record of slot `index`.
    #[must_use]
    pub fn status(&self, index: usize) -> Option<SlotStatus> {
        self.slots.get(index).map(ControlSlot::status)
    }

    /// Loads the render thread's `device_open` flag (`Acquire`).
    #[must_use]
    pub fn device_open(&self) -> bool {
        self.table.device_open.load(Ordering::Acquire)
    }

    /// Telemetry of slot `index` (SPEC §5.12), or `None` for an index out of
    /// range. Each part is read from its seqlock cell and is `None` if its
    /// generation tag differs from the slot's current generation or the
    /// read overlapped a write on every retry. Counters are per session.
    /// Also reads the slot's meters (arming the next request) if a reader
    /// was attached, and discards the first [`METER_DISCARD_AFTER_REBIND`]
    /// readings after the slot's generation changes. Never blocks;
    /// allocation-free.
    pub fn telemetry(&mut self, index: usize) -> Option<SlotTelemetrySnapshot> {
        let slot = self.slots.get_mut(index)?;
        if slot.meter_generation != slot.generation {
            slot.meter_generation = slot.generation;
            slot.meter_discard = METER_DISCARD_AFTER_REBIND;
        }
        // Always read: it arms the next request.
        let reading = match slot.meters.as_mut().and_then(MeterReader::read) {
            Some(_) if slot.meter_discard > 0 => {
                slot.meter_discard -= 1;
                None
            }
            r => r,
        };
        Some(SlotTelemetrySnapshot::read(
            &slot.shared,
            slot.state,
            slot.generation,
            reading,
        ))
    }

    /// The render part of slot `index`'s telemetry alone (SPEC §5.12),
    /// tagged against the slot's current generation: `None` for an index
    /// out of range, a never-used slot, or as [`Self::telemetry`]. Unlike
    /// that call it does not touch the meters, so a second reader (the
    /// burst memory at session end, c11f29) does not take a meter reading.
    #[must_use]
    pub fn render_telemetry(&self, index: usize) -> Option<RenderSample> {
        let slot = self.slots.get(index)?;
        if slot.generation == 0 {
            return None;
        }
        slot.shared.render_telemetry().read(slot.generation)
    }

    /// Table-global telemetry: `malformed`, `unknown_session` and the
    /// largest bus limiter gain reduction since the previous call (which
    /// this call clears, so there should be one caller).
    pub fn global_telemetry(&mut self) -> GlobalTelemetry {
        self.telemetry.take()
    }

    /// Attaches the [`MeterReader`] of slot `index`'s channel strip
    /// (created by the render side with `ChannelStrip::new_metered`),
    /// replacing any previous one. Call at startup.
    ///
    /// # Errors
    ///
    /// [`SlotError::NoSuchSlot`] for an index out of range (the reader is
    /// dropped).
    pub fn set_meter_reader(&mut self, index: usize, reader: MeterReader) -> Result<(), SlotError> {
        let slot = self.slots.get_mut(index).ok_or(SlotError::NoSuchSlot)?;
        slot.meters = Some(reader);
        Ok(())
    }

    /// Admits a session into the lowest-index Free slot (Free -> Active,
    /// SPEC §5.3.4 order). Releasing slots are never admitted. `strip` is
    /// the saved default for the client name.
    ///
    /// # Errors
    ///
    /// [`AdmitError::Full`] if no slot is Free; [`AdmitError::InvalidSession`]
    /// for `session_id == 0`; [`AdmitError::SessionInUse`] if another
    /// non-Free slot has the same `session_id`; [`AdmitError::Strip`] for
    /// invalid defaults.
    pub fn admit(
        &mut self,
        session_id: u32,
        peer: Ipv4Addr,
        fs_in: u32,
        channels: u8,
        strip: StripParams,
    ) -> Result<Admitted, AdmitError> {
        if session_id == 0 {
            return Err(AdmitError::InvalidSession);
        }
        validate_strip(strip).map_err(AdmitError::Strip)?;
        if self
            .slots
            .iter()
            .any(|s| s.state != SlotState::Free && s.session_id == session_id)
        {
            return Err(AdmitError::SessionInUse);
        }
        let (index, slot) = self
            .slots
            .iter_mut()
            .enumerate()
            .find(|(_, s)| s.state == SlotState::Free)
            .ok_or(AdmitError::Full)?;
        for s in slot.activate_plan(session_id, peer, fs_in, channels, strip) {
            slot.shared.apply(s);
        }
        Ok(Admitted {
            index,
            generation: slot.generation,
        })
    }

    /// Accepts a `format_update`: stores only the `format` word.
    ///
    /// # Errors
    ///
    /// [`SlotError`] unless slot `index` is Active with `generation`.
    pub fn format_update(
        &mut self,
        index: usize,
        generation: u32,
        fs_in: u32,
        channels: u8,
        epoch: u8,
    ) -> Result<(), SlotError> {
        let slot = self.slots.get_mut(index).ok_or(SlotError::NoSuchSlot)?;
        let s = slot.format_plan(generation, fs_in, channels, epoch)?;
        slot.shared.apply(s);
        Ok(())
    }

    /// Publishes validated strip parameters, tagged with `generation`.
    ///
    /// # Errors
    ///
    /// [`StripError::GainOutOfRange`] / [`StripError::PanOutOfRange`] for
    /// non-finite or out-of-range values (checked first), else
    /// [`StripError::Slot`] unless slot `index` is Active with
    /// `generation`. Nothing is published on error.
    pub fn set_strip(
        &mut self,
        index: usize,
        generation: u32,
        params: StripParams,
    ) -> Result<(), StripError> {
        let slot = self
            .slots
            .get_mut(index)
            .ok_or(StripError::Slot(SlotError::NoSuchSlot))?;
        let s = slot.strip_plan(generation, params)?;
        slot.shared.apply(s);
        Ok(())
    }

    /// Active -> Releasing at `now_ms` (goodbye, EOF, I/O error, heartbeat
    /// timeout, `replaced`, shutdown). The slot becomes Free in a later
    /// [`poll_releases`](Self::poll_releases).
    ///
    /// # Errors
    ///
    /// [`SlotError`] unless slot `index` is Active with `generation`.
    pub fn release(&mut self, index: usize, generation: u32, now_ms: u32) -> Result<(), SlotError> {
        let slot = self.slots.get_mut(index).ok_or(SlotError::NoSuchSlot)?;
        let s = slot.release_plan(generation, now_ms)?;
        slot.shared.apply(s);
        Ok(())
    }

    /// Releasing -> Free for every slot whose render ack matches its
    /// generation, or whose release is at least [`RELEASE_VALVE_MS`] old
    /// while no device is open. Returns the slots freed. Call at least every
    /// 100 ms.
    pub fn poll_releases(&mut self, now_ms: u32) -> SlotSet {
        let device_open = self.device_open();
        let mut freed = SlotSet::default();
        for (i, slot) in self.slots.iter_mut().enumerate() {
            if let Some(s) = slot.free_plan(device_open, now_ms) {
                slot.shared.apply(s);
                freed.insert(i);
            }
        }
        freed
    }

    /// The 3 s data-plane stall poll (SPEC §5.3.4). Loads every Active
    /// slot's `stalled_since` word first, then calls `now_ms` once, then
    /// releases (Active -> Releasing at that time) every slot for which
    /// [`stall_release_due`] holds. Returns the slots released; the caller
    /// sends `goodbye timeout` and closes their connections. Call at least
    /// every 100 ms.
    pub fn poll_stalls(&mut self, now_ms: impl FnOnce() -> u32) -> SlotSet {
        let mut words = [0u64; MAX_CLIENTS];
        for (w, slot) in words.iter_mut().zip(self.slots.iter()) {
            if slot.state == SlotState::Active {
                *w = slot.shared.stream.load_stalled_since();
            }
        }
        let now = now_ms();
        let mut released = SlotSet::default();
        for (i, (w, slot)) in words.iter().zip(self.slots.iter_mut()).enumerate() {
            if slot.state == SlotState::Active && stall_release_due(*w, slot.generation, now) {
                let g = slot.generation;
                if let Ok(s) = slot.release_plan(g, now) {
                    slot.shared.apply(s);
                    released.insert(i);
                }
            }
        }
        released
    }
}

// ----- network -------------------------------------------------------------

/// Network-thread bundle: one [`NetSlot`] per slot and the global
/// [`DropCounters`].
#[derive(Debug)]
pub struct NetSlots {
    slots: Box<[NetSlot]>,
    drops: DropCounters,
}

impl NetSlots {
    /// Number of slots.
    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Always false: a table has at least one slot.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Slot `index` (`client_id`), if in range.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&NetSlot> {
        self.slots.get(index)
    }

    /// Slot `index`, mutably.
    pub fn get_mut(&mut self, index: usize) -> Option<&mut NetSlot> {
        self.slots.get_mut(index)
    }

    /// All slots, mutably.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut NetSlot> {
        self.slots.iter_mut()
    }

    /// The writer of the global `malformed` and `unknown_session` counters.
    pub fn drop_counters_mut(&mut self) -> &mut DropCounters {
        &mut self.drops
    }

    /// The slots and the global [`DropCounters`].
    #[must_use]
    pub fn into_parts(self) -> (Box<[NetSlot]>, DropCounters) {
        (self.slots, self.drops)
    }
}

/// One slot's network-side parts: the ring and event-queue producers, the
/// shared words and the ingest telemetry publisher.
#[derive(Debug)]
pub struct NetSlot {
    frames: FrameProducer,
    events: EventProducer<IngestEvent>,
    shared: Arc<SlotShared>,
    telemetry: IngestTelemetryPublisher,
}

impl NetSlot {
    /// The consistent control-word snapshot for ingest (see the module
    /// docs). Four `Acquire` loads, no loop; a torn read is non-Active.
    #[must_use]
    pub fn snapshot(&self) -> SlotSnapshot {
        self.shared.snapshot()
    }

    /// The shared words.
    #[must_use]
    pub fn shared(&self) -> &SlotShared {
        &self.shared
    }

    /// Publishes the slot's ingest counters for `generation`; see
    /// [`IngestTelemetryPublisher::publish`].
    pub fn publish_telemetry(&mut self, generation: u32, counters: &IngestCounters) {
        self.telemetry.publish(generation, counters);
    }

    /// The ingest telemetry publisher.
    pub fn telemetry_mut(&mut self) -> &mut IngestTelemetryPublisher {
        &mut self.telemetry
    }

    /// The parts, for `SlotIngest::new`, the arrival clock and the
    /// telemetry call site.
    #[must_use]
    pub fn into_parts(
        self,
    ) -> (
        FrameProducer,
        EventProducer<IngestEvent>,
        Arc<SlotShared>,
        IngestTelemetryPublisher,
    ) {
        (self.frames, self.events, self.shared, self.telemetry)
    }
}

// ----- render --------------------------------------------------------------

/// What the render thread does with a slot this block (see the module docs
/// for the contract).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateAction {
    /// Render silence and read nothing.
    Off,
    /// A new session with this generation: rebind, then render.
    Bind(u32),
    /// Render the bound session.
    Run(u32),
    /// The session is releasing: fade, park, then [`RenderSlot::ack`].
    Release(u32),
}

/// Render-side lifecycle gate: `{bound generation, releasing, last acked}`.
/// All 0 initially (no generation is 0).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RenderGate {
    bound: u32,
    releasing: u32,
    acked: u32,
}

impl RenderGate {
    /// One `state_gen` load; see [`RenderSlot::gate`].
    pub fn poll(&mut self, shared: &SlotShared) -> GateAction {
        match shared.load_state() {
            (SlotState::Active, g) if g != 0 => {
                if self.bound == g {
                    GateAction::Run(g)
                } else {
                    self.bound = g;
                    GateAction::Bind(g)
                }
            }
            (SlotState::Releasing, g) if g != 0 && self.acked != g => {
                self.releasing = g;
                GateAction::Release(g)
            }
            _ => GateAction::Off,
        }
    }

    /// Stores `render_ack = g` if `g` was reported as
    /// [`GateAction::Release`]. Idempotent: a repeat returns `true` without
    /// a store. Returns `false` (and stores nothing) for any other `g`.
    pub fn ack(&mut self, shared: &SlotShared, g: u32) -> bool {
        if g == 0 || g != self.releasing {
            return false;
        }
        if self.acked != g {
            shared.store_render_ack(g);
            self.acked = g;
        }
        true
    }

    /// The strip parameters if the strip cell's tag equals the bound
    /// generation, else `None` (a stale or not-yet-bound command).
    #[must_use]
    pub fn strip(&self, shared: &SlotShared) -> Option<StripParams> {
        if self.bound == 0 {
            return None;
        }
        let cmd = shared.load_strip();
        (cmd.generation == self.bound).then_some(cmd.params)
    }

    /// The bound generation (0 = none yet).
    #[must_use]
    pub fn bound(&self) -> u32 {
        self.bound
    }
}

/// Render-thread bundle: one [`RenderSlot`] per slot and the device flag.
#[derive(Debug)]
pub struct RenderSlots {
    slots: Box<[RenderSlot]>,
    device: RenderDevice,
}

impl RenderSlots {
    /// Number of slots.
    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Always false: a table has at least one slot.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Slot `index`, mutably.
    pub fn get_mut(&mut self, index: usize) -> Option<&mut RenderSlot> {
        self.slots.get_mut(index)
    }

    /// All slots, mutably.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut RenderSlot> {
        self.slots.iter_mut()
    }

    /// Stores `device_open` (`Release`).
    pub fn set_device_open(&self, open: bool) {
        self.device.set_open(open);
    }

    /// Publishes this block's bus limiter gain reduction; see
    /// [`RenderDevice::publish_limiter_gr`].
    pub fn publish_limiter_gr(&self, gr_db: f32) {
        self.device.publish_limiter_gr(gr_db);
    }

    /// The slots and the device flag, for building per-slot renderers at
    /// startup. Drop them off the render thread (see the module docs).
    #[must_use]
    pub fn into_parts(self) -> (Box<[RenderSlot]>, RenderDevice) {
        (self.slots, self.device)
    }
}

/// Writer of the table-global `device_open` flag and the limiter gain
/// reduction word.
#[derive(Debug)]
pub struct RenderDevice {
    table: Arc<TableShared>,
    telemetry: Arc<GlobalTelemetryWords>,
}

impl RenderDevice {
    /// Stores `device_open` (`Release`).
    pub fn set_open(&self, open: bool) {
        self.table.device_open.store(open, Ordering::Release);
    }

    /// Publishes the bus limiter gain reduction of one block (positive dB,
    /// `MasterBus::gain_reduction_db`): raises the shared word to it with
    /// one `fetch_max`. Zero, negative and non-finite values are ignored.
    /// Call once per block, after the bus is processed.
    pub fn publish_limiter_gr(&self, gr_db: f32) {
        self.telemetry.publish_limiter_gr(gr_db);
    }
}

/// One slot's render-side parts: the ring and event-queue consumers, the
/// shared words, the lifecycle gate and the render telemetry publisher.
#[derive(Debug)]
pub struct RenderSlot {
    frames: FrameConsumer,
    events: EventConsumer<IngestEvent>,
    shared: Arc<SlotShared>,
    gate: RenderGate,
    telemetry: RenderTelemetryPublisher,
}

impl RenderSlot {
    /// Per block: one `state_gen` load, mapped to a [`GateAction`].
    /// `Bind(g)` comes exactly once per generation, before any `Run(g)`.
    pub fn gate(&mut self) -> GateAction {
        self.gate.poll(&self.shared)
    }

    /// Acknowledges the release of `g` after the fade and park (stores
    /// `render_ack = g`). See [`RenderGate::ack`].
    pub fn ack(&mut self, g: u32) -> bool {
        self.gate.ack(&self.shared, g)
    }

    /// The strip parameters for the bound generation; `None` for a stale
    /// command. See [`RenderGate::strip`].
    #[must_use]
    pub fn strip(&self) -> Option<StripParams> {
        self.gate.strip(&self.shared)
    }

    /// Publishes this block's render telemetry, tagged with the gate's bound
    /// generation; `gate_off` is true when [`gate`](Self::gate) returned
    /// [`GateAction::Off`]. See [`RenderTelemetryPublisher::publish`].
    pub fn publish_telemetry(&mut self, gate_off: bool, sample: &RenderSample) {
        self.telemetry.publish(self.gate.bound(), gate_off, sample);
    }

    /// The render telemetry publisher.
    pub fn telemetry_mut(&mut self) -> &mut RenderTelemetryPublisher {
        &mut self.telemetry
    }

    /// The shared words (for `request_restart` and the clock).
    #[must_use]
    pub fn shared(&self) -> &SlotShared {
        &self.shared
    }

    /// The frame consumer.
    pub fn frames_mut(&mut self) -> &mut FrameConsumer {
        &mut self.frames
    }

    /// The event consumer.
    pub fn events_mut(&mut self) -> &mut EventConsumer<IngestEvent> {
        &mut self.events
    }

    /// The parts, for building the slot renderer at startup. The caller
    /// then tags each publish with [`RenderGate::bound`].
    #[must_use]
    pub fn into_parts(
        self,
    ) -> (
        FrameConsumer,
        EventConsumer<IngestEvent>,
        Arc<SlotShared>,
        RenderGate,
        RenderTelemetryPublisher,
    ) {
        (
            self.frames,
            self.events,
            self.shared,
            self.gate,
            self.telemetry,
        )
    }
}

#[cfg(test)]
mod tests;
