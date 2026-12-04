---
title: "Triage: v0.1.0 Gate 3 nits (SPEC §7 CI OSes, spike scope wording, forbid unsafe, tag-run reruns)"
status: "backlog"
rank: 290
tags: ["epic:m0-project", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-04T15:14:05Z"
updated_at: "2026-12-04T15:56:30Z"
---
## Requirements

Non-blocking items from the Gate 3 review of the v0.1.0 release (PR #85, Fable, 2026-12-04):

1. SPEC §7 intro says each milestone compiles and passes "on all three CI OSes"; PLAN §4 keeps macOS nightly-only until M4. Make §7 match.
2. SPEC §7 M0 and PLAN §7 say spikes S1-S4 finish in M0, and PLAN §2 says "M0 + spikes + M1 → 0.1.0". Reflect the recorded deferral of S2 (0.4.0) and S3 (0.3.0) (2026-12-01 notes on e33efc and 0c461d).
3. Add `#![forbid(unsafe_code)]` to the `lanmixer` crate, which has no unsafe today (it will need a per-module allow once WASAPI code lands, so decide where the WASAPI backend lives first).
4. Release-process note for CONTRIBUTING: if the tag-triggered Release run fails in a flaky CI job, use "Re-run failed jobs"; never move or re-push the tag (nothing is published before the release job).

Not actionable (recorded only): archived stories 29e9b7, 30bf95 and 995537 have unticked acceptance boxes, closed by their decision notes; the 0.1.0 CHANGELOG is published and stays as it is.

## Acceptance

- [ ] Items 1-4 done or each declined with a reason in the handoff
- [ ] fmt, clippy -D warnings, test, doc -D warnings, all `--locked` (if item 3 touches code)
