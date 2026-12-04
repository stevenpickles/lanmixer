---
title: "macOS nightly red: no-alloc failure in render_host tests"
status: "backlog"
rank: 240
tags: ["epic:m4-macos", "model:opus", "release:0.4.0"]
blocked_by: []
created_at: "2026-12-03T03:00:02Z"
updated_at: "2026-12-03T03:00:02Z"
---
## Requirements

The macOS nightly is red on dev. Run 47020955871 (schedule, 2026-12-03 02:35 UTC, sha ca81a52), job `check (macos-latest)`, step Test: `crates/lanmixer/tests/render_host.rs` tests `loss_service_and_reopen_at_44k1_keeps_the_pitch` and `virtual_callback_sets_ftz_daz_and_does_not_allocate` panic at line 277 with "allocation in no-alloc scope: 1 alloc, 0 realloc, 0 dealloc". Found by Fable at fcf759 Gate 1. Not root-caused: either a real allocation in the callback path on macOS/aarch64 (FTZ/DAZ path, story 995537 item 6) or a harness artefact. The `skeleton` job has never run on macOS dev.

Human decision (AskUserQuestion, 2026-12-02): track it, do not block 0.1.0 (Windows-verified; macOS is nightly only until M4).

## Acceptance

- [ ] Root cause found from a macOS run with a backtrace of the allocation
- [ ] Fixed, with the no-alloc tests green on macOS
- [ ] `macos-nightly.yml` green on dev, both `check` and `skeleton`
