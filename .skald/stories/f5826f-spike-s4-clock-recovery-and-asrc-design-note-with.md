---
title: "Spike S4: clock recovery and ASRC design note with simulation"
status: "in_progress"
rank: 10
tags: ["epic:spikes", "model:opus", "release:0.1.0"]
blocked_by: ["2c441c", "d28b0b"]
assignee: "opus-s4"
created_at: "2026-12-01T15:03:18Z"
updated_at: "2026-12-01T15:50:27Z"
---
## Requirements

Design note (docs/design/clock-asrc.md) plus a simulation: timestamp DLLs on both sides,
fill at a common instant including ASRC fractional phase, PI gains for the PLAN §6 loop
bandwidths, clamp and slew. Evaluate rubato (verify no-alloc process_into_buffer) vs a custom
polyphase windowed-sinc against the THD+N thresholds.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Simulation with block I/O (48/128/480/1024 frames) shows lock < 10 s and fill within ±0.5 ms
- [ ] rubato vs custom decision with measured THD+N and allocation behavior
- [ ] DLL and PI parameters specified with justification
- [ ] Fable review recorded; SPEC.md updated if parameters change
