---
title: "Deps: pin-project-lite 0.2.18 is yanked (cargo-deny warning)"
status: "done"
rank: 180
tags: ["epic:m0-project", "model:sonnet", "release:0.2.1"]
blocked_by: []
assignee: "agent"
created_at: "2026-12-07T09:19:51Z"
updated_at: "2026-12-07T10:05:05Z"
---
## Requirements

`cargo deny check` warns that `pin-project-lite` 0.2.18 (pulled in by `tracing` 0.1.44, which `lanmixer` uses) is a yanked version (seen at the Gate 2 of PR #124, 2026-12-07). Checked at Gate 1 on `dev` at c7087cd: crates.io lists 0.2.19 (2026-12-02) as the only version that is not yanked; `cargo update -p pin-project-lite --dry-run` moves 0.2.18 to 0.2.19 and nothing else; `fuzz/Cargo.lock` has no `pin-project-lite` entry (and cargo-deny reads only the root workspace), so it needs no change; `cargo deny check -D yanked` exits 1 on `dev` and `cargo deny check` exits 0 with the warning.

1. Lockfile: `cargo update -p pin-project-lite` (0.2.19 or later, not yanked). The diff of `Cargo.lock` is that one package (version and checksum). `fuzz/Cargo.lock` is unchanged; confirm it still has no `pin-project-lite`.
2. `deny.toml`: write the level out, `yanked = "warn"` under `[advisories]`, with a comment giving the rule of item 3 and why (a newly yanked crate must not turn every open PR into `dev` red for something the PR did not change, as the serde_json advisory did on 2026-12-07; it must still stop a release).
3. `.github/workflows/ci.yml`, job `deny`: pass `-D yanked` to `cargo deny check` (the action's `command-arguments` input; `cargo deny check -D yanked` was run at Gate 1 with cargo-deny 0.22.2) on every run except a pull request into `dev` and a push to `dev`. So yanked is an error on a pull request into `main` (the release PR, where Gate 3 runs), on a push to `main`, and when `release.yml` calls `ci.yml` (a tag push or a `workflow_dispatch` dry run; in a called workflow `github.event_name`, `github.ref` and `github.base_ref` are the caller's). Write the condition so that an empty string is not the "true" branch of an `a && b || c` expression (an empty string is false there). No change to `release.yml` (story dd3eb7 edits that file).
4. `CONTRIBUTING.md`: the `deny` line of "CI checks" states the rule; "Release process" (or "Local checks") says to run `cargo deny check -D yanked` on the release branch before the release PR and to fix a yanked crate there with `cargo update -p <crate>`.

No SPEC change. Vulnerability advisories stay an error everywhere (unchanged).

## Acceptance

- [x] `git diff origin/dev -- Cargo.lock` shows only `pin-project-lite` (version and checksum), at a version crates.io does not list as yanked; `fuzz/Cargo.lock` unchanged and without `pin-project-lite`
- [x] Local, outputs in the handoff: on the base commit `cargo deny check -D yanked` exits 1 naming `pin-project-lite`; on the branch `cargo deny check` prints no `yanked` warning and `cargo deny check -D yanked` exits 0
- [x] `deny.toml` has `yanked = "warn"` with the comment; the `deny` job passes `-D yanked` except on a pull request into `dev` and a push to `dev`
- [x] On the PR into `dev`, the `deny` job log shows `cargo deny` run without `-D yanked`, and passes
- [x] After the push (the orchestrator pushes; one run): `gh workflow run release.yml --ref chore/668a1d/yanked-pin-project-lite -f version=0.2.1` and the `ci / deny` job log of that run shows `-D yanked` and passes; run URL in a note
- [x] `CONTRIBUTING.md` states the rule and the release-branch command
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` pass; CI green

## [fable] 2026-12-07 09:36 UTC · decision
Gate 1 verdict: APPROVE with changes; no split; no question for the human. Machine A is not needed.

Decisions:
D1. `yanked = "deny"` does not go into `deny.toml`. One file-level setting applies to every run, and a crate yanked upstream would then fail the `deny` job, and so `ci-ok`, on every open PR into `dev` until someone updates the lockfile on `dev`, for a change no PR made. A yank is not a vulnerability (those stay an error): the locked build keeps working, and most yanks are a maintainer withdrawing a release.
D2. A yank must still not ship unnoticed. So the level is raised on the command line (`-D yanked`) where a release is decided: PRs into `main`, pushes to `main`, and every run of `ci.yml` called from `release.yml` (tag and dry run). The cost is one `cargo update -p <crate>` on the release branch. A yank between the merge to `main` and the tag (minutes) would fail the tag run; then the fix is a new patch release, the same as for a vulnerability advisory today.
D3. The condition lives in `ci.yml` and reads the caller's context, instead of a `workflow_call` input set by `release.yml`, so this story does not touch `release.yml` while dd3eb7 edits it.
D4. Stale text removed: `fuzz/Cargo.lock` has no `pin-project-lite` and is not read by cargo-deny.
D5. Proof is local exit codes before and after (the yanked 0.2.18 on the base commit is the failing case) plus two CI logs: the PR run (lenient) and one release dry run on the branch (strict). The dry run uses its own concurrency group (`release-<ref>`), so it does not queue behind dd3eb7's dry runs.

## [sonnet-worker] 2026-12-07 09:48 UTC · handoff
Handoff (sonnet-worker). Files: Cargo.lock (pin-project-lite 0.2.18 -> 0.2.19, version and checksum only), deny.toml (`yanked = "warn"` plus comment), .github/workflows/ci.yml (deny job: `command-arguments: ${{ !((event_name == 'pull_request' && base_ref == 'dev') || (event_name == 'push' && ref == 'refs/heads/dev')) && '-D yanked' || '' }}`; the `||` falls to '' only on the lenient side, so no empty-string true branch), CONTRIBUTING.md (deny line of CI checks; release step 2 runs `cargo deny check -D yanked` and `cargo update -p <crate>`). No tests added. fuzz/Cargo.lock unchanged, 0 occurrences of pin-project-lite. ci.yml `\` continuations unchanged (only line numbers after the edit shifted by 5).

Local results: base commit `cargo deny check -D yanked` exit 1, "error[yanked]: detected yanked crate ... pin-project-lite 0.2.18 ... tracing 0.1.44 <- lanmixer"; branch `cargo deny check` "advisories ok, bans ok, licenses ok, sources ok" (no yanked warning) and `cargo deny check -D yanked` exit 0. fmt ok; clippy -D warnings ok; cargo test --workspace --locked: 180+18+2 passed, 0 failed; cargo doc -D warnings ok.

Unticked (orchestrator): 4 - on the PR into dev, the `deny` job log must show `cargo deny` run without `-D yanked` and pass. 5 - after push, `gh workflow run release.yml --ref chore/668a1d/yanked-pin-project-lite -f version=0.2.1`; the `ci / deny` job log must show `-D yanked` in the cargo deny command line and pass; put the run URL in a note. Also confirm the `command-arguments` input name is accepted by cargo-deny-action v2.1.5 (it is not validated locally; a typo would show as an unexpected-input warning and no `-D yanked` in the log).

## [fable] 2026-12-07 10:04 UTC · review
Gate 2 (Fable, fresh reviewer), PR #125 head e2fe4c6: APPROVE, no blocking findings.
Item 4: PR run 47794058818, job `deny` success; container arguments end `"--all-features" "check" ""` (no `-D yanked`).
Item 5: release dry run https://github.com/stevenpickles/lanmixer/actions/runs/47794054196 (workflow_dispatch), job `ci / deny` success with `command-arguments: -D yanked`; container arguments end `"check" "-D yanked"`; `release` skipped.
Expression logic checked for every event reaching ci.yml (PR into dev and main, push to dev and main, tag push and dry run via release.yml, whose github context is the caller's); only the two rows above were observed in logs. Cargo.lock: only pin-project-lite (0.2.19 not yanked; 0.2.16-0.2.18 yanked); fuzz lockfile has none. Local cargo-deny 0.22.2: plain and `-D yanked` pass. Non-blocking: a dry run dispatched from dev is strict (intended, D2); no CI log shows `-D yanked` failing a yanked crate (rests on the worker's local base-commit result, exit 1 naming 0.2.18).
