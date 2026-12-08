---
title: "Build-provenance attestation for release artifacts"
status: "done"
rank: 280
tags: ["epic:m0-project", "model:sonnet", "release:0.2.1"]
blocked_by: []
assignee: "agent"
created_at: "2026-12-02T03:10:57Z"
updated_at: "2026-12-08T04:46:12Z"
---
## Requirements

Add a GitHub build-provenance attestation for the release zip and `SHA256SUMS` in `.github/workflows/release.yml`, verify it in the workflow before anything is published, and document how a user verifies a download. Deferred from 3aea44 (decision 7: no signing or attestations there). Files: `release.yml`, `CONTRIBUTING.md` ("Release process"), `README.md`. No SPEC change (release packaging is not in SPEC) and no Rust change.

Checked at Gate 1 (2026-12-07): the repository is public, so artifact attestations are available with no plan or repository setting; the Actions policy allows all actions (`gh api repos/stevenpickles/lanmixer/actions/permissions`: `allowed_actions: all`). Nothing but workflow `permissions:` is needed, so there is no human settings step. `actions/attest-build-provenance` is, from its v4, only a wrapper of `actions/attest`, and its README sends new uses to `actions/attest`; the latest release is v4.2.2, commit `1e69f48acb82d1966a394da916b4c1698aa569d6`. Local `gh` is 2.106.0 and has `gh attestation verify` with `--signer-workflow`, `--source-ref` and `--source-digest`.

1. New job `attest` in `release.yml`, between `build` and `release`:
   * `needs: [plan, build]`, `if: needs.plan.outputs.build == 'true'`, `runs-on: ubuntu-latest`, a `timeout-minutes`.
   * Job `permissions:` are exactly `id-token: write` and `attestations: write`. The workflow-level `contents: read` and every other job stay as they are: `build` (which runs cargo, build scripts and proc macros) gets no OIDC token, and `release` (which has `contents: write`) gets none either. Add `artifact-metadata: write` only if the pinned action's README says a file subject needs it or the run warns without it; say which in the handoff.
   * Steps: download the `dist` artifact (the pinned `actions/download-artifact` already used); `sha256sum -c SHA256SUMS`; `actions/attest` pinned by full commit SHA with the version in a comment, as every other action in the file (re-check the SHA against the tag with `gh api repos/actions/attest/git/ref/tags/<tag>`), with `subject-path` naming the zip and `dist/SHA256SUMS`; then a verification step that runs `gh attestation verify` on the zip and on `SHA256SUMS` with `--repo "$GITHUB_REPOSITORY"`, `--signer-workflow "$GITHUB_REPOSITORY/.github/workflows/release.yml"` and `--source-digest "$GITHUB_SHA"`, `GH_TOKEN` from `github.token`, and fails the job if either fails (a short bounded retry is allowed if the attestation is not listed at once). No checkout and no cargo in this job.
   * The job runs on a tag push and, subject to Q1 below, on a `workflow_dispatch` dry run, so that the dry run exercises the same steps as a release. If the human answers no to Q1, add `github.event_name == 'push'` to the job's `if`.
2. `release` job: add `attest` to `needs`, and to its `if` the same clause as for `build` (`needs.attest.result == 'success' || needs.attest.result == 'skipped'`), so a v0.2.0+ release is never published without a verified attestation, and v0.1.* tags (no build) still work. No other change to `release`.
3. Header comment of `release.yml`: the job chain and what the dry run now does.
4. `CONTRIBUTING.md`, "Release process": replace "Nothing is signed." (the exe is still not code-signed; the zip and `SHA256SUMS` have a build-provenance attestation); the dry-run paragraph lists `attest`; the "Verify a download" part gains
   `gh attestation verify lanmixer-vX.Y.Z-x86_64-pc-windows-msvc.zip --repo stevenpickles/lanmixer --signer-workflow stevenpickles/lanmixer/.github/workflows/release.yml --source-ref refs/tags/vX.Y.Z`
   with one sentence on what it proves (this file was built by this repository's release workflow from that tag) and that it needs the GitHub CLI and network access; "Recovering from a failed release" says that a re-run that rebuilds makes a new zip with a new digest and a new attestation, and that attestations of unpublished builds and of dry runs exist and are harmless (they name their own ref, so the command above rejects them).
5. `README.md` (line 24 now says "it is not signed"): say that releases after 0.2.0 carry a build-provenance attestation and give the command or point to CONTRIBUTING. v0.2.0 has none; do not claim it.
6. A `## Changelog` section in this story (one or two sentences for users), as `.skald/AGENTS.md` asks for user-visible changes.

Dry runs (the orchestrator pushes and starts them; the worker does not push unless told to). `gh workflow run release.yml --ref feature/dd3eb7/build-attestation -f version=0.2.1`. The concurrency group `release-<ref>` keeps one running and one pending run per ref and a newer pending run replaces the older, so start one, wait for it to end (`gh run watch`), then start the next; expect one or two in all. Each is a full CI run.

Out of scope: code-signing the exe, an SBOM, uploading the attestation bundle as a release asset (offline verification), attesting `lanmixer.exe` on its own.

## Acceptance

- [x] `release.yml`: job `attest` as specified; `id-token: write` and `attestations: write` appear in that job only (`grep -n "id-token\|attestations" .github/workflows/release.yml`); the action is pinned by a 40-character SHA with a version comment that matches the tag
- [x] `release` needs `attest` and runs only if it succeeded or was skipped; the v0.1.* path (no build, no attest) is unchanged by reading
- [x] N/A (Q1 answered no, see the 2026-12-08 decision note): Dry run on the pushed branch (after Q1 is answered yes): `plan`, `ci`, `notices`, `build` and `attest` succeed and `release` is skipped; the `attest` log shows the attestation URL and both in-workflow `gh attestation verify` calls passing. Run URL in a note
- [x] N/A (Q1 answered no, see the 2026-12-08 decision note): From machine A, on that run's `dist` artifact (`gh run download <run-id> -n dist -D <dir>`), commands and exit codes in a note: `gh attestation verify <zip> --repo stevenpickles/lanmixer --signer-workflow stevenpickles/lanmixer/.github/workflows/release.yml` exits 0, the same for `SHA256SUMS` exits 0, with `--source-ref refs/tags/v0.2.1` added it exits non-zero (a dry-run build does not pass as the release), and a copy of the zip with one byte appended exits non-zero
- [x] If Q1 is answered no: `attest` runs on tag pushes only, the dry run shows it skipped and `release` skipped, and the note says the first proof is the v0.2.1 release run (the in-workflow verify step stops the release before the draft is created if it fails)
- [x] `CONTRIBUTING.md` and `README.md` updated as specified; no text says a v0.2.0 download has an attestation; "Nothing is signed" is gone
- [x] `## Changelog` section present in the story
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` pass (no Rust change expected); PR CI green

## Changelog

Releases after 0.2.0 carry a GitHub build-provenance attestation for the zip and `SHA256SUMS`, which `gh attestation verify` can check against the release tag.

## [fable] 2026-12-07 09:39 UTC · decision
Gate 1 verdict: APPROVE with changes; no split; one question for the human (Q1, with a default, does not block the worker). Machine A is used only to run `gh` commands.

Decisions:
D1. No GitHub setting is needed. Public repository (attestations are available on all current plans for public repositories), all actions allowed, and the only requirement is job permissions in the workflow file. So there is no human settings step. If the first dry run fails with a plan or feature error, stop and raise a question; do not look for a setting to change.
D2. A separate `attest` job, not the `release` job the original text named. Reasons: (a) the `release` job never runs in a dry run, so an attestation step there could not be tried before the first real tag; (b) `id-token: write` stays away from both the job that runs cargo (build scripts and proc macros could mint an OIDC token) and the job that holds `contents: write`; (c) `release` then needs `attest`, so nothing is published without a verified attestation.
D3. `actions/attest` (v4.2.2 today), not `actions/attest-build-provenance`: the latter is a wrapper since v4 and its README says new uses should take `actions/attest`. Same attestation (SLSA provenance v1), verified by the same `gh attestation verify`.
D4. The workflow verifies its own attestation (`gh attestation verify` with the signer workflow and the commit) before `release` can start. This is the standing proof on every release and dry run; the manual verification from machine A is the one-time proof for Gate 2, including two negative cases (wrong ref, changed file).
D5. One attestation with two subjects (the zip and `SHA256SUMS`), as the original requirement asked. The user-facing command pins `--signer-workflow` and `--source-ref refs/tags/vX.Y.Z`, so an attestation made by a dry run or by any other workflow in the repository does not verify as a release.
D6. Dry runs attest by default (see Q1); otherwise the code path is first run at the v0.2.1 tag.
D7. README must not imply v0.2.0 is attested (it was released today without one).

## [fable] 2026-12-07 09:39 UTC · question
Q for the human (default: yes). With this story a release dry run (`workflow_dispatch`) also creates an attestation, so the step is tested before the first real tag. For a public repository the signature goes to the public Sigstore transparency log, which is permanent: each dry run leaves a public record naming the repository, the workflow, the branch and commit, and the digest of a zip that was never released (the zip itself expires with the run's artifacts after 7 days; the GitHub-side attestation can be deleted later, the log entry cannot). It cannot be mistaken for a release by the documented verify command, which requires the tag ref. Is that acceptable? If no, the `attest` job runs on tag pushes only and its first real test is the v0.2.1 release (a failure there stops the run before the release is created, and the run can be re-run). The worker can implement everything before the answer; only the dry run waits for it.

## [sonnet-worker] 2026-12-07 09:50 UTC · handoff
Implemented per Gate 1, default Q1 = yes (dry runs attest).

Files: .github/workflows/release.yml (new job `attest`, `release` needs it, header comment), CONTRIBUTING.md (Release process: exe not code-signed, attestation from v0.2.1, dry-run list, verify command, recovery bullet), README.md (line 24), this story (## Changelog). No Rust change.

Details:
- `attest`: needs [plan, build], if build == 'true', ubuntu-latest, 15 min; permissions exactly id-token: write and attestations: write (only occurrences in a job; grep shows them once). Steps: download dist, sha256sum -c, actions/attest pinned 1e69f48acb82d1966a394da916b4c1698aa569d6 # v4.2.2 (gh api git/ref/tags/v4.2.2 returns this SHA, type commit), subject-path `dist/*.zip` + `dist/SHA256SUMS`, then `gh attestation verify` on each with --repo, --signer-workflow, --source-digest "$GITHUB_SHA" (via github.sha env), up to 5 attempts 10 s apart, fails the job otherwise. No checkout, no cargo.
- artifact-metadata: write NOT added: the action README says storage records are emitted only with push-to-registry (not used for file subjects). If the run warns, add it.
- `release`: needs gains attest; if gains `needs.attest.result == 'success' || 'skipped'`. v0.1.* path unchanged.
- Q1 switch: in release.yml job `attest`, change `if: needs.plan.outputs.build == 'true'` to `if: needs.plan.outputs.build == 'true' && github.event_name == 'push'` (comment above the job says so). The `release` clause already accepts skipped.
- The `\` continuations in the verify step were checked after editing.

Unmet / for the human (not run: cannot push or start runs): acceptance 3, 4, 5, and "PR CI green" part of 8.
Dry run: git push -u origin feature/dd3eb7/build-attestation ; gh workflow run release.yml --ref feature/dd3eb7/build-attestation -f version=0.2.1 ; gh run watch <id>
Then on its dist (accept 4):
  gh run download <run-id> -n dist -D d
  gh attestation verify d/lanmixer-v0.2.1-x86_64-pc-windows-msvc.zip --repo stevenpickles/lanmixer --signer-workflow stevenpickles/lanmixer/.github/workflows/release.yml   (expect 0)
  gh attestation verify d/SHA256SUMS --repo stevenpickles/lanmixer --signer-workflow stevenpickles/lanmixer/.github/workflows/release.yml   (expect 0)
  same zip command plus --source-ref refs/tags/v0.2.1   (expect non-zero)
  cp d/<zip> t.zip; printf x >> t.zip; gh attestation verify t.zip --repo stevenpickles/lanmixer --signer-workflow ...   (expect non-zero)
Record run URL and exit codes in a note.

Checks: cargo fmt --all --check OK; cargo clippy --workspace --all-targets --locked -D warnings OK; cargo test --workspace --locked: 22 test binaries reported "ok, 0 failed"; the last binary (`holds_no_output_gap`, a slow debug-mode sim test, with other workers' builds contending for CPU) had not finished after ~10 minutes of waiting, so the full run was not seen to complete. No Rust change in this branch. Acceptance 8 left unticked for that reason; PR CI will settle it. cargo doc not run (no Rust or doc-comment change).

## [fable] 2026-12-07 10:03 UTC · review
Gate 2 (Fable, fresh reviewer), PR #126 head 801cbe0: APPROVE, conditional on the release dry run (acceptance 3/4, or 5 if Q1 is no). No blocking findings. Checked by reading (no actionlint or YAML parser available; the dry run will be the first real parse): permissions least-privilege (id-token and attestations write only in `attest`); the SHA pin matches the v4.2.2 tag (commit); the action with only `subject-path` makes SLSA build provenance; `if` logic for tag push v0.2.0+, attest failure, earlier failures, v0.1.* tags and workflow_dispatch; the tag-only switch comment; the verify step cannot pass vacuously (exactly one zip, both files, fails after 5 attempts, env-passed values); `\` continuations; docs claim no attestation for v0.2.0. PR CI green on all 10 checks. Findings fixed by the orchestrator: (1) CONTRIBUTING said unpublished builds are rejected by the verify command; only branch-ref dry runs are, an earlier unpublished build of the same tag passes (harmless, genuine build); (2) a dry run dispatched on a tag ref would also pass: docs and the workflow header now say to dispatch dry runs on a branch; (3) the verify loop no longer prints "retrying" and sleeps after the last attempt. For the dry run: check the attest log for any permission or `artifact-metadata` warning.

## [orchestrator] 2026-12-08 04:34 UTC · decision
Human answer to Q1 (2026-12-07): No. Release dry runs must not create public attestations; attest on push only. Done: job `attest` now has `if: needs.plan.outputs.build == 'true' && github.event_name == 'push'`; the release.yml header and CONTRIBUTING (dry-run list, the re-run bullet) say a dry run skips `attest` and creates no attestation, and that the first proof of `attest` is the v0.2.1 release run (its in-workflow verify step stops the release before the draft is created if it fails). Acceptance items 3 and 4 (the attested dry run and the from-A verify) no longer apply; item 5 applies.

## [orchestrator] 2026-12-08 04:44 UTC · review
Dry run after the Q1 change (head d0910c1): https://github.com/stevenpickles/lanmixer/actions/runs/47987608667 — conclusion success; plan, notices, every ci job and build (x86_64-pc-windows-msvc) succeeded; `attest` skipped and `release` skipped, as acceptance item 5 requires. No attestation was created. The first proof of `attest` is the v0.2.1 release run (its in-workflow verify step stops the release before the draft is created if it fails). Items 3 and 4 are marked N/A. Gate 2's approval was conditional on this dry run; the change since that review is the one-clause `if` and its docs.

## [orchestrator] 2026-12-08 04:44 UTC · review
PR CI at d0910c1 (run 47987615081): green on all checks; the ci jobs run fmt, clippy -D warnings and the workspace tests on Ubuntu and Windows (no Rust change in this branch).
