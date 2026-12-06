---
title: "Skeleton two-client gate missed once on Windows CI after c11f29"
status: "ready"
rank: 530
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-06T18:11:33Z"
updated_at: "2026-12-06T18:11:33Z"
---
## Requirements

`two_clients_mix_to_the_wav` (crates/lanmixer/tests/skeleton.rs) failed once on windows-latest CI on 2026-12-06 (release dry run https://github.com/stevenpickles/lanmixer/actions/runs/47682586662, first attempt): "gate missed after 120.0039397s, and the worst host stall was 13.3632ms". The rerun passed. It is the first failure of this test seen after c11f29 (jitter buffer changes: 600 s burst window, setpoint ramp at 0.05 ms/s, re-buffer only from Concealing), which may make the gate's "clean" condition take longer on a loaded runner. Find out whether c11f29 changed what the gate waits for (for example a ramp that outlasts the gate, or a first-hold underrun that the gate counts), measure the gate time distribution on Windows before and after c11f29, and fix the test or the gate without weakening any counter check.

## Acceptance

To be written at Gate 1.
