//! Shared mixer state: per-client gain, mute and slot status.
//!
//! [`MixerState`] is a thin typed wrapper over the control-thread bundle
//! [`ControlSlots`] (SPEC §5.3, §5.8). It lives on the control thread, which
//! is the single writer of the slot words; a control API on another thread
//! goes through the control thread. Clients are addressed by `client_id`
//! (the slot index). A strip change applies to the slot's current Active
//! generation and is validated (gain -60..=+12 dB, pan -1..=1, both finite)
//! before it is published.

use std::fmt;
use std::net::Ipv4Addr;

use lanmixer_dsp::channel::StripParams;
use lanmixer_dsp::ingest::SlotState;
use lanmixer_dsp::slot::{ControlSlots, SlotError, StripError};
use lanmixer_dsp::telemetry::{GlobalTelemetry, SlotTelemetrySnapshot};

/// Lifecycle status of one client slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotStatus {
    /// No session.
    Free,
    /// A session is live.
    Active,
    /// The session ended; the slot is waiting for the render thread.
    Releasing,
}

impl From<SlotState> for SlotStatus {
    fn from(s: SlotState) -> Self {
        match s {
            SlotState::Free => Self::Free,
            SlotState::Active => Self::Active,
            SlotState::Releasing => Self::Releasing,
        }
    }
}

/// Status and strip settings of one client slot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClientStatus {
    /// Slot index.
    pub client_id: u16,
    /// Lifecycle status.
    pub status: SlotStatus,
    /// Slot generation (0 for a never-used slot).
    pub generation: u32,
    /// Session id (meaningful while not Free).
    pub session_id: u32,
    /// Session peer address.
    pub peer: Ipv4Addr,
    /// Stream rate, Hz.
    pub sample_rate: u32,
    /// Stream channel count.
    pub channels: u8,
    /// Gain, dB.
    pub gain_db: f32,
    /// Pan, -1..=1.
    pub pan: f32,
    /// Muted.
    pub muted: bool,
}

/// Why a mixer operation was rejected.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MixerError {
    /// `client_id` is not below `max_clients`.
    UnknownClient(u16),
    /// The client's slot has no live session.
    NotActive(u16),
    /// Gain is non-finite or outside -60..=+12 dB.
    GainOutOfRange(f32),
    /// Pan is non-finite or outside -1..=1.
    PanOutOfRange(f32),
}

impl fmt::Display for MixerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownClient(id) => write!(f, "unknown client_id {id}"),
            Self::NotActive(id) => write!(f, "client_id {id} has no active session"),
            Self::GainOutOfRange(g) => write!(f, "gain {g} dB is outside -60..=12 dB"),
            Self::PanOutOfRange(p) => write!(f, "pan {p} is outside -1..=1"),
        }
    }
}

impl std::error::Error for MixerError {}

/// Typed mixer controls over the control-thread slot bundle.
#[derive(Debug)]
pub struct MixerState {
    slots: ControlSlots,
}

impl MixerState {
    /// Wraps the control bundle.
    #[must_use]
    pub fn new(slots: ControlSlots) -> Self {
        Self { slots }
    }

    /// The control bundle, for the session lifecycle (admit, release, polls).
    pub fn slots_mut(&mut self) -> &mut ControlSlots {
        &mut self.slots
    }

    /// The control bundle, read-only.
    #[must_use]
    pub fn slots(&self) -> &ControlSlots {
        &self.slots
    }

    /// Number of client slots (`max_clients`).
    #[must_use]
    pub fn max_clients(&self) -> usize {
        self.slots.len()
    }

    /// Status of `client_id`.
    ///
    /// # Errors
    ///
    /// [`MixerError::UnknownClient`] for an out-of-range id.
    pub fn status(&self, client_id: u16) -> Result<ClientStatus, MixerError> {
        let s = self
            .slots
            .status(usize::from(client_id))
            .ok_or(MixerError::UnknownClient(client_id))?;
        Ok(ClientStatus {
            client_id,
            status: s.state.into(),
            generation: s.generation,
            session_id: s.session_id,
            peer: s.peer,
            sample_rate: s.fs_in,
            channels: s.channels,
            gain_db: s.strip.gain_db,
            pan: s.strip.pan,
            muted: s.strip.muted,
        })
    }

    /// Statuses of every slot, by `client_id`.
    pub fn statuses(&self) -> impl Iterator<Item = ClientStatus> + '_ {
        (0..self.slots.len())
            .filter_map(|i| u16::try_from(i).ok().and_then(|id| self.status(id).ok()))
    }

    /// Telemetry of `client_id` (SPEC §5.12); see
    /// [`ControlSlots::telemetry`]. Per-session counters; a part is `None`
    /// until its writer has published for the current generation.
    ///
    /// # Errors
    ///
    /// [`MixerError::UnknownClient`] for an out-of-range id.
    pub fn telemetry(&mut self, client_id: u16) -> Result<SlotTelemetrySnapshot, MixerError> {
        self.slots
            .telemetry(usize::from(client_id))
            .ok_or(MixerError::UnknownClient(client_id))
    }

    /// Table-global telemetry; see [`ControlSlots::global_telemetry`]. The
    /// limiter gain reduction is the maximum since the previous call.
    pub fn global_telemetry(&mut self) -> GlobalTelemetry {
        self.slots.global_telemetry()
    }

    /// Sets the gain of `client_id`, in dB.
    ///
    /// # Errors
    ///
    /// See [`MixerError`].
    pub fn set_gain(&mut self, client_id: u16, gain_db: f32) -> Result<(), MixerError> {
        self.update(client_id, |p| p.gain_db = gain_db)
    }

    /// Mutes or unmutes `client_id`.
    ///
    /// # Errors
    ///
    /// See [`MixerError`].
    pub fn set_mute(&mut self, client_id: u16, muted: bool) -> Result<(), MixerError> {
        self.update(client_id, |p| p.muted = muted)
    }

    /// Sets the pan of `client_id`, -1..=1.
    ///
    /// # Errors
    ///
    /// See [`MixerError`].
    pub fn set_pan(&mut self, client_id: u16, pan: f32) -> Result<(), MixerError> {
        self.update(client_id, |p| p.pan = pan)
    }

    fn update(
        &mut self,
        client_id: u16,
        change: impl FnOnce(&mut StripParams),
    ) -> Result<(), MixerError> {
        let index = usize::from(client_id);
        let s = self
            .slots
            .status(index)
            .ok_or(MixerError::UnknownClient(client_id))?;
        let mut p = s.strip;
        change(&mut p);
        self.slots
            .set_strip(index, s.generation, p)
            .map_err(|e| match e {
                StripError::GainOutOfRange(g) => MixerError::GainOutOfRange(g),
                StripError::PanOutOfRange(p) => MixerError::PanOutOfRange(p),
                StripError::Slot(SlotError::NoSuchSlot) => MixerError::UnknownClient(client_id),
                StripError::Slot(SlotError::NotActive | SlotError::StaleGeneration) => {
                    MixerError::NotActive(client_id)
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanmixer_dsp::slot::{GateAction, SlotTable};
    use lanmixer_dsp::telemetry::RenderSample;
    use lanmixer_testkit::no_alloc::assert_no_alloc;

    fn mixer(n: usize) -> (MixerState, lanmixer_dsp::slot::RenderSlots) {
        let (c, _n, r) = SlotTable::new(n).expect("table").split();
        (MixerState::new(c), r)
    }

    #[test]
    fn status_and_strip_controls() {
        let (mut m, mut r) = mixer(2);
        assert_eq!(m.max_clients(), 2);
        assert_eq!(m.status(0).expect("status").status, SlotStatus::Free);
        assert_eq!(m.status(2), Err(MixerError::UnknownClient(2)));
        assert_eq!(m.set_gain(0, -6.0), Err(MixerError::NotActive(0)));
        assert_eq!(m.set_gain(5, -6.0), Err(MixerError::UnknownClient(5)));

        let peer = Ipv4Addr::new(10, 0, 0, 7);
        let a = m
            .slots_mut()
            .admit(42, peer, 48_000, 2, StripParams::default())
            .expect("admit");
        assert_eq!(a.index, 0);
        m.set_gain(0, -6.0).expect("gain");
        m.set_pan(0, 0.5).expect("pan");
        m.set_mute(0, true).expect("mute");
        let s = m.status(0).expect("status");
        assert_eq!(
            (
                s.status,
                s.generation,
                s.session_id,
                s.peer,
                s.sample_rate,
                s.channels
            ),
            (SlotStatus::Active, 1, 42, peer, 48_000, 2)
        );
        assert_eq!((s.gain_db, s.pan, s.muted), (-6.0, 0.5, true));

        // The render side sees the combined parameters.
        let rs = r.get_mut(0).expect("slot");
        assert_eq!(assert_no_alloc(|| rs.gate()), GateAction::Bind(1));
        let p = assert_no_alloc(|| rs.strip()).expect("strip");
        assert!(p.muted && (p.gain_db + 6.0).abs() < 1e-6 && (p.pan - 0.5).abs() < 1e-4);

        // Validation errors leave the settings unchanged.
        assert_eq!(m.set_gain(0, 12.5), Err(MixerError::GainOutOfRange(12.5)));
        assert!(matches!(
            m.set_gain(0, f32::NAN),
            Err(MixerError::GainOutOfRange(_))
        ));
        assert_eq!(m.set_pan(0, -1.5), Err(MixerError::PanOutOfRange(-1.5)));
        assert!(matches!(
            m.set_pan(0, f32::INFINITY),
            Err(MixerError::PanOutOfRange(_))
        ));
        let s = m.status(0).expect("status");
        assert_eq!((s.gain_db, s.pan, s.muted), (-6.0, 0.5, true));

        // Releasing: no longer controllable.
        m.slots_mut().release(0, 1, 0).expect("release");
        assert_eq!(m.set_mute(0, false), Err(MixerError::NotActive(0)));
        assert_eq!(m.status(0).expect("status").status, SlotStatus::Releasing);
        assert_eq!(m.statuses().count(), 2);
        assert!(!MixerError::NotActive(0).to_string().is_empty());
    }

    #[test]
    fn telemetry_by_client_id() {
        let (mut m, mut r) = mixer(2);
        assert_eq!(
            m.telemetry(2).map(|_| ()),
            Err(MixerError::UnknownClient(2))
        );
        let g = m
            .slots_mut()
            .admit(7, Ipv4Addr::LOCALHOST, 48_000, 2, StripParams::default())
            .expect("admit")
            .generation;
        let rs = r.get_mut(0).expect("slot");
        assert_eq!(rs.gate(), GateAction::Bind(g));
        let sample = RenderSample {
            underrun: 2,
            ..RenderSample::default()
        };
        assert_no_alloc(|| rs.publish_telemetry(false, &sample));
        r.publish_limiter_gr(3.0);
        let t = m.telemetry(0).expect("telemetry");
        assert_eq!((t.generation, t.ingest), (g, None));
        assert_eq!(t.render.map(|s| s.underrun), Some(2));
        assert_eq!(m.global_telemetry().limiter_gr_db, 3.0);
        assert_eq!(m.global_telemetry().limiter_gr_db, 0.0);
    }
}
