---
title: "Release workflow"
status: "done"
rank: 280
tags: ["epic:m0-project", "model:sonnet", "release:0.1.0"]
blocked_by: ["01a000"]
assignee: "sonnet-release"
released: "0.1.0"
created_at: "2026-12-01T15:03:18Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Tag-triggered GitHub workflow building per-OS binaries with checksums and release notes
from `skald release`. 0.1.0 is tag-only: the workflow skips artifact builds for v0.1.*; artifacts start at v0.2.0.
macOS packaging follows S2.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

Rescoped at Gate 1 (Fable) for the human's decision that 0.1.0 is Windows-only and tag-only. `release.yml`: `plan` (validate) → `ci` (reuse `ci.yml` via `workflow_call`) → `build` (v0.2+ only, Windows matrix) → `release`. Release notes come from the committed `CHANGELOG.md` section written by `skald release` on the release branch.

- [x] `release.yml` triggers on `v*` tag push and on `workflow_dispatch` (input `version`); dispatch never publishes (`release` job has `if: github.event_name == 'push'`)
- [x] `plan` job rejects tags not matching `^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$`; the ref name reaches scripts through `env:`, never inline `${{ }}` in `run:`
- [x] `plan` fails unless the tagged commit is on the first-parent history of `origin/main` (`fetch-depth: 0`)
- [x] `plan` fails unless the `lanmixer` package version equals the tag version
- [x] `plan` fails unless `CHANGELOG.md` has a `## X.Y.Z` section; that section becomes the Release body
- [x] The full CI job set runs on the tagged commit via `workflow_call` on `ci.yml`, and `release` needs it; `ci-ok` behaviour and check names on PRs are unchanged
- [x] v0.1.* tags: no build job; a GitHub Release with notes only
- [x] ≥ v0.2.0 tags: Windows build with `--locked`, asset `lanmixer-vX.Y.Z-x86_64-pc-windows-msvc.zip` (exe, LICENSE, README) plus `SHA256SUMS`; release created as a draft, assets uploaded, then published
- [x] Top-level `permissions: contents: read`; `contents: write` only on the `release` job; no other write scopes
- [x] All actions SHA-pinned with version comments; `persist-credentials: false`; `timeout-minutes` on every job except the reusable-workflow caller `ci`; concurrency `release-${{ github.ref }}` without cancel
- [x] No secrets other than `GITHUB_TOKEN`
- [x] Dry run proven before merge on a throwaway `ci-proof/3aea44` branch (temporary push trigger and a fixture `CHANGELOG.md`, never merged): one run as 0.1.0 (no build) and one as 0.2.0 (zip and `SHA256SUMS` as a workflow artifact, checksum verified after download); run URLs in the handoff note; `gh release list` and `git ls-remote --tags` still empty
- [x] After merge, `gh workflow run release.yml --ref dev -f version=0.2.0` passes and publishes nothing
- [x] CONTRIBUTING "Release process" filled in: cut `release/vX.Y.Z` from `dev`; bump versions; `skald release`; PR to `main`; Gate 3 Fable review; **human-only merge**; human pushes annotated tag `vX.Y.Z` on the merge commit; merge `main` back to `dev`; how to verify `SHA256SUMS`; how to dry-run. "CI checks" updated for `workflow_call`
- [x] Follow-up stories filed: build-provenance attestation (0.2.0) and third-party licence notices in the zip (0.2.0)

## Gate 1 decisions (Fable)

1. Trigger: `v*` tag push only; `workflow_dispatch` is dry-run only. No branch or release-event trigger.
2. Tag format: strict `vMAJOR.MINOR.PATCH`; pre-release or suffixed tags fail in `plan`.
3. Tag location: must be a first-parent commit of `main` (the release merge commit) and equal the Cargo version; otherwise fail before anything is created.
4. Notes source: the committed `CHANGELOG.md` section written by `skald release`. Skald is not installed in CI; `skald changelog` is not used.
5. Artifact threshold: computed in `plan` (`major > 0 || minor >= 2`), not by tag glob.
6. Naming: `lanmixer-vX.Y.Z-<rust-target-triple>.zip` plus one `SHA256SUMS` (sha256sum format) per release.
7. Signing: no code signing, Authenticode or attestations in this story.
8. Release build cache: none.
9. Tag pusher: the human. The workflow never creates or moves tags.

## Out of scope

- macOS and Linux artifacts, installers/MSI, code signing; attestations and SBOM; crates.io publishing; automating version bumps or the `main`→`dev` merge-back; cutting 0.1.0 itself; changing GitHub settings.

## [steven] 2026-12-02 03:01 UTC · decision
Human decision 2026-12-01: 0.1.0 is Windows-only; no longer blocked by S2 (e33efc). macOS packaging is decided in M4 after S2.

## [fable] 2026-12-02 03:08 UTC · decision
Gate 1 (Fable): READY. Acceptance replaced (Windows-only, tag-only 0.1.0); decisions 1-9 in the body. main is protected by ruleset 'Protect dev and main'; v* tags are not protected (human question).

## [sonnet-release] 2026-12-02 03:20 UTC · handoff
Built release.yml (plan -> ci via workflow_call -> Windows build from v0.2.0 -> release); ci.yml gained workflow_call only; CONTRIBUTING Release process and CI checks updated. actionlint clean.
Dry runs on throwaway ci-proof/3aea44 (deleted from origin, never merged):
- 0.1.0: https://github.com/stevenpickles/lanmixer/actions/runs/46800805670 plan+ci passed, build and release skipped.
- 0.2.0: https://github.com/stevenpickles/lanmixer/actions/runs/46800867043 plan, ci, build passed, release skipped; dist artifact checked: sha256sum -c OK, zip holds lanmixer.exe, LICENSE, README.md.
gh release list and git ls-remote --tags origin both empty afterwards.
Deviations: (1) the ci job has no timeout-minutes (GitHub disallows it on reusable-workflow callers; jobs in ci.yml keep theirs). (2) In dispatch/dry-run mode the main-ancestry, Cargo-version and CHANGELOG checks only warn; they are enforced for tag pushes. Tag format is always fatal.
Follow-up stories: dd3eb7 (build-provenance attestation), 8e59a3 (third-party licence notices in zip).
Still open (item 13, unticked): after merge, orchestrator runs gh workflow run release.yml --ref dev -f version=0.2.0 and confirms it passes and publishes nothing.

## [fable] 2026-12-02 03:24 UTC · decision
Gate 2 (Fable): APPROVE. No injection; least privilege; pins verified upstream; plan checks correct incl. CHANGELOG awk edge cases; both deviations ACCEPTED (dispatch can never publish). Follow-up before v0.1.0: a2aca9. Post-merge item 13 (dispatch dry run on dev) to be run by the orchestrator.

## [claude] 2026-12-02 04:08 UTC · context
Item 13 verified post-merge: dispatch dry run on dev passed — https://github.com/stevenpickles/lanmixer/actions/runs/46803400571 (plan, ci, Windows build success; release skipped; no releases/tags).
