---
title: "Drift, packet-loss and NaN integration tests"
status: "ready"
rank: 230
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["0b18ec", "29b102", "42cc2c", "6e253b", "842a4d", "a24577", "aa635f", "c2fa21"]
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-01T21:44:21Z"
---
## Requirements

End-to-end simulated pipeline tests in crates/lanmixer/tests/ using the mock backend.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Scenarios: +100 ppm, -100 ppm, 44.1k→48k, 96k→48k, each with block I/O from PLAN §6
- [ ] Each with 2% random loss, 20 ms burst loss, and NaN/Inf/1e30 injection
- [ ] All PLAN §6 threshold assertions pass; deterministic by seed
- [ ] Suite under 60 s CI time; 1 h simulated run available as #[ignore]

## [claude] 2026-12-01 19:59 UTC · context
From a24577 Gate 1: the mock's jitter is uniform 0..=jitter_ns (mock/engine.rs ~351-358) but §5.11 budgets are exponential i.i.d.; add an exponential-jitter option or state the mapping. From 0b18ec Gate 1: 2bacdb asserts loop-driven TH-1/TH-2 (±2 Hz notch, close-in limits) using testkit thd_n_db_notch/close_in_dbc added by 0b18ec.
