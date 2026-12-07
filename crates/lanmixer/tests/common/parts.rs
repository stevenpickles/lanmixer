//! Waiting out absent telemetry parts (story 8fb7d1).
//!
//! SPEC §5.12 lets a slot's render or ingest part be absent from any one
//! sample: not yet published for the generation, or a read whose retries
//! ran out while the writer was publishing. A check that needs a part
//! therefore samples until a sample of the session has both parts. Only
//! absence is waited out: a part that is present and wrong fails at once.

use lanmixer::server::telemetry::TelemetrySample;
use lanmixer_dsp::ingest::IngestCounters;
use lanmixer_dsp::telemetry::SlotTelemetrySnapshot;

/// Where [`until_parts`] takes its samples from: the server's 1 Hz samples
/// up to a time limit, or a list in a unit test.
pub trait SampleSource {
    /// Feeds each new sample to `f` until it returns a value; `None` once
    /// the source ends (its limit passed).
    fn feed<T>(&mut self, f: impl FnMut(&TelemetrySample) -> Option<T>) -> Option<T>;
}

impl SampleSource for std::vec::IntoIter<TelemetrySample> {
    fn feed<T>(&mut self, mut f: impl FnMut(&TelemetrySample) -> Option<T>) -> Option<T> {
        self.find_map(|s| f(&s))
    }
}

/// Feeds slot `id` of each sample from `source` until one has both parts,
/// and returns that sample and the slot's snapshot in it.
///
/// Samples in which the slot is missing or `of` is false are skipped (not
/// yet the session). On every other sample `check` runs first, on the
/// parts it has, and an error ends the wait at once. The wait ends with
/// that sample if both parts are present and `ready` holds. If the source
/// ends first, the error says which part was absent in the last sample of
/// the session.
///
/// # Errors
///
/// The first error of `check`, or the absent part(s) at the limit.
pub fn until_parts(
    source: &mut impl SampleSource,
    id: u16,
    of: impl Fn(&SlotTelemetrySnapshot) -> bool,
    ready: impl Fn(&SlotTelemetrySnapshot) -> bool,
    mut check: impl FnMut(&SlotTelemetrySnapshot) -> Result<(), String>,
) -> Result<(TelemetrySample, SlotTelemetrySnapshot), String> {
    let mut last: Option<SlotTelemetrySnapshot> = None;
    let out = source.feed(|s| {
        let t = *s.slot(id).filter(|t| of(t))?;
        if let Err(e) = check(&t) {
            return Some(Err(e));
        }
        if t.render.is_some() && t.ingest.is_some() && ready(&t) {
            return Some(Ok((s.clone(), t)));
        }
        last = Some(t);
        None
    });
    out.unwrap_or_else(|| {
        let Some(t) = last else {
            return Err(format!(
                "slot {id}: no sample of the session before the limit"
            ));
        };
        let part = |present: bool| if present { "present" } else { "absent" };
        Err(format!(
            "slot {id}: no sample with both parts before the limit; the last (gen {}) had the \
             render part {}, the ingest part {}, ready {}",
            t.generation,
            part(t.render.is_some()),
            part(t.ingest.is_some()),
            ready(&t)
        ))
    })
}

/// The checks on the first readings of a new session (no loss, no fault
/// yet), on the parts `t` has: every render counter 0 and the ingest
/// counters all 0.
///
/// # Errors
///
/// The first part with a nonzero counter, and its values.
pub fn fresh_session(t: &SlotTelemetrySnapshot) -> Result<(), String> {
    if let Some(r) = t.render {
        let counters = [
            r.underrun,
            r.rebuffers,
            r.reacquires,
            r.pending_overflow,
            r.render_faults,
            r.restarts,
        ];
        if counters != [0; 6] {
            return Err(format!(
                "render counters {counters:?} (underrun, rebuffers, reacquires, \
                 pending_overflow, render_faults, restarts), expected all 0"
            ));
        }
    }
    match t.ingest {
        Some(i) if i != IngestCounters::default() => {
            Err(format!("ingest counters {i:?}, expected all 0"))
        }
        _ => Ok(()),
    }
}
