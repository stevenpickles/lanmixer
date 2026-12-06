---
title: "Release notices: Gate 2 follow-ups (line endings, CONTRIBUTING dry-run text, tool toolchain)"
status: "done"
rank: 10
tags: ["epic:m0-project", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-06T18:12:19Z"
updated_at: "2026-12-06T20:37:42Z"
---
## Requirements

Non-blocking Gate 2 notes from PR #93 (8e59a3 (Third-party licence notices in the release zip), 2026-12-06). Rewritten at Gate 1 (2026-12-06, Fable): three of the four are done here, one is declined.

1. **Line endings: do.** `THIRD-PARTY-NOTICES.txt` mixes LF (the
   `about.hbs` template) and CRLF (some upstream licence texts). In
   `.github/workflows/release.yml`, job `notices`, convert the generated
   file to LF only, straight after `cargo about generate` and before
   "Check notices" (for example `sed -i 's/\r$//'`), and make "Check
   notices" fail if a CR byte is left. LF, not CRLF: `LICENSE` and
   `README.md` in the zip are LF (`.gitattributes` `eol=lf`), and Windows
   11 Notepad reads LF. The local-generation sentence in CONTRIBUTING
   gets a half sentence saying the workflow normalizes to LF.
2. **`tracing-core` in two MIT blocks: not done.** Both blocks are
   licence texts that `tracing-core 0.1.36` ships (the Tokio text and an
   embedded 2014 text); cargo-about groups by text, so the crate is
   listed under each. Removing one needs a `clarify` override that picks
   one file and would drop a notice the crate carries. Redundant output
   is the safe side for a notices file. No change; no story.
3. **CONTRIBUTING "Dry run" paragraph: do.** The older paragraph near
   the end of "Release process" ("Dry run (never publishes; ... uploads
   the zip and `SHA256SUMS` as the `dist` workflow artifact)" with
   `--ref dev -f version=0.2.0`) predates the notices job. Make it
   agree with the paragraph above it ("Before the PR from
   `release/vX.Y.Z` to `main` is merged, dry-run the workflow ..."):
   one description of the dry run, saying that `plan`, `ci`, `notices`
   and `build` run, that the `notices` and `dist` artifacts are uploaded,
   that the zip holds four files, and with a version-neutral example
   (`--ref <branch> -f version=X.Y.Z`). Do not keep two paragraphs that
   can drift apart.
4. **Toolchain for `cargo install cargo-about`: do, with a fallback.**
   The step uses `RUSTUP_TOOLCHAIN=stable`, whatever the runner image
   has. Build the tool with the repository's pinned toolchain instead
   (`rust-toolchain.toml`, channel 1.100): move "Install toolchain"
   before "Install cargo-about" and drop `RUSTUP_TOOLCHAIN=stable` from
   the install, so the tool is built by the compiler every other job
   uses and a runner image update cannot change or break it. Update the
   step's comment and the CONTRIBUTING sentence about the tool. If
   `cargo-about 0.9.3` does not build with the pinned toolchain (the dry
   run shows it), keep `stable`, and say so and why in the step's comment
   and in the handoff note; do not raise the tool version or the
   repository toolchain in this story.

Out of scope: the `plan` job's `RUSTUP_TOOLCHAIN=stable cargo metadata`
(it runs no third-party code and is not about notices), the tool's
version, `about.toml`, `about.hbs`, the zip's contents.

Files: `.github/workflows/release.yml` (job `notices` only),
`CONTRIBUTING.md` ("Release process"). No Rust code, no SPEC change.
Security (PLAN §6 item 15): the `notices` job stays separate from
`build`, keeps `persist-credentials: false` and `contents: read`, and
actions stay pinned by commit.

## Acceptance

- [x] `release.yml`, job `notices`: the file is normalized to LF after generation, and "Check notices" fails when `grep -c $'\r' THIRD-PARTY-NOTICES.txt` is not 0 (shown by a local run of the check's commands on a file with one CRLF line: non-zero exit, quoted in the handoff note)
- [x] `release.yml`, job `notices`: "Install toolchain" runs before "Install cargo-about" and the install has no `RUSTUP_TOOLCHAIN=stable`; or, if 0.9.3 does not build on the pinned toolchain, `stable` is kept and the comment and the handoff note give the build error
- [x] `git diff dev -- .github/workflows/release.yml` touches only the `notices` job and the header comment
- [x] CONTRIBUTING "Release process" describes the dry run once, with the four jobs, both artifacts and the four-file zip, and no `--ref dev -f version=0.2.0` example; `grep -n "Dry run" CONTRIBUTING.md` shows no second, older description
- [x] Release dry run on the branch (the orchestrator runs it after pushing: `gh workflow run release.yml --ref feature/7b972d/notices-followups -f version=0.2.1`): `plan`, `ci`, `notices` and `build` succeed and `release` is skipped
- [x] From that run's artifacts (`gh run download <run> -n dist -n notices`): the zip lists exactly `LICENSE`, `README.md`, `THIRD-PARTY-NOTICES.txt`, `lanmixer.exe`; `sha256sum -c SHA256SUMS` passes; `THIRD-PARTY-NOTICES.txt` inside the zip has 0 CR bytes and is byte-identical to the `notices` artifact; it still lists `tracing-core` (both MIT blocks) and `windows 0.101.0`
- [x] The "Install cargo-about" step's log in that run shows the toolchain that built the tool (1.100.x when pinned)

## [fable] 2026-12-06 20:25 UTC · decision
Gate 1 (Fable, 2026-12-06): APPROVED for kickoff with the rewritten Requirements and Acceptance. Not split; workflow and docs only.

Decisions on the four items:
1. Line endings: done, to LF (matches LICENSE and README in the zip), with a CR check so it cannot regress. One `sed` line.
2. Duplicate `tracing-core` MIT block: declined. Both texts ship in the crate; removing one means overriding cargo-about with a hand-picked file, which trades a cosmetic redundancy for a risk of dropping a notice. Not filed as a story.
3. CONTRIBUTING: the two dry-run descriptions are merged into one, so they cannot disagree again.
4. Toolchain: build cargo-about with the repository's pinned toolchain (reorder two steps). The Gate 2 note said "consider"; it is worth doing because the runner's `stable` changes without notice and the tool's output goes into the release zip. Fallback if 0.9.3 does not build on 1.100: keep `stable` and document the error; no version bumps here. The `plan` job's use of `stable` for `cargo metadata` is left alone (out of scope, runs no third-party code).

Verification is a release dry run on the branch plus checks on its artifacts; the orchestrator starts the run after pushing (the worker cannot push). The CR check's failure path is shown locally, since a dry run only shows the passing path.

Nothing here needs the human.

## [sonnet-worker] 2026-12-06 20:29 UTC · handoff
Handoff (sonnet-worker). Files: .github/workflows/release.yml (job notices only), CONTRIBUTING.md (Release process). No Rust code; cargo fmt --check passes, clippy/test/doc not affected.

1. Line endings: new step "Normalize line endings" (sed -i 's/\r$//') right after "Generate notices"; "Check notices" now fails when the CR line count is not 0. Local run of the check's commands (Git Bash grep needs -U to see CRs; Linux grep does not): file 'a\r\nb\n' -> "::error::N.txt has 1 lines with a CR byte; expected LF only." exit 1; LF file -> exit 0. Note: inside $( ) the pattern $'\r' misbehaved in this bash, so the step assigns cr=$'\r' first and greps "$cr".
2. Toolchain: "Install toolchain" now precedes "Install cargo-about"; RUSTUP_TOOLCHAIN=stable removed. cargo-about 0.9.3 --features cli --locked built successfully locally from the repo dir under the pinned 1.100.1 toolchain (rustup said "default toolchain implicitly overridden with 1.100"), exit 0. So no fallback; stable not kept.
3. Diff vs dev touches only the notices job (3 hunks; header comment needs no change).
4. CONTRIBUTING: one dry-run paragraph (plan/ci/notices/build run, release skipped, notices + dist artifacts, four-file zip, --ref <branch> -f version=X.Y.Z); old "Dry run" paragraph removed; tool sentence mentions pinned toolchain; local-generation sentence notes LF normalization.

Unticked 5-7 (need the dry run: gh workflow run release.yml --ref feature/7b972d/notices-followups -f version=0.2.1):
5. plan, ci, notices, build succeed; release skipped.
6. gh run download <run> -n dist -n notices: zip lists exactly LICENSE, README.md, THIRD-PARTY-NOTICES.txt, lanmixer.exe; sha256sum -c SHA256SUMS passes; zip's notices file has 0 CR bytes (grep -c -U $'\r' on Windows; unzip -p | tr -cd '\r' | wc -c is portable) and is byte-identical to the notices artifact (cmp); still lists tracing-core (both MIT blocks) and windows 0.101.0.
7. In the notices job log, step "Install cargo-about": look for the rustup line "overridden with `1.100-x86_64-unknown-linux-gnu`" and that rustc/cargo used is 1.100.x (the "Install toolchain" step output above it shows 1.100.x installed); no "stable" there. If it fails to build on Linux, that is a fallback case: restore RUSTUP_TOOLCHAIN=stable and document the error.

## [fable] 2026-12-06 20:37 UTC · decision
Gate 2 (Fable) on PR #96 at 7bc7a58: APPROVE, no blocking findings. Acceptance 5-7 verified against release dry run https://github.com/stevenpickles/lanmixer/actions/runs/47697966657: plan, ci, notices and build succeeded, release skipped; the zip holds exactly LICENSE, README.md, THIRD-PARTY-NOTICES.txt and lanmixer.exe and SHA256SUMS verifies; the notices file has 0 CR bytes, is byte-identical to the notices artifact (26968 bytes), lists tracing-core 0.1.36 under two blocks and windows 0.101.0; the notices job installed toolchain 1.100.1 via rust-toolchain.toml and built cargo-about 0.9.3 with it (no stable fallback).
Non-blocking: `sed -i 's/\r$//'` strips only a trailing CR; a bare CR in a future upstream text would fail the CR check (fails closed, caught by the dry run). Filed as triage story (see below).
