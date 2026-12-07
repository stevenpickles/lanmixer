---
title: "Skeleton retry: WAV driver evidence from the render-gap bound (100 ms), not 20 ms (merged into 326842)"
status: "done"
rank: 120
tags: ["epic:m1-foundation", "model:sonnet"]
blocked_by: ["e00bda"]
created_at: "2026-12-07T03:37:03Z"
updated_at: "2026-12-07T05:32:22Z"
---
## Requirements

Split from e00bda at its Gate 1 (Fable, 2026-12-06); it is 8e80f2 Gate 2
finding 4.

`common::host_stall` (`crates/lanmixer/tests/common/mod.rs`) allows the
single retry of a missed gate when the WAV driver thread overran one of
its own sleeps by `STALL` (20 ms) or spent 20 ms in one file write. Two
facts make 20 ms too small for the driver kind:

* Under disk load on A, 5 of 40 attempts had a file write of 20 ms or
  more and none of them missed its gate (8e80f2, acceptance 7).
* Since a00397 the server is specified to be unaffected by a render
  interval below `RENDER_GAP` (100 ms, SPEC §5.6.2: "Without a render gap
  nothing changes"), and a single 2 s stall is recovered from in 17 to
  18 s. A driver delay under 100 ms does not explain a missed gate.

So such a delay buys a retry that the host did not cause. The monitor
kind (a host-wide stall, which also hits the clients and senders) and the
sender kind (e00bda) stay at 20 ms.

### Change (tests only)

1. First show the premise with the existing injection
   (`inject_wav_sink_stall`, `Stalls` in `skeleton.rs`): a temporary,
   uncommitted variant of `two_clients_mix_to_the_wav` with the WAV
   driver stalled for 90 ms every 10 s from 15 s after both slots stream.
   Release, on A, 5 runs. The premise holds if all 5 open the gate within
   40 s with every check passing and no `RETRY` line.
2. If it holds: `host_stall` takes driver evidence (sleep overrun or file
   write) only from a new constant `DRIVER_STALL` = 100 ms, with a doc
   comment that ties it to `RENDER_GAP`. The monitor and sender kinds
   keep `STALL`. Update `host_stall_evidence_is_never_the_render_callback`
   for the new edges (99 ms no, 100 ms yes) and the doc comments that say
   "of `STALL`" for the driver. `two_clients_retry_after_a_render_stall`
   (2 s stalls) must still retry.
3. If it does not hold: change nothing, record the runs, and file a clock
   story with the numbers (a render delay below the gap bound costs the
   gate).

Files: `crates/lanmixer/tests/common/mod.rs`,
`crates/lanmixer/tests/skeleton.rs`, `crates/lanmixer/tests/server_runtime.rs`
(doc text and the sender test only if affected), `CONTRIBUTING.md` and
SPEC §3.6 only where they state the 20 ms for the driver. No change under
`crates/*/src`.

## Acceptance

- [ ] Premise runs on A (release, 5 runs, 90 ms driver stall every 10 s): a note gives the gate time, the driver record and the retry lines of each run, and says whether the premise holds
- [ ] If it holds: `DRIVER_STALL` = 100 ms applies to the driver's sleep overrun and file write only; the unit test covers 99 ms (no evidence) and 100 ms (evidence) for both, and 20 ms for the monitor is unchanged
- [ ] If it holds: `two_clients_retry_after_a_render_stall` passes 3 of 3 on A with exactly one `RETRY` line naming a WAV driver file write; `two_clients_mix_to_the_wav` and `two_clients_track_opposing_drift` pass 10 of 10 unloaded
- [ ] If it does not hold: no code change; a clock story is filed with the runs
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` pass; the `skeleton` CI job passes with its test counts unchanged

## [fable] 2026-12-07 05:32 UTC · decision
Gate 1 of 326842 (Fable, 2026-12-07): closed as merged into 326842 (Tests: busy-host evidence rules). Nothing was implemented under this id. The premise run (90 ms driver stall every 10 s, 5 release runs on A), `DRIVER_STALL` = 100 ms and the acceptance runs of this story are now sections C and "Measurement" and acceptance items 1, 7, 8 and 11 of 326842, where the sender bound and the gate-never-opens check at the 90 s deadline are decided together with it. Commits carry `Skald-Story: 326842`.
