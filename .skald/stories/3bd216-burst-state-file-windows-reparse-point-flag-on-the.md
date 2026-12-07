---
title: "Burst state file: Windows reparse-point flag on the tmp open; keep short toml diagnostics"
status: "done"
rank: 70
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1", "security", "triage"]
blocked_by: []
assignee: "claude"
created_at: "2026-12-07T01:29:22Z"
updated_at: "2026-12-07T02:21:29Z"
---
## Requirements

From the PR #107 (2d474c, state-file hardening) Gate 2, 2026-12-07.
Rewritten at Gate 1 (Fable, 2026-12-07) against `dev` at d390e75.

### 1. Windows: the temporary file's open must not follow a symbolic link

`open_tmp` in `crates/lanmixer/src/server/burst_state.rs` opens
`burst-memory.toml.tmp` with `create_new` (`CREATE_NEW`). `save` removes
the name first, but a file symbolic link put back between the
`remove_file` and the open is, as far as the Windows documentation goes,
followed: `CreateFileW` resolves the link, finds no target, creates the
target and the state text is written there; the rename then moves the
link over the state file. This is unverified (Gate 2 said "probably").
Impact is low: it needs write access to the state directory, the
symbolic-link privilege or Developer Mode, a window of microseconds, and
it only creates a new file with the state text.

* Under `cfg(windows)`, add
  `std::os::windows::fs::OpenOptionsExt::custom_flags(0x0020_0000)`
  (`FILE_FLAG_OPEN_REPARSE_POINT`, as a named constant) to the options in
  `open_tmp`. No `unsafe`, no new crate, no change on Unix.
* Test at the level of `open_tmp`, not `save`: `save` removes the link
  first, so a test through `save` passes with or without the flag. New
  `#[cfg(windows)]` test `open_tmp_does_not_follow_a_file_symlink` in
  the module's tests:
  1. plant a dangling file symlink at the tmp name
     (`std::os::windows::fs::symlink_file`), call `open_tmp`: it fails
     with `AlreadyExists`, the target does not exist afterwards, and the
     link is still a link;
  2. **control**, in the same test: a second dangling file symlink
     opened with plain `OpenOptions::new().write(true).create_new(true)`
     (no flag). Assert what Windows really does. Expected: the open
     succeeds and the target now exists, which shows that the flag is
     what protects. If instead the plain open also fails without
     creating the target, keep the flag (it costs nothing), make the
     control assert that behaviour, and say in the comment and in SPEC
     that `CREATE_NEW` alone was measured to be enough.
* **A skip must not count as a pass.** Creating a file symlink needs a
  privilege that A's user does not have (checked at Gate 1: `mklink`
  answers "You do not have sufficient privilege"); GitHub's
  `windows-latest` runners run elevated and have it.
  * When `symlink_file` fails with OS error 1314
    (`ERROR_PRIVILEGE_NOT_HELD`): if the environment variable
    `GITHUB_ACTIONS` is set, the test **panics** ("the symlink privilege
    is missing on CI; this test must run here"); otherwise it writes
    `SKIPPED open_tmp_does_not_follow_a_file_symlink: no symlink
    privilege (OS error 1314)` to stderr and returns. Any other error
    from `symlink_file` panics everywhere.
  * `ci.yml`, job `check`, a step that runs only on `windows-latest`
    after "Test": `cargo test --locked -p lanmixer --lib -- --exact
    server::burst_state::tests::open_tmp_does_not_follow_a_file_symlink
    --nocapture 2>&1 | tee symlink.log`, then fails unless the log has
    `test result: ok. 1 passed; 0 failed; 0 ignored` and has no line
    starting with `SKIPPED` (bash, the pattern of the skeleton steps). So
    a renamed, filtered-out, ignored or skipped test fails the job.
* Correct the module comment (the bullet "The temporary name is never
  followed", which ends "Windows needs no extra code ... `CREATE_NEW`
  fails on any existing name, reparse points included") and the doc
  comment of `open_tmp`, and SPEC §5.6.5 *Save* ("`CREATE_NEW` on
  Windows"), to say what the test verified: on Windows the open carries
  `FILE_FLAG_OPEN_REPARSE_POINT`, so a link at the name is opened as
  itself and the exclusive create fails; and whether the plain
  `CREATE_NEW` follows a dangling link (the control's result).

Checked at Gate 1 on A, for the comment's junction claim: a junction to
a missing target at the name cannot be deleted with `DeleteFile` and a
`CREATE_NEW` open of it fails with access denied without creating the
target, so the existing "a Windows junction ... the save fails" text
stands and needs no test here.

### 2. Keep short TOML diagnostics whole

`decode_state` in `crates/lanmixer/src/server/burst_memory.rs` cuts the
whole TOML message with `excerpt` (48 characters,
`STATE_ERROR_EXCERPT_CHARS`), so "unknown field `foo`, expected
`version` or `entry`" (49 characters) loses its tail.

* Decision: the TOML message gets its own limit of 96 characters (a new
  constant; `...` appended when cut). The 48-character cut stays for the
  quoted client names. 96 keeps the property that
  `the_ignored_reason_is_bounded_and_escaped` asserts: the reason cannot
  contain a 100-character run of the file's text, and it stays within
  `BURST_STATE_REASON_MAX` (200 bytes) after escaping, or is cut there.
* SPEC §5.6.5 *Load*: "(a key or name it quotes is cut to 48
  characters)" becomes the two limits.

No change to the file format, to when a save happens, or to any
real-time path (the state file is read and written on the control
thread and at startup only).

## Acceptance

- [x] `open_tmp` passes `FILE_FLAG_OPEN_REPARSE_POINT` (0x0020_0000) under `cfg(windows)` through `OpenOptionsExt::custom_flags`; no `unsafe`, no new dependency; the Unix code is unchanged
- [x] `server::burst_state::tests::open_tmp_does_not_follow_a_file_symlink` (Windows only): `open_tmp` on a dangling file symlink fails with `AlreadyExists` and leaves the target absent; the control with a plain `create_new` open asserts the measured Windows behaviour
- [x] Skip handling: on OS error 1314 the test panics when `GITHUB_ACTIONS` is set and otherwise prints a line starting `SKIPPED open_tmp_does_not_follow_a_file_symlink`; on A the worker runs it with `--nocapture` and records the output (expected: the SKIPPED line) in the handoff note
- [x] `ci.yml` job `check` has a `windows-latest`-only step that runs exactly this test and fails unless the log shows `test result: ok. 1 passed; 0 failed; 0 ignored` and no `SKIPPED` line
- [x] (Orchestrator, at the PR) the `check (windows-latest)` log of the PR's CI run shows that step passed and what the control found; the run URL is recorded in a note. If the control's assertion had to be changed after the first CI run, the comment and SPEC text match the final result
- [x] The `burst_state.rs` module comment, the `open_tmp` doc comment and SPEC §5.6.5 *Save* state the Windows behaviour as verified
- [x] New test `a_short_unknown_field_diagnostic_keeps_its_tail` in `burst_memory.rs`: for `version = 1\nfoo = 1\n` and for an unknown key inside an `[[entry]]`, the `decode_state` error contains the message's whole "expected ..." tail and no `...`; a 9000-character unknown key is still cut, to 96 characters plus `...`
- [x] `the_ignored_reason_is_bounded_and_escaped` passes unchanged (200-byte cap, printable ASCII, no 100-character run of source text); SPEC §5.6.5 *Load* names both limits
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass on A; CI green on Windows and Ubuntu

## [fable] 2026-12-07 01:47 UTC · decision
Gate 1 (Fable, 2026-12-07): APPROVED, body rewritten; no split (one small PR). Checked against SPEC §5.6.5, PLAN §6 item 15 and the code on `dev` (d390e75).

Decisions:

1. **Test `open_tmp`, not `save`.** The old acceptance ("plants a dangling file symlink at the tmp name and shows the save does not create the target") cannot fail: `save` removes the link before the open, and the race cannot be staged. The test calls `open_tmp` on a planted link.
2. **A control makes the claim verified instead of "probably".** The same test opens a second dangling link with a plain `create_new`. If Windows follows it (expected), the flag is shown to be what protects; if not, the flag stays as defence in depth and the comment and SPEC say that `CREATE_NEW` alone was measured to be enough. Either way the text states what was measured.
3. **Silent skip.** A's user cannot create file symlinks (checked: `mklink` is refused); `windows-latest` runners can. The test panics on a missing privilege when `GITHUB_ACTIONS` is set, prints `SKIPPED ...` elsewhere, and a Windows-only CI step runs exactly this test and requires `1 passed; 0 failed; 0 ignored` and no `SKIPPED` line. So the test must have run, with the privilege, on every PR; a rename or a filter that drops it fails the job. The CI evidence item is the orchestrator's (the worker does not push).
4. **Junctions** (same comment bullet): checked on A that a junction to a missing target at the name is neither deletable by `DeleteFile` nor followed by a `CREATE_NEW` open (access denied, target not created). The existing text stands; no test added.
5. **Diagnostics**: a separate 96-character limit for the TOML message, 48 kept for names. Cutting "only the quoted file text" would need parsing of serde's message; 96 keeps the no-100-character-run property by construction and keeps every short "unknown field ..., expected ..." message whole.
6. No human step and no machine other than A and CI. Enabling Developer Mode on A would let the test run locally, but it changes a system setting and is not needed.

## [sonnet-worker] 2026-12-07 01:57 UTC · handoff
Handoff (sonnet-worker).
Files: crates/lanmixer/src/server/burst_state.rs (FILE_FLAG_OPEN_REPARSE_POINT const + custom_flags in open_tmp under cfg(windows), new test open_tmp_does_not_follow_a_file_symlink, module and open_tmp comments), crates/lanmixer/src/server/burst_memory.rs (STATE_ERROR_MESSAGE_CHARS = 96, excerpt takes a limit, names keep 48, new test a_short_unknown_field_diagnostic_keeps_its_tail), docs/SPEC.md 5.6.5 Load and Save, .github/workflows/ci.yml (windows-only step after Test).
Item 3 output on A (cargo test --locked -p lanmixer --lib -- --exact server::burst_state::tests::open_tmp_does_not_follow_a_file_symlink --nocapture):
  SKIPPED open_tmp_does_not_follow_a_file_symlink: no symlink privilege (OS error 1314)
  test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 176 filtered out
Results on A: fmt --check ok, clippy -D warnings ok, cargo test --workspace all ok (lanmixer lib 176 passed, 1 ignored), cargo doc -D warnings ok.
Unverified here: the symlink assertions and the control (expected: plain create_new follows a dangling link and creates the target) never ran locally; comments and SPEC say the control's result is read from the check (windows-latest) CI log. If the control fails on CI, change the control assertion and the module comment, SPEC 5.6.5 Save and the open_tmp doc to say CREATE_NEW alone was enough (item 5).
Unticked: 5 and 9 (CI part is the orchestrator's). Release-mode tests not needed. Linux build not run here (new code is cfg(windows) or portable).

## [claude] 2026-12-07 02:05 UTC · decision
Item 5 (orchestrator, 2026-12-07): first CI run on PR #108 (run 47732394927, `check (windows-latest)`) ran `open_tmp_does_not_follow_a_file_symlink` with the symlink privilege. `open_tmp` (with `FILE_FLAG_OPEN_REPARSE_POINT`) refused the link as asserted. The control printed `control: plain create_new on a dangling link: Err(Os { code: 80, kind: AlreadyExists, message: "The file exists." })`: a plain `CREATE_NEW` also refuses a dangling file symlink and creates no target. So the PR #107 Gate 2 finding 1 concern did not hold on the runner, and 2d474c's code was already safe there. The test failed only on the control's expectation. The orchestrator flipped the control assertion (plain open must fail with `AlreadyExists` and create no target) and reworded the module comment, the `open_tmp` doc and SPEC §5.6.5 Save to the measured result. The flag is kept as a second guard (decision: harmless, no `unsafe`, and it covers a future Windows behaviour change, which the control would flag).

## [claude] 2026-12-07 02:13 UTC · decision
Correction to the orchestrator's 02:05 UTC note (from the PR #108 Gate 2, round 1, CHANGES REQUIRED): the "control" was not a no-flag control. Rust std's Windows `create_new` ORs `FILE_FLAG_OPEN_REPARSE_POINT` into every open (`library/std/src/sys/fs/windows.rs`, pinned rustc 1.100.1), so the control and `open_tmp` made the same `CreateFileW` call. What CI measured: `CREATE_NEW` with that flag refuses a dangling file symlink (OS error 80) and creates no target. Win32 `CREATE_NEW` without the flag was never exercised, so "the PR #107 Gate 2 concern did not hold" is unproven; the accurate conclusion is that 2d474c's code was already safe because std sets the flag. Fixed in the PR: the module comment, the `open_tmp` doc and SPEC §5.6.5 Save now say std adds the flag, `open_tmp` sets it explicitly so the protection does not depend on std, what was measured, and that no-flag `CREATE_NEW` was not measured. The control is relabelled a std check (it fails if std stops setting the flag). Also: the CI step's SKIPPED grep is no longer anchored at line start (Gate 2 finding 2), and two badly wrapped SPEC lines are reflowed (finding 3).

## [fable] 2026-12-07 02:21 UTC · decision
Gate 2 (fresh Fable, PR #108, 2026-12-07): round 1 CHANGES REQUIRED. One blocking finding: the "control" (a plain `create_new` on a dangling file symlink) made the same `CreateFileW` call as `open_tmp`, because Rust std's Windows `create_new` adds `FILE_FLAG_OPEN_REPARSE_POINT` itself (1.100.1). So the comments and SPEC claimed more than was measured. Also non-blocking: an anchored SKIPPED grep, and badly wrapped SPEC lines. Fixed in 51cedcb. Round 2: APPROVE. CI run 47734125599 is green on all ten checks; the Windows symlink step ran the test with the privilege (`1 passed`, no SKIPPED line, std check prints OS error 80). Checked: keeping the explicit flag is sound (same call as dev, no side effect); skip detection cannot pass silently on CI (pipefail; a renamed, filtered or ignored test fails the grep; 1314 panics under GITHUB_ACTIONS); the 96/48-character diagnostic cuts are by chars and escaped before the 200-byte cap. Remaining nits: the std-check `eprintln!` label was fixed by the orchestrator in the Done commit; a few ragged short lines in comments and SPEC are left as cosmetic. Finding 4 (`client_rate_change_keeps_the_session` red on dev) is story 80a844.
