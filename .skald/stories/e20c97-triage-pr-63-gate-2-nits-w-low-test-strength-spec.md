---
title: "Triage: PR #63 Gate 2 nits (W_low test strength, SPEC wording)"
status: "backlog"
rank: 110
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-02T03:16:07Z"
updated_at: "2026-12-04T15:56:35Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #63 (13ce22, W_low δ margin + SPEC), Fable:

1. `plc.rs:1245-1268`: the trim-clamp sweep derives `dmax` from `W_LOW_DELTA_MAX_PPM`, so a wrong constant isn't caught — hard-code 2000e-6 in the test.
2. `render.rs:1337`, `:1384-1398`: render tests catch the `+1`/`floor` mutants only via the 611 pin (48/48 B=480 has one frame of slack); add a zero-slack configuration (e.g. 44.1→48, B=421).
3. `render.rs:1413-1419`: rename `a_lying_w_within_h_still_faults` (W is honest; ring is short), use `all`, and add a case "defence taken + ring short still faults".
4. SPEC §5.5.3 Gap fade-out latch: "2500 ppm exceeds anything the clock can apply" is loose — say "covers", cite the slew limit (≤ 800 ppm/block at 40 ms) and that the lock switch can step δ by up to the bound.
5. SPEC §5.5/TH-14: scope "every test that asserts TH-14 also asserts render_faults == 0" to renderer-level tests.

## Acceptance

- [ ] Items 1-5 applied; new tests kill their mutants; checks green

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Items 4-5 moved to 839bba; the rest moves to 0.2.0.
