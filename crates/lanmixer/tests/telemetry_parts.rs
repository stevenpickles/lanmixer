//! Unit tests of `common::parts::until_parts`, the wait for a sample with
//! both telemetry parts (story 8fb7d1), fed from lists of samples.

use lanmixer::server::telemetry::TelemetrySample;
use lanmixer_dsp::ingest::{IngestCounters, SlotState};
use lanmixer_dsp::plc::StreamState;
use lanmixer_dsp::telemetry::{GlobalTelemetry, RenderSample, SlotTelemetrySnapshot};

mod common;
use common::parts::{fresh_session, until_parts};

const GEN: u32 = 7;

fn render() -> RenderSample {
    RenderSample {
        state: Some(StreamState::Streaming),
        fill_ms: Some(52.0),
        target_ms: 52.0,
        ..RenderSample::default()
    }
}

/// A sample at `at_s` seconds with slot 0 Active in [`GEN`] and the given
/// parts.
fn sample(
    at_s: u64,
    render: Option<RenderSample>,
    ingest: Option<IngestCounters>,
) -> TelemetrySample {
    TelemetrySample {
        at_ns: at_s * 1_000_000_000,
        global: GlobalTelemetry::default(),
        slots: vec![(
            0,
            SlotTelemetrySnapshot {
                slot_state: SlotState::Active,
                generation: GEN,
                ingest,
                render,
                meters: None,
            },
        )],
    }
}

fn active(t: &SlotTelemetrySnapshot) -> bool {
    t.slot_state == SlotState::Active
}

fn streaming(t: &SlotTelemetrySnapshot) -> bool {
    t.render
        .is_some_and(|r| r.state == Some(StreamState::Streaming))
}

/// [`until_parts`] over `samples` with the first-reading checks of a new
/// session; also returns the samples it did not take.
fn run(samples: Vec<TelemetrySample>) -> (Result<SlotTelemetrySnapshot, String>, usize) {
    let mut source = samples.into_iter();
    let out = until_parts(&mut source, 0, active, streaming, fresh_session);
    (out.map(|(_, t)| t), source.len())
}

#[test]
fn an_absent_ingest_part_is_waited_out() {
    let zero = IngestCounters::default();
    let (out, left) = run(vec![
        sample(1, Some(render()), None),
        sample(2, Some(render()), Some(zero)),
        sample(3, Some(render()), Some(zero)),
    ]);
    let t = out.expect("the second sample has both parts");
    assert_eq!((t.render, t.ingest), (Some(render()), Some(zero)));
    assert_eq!(left, 1, "the wait ends with the second sample");
}

#[test]
fn a_nonzero_counter_fails_at_once() {
    let lost = IngestCounters {
        lost: 1,
        ..IngestCounters::default()
    };
    let (out, left) = run(vec![
        sample(1, None, Some(lost)),
        sample(2, Some(render()), Some(IngestCounters::default())),
    ]);
    let e = out.expect_err("a lost datagram in a new session");
    assert!(e.contains("ingest counters"), "{e}");
    assert_eq!(left, 1, "no sample after the wrong one is taken");

    let underrun = RenderSample {
        underrun: 1,
        ..render()
    };
    let (out, _) = run(vec![sample(1, Some(underrun), None)]);
    let e = out.expect_err("an underrun in a new session");
    assert!(e.contains("render counters"), "{e}");
}

#[test]
fn absence_until_the_limit_fails_as_absent() {
    let (out, left) = run(vec![
        sample(1, Some(render()), None),
        sample(2, Some(render()), None),
    ]);
    let e = out.expect_err("no ingest part before the limit");
    assert!(e.contains("the ingest part absent"), "{e}");
    assert!(!e.contains("counters"), "not a counter mismatch: {e}");
    assert_eq!(left, 0);

    // Samples before the session are skipped, not reported.
    let free = TelemetrySample {
        slots: vec![(
            0,
            SlotTelemetrySnapshot {
                slot_state: SlotState::Free,
                generation: GEN - 1,
                ingest: None,
                render: None,
                meters: None,
            },
        )],
        ..sample(0, None, None)
    };
    let (out, _) = run(vec![free]);
    let e = out.expect_err("no sample of the session");
    assert!(e.contains("no sample of the session"), "{e}");
}
