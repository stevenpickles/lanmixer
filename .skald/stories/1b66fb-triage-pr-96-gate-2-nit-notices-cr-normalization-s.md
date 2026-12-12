---
title: "Triage: PR #96 Gate 2 nit (notices CR normalization strips only trailing CR)"
status: "done"
rank: 450
tags: ["epic:m0-project", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-06T20:37:34Z"
updated_at: "2026-12-12T22:01:43Z"
---
## Requirements

Non-blocking Gate 2 note from PR #96 (7b972d), re-checked at Gate 1 on 2026-12-12 against `dev` 8277d17: still applies. Part of the batch PR on `feature/triage-m0/project-nits`.

`.github/workflows/release.yml`, `notices` job, step "Normalize line endings" (line 191) runs `sed -i 's/\r$//' THIRD-PARTY-NOTICES.txt`, which removes one CR before a line feed. A `\r\r\n` or a bare CR in an upstream licence text would survive and fail "Check notices" (it fails closed, so this is a robustness fix, not a correctness bug).

1. Change the command to `sed -i -e 's/\r\+$//' -e 's/\r/\n/g' THIRD-PARTY-NOTICES.txt`: first drop every CR at the end of a line, then turn any CR left inside a line into a line feed. Do not simply delete all CRs (`tr -d '\r'`): a licence text with bare-CR line ends would have its lines joined.
2. Update the comment above the step (lines 188-189) to say so in one more line.
3. Leave "Check notices" (lines 198-204) and `CONTRIBUTING.md:399-401` as they are; both stay true.

No SPEC change.

## Acceptance

- [x] `release.yml:191` is the two-expression `sed`; `git diff` of the file shows only that line and its comment
- [x] With GNU sed (Git Bash on A, or `docker run --rm ubuntu`): `printf 'a\r\nb\r\r\nc\rd\ne\r\n' | sed -e 's/\r\+$//' -e 's/\r/\n/g' | od -c` shows `a`, `b`, `c`, `d`, `e` each followed by `\n` and no `\r`; the output is in the handoff
- [x] actionlint reports nothing for `release.yml` (see 2f1cdd for how to run it)
- [x] Orchestrator, after the push: `gh workflow run release.yml --ref feature/triage-m0/project-nits -f version=0.2.1` (a dry run; never publishes); the `notices` job is green, including "Normalize line endings" and "Check notices"
- [x] `ci-ok` green on the PR

## [fable] 2026-12-12 21:29 UTC · decision
Gate 1 (Fable, 2026-12-12, dev 8277d17): PASS, stays on 0.2.1.

- Still applies (release.yml:191). One line in the `notices` job, which a dry run exercises, so it can be proved before the v0.2.1 tag (unlike the `release` job; compare 46a8ca item 3, declined).
- Chose convert over delete: `sed 's/\r//g'` or `tr -d '\r'`, as the story suggested, would join the lines of a licence text that ends its lines with a bare CR. The command strips CRs at line ends and turns the rest into line feeds.
- The step stays fail-closed: "Check notices" still rejects any CR byte.

## [sonnet-worker] 2026-12-12 21:40 UTC · handoff
Changed .github/workflows/release.yml: notices step now sed -i -e 's/\r\+$//' -e 's/\r/\n/g', plus one comment line. GNU sed test output (od -c): 0000000   a  \n   b  \n   c  \n   d  \n   e  \n. actionlint v1.7.12 clean on all workflows. Unticked: dry run (orchestrator) and ci-ok.

## [orchestrator] 2026-12-12 22:01 UTC · review
Gate 2 (Fable, PR #162): APPROVE. The dispatched runs (human-approved): macOS nightly 49030718154 has the jobs `macos-nightly (check)` and `macos-nightly (skeleton)` (the run is red, b1a48d); release dry run 49030720832 has `notices` green, including "Normalize line endings" and "Check notices". The dry run is red only through `ci / deny` on the yanked serde 1.0.229 (not this PR; a separate 0.2.1 story). `ci-ok` and Fuzz are green on the PR.
