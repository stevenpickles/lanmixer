---
title: "Triage: S1 probe fixes before the C run (f69926)"
status: "in_progress"
rank: 10
tags: ["epic:spikes", "hw:win-a", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-s1fix"
created_at: "2026-12-01T16:23:21Z"
updated_at: "2026-12-01T16:23:50Z"
---
## Requirements

Fixes from the Gate 2 review of PR #17 (S1 probe, story f69926) that must land before the human runs the probe on Computer C (9ccfe2). Refs are `spikes/s1-wasapi-probe/` at the PR head.

1. `--tone` can hang (render.rs:150–155, 166–173): with an unsupported mix format `fill` never runs, `done()` never becomes true and the stop loop spins forever (ignores Ctrl+C, never joins). Return `None` from `ToneState::new` for unsupported kinds, or break.
2. Fade-out cut short (render.rs:152–153, 201): write one buffer of silence after `done()` before `Stop()` so the queued tail is not discarded as a step.
3. A CSV write error in the volume phase loses the whole report (main.rs:309, 449–456): log and continue so the `.md` is still written.
4. RUN-ON-C.md:
   - make rebuilding from source the primary route (the prebuilt exe lived in a temp worktree), and record the SHA-256 of any copied exe;
   - PowerShell env syntax `$env:CARGO_BUILD_BUILD_DIR='C:\s1b'` (line 56);
   - pasting: use `pwsh` or paste by hand (Windows PowerShell 5.1 mangles non-ASCII when piping) (line 152);
   - header "lanmixer commit" field names the probe commit;
   - recommend `--tone` over music for the volume phase;
   - tell the human to skim the report for names (device names like "X's AirPods", profile folder) before pasting.
5. Minor: closing the console window skips Drop guards (win.rs:59) — document; report the ppm figure as "≈ +8 ppm ±1" precision (report.rs:212, 231).

## Acceptance

- [ ] Items 1–5 done; crate fmt/clippy -D warnings/tests clean; release build works
- [ ] RUN-ON-C.md re-read end to end for a human running it cold

## [claude] 2026-12-01 16:23 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).
