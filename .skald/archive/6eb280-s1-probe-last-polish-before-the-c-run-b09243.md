---
title: "S1 probe: last polish before the C run (b09243)"
status: "done"
rank: 80
tags: ["epic:spikes", "hw:win-a", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-s1polish"
released: "0.1.0"
created_at: "2026-12-01T16:53:29Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Final pre-C-run polish from Gate 2 round 2 of PR #21 (b09243), `spikes/s1-wasapi-probe/`:

1. F2 (recommended before the C run): a side-stream failure (keepalive or tone thread dying mid-capture) goes to stderr only (capture.rs:231-235). Carry the error into `Loopback` and print it in that report section so the section never claims keepalive/tone ON over data captured without it.
2. F1: report.rs:355 prints `- test tone: ON (...)` even when the mix format is unsupported and nothing played; make it consistent with the NO TONE PLAYED header (also for `loopback --tone`).
3. F3: write the fade-out timeout and fade-tail warnings into the report, not only stderr.
4. F4 (RUN-ON-C.md): exact commands to create C:\s1 and copy the exe there and cd into it; open a new PowerShell after installing Git/rustup/Build Tools so PATH updates; list `skald` (pip install skald-kanban) as a prerequisite for the posting step; a command to confirm the checkout contains the PR #21 merge.
5. F5: resolve the step-4 wording (stop the music vs. music as an alternative).

## Acceptance

- [x] Items 1–5 done; crate fmt/clippy -D warnings/tests clean; release build works; probe not run on A
- [x] RUN-ON-C.md re-read cold end to end

## [claude] 2026-12-01 16:54 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).

## [sonnet-s1polish] 2026-12-01 16:58 UTC · handoff
Items 1-5 done in spikes/s1-wasapi-probe. (1) capture::Loopback.side_issues carries keepalive/tone thread failures and warnings; loopback_section prints a WARNING list under the keepalive/tone lines. (2) tone line prints 'NO TONE PLAYED (mix format not writable)' when the tone stream's format is Unsupported (also loopback --tone). (3) render::run now returns warnings (fade-out timeout, fade tail) which flow into side_issues and the report. (4) RUN-ON-C.md: new PowerShell after installs, skald prerequisite, C:\s1 create/copy/cd commands, 'git merge-base --is-ancestor 8e57168 HEAD' check of the PR #21 merge. (5) step 4 now says stop music and use --tone; music only if the probe reports NO TONE PLAYED. fmt, clippy -D warnings, tests (5), release build all clean (CARGO_BUILD_BUILD_DIR short path). RUN-ON-C.md re-read cold. Probe binary NOT run. Not pushed.

## [sonnet-s1polish] 2026-12-01 17:05 UTC
Gate 2 fix: PR #21 check now uses git merge-base ...; if ($LASTEXITCODE -eq 0); added pwsh 7 prerequisite; moved LNK1104/CARGO_BUILD_BUILD_DIR fallback before the copy step; no other output-tested commands found. fmt/clippy/test/release build clean; probe not run.

## [fable] 2026-12-01 17:06 UTC · decision
Gate 2 round 2 (Fable): APPROVE. Ancestry check fixed (tests $LASTEXITCODE; orchestrator verified OK on dev / STOP on old commit), pwsh listed, LNK1104 fallback moved. Minor doc nits accepted: pasting the whole block still builds after a STOP (prose says not to use it); prebuilt-exe fallback doesn't say to cd to C:\s1.
