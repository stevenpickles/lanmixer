---
title: "Fuzz target follow-ups from PR #34 review (a7e546)"
status: "done"
rank: 140
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-fuzzfix"
released: "0.1.0"
created_at: "2026-12-01T18:27:36Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Follow-ups from the Gate 2 review of PR #34 (fuzz targets, a7e546):

1. `fuzz/fuzz_targets/control_payload.rs:15`: return early when `data.len() > MAX_PAYLOAD` (inputs > 4096 B can decode then hit PayloadTooLarge in the catch-all panic — false crash under manual `-max_len`).
2. `control_frames.rs:59`: allow chunk size 0 (empty feeds mid-frame); in `feed` (L23) assert the input slice is empty on `Ok(None)`.
3. CONTRIBUTING Fuzzing commands: add `MSYS_NO_PATHCONV=1` (Git Bash on Windows) or a PowerShell form; pin the Docker image and cargo-fuzz version to match CI.
4. Align `fuzz.yml`'s pinned nightly with the documented toolchain (or note the difference).
5. Run each target 600 s again on current code (post seed change and #29/#31/#37 codec changes) and record the libFuzzer summaries.
6. `crates/lanmixer-protocol/tests/fuzz_seeds.rs:298`: regenerate only when `LANMIXER_REGEN_FUZZ_SEEDS == "1"`.
7. Optional: run `cargo fmt --check`/clippy for `fuzz/` in fuzz.yml; use `--locked` for `cargo fuzz run` where supported.

## Acceptance

- [x] Items 1–6 done (7 optional); fuzz smoke CI green

## [claude] 2026-12-01 18:41 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).

## [sonnet-fuzzfix] 2026-12-01 18:54 UTC · handoff
Items 1-6 done, item 7 partly: fuzz.yml now runs `cargo fmt --check` and `cargo clippy --locked -D warnings` for fuzz/ (udp_decode matrix leg only). `--locked` for `cargo fuzz run` skipped: cargo-fuzz 0.13.2 has no such flag. Draft PR #42.
1 control_payload returns early above MAX_PAYLOAD (imported from the crate). 2 control_frames chunk size now b%65 (0 = empty feed); an all-zero size list falls back to one-shot to avoid a non-advancing loop; feed asserts input drained on Ok(None). 3 CONTRIBUTING Docker recipe: image pinned by digest, nightly-2026-11-30 installed explicitly, cargo-fuzz 0.13.2, PowerShell / MSYS_NO_PATHCONV / pwd -W notes. 4 fuzz.yml and CONTRIBUTING now use the same nightly and cargo-fuzz version (cross-referenced). 6 seed regen only when LANMIXER_REGEN_FUZZ_SEEDS == "1".
Item 5: origin/dev was already merged (branch up to date with dev at the time). Ran 3 targets in parallel, 600 s each, Docker rustlang/rust:nightly@sha256:270d50d8..., rustc 1.102.0-nightly (2be539647 2026-11-29) = nightly-2026-11-30, cargo-fuzz 0.13.2, no crashes, no artifacts:
- udp_decode:      #117697178 DONE cov: 136 ft: 210 corp: 26/5250b lim: 4096 exec/s: 195835 rss: 495Mb | Done 117697178 runs in 601 second(s)
- control_frames:  #8033684 DONE cov: 1699 ft: 3966 corp: 1216/156Kb lim: 4096 exec/s: 13367 rss: 435Mb | Done 8033684 runs in 601 second(s)
- control_payload: #7725254 DONE cov: 2054 ft: 5719 corp: 1934/230Kb lim: 4096 exec/s: 12811 rss: 459Mb | Done 7725254 runs in 603 second(s)
Local root checks (fmt, clippy -D warnings, test incl. seed sync, doc -D warnings; --locked) pass. Note: on Git Bash the mount needed $(pwd -W) because the worktree is under a temp path.

## [sonnet-fuzzfix] 2026-12-01 19:12 UTC · handoff
Gate 2 rework. Merged origin/dev (464a104 from PR #40 confirmed an ancestor of HEAD via merge-base --is-ancestor) and reran control_frames and control_payload for 600 s each (udp_decode evidence from the earlier handoff stands; its decoder is unchanged). Same Docker recipe as CONTRIBUTING (image digest 270d50d8..., nightly-2026-11-30 rustc 1.102.0-nightly (2be539647 2026-11-29), cargo-fuzz 0.13.2), run in parallel on HEAD c17d4c7; no crashes, fuzz/artifacts empty. Full stdout/stderr tee'd to log files with START/END wall-clock lines (-0500):
- control_frames: START 2026-12-01 14:02:07, END 14:12:09. #5492187 DONE cov: 1714 ft: 4226 corp: 1000/135Kb lim: 4096 exec/s: 9138 rss: 446Mb | Done 5492187 runs in 601 second(s). Log: C:\Users\Steven\AppData\Local\Temp\claude\9101e44ae487e235\59252222-3920-4241-ab8c-01b44b5ad8f5\scratchpad\fuzzlogs\control_frames.log
- control_payload: START 2026-12-01 14:02:07, END 14:12:15. #7596686 DONE cov: 2075 ft: 5942 corp: 1871/236Kb lim: 4096 exec/s: 12515 rss: 436Mb | Done 7596686 runs in 607 second(s). Log: C:\Users\Steven\AppData\Local\Temp\claude\9101e44ae487e235\59252222-3920-4241-ab8c-01b44b5ad8f5\scratchpad\fuzzlogs\control_payload.log
(Both started after the cargo fuzz build, so the 600 s is fuzz time only. The earlier-handoff runs on the pre-#40 decoder are superseded.)
N1-N3 fixed (CONTRIBUTING wording and multi-line recipe; fmt/clippy of fuzz/ now a separate lint job). Acceptance item unticked until CI on the final push is green.

## [sonnet-fuzzfix] 2026-12-01 19:14 UTC
CI green on 632c545 incl. macOS, lint and 3 smoke jobs; acceptance ticked.

## [fable] 2026-12-01 19:23 UTC · decision
Gate 2 round 2 (Fable): APPROVE. Fuzz evidence tied to post-#40 code via libFuzzer counter counts (5393/6068 match CI on head); no protocol/fuzz changes after c17d4c7; fuzz.yml lint job correct; CI green on all jobs. Non-blocking nits filed as a triage story.
