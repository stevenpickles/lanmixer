---
title: "Triage: S1 probe fixes before the C run (f69926)"
status: "done"
rank: 70
tags: ["epic:spikes", "hw:win-a", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-s1fix"
released: "0.1.0"
created_at: "2026-12-01T16:23:21Z"
updated_at: "2026-12-04T15:04:21Z"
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

- [x] Items 1–5 done; crate fmt/clippy -D warnings/tests clean; release build works
- [x] RUN-ON-C.md re-read end to end for a human running it cold

## [claude] 2026-12-01 16:23 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).

## [sonnet-s1fix] 2026-12-01 16:28 UTC · handoff
Items 1-5 done in spikes/s1-wasapi-probe. Probe binary NOT run (Computer A rule); only fmt/clippy -D warnings/test/release build, all clean.
1. ToneState::new takes the sample kind and returns None for Unsupported, so --tone cannot hang on an unsupported mix format.
2. After the loop, a tone run writes one SILENT buffer and sleeps one buffer duration before Stop() (render.rs), so the fade tail plays out.
3. CSV write failures in render_section/loopback_section are logged and noted in the report ("NOT WRITTEN"); volume_phase no longer propagates loopback_section errors, so the .md is always written.
4. RUN-ON-C.md: build-from-source primary (git rev-parse HEAD recorded), prebuilt exe is fallback with Get-FileHash SHA-256; $env: syntax; pwsh-only piping or paste by hand; header names the probe commit; volume phase uses --tone by default; skim-for-names step before pasting.
5. Console-close caveat documented in RUN-ON-C.md and a comment in win.rs; ppm now shown as "≈ +N ±1" (report.rs).
Cold re-read of RUN-ON-C.md done; fixed step ordering/wording. Note step 3 (playing run) still needs real music.

## [sonnet-s1fix] 2026-12-01 16:49 UTC · handoff
Gate 2 follow-up done (B1, N1-N9). RUN-ON-C.md: build from dev at/after PR #21 with exact clone/switch/pull/log commands; exe path; probe vs build prerequisites (Git, rustup, VS Build Tools, crates.io); 10 min excludes build; stop music before volume step; skald runs from the checkout with explicit C:\s1 paths and a stale-report warning. Code: 1 s wall-clock cap on tone fade-out; fade tail and side-stream finish are best-effort (log only); report states no tone played on unsupported formats; non-CSV render/loopback section errors now written to the report. fmt/clippy/test/release build clean; probe not run.

## [fable] 2026-12-01 16:53 UTC · decision
Gate 2 round 2 (Fable): APPROVE. B1 and N1-N9 resolved; safety rules re-verified; CI green on 7b49d1a. Final polish (F1-F5, incl. surfacing side-stream failures in the report) filed as 6eb280, which blocks the human C run 9ccfe2.
