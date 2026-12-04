---
title: "SPEC wording follow-ups (PR #67 nits, pipeline-sim location, TH-15 under loss)"
status: "done"
rank: 430
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0", "triage"]
blocked_by: []
released: "0.1.0"
created_at: "2026-12-02T04:43:18Z"
updated_at: "2026-12-04T15:04:22Z"
---
## Requirements

SPEC wording follow-ups. From PR #67 (ac71ec) Gate 2 (Fable) and from 2bacdb Gate 1 decision 6. SPEC-only.

1. §5.3.4 ~L1151: "While parked or draining, every block … is silent, and the ring is skipped" over-claims for gate-Off device blocks (the Mixer doesn't render them). Say "every block the slot is rendered in (gate not Off) and every service pass".
2. §5.5 ~L1451 and TH-14 row ~L2727: the session-cut exception list also includes Off (valve then Free) and Release(g′) with the renderer bound to another generation — add them or say "any park without the release cap".
3. §5.12 ~L2782: the Release-without-Bind tag is `RenderGate::bound`, which can be 0 — add "(or 0, no generation)".
4. B.1 ~L3172 and §5.2: say the 40 ms row is "closed by rule; enforced by 5380bb" until the render host lands (adjust after 5380bb merges).
5. §2 ~L179: FTZ/DAZ "lives in lanmixer-audio (`denormals`, called by the render host's callback wrapper, §5.2)".
6. From 2bacdb decision 6: §7 M1 item 5 — integration tests live in `lanmixer-dsp/tests/pipeline_sim` (not the "mock backend"); TH-15 under random loss is judged after the last loss; TH-1/TH-2 loop-driven measurement point is the Mixer output with strip −6 dB.

## Acceptance

- [ ] Items 1-6 applied; §4.D, step numbers and TH IDs unchanged

## [claude] 2026-12-02 20:49 UTC · decision
Absorbed by 839bba (SPEC accuracy sweep), which closes it.

## [claude] 2026-12-03 14:33 UTC · decision
Closed: per the human decision of 2026-12-02 (only correctness and SPEC-accuracy items stay in 0.1.0), its correctness items were done in fcf759 (PR #79) and its SPEC items in 839bba (PR #82); the rest were sorted into 0.2.0 triage stories (PR #77). The acceptance box is left unticked because the items were done elsewhere, not here.
