---
title: "README status for 0.1.0"
status: "ready"
rank: 680
tags: ["epic:m0-project", "model:sonnet", "release:0.1.0"]
blocked_by: ["29fca1"]
created_at: "2026-12-03T14:12:36Z"
updated_at: "2026-12-04T14:38:12Z"
---
## Requirements

`README.md` still says "There is no code and there are no binaries yet" and that the SPEC "lands with story d28b0b". Update it to describe the 0.1.0 state: a foundation release (tag only, no binaries) with the full pipeline over the network to a WAV sink and mock test sources, no real audio devices yet (0.2.0 Windows, 0.3.0 Linux, 0.4.0 macOS, 1.0 discovery and UI). Keep the latency sentence consistent with what 29fca1 folds in from the S1 runs.

Human decision (AskUserQuestion, 2026-12-03): a separate 0.1.0 story, not part of the 839bba SPEC sweep. Do it after 29fca1 so the latency sentence is right; the orchestrator drafts the claims for the human's review.

## Acceptance

- [ ] README status section matches the 0.1.0 feature set and roadmap; no claim beyond what is implemented and tested
- [ ] The latency sentence matches SPEC after 29fca1
- [ ] Human reviewed the wording

## [opus-worker] 2026-12-04 14:28 UTC · context
From 29fca1: README latency sentence that matches the new SPEC §1.2 goal 2 (replace the current "Latency goal ... until that spike has measured it." bullet):

* Latency goal: lanmixer adds ≤ 40 ms over local playback at 48 kHz with
  capture and render periods of 10 ms or less on a wired LAN. This is a
  design bound computed from the S1 measurements (stories f69926 and
  9ccfe2), not yet measured end to end; the M2 latency tool (story 1a0079)
  confirms or tightens it.

## [opus-worker] 2026-12-04 14:38 UTC · context
From 29fca1, Gate 2 round 1: this supersedes my earlier sentence on this story ("confirms or tightens" became "confirms, tightens or revises" in SPEC §1.2). README latency bullet that matches SPEC §1.2:

* Latency goal: lanmixer adds ≤ 40 ms over local playback at 48 kHz with
  capture and render periods of 10 ms or less on a wired LAN. This is a
  design bound computed from the S1 measurements (stories f69926 and
  9ccfe2), not yet measured end to end; the M2 latency tool (story 1a0079)
  confirms, tightens or revises it.
