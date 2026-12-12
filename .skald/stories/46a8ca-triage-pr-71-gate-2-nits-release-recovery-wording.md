---
title: "Triage: PR #71 Gate 2 nits (release recovery wording, temp-file trap)"
status: "done"
rank: 430
tags: ["epic:m0-project", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-02T13:00:18Z"
updated_at: "2026-12-12T22:00:45Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #71 (045214), re-checked at Gate 1 on 2026-12-12 against `dev` 8277d17. All four still apply to the text as it is. Items 1, 2 and 4 are kept; item 3 is declined (see the Gate 1 note). This story also carries item 4 of 92aeca, which edits the same paragraph. Part of the batch PR on `feature/triage-m0/project-nits`.

Everything is in `CONTRIBUTING.md`, section "### Recovering from a failed release" (lines 440-463). Wrap at 79 columns. `release.yml` is not changed by this story.

1. **Rewrite the first bullet (lines 445-449)** so that it says, in this order:
   * Fix the cause, then re-run the failed `Release` run.
   * "Re-run failed jobs" (`gh run rerun <run-id> --failed`) keeps the jobs that passed and uses their workflow artifacts: `release-notes` (every release) and, from `v0.2.0`, `notices` and `dist`. Each is kept 7 days (`retention-days: 7` in `release.yml`, lines 150, 263, 328).
   * After 7 days, or whenever an artifact is gone, use "Re-run all jobs" (`gh run rerun <run-id>`): `plan`, `ci`, `notices` and `build` run again and make the artifacts again. It does not need the old artifacts. (The existing bullet at 457-461 already says a rebuild gives a new digest and attestation; keep it.)
   * If a flaky CI job failed the tag run, "Re-run failed jobs" is the fix. Nothing is published before the `release` job, so there is never a reason to move or re-push the tag for this (92aeca item 4).
   * Only if the run can no longer be re-run at all (GitHub allows re-runs for 30 days after the first attempt): the human deletes the tag on the remote and pushes it again **on the same commit** (`git push origin :refs/tags/vX.Y.Z`, then `git push origin vX.Y.Z`), which starts a new run. Say that this is not "moving" the tag: it points at the same commit. The phrase "re-push the tag instead" must not remain without this qualification.
   * Keep the sentence that the job deletes a leftover draft for the tag (never the tag) and carries on.
2. **Split the third bullet (lines 452-456)** into two bullets that quote the workflow's messages (`release.yml:449` and `:453`):
   * "The tag moved; not releasing.": the tag now points at a different commit than the one the run was triggered for.
   * "Tag vX.Y.Z does not resolve to a commit.": the tag was re-created pointing at something that is not a commit (a tree or blob, or a tag of a tag). This is not a moved tag.
   * The remedy stays as it is and applies to both: do not move tags to force it through; delete the bad tag and push a new one (a new patch version if the old one was ever public), after fixing what changed it.

No SPEC change.

## Acceptance

- [x] The section names the artifacts `release-notes`, `notices` and `dist` and their 7-day retention
- [x] It distinguishes "Re-run failed jobs" (needs the artifacts) from "Re-run all jobs" (makes them again), with the `gh run rerun` form of each
- [x] It says a flaky CI failure on the tag run is fixed by "Re-run failed jobs" and that nothing is published before the `release` job (92aeca item 4)
- [x] "re-push the tag" appears only as delete-and-push-again on the same commit, done by the human, and no sentence in the section contradicts "Do not move tags"
- [x] "tag moved" and "does not resolve to a commit" are separate bullets, each quoting the message in `release.yml`
- [x] The commit for this story touches only `CONTRIBUTING.md` and `.skald/`; no line in the section is longer than 79 columns
- [x] `ci-ok` green on the PR

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Moves to 0.2.0.

## [fable] 2026-12-12 21:29 UTC · decision
Gate 1 (Fable, 2026-12-12, dev 8277d17): PASS for items 1, 2 and 4, which stay on 0.2.1 (CONTRIBUTING wording only). Item 3 DECLINED.

- Items 1, 2, 4: all still apply (CONTRIBUTING.md:445-456). Added `notices` to the artifact list: it exists since 8e59a3, has the same 7-day retention, and `build` needs it on a "Re-run failed jobs". Added the 30-day re-run limit as the only case where the tag is deleted and pushed again, on the same commit, which reconciles "re-push the tag" with "do not move tags".
- 92aeca item 4 (flaky CI job on the tag run: re-run failed jobs, never touch the tag) is the same paragraph, so it is written here and ticked there.
- Item 3 (`trap 'rm -f "$err"' EXIT` and stderr text in the `::error::` annotation, release.yml:460-479) is declined, not deferred. The step runs only in the `release` job, which a dry run skips, so the first execution of any edit would be the real v0.2.1 tag run. The gain is cosmetic: the runner is thrown away after the job, so the temp file needs no trap, and the stderr text is already printed to the log by `cat "$err"` on the next line. Not worth an unexercised change to the publishing step.

## [sonnet-worker] 2026-12-12 21:33 UTC · handoff
Changed only CONTRIBUTING.md 'Recovering from a failed release': first bullet rewritten (artifacts release-notes/notices/dist, 7 days; rerun --failed vs rerun all; flaky CI; delete-and-push on same commit only after 30 days, by the human); third bullet split into 'The tag moved; not releasing.' and 'Tag vX.Y.Z does not resolve to a commit.'. No line over 79 columns. Item 3 declined at Gate 1. ci-ok unticked (post-PR).

## [orchestrator] 2026-12-12 22:00 UTC · review
Gate 2 (Fable, PR #162): APPROVE. The dispatched runs (human-approved): macOS nightly 49030718154 has the jobs `macos-nightly (check)` and `macos-nightly (skeleton)` (the run is red, b1a48d); release dry run 49030720832 has `notices` green, including "Normalize line endings" and "Check notices". The dry run is red only through `ci / deny` on the yanked serde 1.0.229 (not this PR; a separate 0.2.1 story). `ci-ok` and Fuzz are green on the PR.
