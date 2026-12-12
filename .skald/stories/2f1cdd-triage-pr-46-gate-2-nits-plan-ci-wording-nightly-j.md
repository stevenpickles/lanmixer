---
title: "Triage: PR #46 Gate 2 nits (PLAN CI wording, nightly job name)"
status: "done"
rank: 420
tags: ["epic:m0-project", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-01T19:46:38Z"
updated_at: "2026-12-12T22:00:14Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #46 (bde7e5, macOS off the required PR checks), re-checked at Gate 1 on 2026-12-12 against `dev` 8277d17. One sonnet worker does this with 46a8ca, 92aeca, b88f3c and 1b66fb in one PR (branch `feature/triage-m0/project-nits`); one commit per story.

Original item 1 (PLAN CI wording) is **done**: `docs/PLAN.md:123-125` already says macOS runs nightly and on demand until M4 (story 839bba). Nothing to do.

What remains:

1. **Job names** (`.github/workflows/macos-nightly.yml`). Line 22 `name: check (macos-latest)` becomes `name: macos-nightly (check)`; line 55 `name: skeleton (macos-latest)` becomes `name: macos-nightly (skeleton)`. Job ids (`check`, `skeleton`) and everything else stay. Reason: `ci.yml` names its jobs `check (<os>)` and `skeleton (<os>)`, so the branch-protection picker offers `check (macos-latest)` as if it were a PR check that never reports. No other file cites the old names (grep at Gate 1).
2. **Keep-in-sync comments.** In `macos-nightly.yml`, extend the header comment (lines 3-4) with: the steps of `check` and `skeleton` mirror the jobs of the same id in `ci.yml` (without the Linux dependency step and the Windows symlink test); change both files together. In `.github/workflows/ci.yml`, extend the comment at line 21 with the same rule pointing at `macos-nightly.yml`.
3. **`CONTRIBUTING.md` "CI checks", paragraph at lines 266-273.**
   * Replace "and no macOS-specific code exists yet" (267-268). It is no longer true. State what exists: the empty `macos_capture` stub module (`crates/lanmixer-audio/src/macos_capture.rs`, one doc line) and the aarch64 path of `denormals` (`crates/lanmixer-audio/src/denormals.rs:118`), which only this workflow compiles and tests.
   * Add: a PR that touches `cfg(target_os = "macos")` or `cfg(target_arch = "aarch64")` code dispatches the workflow on its branch, `gh workflow run "macOS nightly" --ref <branch>`, and cites the run in the PR.
   * Add: before the M4 epic starts, check that the latest nightly on `dev` is green (`gh run list --workflow "macOS nightly" --branch dev --limit 1`); story b1a48d tracks the current red nightly.
   * Name the two jobs by their new names if the paragraph names them. Wrap at 79 columns like the text around it.

No SPEC change. No Rust change.

## Acceptance

- [x] `grep -c "(macos-latest)" .github/workflows/macos-nightly.yml` prints 0, and the file has `name: macos-nightly (check)` and `name: macos-nightly (skeleton)`; `git diff` of the file shows only those two lines and the header comment
- [x] Both `macos-nightly.yml` and `ci.yml` carry the keep-in-sync comment naming the other file
- [x] `CONTRIBUTING.md` no longer contains "no macOS-specific code exists yet"; the paragraph names the `macos_capture` stub and the aarch64 `denormals` path, gives `gh workflow run "macOS nightly" --ref <branch>`, and says to check the latest nightly before M4 (citing b1a48d)
- [x] actionlint reports nothing for `macos-nightly.yml` and `ci.yml` (`go run github.com/rhysd/actionlint/cmd/actionlint@latest`, or the `rhysd/actionlint` Docker image; neither is installed on A, Go and Docker are)
- [x] Orchestrator, after the push: `gh workflow run "macOS nightly" --ref feature/triage-m0/project-nits`, then `gh run view <id> --json jobs` lists the jobs as `macos-nightly (check)` and `macos-nightly (skeleton)`. The run's result is not part of this story: the nightly has been red on `dev` since 2026-12-03 (b1a48d)
- [x] `ci-ok` green on the PR

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Item 1 moved to 839bba; the rest moves to 0.2.0.

## [fable] 2026-12-12 21:29 UTC · decision
Gate 1 (Fable, 2026-12-12, dev 8277d17): PASS, stays on 0.2.1. Workflow comments, two job display names and one CONTRIBUTING paragraph; no code.

- Item 1 is done already (PLAN.md:123-125, by 839bba); dropped.
- Item 2 kept, adapted: the workflow now has two jobs, so both are renamed (`macos-nightly (check)`, `macos-nightly (skeleton)`), job ids unchanged. Only `ci-ok` is a required check, so the rename cannot break branch protection; nothing else cites the old names.
- Item 3 kept and corrected: "only an empty stub module" would be wrong today, because the aarch64 `denormals` path is real code that only the nightly builds. The dispatch advice therefore covers `target_arch = "aarch64"` too.
- Item 4 kept. Found while checking: the nightly has failed on every scheduled run since 2026-12-03 (latest 49010227428 on 2026-12-12: `a_pending_reopen_does_not_pause_the_service_loop` in `check`, `two_clients_mix_to_the_wav` "gate missed twice" in `skeleton`). b1a48d (0.4.0) already tracks this with the human's decision not to block releases before M4, so the "check before M4" line cites b1a48d and the acceptance does not require a green dispatch.

## [sonnet-worker] 2026-12-12 21:32 UTC · handoff
Changed .github/workflows/macos-nightly.yml (two job names, header sync comment), .github/workflows/ci.yml (sync comment), CONTRIBUTING.md CI checks paragraph (stub + aarch64 denormals, dispatch rule, pre-M4 nightly check citing b1a48d). actionlint v1.7.12 clean on all workflows. Unticked: item 5 (orchestrator dispatch to verify job names) and ci-ok on the PR.

## [orchestrator] 2026-12-12 21:59 UTC · review
Gate 2 (Fable, PR #162): APPROVE. The dispatched runs (human-approved): macOS nightly 49030718154 has the jobs `macos-nightly (check)` and `macos-nightly (skeleton)` (the run is red, b1a48d); release dry run 49030720832 has `notices` green, including "Normalize line endings" and "Check notices". The dry run is red only through `ci / deny` on the yanked serde 1.0.229 (not this PR; a separate 0.2.1 story). `ci-ok` and Fuzz are green on the PR.
