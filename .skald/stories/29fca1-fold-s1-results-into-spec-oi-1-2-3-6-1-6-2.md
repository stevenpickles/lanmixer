---
title: "Fold S1 results into SPEC (OI-1/2/3, §6.1, §6.2)"
status: "ready"
rank: 490
tags: ["epic:spikes", "model:opus", "release:0.1.0"]
blocked_by: ["9ccfe2", "f65934"]
created_at: "2026-12-01T15:53:38Z"
updated_at: "2026-12-01T16:23:21Z"
---
## Requirements

Using the A report and proposed text on f69926 and the C report on its human run story, set final values for OI-1/OI-2/OI-3 (latency headline N, WASAPI periods/loopback chunk/target defaults, render timestamp source) and update SPEC §6.1 and §6.2 and Appendix B. Update README's latency sentence once N is final.

## Acceptance

- [ ] OI-1/2/3 resolved in SPEC with data citations
- [ ] §6.1 and §6.2 updated; Appendix B open items removed or narrowed
- [ ] README latency sentence states N

## [claude] 2026-12-01 16:23 UTC
From f69926 Gate 2: N = 35 ms has almost no worst-case margin (12.9 ms burst was max over 20 s idle; >13 ms breaches 35 ms at H=48) and the sum is conservative on average; 'render path = 0' is an assumption for the M2 latency tool to confirm. The proposed PERIODICITY_LOCKED fallback and 'SHOULD prefill ~one period' rules were not measured; treat as proposals. DAC-vs-QPC ppm on A ≈ +8 ±1 ppm.
