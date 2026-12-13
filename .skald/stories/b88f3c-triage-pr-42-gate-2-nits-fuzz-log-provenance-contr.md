---
title: "Triage: PR #42 Gate 2 nits (fuzz log provenance, CONTRIBUTING wording)"
status: "done"
rank: 620
tags: ["epic:m0-project", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-01T19:23:39Z"
updated_at: "2026-12-13T14:46:11Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #42 (6d6e8b, fuzz follow-ups), re-checked at Gate 1 on 2026-12-12 against `dev` 8277d17. All five still apply. Part of the batch PR on `feature/triage-m0/project-nits`.

`CONTRIBUTING.md`, section "## Fuzzing" (lines 281-336):

1. **Self-identifying logs.** The recipe (code block, lines 300-310) has no "START line" any more, so add two lines just before the `cargo fuzz run` line: `git rev-parse HEAD` (run on the host: git inside the container can refuse the bind-mounted `/work` as unsafe) and `docker exec lanmixer-fuzz rustc -V`. Add one sentence after the block: keep these two lines with the log when a fuzz run is cited as evidence.
2. **Rewrap line 327** ("with the variable unset (only the exact value `1` regenerates) the same test fails if a committed seed is stale.") to 79 columns.
3. **Workflow triggers, lines 329-330.** Say what `.github/workflows/fuzz.yml:6-18` does: it runs on pull requests into `dev` and `main` and on pushes to `dev`, when `crates/lanmixer-protocol/**`, `fuzz/**` or `.github/workflows/fuzz.yml` changes.
4. **One-line `sh -c`.** Lines 307-308 become one line: `docker exec lanmixer-fuzz sh -c 'mkdir -p fuzz/corpus/udp_decode && cargo fuzz run udp_decode fuzz/corpus/udp_decode fuzz/seeds/udp_decode -- -max_total_time=600'`, so a CRLF paste into PowerShell cannot split the quoted string. The paragraph at 312-316 stays true (the `docker run` lines still use `\`).

`fuzz/fuzz_targets/control_frames.rs`, header comment (lines 1-4):

5. Say that a size list whose bytes are all 0 modulo 65 feeds the stream in one piece (code at lines 58-63), in addition to "0 feeds an empty slice". Comment only; no code change.

No SPEC change.

## Acceptance

- [x] The recipe prints `git rev-parse HEAD` and `rustc -V` before the fuzz run, and the text says to keep them with cited logs
- [x] No line of the "## Fuzzing" prose is longer than 79 columns (the code block is exempt)
- [x] The workflow paragraph names pushes to `dev` and the `.github/workflows/fuzz.yml` path, matching `fuzz.yml:6-18`
- [x] The `sh -c '...'` command is on one line
- [x] The recipe as printed runs on A from PowerShell (`${PWD}`, backticks) with `-max_total_time=60`: the handoff quotes the commit hash, the `rustc -V` line (`nightly-2026-11-30`'s compiler) and libFuzzer's final `Done ... runs` line, and the container is removed afterwards. If Docker Desktop is not running on A, say so in the handoff instead of starting it
- [x] `control_frames.rs` header mentions the all-zero case; `git diff fuzz/` shows comment lines only; `cargo fmt --manifest-path fuzz/Cargo.toml --check` passes
- [x] The `Fuzz` workflow (lint and the three 60 s targets) is green on the PR, and `ci-ok` is green

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Moves to 0.2.0.

## [fable] 2026-12-12 21:29 UTC · decision
Gate 1 (Fable, 2026-12-12, dev 8277d17): PASS, stays on 0.2.1. CONTRIBUTING wording and one comment in an unshipped fuzz target.

- All five items still apply (CONTRIBUTING.md:300-310, 327, 329-330; control_frames.rs:1-4).
- Item 1 referred to a "START line" that the recipe no longer has; it becomes two commands before the fuzz run. `git rev-parse HEAD` runs on the host because git in the container can reject the bind mount (different owner).
- Fuzz crate clippy needs the Linux nightly, so it is checked by the `Fuzz` workflow, which this PR triggers by touching `fuzz/**`; only `cargo fmt --check` is asked for locally.
- Added one agent-run check on A: paste the recipe into PowerShell for 60 s, because items 1 and 4 change what is pasted. It creates and removes one container (`lanmixer-fuzz`) and writes only to the gitignored `fuzz/corpus/`.

## [sonnet-worker] 2026-12-12 21:39 UTC · handoff
Changed CONTRIBUTING.md Fuzzing (git rev-parse HEAD and rustc -V lines plus keep-with-log sentence, one-line sh -c, rewrapped seed sentence, fuzz.yml trigger paragraph) and fuzz/fuzz_targets/control_frames.rs (comment only). fuzz fmt --check passes. Prose has one line over 79 columns: the pre-existing inline-code LANMIXER_REGEN_FUZZ_SEEDS command, which cannot be wrapped. Unmet: item 5 (PowerShell recipe run with -max_total_time=60): Docker Desktop is not running on A (docker info: daemon pipe missing), not started, so no hash/rustc/Done line to quote. Fuzz workflow and ci-ok are post-PR.

## [orchestrator] 2026-12-12 22:01 UTC · review
Gate 2 (Fable, PR #162): APPROVE. The dispatched runs (human-approved): macOS nightly 49030718154 has the jobs `macos-nightly (check)` and `macos-nightly (skeleton)` (the run is red, b1a48d); release dry run 49030720832 has `notices` green, including "Normalize line endings" and "Check notices". The dry run is red only through `ci / deny` on the yanked serde 1.0.229 (not this PR; a separate 0.2.1 story). `ci-ok` and Fuzz are green on the PR. b88f3c stays in review: the 60 s Docker recipe run on A is still to do (Docker Desktop was not running). Gate 2 judged it deferrable; run it when Docker is next up, or the human waives it.

## [sonnet-worker] 2026-12-13 14:45 UTC · handoff
Item 5 done on A from PowerShell, recipe as printed (${PWD}, backticks), only -max_total_time=60. Docker 29.10.1. All lines pasted and ran as printed; no deviations.
git rev-parse HEAD: af80256fc609946cf78fd882b35418b474c08ac2
rustc -V: rustc 1.102.0-nightly (2be539647 2026-11-29)
libFuzzer: Done 16337971 runs in 61 second(s)
Container lanmixer-fuzz removed (docker rm -f; docker ps -a empty). No images or volumes touched.

## [orchestrator] 2026-12-13 14:45 UTC · review
Orchestrator, 2026-12-13: the last acceptance item (the 60 s PowerShell recipe run on A, Docker Desktop started by the human) is met per the handoff note: HEAD af80256, rustc 1.102.0-nightly (2be539647 2026-11-29), `Done 16337971 runs in 61 second(s)`, every line ran as printed, container removed. With PR #162's Gate 2 APPROVE, all items are met; moved to done.
