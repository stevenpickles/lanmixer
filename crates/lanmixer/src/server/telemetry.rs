//! Periodic telemetry summary (SPEC §5.12): a pure one-line formatter and
//! a `tracing` emitter for the control thread.
//!
//! Neither function is real-time safe: both allocate, and [`log_summary`]
//! logs. Call them from a non-real-time thread only (the 1 Hz control
//! timer, 9e8f77). [`log_summary`] reads through [`MixerState`], so it also
//! takes the limiter gain reduction (maximum since the previous read) and
//! answers the meter requests: it should be the only telemetry reader, or
//! the readers should share one snapshot.

use std::fmt::Write as _;

use lanmixer_dsp::channel::lin_to_db;
use lanmixer_dsp::ingest::{IngestCounters, SlotState};
use lanmixer_dsp::plc::StreamState;
use lanmixer_dsp::telemetry::{GlobalTelemetry, RenderSample, SlotTelemetrySnapshot};

use super::mixer_state::MixerState;

/// Formats one summary line: the global counters, then one group per slot
/// that is not Free, in the order given. Each value uses its SPEC §5.12
/// name; an absent part reads `ingest=n/a` or `render=n/a`: not yet
/// published for the slot's generation, or a read whose retries ran out
/// while the writer was publishing (rare, SPEC §5.12). A part can be
/// absent from one line and present in the next.
///
/// ```text
/// telemetry malformed=0 unknown_session=0 limiter_gr_db=0.00 clients=1 | client=0 gen=1 slot=active state=streaming fill_ms=10.50 target_ms=12.00 setpoint_ms=11.50 burst_ms=23.50 target_capped=false delta_ppm=-3.25 underrun=0 ...
/// ```
#[must_use]
pub fn summary_line(global: &GlobalTelemetry, slots: &[(u16, SlotTelemetrySnapshot)]) -> String {
    let live = || {
        slots
            .iter()
            .filter(|(_, s)| s.slot_state != SlotState::Free)
    };
    let mut out = String::with_capacity(160 + 400 * slots.len());
    let _ = write!(
        out,
        "telemetry malformed={} unknown_session={} limiter_gr_db={:.2} clients={}",
        global.malformed,
        global.unknown_session,
        global.limiter_gr_db,
        live().count()
    );
    for (id, s) in live() {
        let slot = match s.slot_state {
            SlotState::Active => "active",
            SlotState::Releasing => "releasing",
            SlotState::Free => "free",
        };
        let _ = write!(out, " | client={id} gen={} slot={slot}", s.generation);
        match &s.render {
            Some(r) => write_render(&mut out, r),
            None => out.push_str(" render=n/a"),
        }
        match &s.ingest {
            Some(i) => write_ingest(&mut out, i),
            None => out.push_str(" ingest=n/a"),
        }
        if let Some(m) = &s.meters {
            let _ = write!(
                out,
                " peak_dbfs={:.1}/{:.1} rms_dbfs={:.1}/{:.1}",
                lin_to_db(m.peak[0]),
                lin_to_db(m.peak[1]),
                lin_to_db(m.rms[0]),
                lin_to_db(m.rms[1])
            );
        }
    }
    out
}

fn state_name(s: Option<StreamState>) -> &'static str {
    match s {
        None => "off",
        Some(StreamState::Priming) => "priming",
        Some(StreamState::Streaming) => "streaming",
        Some(StreamState::Concealing) => "concealing",
        Some(StreamState::Stalled) => "stalled",
        Some(StreamState::Idle) => "idle",
    }
}

fn write_render(out: &mut String, r: &RenderSample) {
    let _ = write!(out, " state={}", state_name(r.state));
    match r.fill_ms {
        Some(f) => {
            let _ = write!(out, " fill_ms={f:.2}");
        }
        None => out.push_str(" fill_ms=n/a"),
    }
    let _ = write!(
        out,
        " target_ms={:.2} setpoint_ms={:.2} burst_ms={:.2} target_capped={} delta_ppm={:.2} \
         underrun={} rebuffers={} restarts={} reacquires={} pending_overflow={} render_faults={}",
        r.target_ms,
        r.setpoint_ms,
        r.burst_ms,
        r.target_capped,
        r.delta_ppm,
        r.underrun,
        r.rebuffers,
        r.restarts,
        r.reacquires,
        r.pending_overflow,
        r.render_faults
    );
}

fn write_ingest(out: &mut String, i: &IngestCounters) {
    let _ = write!(
        out,
        " wrong_epoch={} lost={} late={} duplicate={} timeline_reset={} overrun={} \
         event_overflow={}",
        i.wrong_epoch, i.lost, i.late, i.duplicate, i.timeline_reset, i.overrun, i.event_overflow
    );
}

/// One telemetry reading: the global words and every slot's snapshot, in
/// slot order (Free slots included).
#[derive(Debug, Clone, PartialEq)]
pub struct TelemetrySample {
    /// When the sample was read, `lanmixer_audio::monotonic_ns()` (0 when
    /// the caller does not stamp it).
    pub at_ns: u64,
    /// Table-global counters; `limiter_gr_db` is the maximum since the
    /// previous sample.
    pub global: GlobalTelemetry,
    /// `(client_id, snapshot)` for every slot.
    pub slots: Vec<(u16, SlotTelemetrySnapshot)>,
}

impl TelemetrySample {
    /// The snapshot of `client_id`, if it is in range.
    #[must_use]
    pub fn slot(&self, client_id: u16) -> Option<&SlotTelemetrySnapshot> {
        self.slots
            .iter()
            .find(|(id, _)| *id == client_id)
            .map(|(_, s)| s)
    }

    /// The [`summary_line`] of this sample.
    #[must_use]
    pub fn summary_line(&self) -> String {
        summary_line(&self.global, &self.slots)
    }
}

/// Reads every slot's telemetry and the global words through `mixer`. It
/// consumes the limiter maximum and the meter windows, so it should be the
/// only reader (SPEC §5.12). Allocates.
pub fn read_sample(mixer: &mut MixerState, at_ns: u64) -> TelemetrySample {
    let global = mixer.global_telemetry();
    let slots = (0..mixer.max_clients())
        .filter_map(|i| {
            let id = u16::try_from(i).ok()?;
            mixer.telemetry(id).ok().map(|s| (id, s))
        })
        .collect();
    TelemetrySample {
        at_ns,
        global,
        slots,
    }
}

/// [`read_sample`], then logs its [`summary_line`] at `info` (target
/// `lanmixer::telemetry`) and returns it. Control thread only: it
/// allocates and logs.
pub fn log_summary(mixer: &mut MixerState) -> TelemetrySample {
    let sample = read_sample(mixer, 0);
    tracing::info!(target: "lanmixer::telemetry", "{}", sample.summary_line());
    sample
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanmixer_dsp::channel::MeterReading;

    fn snap(slot_state: SlotState, generation: u32) -> SlotTelemetrySnapshot {
        SlotTelemetrySnapshot {
            slot_state,
            generation,
            ingest: None,
            render: None,
            meters: None,
        }
    }

    #[test]
    fn formats_every_name_and_skips_free_slots() {
        let global = GlobalTelemetry {
            malformed: 3,
            unknown_session: 4,
            limiter_gr_db: 1.5,
        };
        let full = SlotTelemetrySnapshot {
            ingest: Some(IngestCounters {
                wrong_epoch: 1,
                lost: 2,
                late: 3,
                duplicate: 4,
                timeline_reset: 5,
                overrun: 6,
                event_overflow: 7,
            }),
            render: Some(RenderSample {
                underrun: 8,
                rebuffers: 9,
                reacquires: 10,
                pending_overflow: 11,
                render_faults: 12,
                restarts: 13,
                state: Some(StreamState::Streaming),
                fill_ms: Some(10.5),
                target_ms: 12.0,
                delta_ppm: -3.25,
                setpoint_ms: 11.5,
                burst_ms: 23.5,
                target_capped: true,
            }),
            meters: Some(MeterReading {
                peak: [0.5, 1.0],
                rms: [0.25, 0.0],
            }),
            ..snap(SlotState::Active, 2)
        };
        let slots = [
            (0, snap(SlotState::Free, 1)),
            (1, full),
            (2, snap(SlotState::Releasing, 5)),
            (3, snap(SlotState::Free, 0)),
        ];
        let line = summary_line(&global, &slots);
        assert_eq!(
            line,
            "telemetry malformed=3 unknown_session=4 limiter_gr_db=1.50 clients=2 \
             | client=1 gen=2 slot=active state=streaming fill_ms=10.50 target_ms=12.00 \
             setpoint_ms=11.50 burst_ms=23.50 target_capped=true delta_ppm=-3.25 underrun=8 rebuffers=9 restarts=13 reacquires=10 pending_overflow=11 \
             render_faults=12 wrong_epoch=1 lost=2 late=3 duplicate=4 timeline_reset=5 \
             overrun=6 event_overflow=7 peak_dbfs=-6.0/0.0 rms_dbfs=-12.0/-inf \
             | client=2 gen=5 slot=releasing render=n/a ingest=n/a"
        );
        assert!(!line.contains("client=0") && !line.contains("client=3"));
    }

    #[test]
    fn gate_off_and_missing_fill_read_as_off_and_na() {
        let s = SlotTelemetrySnapshot {
            render: Some(RenderSample::default()),
            ..snap(SlotState::Active, 1)
        };
        let line = summary_line(&GlobalTelemetry::default(), &[(0, s)]);
        assert!(
            line.contains(" state=off fill_ms=n/a target_ms=0.00"),
            "{line}"
        );
        assert_eq!(
            summary_line(&GlobalTelemetry::default(), &[]),
            "telemetry malformed=0 unknown_session=0 limiter_gr_db=0.00 clients=0"
        );
    }

    #[test]
    fn log_summary_reads_through_the_mixer() {
        let (c, _n, r) = lanmixer_dsp::slot::SlotTable::new(2)
            .expect("table")
            .split();
        let mut m = MixerState::new(c);
        r.publish_limiter_gr(2.0);
        let s = log_summary(&mut m);
        assert_eq!(s.global.limiter_gr_db, 2.0);
        assert_eq!(s.slots.len(), 2);
        assert!(s.slot(1).is_some() && s.slot(2).is_none());
        assert!(s.summary_line().ends_with("clients=0"));
        // The emitter took (and cleared) the limiter maximum.
        assert_eq!(m.global_telemetry().limiter_gr_db, 0.0);
    }
}
