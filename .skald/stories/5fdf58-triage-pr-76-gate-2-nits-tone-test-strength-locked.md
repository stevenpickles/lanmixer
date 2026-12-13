---
title: "Triage: PR #76 Gate 2 nits (tone test strength, locked flag, retry visibility)"
status: "done"
rank: 540
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-02T20:59:25Z"
updated_at: "2026-12-13T00:12:31Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #76 (0e1b25 (Harden server runtime tests (tone test under load, untested mutants))), Fable, as re-checked at Gate 1 on 2026-12-12 against dev 09f5733. The tone test was reworked since by e00bda, 326842, afbe54 and 7fd335. Item numbers are the original ones. Tests and one CONTRIBUTING sentence only.

Closed or moved:

* Items 1, 3 and 6 (underruns without a cause, one dropped frame outside the judged 3 s, the 500 ppm steady pitch bound) tighten timing-sensitive checks and need run data first: moved to cbbe99, backlog, not on 0.2.1.
* Item 2 (a `locked` flag in telemetry) adds a word to the render thread's publish: moved to f2ad66, backlog, not on 0.2.1.
* Item 4 (the L2 margin) was advice for a check that no longer exists in that form: the gap limit is `tone_gap_limit` with measured stalls since e00bda and 7fd335. Nothing to do.
* Item 8 (a doc line past 100 columns in the tone-test header): the header was rewritten; no `//` line of `server_runtime.rs` is over 100 columns today. Nothing to do.

To do:

5. **A `::warning` for the tone test's RETRY line under GitHub Actions.** `two_clients` in `crates/lanmixer/tests/skeleton.rs` already writes `::warning title=skeleton retry::{why}` when `GITHUB_ACTIONS` is set; `raw_socket_session_writes_the_tone_to_the_wav` in `crates/lanmixer/tests/server_runtime.rs` writes only its `RETRY` line.
   * Add to `crates/lanmixer/tests/common/mod.rs`: `pub fn retry_warning(title: &str, why: &str, github_actions: bool) -> Option<String>`, which returns `Some("::warning title={title}::{why}")` when `github_actions` is true and `None` otherwise.
   * `two_clients` uses it with the title `skeleton retry`; its output must stay byte-identical (the `RETRY {why}` line is not changed). Change only the lines of that `if std::env::var_os("GITHUB_ACTIONS")` block.
   * The tone test writes, after its existing `RETRY` line (unchanged), the warning with the title `server_runtime retry` and the same cause and evidence text as the `RETRY` line.
   * Unit test `retry_warning_only_under_github_actions` in `server_runtime.rs` (where the other `common` unit tests live): `retry_warning("t", "why", true) == Some("::warning title=t::why".to_owned())` and `retry_warning("t", "why", false) == None`. Mutant: the function ignores `github_actions` and always returns `Some`.
   * `CONTRIBUTING.md`, the sentence "A `RETRY` line or a `skeleton retry` warning outside the retry test means...": add one sentence that the tone test's retry shows as a `RETRY` line and a `server_runtime retry` warning.
7. **`one_pass_reads_at_most_the_read_cap`** (`crates/lanmixer/src/server/runtime/control.rs`, unit tests) reads two passes of pings and relies on the pongs they produce staying under the out-buffer cap (a full out-buffer closes the connection and the test would fail for the wrong reason). State the dependency in the test: before the passes, assert that the pongs of two passes fit, `2 * (READ_CAP_PER_TICK / ping.len() + 1) * pong_len <= OUT_BUFFER_CAP`, where `pong_len` is the encoded length of the `Pong` for that ping, with a message that names both constants. No mutant (a precondition, true today: 16400-byte passes against 65536).

Overlap: PR #166 changes `skeleton.rs` near `LIMIT_RETRY_TEST`, `Children` and `binaries_reach_a_streaming_summary`, and `server/runtime.rs` (not `runtime/control.rs`); the `two_clients` block is not near them. The other foundation batch (wt\triage-f2: 780da1, b81df8, 95a11c) may also edit `tests/common/mod.rs` and `server_runtime.rs`: add the helper at the end of `common/mod.rs` and the unit test at the end of the common unit tests' group, and expect a textual merge.

Mutant protocol (every item that names a mutant): apply the mutant as a temporary edit, run the named test, copy the failing assertion message into the handoff note, revert, and confirm `git diff` shows no trace of it. A mutant that the test does not fail is a finding: strengthen the test, do not drop the item.

This story is one of eight in one PR (branch `feature/triage-f1/foundation-nits-1`); the workspace checks are run once on the PR head and ticked here on that evidence.

## Acceptance

- [x] Item 5: `retry_warning` exists in `tests/common/mod.rs` and both tests use it; `retry_warning_only_under_github_actions` passes and fails with its mutant (message in the handoff); `grep -n "server_runtime retry" CONTRIBUTING.md crates/lanmixer/tests/server_runtime.rs` finds both places
- [x] Item 5: the skeleton warning text is unchanged (`::warning title=skeleton retry::{why}`), and `git diff dev -- crates/lanmixer/tests/skeleton.rs` touches only the `GITHUB_ACTIONS` block of `two_clients` and the `use common::{...}` list for this story
- [x] Item 7: the precondition assert is in `one_pass_reads_at_most_the_read_cap`, which passes; nothing outside `mod tests` of `runtime/control.rs` changed
- [x] On the PR head: `cargo fmt --all --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings`; `cargo test --workspace --locked` (debug) and `cargo test --workspace --locked --release`; `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`

## [fable] 2026-12-12 23:17 UTC · decision
Gate 1 (Fable, 2026-12-12, batch triage-f1, checked against dev 09f5733): APPROVE with the rewritten Requirements. Items 5 and 7 stay on 0.2.1 (test helper, one precondition assert, one CONTRIBUTING sentence). Size: small, about 40 lines.

1. Items 1, 3, 6 off the release: each tightens a check of a timing-sensitive CI test. Item 3 is real (a dropped frame is 0.0208 cycles against a whole-run clamp of 0.0209), item 1 is real (counted breaks need no cause), but neither bound has run data behind it. Filed together as cbbe99 (backlog, model:opus, no release tag) with a measure-first rule.
2. Item 2 off the release: a lock flag is a new word in the render thread's publish and a telemetry field (SPEC §5.12). Filed as f2ad66 (backlog, model:opus, no release tag).
3. Item 4 closed: the "L2" check it advised on was replaced by `tone_gap_limit` and the evidence rules (e00bda, 326842, 7fd335).
4. Item 5 valid: skeleton writes the `::warning`, the tone test does not. One helper in `tests/common/mod.rs`, used by both, with a unit test and mutant; the skeleton output stays byte-identical.
5. Item 7 valid and cheap: the dependency becomes an assert in the test (true today: two passes of 16400 bytes against a 65536-byte out-buffer).
6. Item 8 stale: no comment line of `server_runtime.rs` is over 100 columns (the three over-long lines there and in `skeleton.rs` are string literals and a chained expression that rustfmt leaves).
7. Overlap: `skeleton.rs` with PR #166 (other regions); `tests/common/mod.rs` and `server_runtime.rs` possibly with the triage-f2 batch (780da1, b81df8, 95a11c). Additions go at the end of their groups; expect a textual merge for whichever PR lands second.

## [sonnet-worker] 2026-12-12 23:37 UTC · handoff
Files: crates/lanmixer/tests/common/mod.rs (retry_warning appended at the end), crates/lanmixer/tests/skeleton.rs (only the GITHUB_ACTIONS block of two_clients and the use common list; output text unchanged: "::warning title=skeleton retry::{why}"), crates/lanmixer/tests/server_runtime.rs (the tone test writes "::warning title=server_runtime retry::<cause>; <evidence>" after its unchanged RETRY line; unit test retry_warning_only_under_github_actions appended at the end of the common unit tests' group, after monitor_mean_period_is_the_mean_sleep), CONTRIBUTING.md (one sentence), crates/lanmixer/src/server/runtime/control.rs (mod tests only: precondition assert in one_pass_reads_at_most_the_read_cap, plus the Pong import).
Results: retry_warning_only_under_github_actions passes; one_pass_reads_at_most_the_read_cap passes with the precondition (2 * (16400/ping_len + 1) * pong_len <= 65536); clippy -D warnings clean.
Mutant (retry_warning ignores github_actions, always Some): fails: "assertion left == right failed  left: Some("::warning title=t::why")  right: None". Reverted; common/mod.rs diff is the appended function only.
Unmet: nothing; workspace checks are ticked on the PR head. The tone-test warning under real GitHub Actions was not exercised (it prints only when GITHUB_ACTIONS is set and a retry happens).

## [orchestrator] 2026-12-13 00:12 UTC · review
Gate 2 (Fable, PR #168): round 1 CHANGES REQUIRED (4fa500: the natural parked-supersede mutant survived the property test), fixed in fb93ab3 (supersede assertion and count; 6 supersedes on the fixed seed); round 2 APPROVE. CI green on fb93ab3, all 10 checks.
