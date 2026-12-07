---
title: "macOS nightly red: no-alloc failure in render_host tests"
status: "backlog"
rank: 240
tags: ["epic:m4-macos", "model:opus", "release:0.4.0"]
blocked_by: []
created_at: "2026-12-03T03:00:02Z"
updated_at: "2026-12-07T03:48:33Z"
---
## Requirements

The macOS nightly is red on dev. Run 47020955871 (schedule, 2026-12-03 02:35 UTC, sha ca81a52), job `check (macos-latest)`, step Test: `crates/lanmixer/tests/render_host.rs` tests `loss_service_and_reopen_at_44k1_keeps_the_pitch` and `virtual_callback_sets_ftz_daz_and_does_not_allocate` panic at line 277 with "allocation in no-alloc scope: 1 alloc, 0 realloc, 0 dealloc". Found by Fable at fcf759 Gate 1. Not root-caused: either a real allocation in the callback path on macOS/aarch64 (FTZ/DAZ path, story 995537 item 6) or a harness artefact. The `skeleton` job has never run on macOS dev.

Human decision (AskUserQuestion, 2026-12-02): track it, do not block 0.1.0 (Windows-verified; macOS is nightly only until M4).

## Acceptance

- [ ] Root cause found from a macOS run with a backtrace of the allocation
- [ ] Fixed, with the no-alloc tests green on macOS
- [ ] `macos-nightly.yml` green on dev, both `check` and `skeleton`

## [claude] 2026-12-07 01:27 UTC · context
2026-12-07, macOS nightly dispatch 47727918206 on feature/4d32e3/pr100-nits (dev + whitespace/comment changes only), new macOS failures beyond the render_host no-alloc ones (the `check` log stopped at the first failing binary, so whether the no-alloc tests still fail was not visible):
- `check`: `server::runtime::tests::a_pending_reopen_does_not_pause_the_service_loop` (06af49) panicked at `runtime.rs:1494`, "... service passes in 466.14 ms" (a host-timing bound on the macOS runner).
- `skeleton`: `client_rate_change_keeps_the_session` (fc1f21) panicked at `skeleton.rs:1364`: tone 998.99 Hz against 997 ±1 Hz, with `wrong_epoch` +11 and the client's `dropped_frames` 960. Passed 10/10 on A and on Windows/Ubuntu CI; investigate whether the mock capture's re-init on macOS skips or repeats audio.
- `skeleton`: `two_clients_mix_to_the_wav` "gate missed twice": both attempts had host-stall evidence (WAV driver sleep overrun 85.8 ms, 2 ms monitor overrun 85.6 ms, a 26.1 ms write); the macOS runner stalls more than the Windows/Ubuntu ones (relevant to e00bda and a00397).
Add these to this story's acceptance at its Gate 1 (macOS is nightly-only until M4; 0.4.0).

## [claude] 2026-12-07 02:25 UTC · context
From the 80a844 Gate 1 (2026-12-07): the macOS nightly's 998.99 Hz in `client_rate_change_keeps_the_session` is the same test-design defect as the 995.006 Hz CI failures (a legitimate ±2000 ppm slew inside the pitch window); 80a844 fixes the test. The `wrong_epoch` +11 and client `dropped_frames` 960 in that macOS run are not explained by it and stay open here.

## [claude] 2026-12-07 03:48 UTC · context
2026-12-07, macOS nightly dispatch 47742699748 on dev f4e93d3 (after a00397 and 80a844).
- **`check` job:** the lanmixer lib passed (182). `render_host.rs` still fails `loss_service_and_reopen_at_44k1_keeps_the_pitch` (line 279) and `virtual_callback_sets_ftz_daz_and_does_not_allocate` (line 322), which is this story's original no-alloc failure. `a_pending_reopen_does_not_pause_the_service_loop` passed this time.
- **`skeleton` job:** `client_rate_change_keeps_the_session` passed (997.273 Hz; 80a844 fixed the pitch window). `two_clients_mix_to_the_wav` missed the gate twice. Both attempts had host-stall evidence (WAV driver sleep and 2 ms monitor overran by about 150 ms at 54.5 s), so the macOS runner stalls badly enough that two attempts are not enough. That is relevant to e00bda / ca92a3.
