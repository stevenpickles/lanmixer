---
title: "README status for 0.1.0"
status: "done"
rank: 480
tags: ["epic:m0-project", "model:sonnet", "release:0.1.0"]
blocked_by: ["29fca1"]
assignee: "claude"
released: "0.1.0"
created_at: "2026-12-03T14:12:36Z"
updated_at: "2026-12-04T15:04:22Z"
---
## Requirements

`README.md` still says "There is no code and there are no binaries yet" and that the SPEC "lands with story d28b0b". Update it to describe the 0.1.0 state: a foundation release (tag only, no binaries) with the full pipeline over the network to a WAV sink and mock test sources, no real audio devices yet (0.2.0 Windows, 0.3.0 Linux, 0.4.0 macOS, 1.0 discovery and UI). Keep the latency sentence consistent with what 29fca1 folds in from the S1 runs.

Human decision (AskUserQuestion, 2026-12-03): a separate 0.1.0 story, not part of the 839bba SPEC sweep. Do it after 29fca1 so the latency sentence is right; the orchestrator drafts the claims for the human's review.

## Acceptance

- [x] README status section matches the 0.1.0 feature set and roadmap; no claim beyond what is implemented and tested
- [x] The latency sentence matches SPEC after 29fca1
- [x] Human reviewed the wording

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

## [claude] 2026-12-04 14:47 UTC · decision
Human decision made directly in the orchestrator session (2026-12-04): the human reviewed the orchestrator's README draft and replied "Approved". The latency sentence is the one 29fca1 filed on this story (≤ 40 ms, a computed design bound; the M2 latency tool confirms, tightens or revises it). The "macOS packaging pending spike S2" note stays because S2 has not run.

## [claude] 2026-12-04 14:49 UTC · decision
Gate 2 (Fable, PR #84): APPROVE WITH NITS; every README claim checked against the code, tests, workflows and stories. Nit 1 applied in the Done commit (Fable's exact text): macOS nightly "does not pass yet" (tracked by b1a48d, release 0.4.0), so the sentence cannot be read as macOS passing. Nits 2-5 need no change (4 is resolved by the release/v0.1.0 version bump).
