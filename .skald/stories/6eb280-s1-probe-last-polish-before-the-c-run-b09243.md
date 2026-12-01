---
title: "S1 probe: last polish before the C run (b09243)"
status: "in_progress"
rank: 10
tags: ["epic:spikes", "hw:win-a", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-s1polish"
created_at: "2026-12-01T16:53:29Z"
updated_at: "2026-12-01T16:54:47Z"
---
## Requirements

Final pre-C-run polish from Gate 2 round 2 of PR #21 (b09243), `spikes/s1-wasapi-probe/`:

1. F2 (recommended before the C run): a side-stream failure (keepalive or tone thread dying mid-capture) goes to stderr only (capture.rs:231-235). Carry the error into `Loopback` and print it in that report section so the section never claims keepalive/tone ON over data captured without it.
2. F1: report.rs:355 prints `- test tone: ON (...)` even when the mix format is unsupported and nothing played; make it consistent with the NO TONE PLAYED header (also for `loopback --tone`).
3. F3: write the fade-out timeout and fade-tail warnings into the report, not only stderr.
4. F4 (RUN-ON-C.md): exact commands to create C:\s1 and copy the exe there and cd into it; open a new PowerShell after installing Git/rustup/Build Tools so PATH updates; list `skald` (pip install skald-kanban) as a prerequisite for the posting step; a command to confirm the checkout contains the PR #21 merge.
5. F5: resolve the step-4 wording (stop the music vs. music as an alternative).

## Acceptance

- [ ] Items 1–5 done; crate fmt/clippy -D warnings/tests clean; release build works; probe not run on A
- [ ] RUN-ON-C.md re-read cold end to end

## [claude] 2026-12-01 16:54 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).
