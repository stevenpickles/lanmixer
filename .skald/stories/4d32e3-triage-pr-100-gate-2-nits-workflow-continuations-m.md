---
title: "Triage: PR #100 Gate 2 nits (workflow continuations, mock timing assertion, lock wait, stall hook)"
status: "done"
rank: 50
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "claude"
created_at: "2026-12-06T23:34:58Z"
updated_at: "2026-12-07T01:27:28Z"
---
## Requirements

Non-blocking findings from the PR #100 (8e80f2, skeleton retry on a host stall) Gate 2, 2026-12-06, tightened at Gate 1 (Fable, 2026-12-06; decisions in the note). Line numbers are those of `dev` at d390e75, after fc1f21 changed the same workflow steps (the first skeleton step now expects 7 passed, its timeout is 12 min, the job's 40 min: keep all of that). Nothing needs C, a device or a human.

1. **Workflow line continuations.** Four `run:` lines lost their `\` continuations and are one long line padded with spaces (they still work, since bash sees one line):
   * `.github/workflows/ci.yml` 161 (`--skip two_clients_track_opposing_drift` and `--skip two_clients_retry_after_a_render_stall` on one line) and 180 (the whole render-stall command).
   * `.github/workflows/macos-nightly.yml` 82 and 101 (the same two).
   Restore the form of the drift step (`ci.yml` 169-171): one option group per line, each line but the last ending in ` \`, continuation lines indented 12 spaces. The commands must stay the same word for word: same flags, same order, same `2>&1 | tee <log>` and the same `grep -q` line after them. Change nothing else in the workflows (names, timeouts, the "7 passed" count, pinned action SHAs).
2. **Host-timing assertion in a default test.** `crates/lanmixer-audio/tests/mock.rs` `wav_sink_driver_records_its_delays_by_kind` (1267), line 1316: `assert!(d.wake.duration < SLOW_CALLBACK, ...)` fails if the runner stalls one driver sleep for 60 ms, and the test runs in the parallel debug `check` job. Remove the assertion and its comment (1315); the record is already printed (`eprintln!("{d:?}")`, 1310). Keep every other assertion: the `callback` and `output` ones (1311-1314) prove the kinds are kept apart, and they are lower bounds or orderings.
3. **Lock wait of the wall-clock driver: state that it is not recorded.** Decision: document, do not record. `wall_thread` (`crates/lanmixer-audio/src/mock/engine.rs` 749-786) takes `device.state` at 773 (and in `next_due`, 500-505); that wait, and a preemption between the due check (765) and the block's timestamp (776), is in none of `wake`, `callback` and `output`. On a running wall-clock stream nothing else holds that lock for long (`stop` joins the driver first, `delays()` reads atomics, and `set_tap` holds it for a pointer swap and does not apply to a WAV sink), so it is two windows of microseconds. Say so in:
   * the `DriverDelays` doc (engine.rs 45-60): one more bullet or sentence, "not recorded: the wait for the device lock and the time from the due check to the block's timestamp", with the reason and the consequence (a host stall that falls there is in no kind);
   * a comment at the lock in `wall_thread`;
   * the doc of `driver_text` and of `host_stall` in `crates/lanmixer/tests/common/mod.rs` (137-159): a stall in that window gives no evidence, so the attempt is not retried and fails (the conservative side). The printed line itself does not change;
   * SPEC §3.6 (the sentence at 533-537 about the driver's record): add that the wait for the device lock is not part of the record.
4. **`inject_wav_sink_stall` is test-only.** `crates/lanmixer-audio/src/mock.rs` 631-640: it is public in the module that backs the shipped `wav` backend, and tests in two crates call it, so it cannot be `cfg(test)`. Decision: keep it visible (SPEC §3.6 names it) and extend its doc: test only; nothing in the shipped code calls it; without a call the driver never stalls (one relaxed atomic load per block). Add the same "test only" sentence to `Device::inject_output_stall` (engine.rs 491-498). No `#[doc(hidden)]`, no cargo feature.

## Acceptance

- [x] `grep -nE '[^ ] {4,}--' .github/workflows/*.yml` prints nothing (it prints 4 lines on dev), and the two commands in each workflow use ` \` continuations like the drift step.
- [x] The workflow diff changes only whitespace and `\` in those four commands: `git diff dev -- .github/workflows | grep '^[-+]' | grep -v '^[-+][-+]' | sed 's/^[-+]//; s/\\$//' | tr -s ' \n' ' '` shows the removed and the added text as the same words in the same order (pasted in the closing note).
- [x] On the PR, CI `skeleton` is green on Windows and Ubuntu, and its three step logs still end in `7 passed`, `1 passed` (drift) and `1 passed` (render-stall retry).
- [x] macOS (not a PR check): the orchestrator runs `gh workflow run macos-nightly.yml --ref <branch>` after the push and records the result of the skeleton steps in the story; a failure unrelated to this change does not block the merge.
- [x] `wav_sink_driver_records_its_delays_by_kind` has no upper bound on any `DriverDelays` duration (`grep -n "wake.duration" crates/lanmixer-audio/tests/mock.rs` prints nothing) and still passes; its other assertions are unchanged.
- [x] The `DriverDelays` doc, the `wall_thread` comment, the `driver_text` and `host_stall` docs and SPEC §3.6 say that the device-lock wait is not recorded; no code path in `engine.rs` changes (`git diff dev -- crates/lanmixer-audio/src/mock/engine.rs` shows comment lines only).
- [x] `inject_wav_sink_stall` and `Device::inject_output_stall` are documented as test only; `grep -rn "inject_wav_sink_stall" crates/*/src` shows the definition and doc references only (no caller outside `tests/`).
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `cargo doc --workspace --no-deps` (no new warnings) pass on A.

## [fable] 2026-12-07 01:06 UTC · decision
Gate 1 (Fable): PASS, no split. Requirements and acceptance rewritten against dev at d390e75; model:sonnet kept (workflow whitespace, one assertion, comments). Status backlog -> ready. No C step and no human step.

Decisions:
D1. Item 1: the line references moved after fc1f21 and are now `ci.yml` 161 and 180, `macos-nightly.yml` 82 and 101 (four lines; `grep -nE '[^ ] {4,}--'` finds exactly these). fc1f21's values (7 passed, 12 min step, 40 min job) stay. macOS is not a PR check, so its proof is one manual `workflow_dispatch` run by the orchestrator, not a merge blocker.
D2. Item 2: only the `wake` upper bound goes. The other assertions cannot fail on a host stall of the kind seen on CI: they are lower bounds, or orderings that only a stall inside a microsecond-long callback or a file write longer than the injected 150 ms could break.
D3. Item 3: document as not recorded instead of recording. On a running wall-clock stream the device lock is uncontended (stop joins the driver before it locks, the record is read from atomics, set_tap is a pointer swap and never applies to a WAV sink), so the unrecorded time is two windows of microseconds. Recording it would need a fourth kind (a public struct change through the skeleton's evidence rule) or would blur `wake`, and a deterministic test of it needs a lower-bound timing test of its own. The consequence of the gap is conservative: a stall there gives no evidence, so the skeleton attempt fails instead of being retried.
D4. Item 4: a doc line, not `#[doc(hidden)]`: SPEC §3.6 names the function, and its doc already starts "Test fault injection"; the missing part is the statement that shipped code never calls it and what the idle cost is.

## [sonnet-worker] 2026-12-07 01:15 UTC · handoff
Handoff (sonnet-worker). Files: .github/workflows/ci.yml, macos-nightly.yml (4 commands restored to ` \` continuations, whitespace and backslash only: word-for-word comparison of removed vs added text, ignoring `\`, is identical, 52 words); crates/lanmixer-audio/tests/mock.rs (wake upper bound and its comment removed); crates/lanmixer-audio/src/mock/engine.rs (comments/docs only, verified: git diff shows no non-comment line); crates/lanmixer-audio/src/mock.rs (inject_wav_sink_stall doc); crates/lanmixer/tests/common/mod.rs (driver_text, host_stall docs); docs/SPEC.md 3.6. No tests added. Results: fmt, clippy -D warnings, doc -D warnings, cargo test --workspace all green (debug). `grep -nE '[^ ] {4,}--' .github/workflows/*.yml` prints nothing; `grep -n wake.duration tests/mock.rs` prints nothing; inject_wav_sink_stall in crates/*/src appears only as definition and doc references. Unmet by design: items 3 (CI) and 4 (macOS dispatch) are the orchestrator's. Note: my doc comment on DriverDelays avoids an intra-doc link to the pub(super) Device::delays.

## [fable] 2026-12-07 01:18 UTC · decision
Gate 2 (fresh Fable, PR #105, 2026-12-07): APPROVE on the diff, conditional on CI and the macOS dispatch (items 3 and 4). Checked: the four workflow commands differ only by whitespace and `\` (same flags, skips, tee targets; grep lines 7/1/1 untouched); every `engine.rs` addition is a comment; `wav_sink_driver_records_its_delays_by_kind` still fails if kinds are mixed or the injection is lost; the test-only docs and the "lock wait not recorded" statements match the code. Three non-blocking wording findings were applied by the orchestrator in the PR: `host_stall` doc now says the monitor can still supply evidence for a stall in the driver's unrecorded window; the `DriverDelays` list of unrecorded time adds the driver's own bookkeeping between blocks; the SPEC §3.6 sentence moved after the story reference.

## [claude] 2026-12-07 01:27 UTC · context
Items 3 and 4 (orchestrator, 2026-12-07): PR #105 CI green on Windows and Ubuntu; each skeleton job's three steps report `7 passed`, `1 passed`, `1 passed`. macOS nightly dispatch 47727918206 on this branch: both jobs ran the restored multi-line commands (the skeleton step ran 7 tests with the two skips, so the continuations work on macOS), but the run failed on three tests unrelated to this change (a 06af49 timing test, `client_rate_change_keeps_the_session` at 998.99 Hz, `two_clients_mix_to_the_wav` with host stalls). The macOS nightly has been red on dev since 2026-12-03 (b1a48d); details added there. Not a blocker per Gate 1.
