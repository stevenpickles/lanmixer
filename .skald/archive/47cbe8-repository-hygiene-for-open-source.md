---
title: "Repository hygiene for open source"
status: "done"
rank: 20
tags: ["epic:m0-project", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-hygiene"
released: "0.1.0"
created_at: "2026-12-01T15:03:17Z"
updated_at: "2026-12-04T15:04:20Z"
---
## Requirements

Add README, CONTRIBUTING, CODE_OF_CONDUCT, SECURITY.md, CLAUDE.md,
.gitattributes (LF normalization), GitHub issue and PR templates, and `docs/hw-report-template.md`.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [x] LICENSE is unchanged (MIT, from d10f08); README and CONTRIBUTING state MIT. No Cargo.toml is created (2c441c owns `license = "MIT"`)
- [x] .gitattributes sets `* text=auto eol=lf`, marks *.wav/*.png/*.ico/*.icns binary, and `git add --renormalize .` yields no content changes beyond .gitattributes (output pasted in a note)
- [x] All files added by this story are committed with LF endings (`git ls-files --eol` shows i/lf)
- [x] SECURITY.md states the trusted-LAN threat model (PLAN §6.15: no auth/encryption in 1.0, PSK/HMAC post-1.0), supported versions (latest release only; none yet), and GitHub private vulnerability reporting as the only channel; contains no email address
- [x] README states the latency goal as "adds ≤ N ms over local playback, N to be set by spike S1" with no numeric claim, and does not say "sub-10 ms", "bit-perfect" or "true-peak"
- [x] README states platform roles and minimums (macOS 14.2+ client; Windows 10+ server/client; Linux with PipeWire 0.3 client), project status (pre-alpha, no code or binaries yet), MIT license, and links docs/PLAN.md and docs/SPEC.md
- [x] CONTRIBUTING documents branching (PRs target dev), merge-commit-only policy, Skald workflow and `Skald-Story:` trailer, Gates 1–3, RT rules (PLAN §6.11 wording), and the local checks (fmt, clippy, test); has stub "CI checks" and "Release process" sections marked as filled by 01a000 and 3aea44
- [x] CODE_OF_CONDUCT.md is Contributor Covenant 2.1, verbatim from the official source, with only the contact placeholder replaced
- [x] CLAUDE.md is under 40 lines, imports `@AGENTS.md`, and points to .skald/AGENTS.md, docs/PLAN.md §3 gates and worker protocol, and the RT-safety rules, without copying their text
- [x] .github/ISSUE_TEMPLATE/ has bug_report.yml, feature_request.yml and config.yml (blank issues disabled; security contact link to the advisory form); .github/PULL_REQUEST_TEMPLATE.md has a checklist (targets dev, Skald-Story trailer, local checks, RT-safety, `unsafe` SAFETY comments)
- [x] docs/hw-report-template.md captures machine (hw:* tag), OS/build, audio device and format, lanmixer commit, commands run, telemetry (underruns/overruns, fill, trim ppm, added latency), duration, verdict; usable as a pasted Skald note
- [x] All relative links resolve, except docs/SPEC.md (lands with d28b0b)

## Gate 1 decisions (Fable)

1. .gitattributes: `* text=auto eol=lf` plus binary patterns only; no per-language rules; no destructive re-checkout.
2. CLAUDE.md: thin pointer; do not duplicate or edit AGENTS.md or .skald/AGENTS.md.
3. Security channel: GitHub private vulnerability reporting, `https://github.com/stevenpickles/lanmixer/security/advisories/new` (enabling it is tracked on 29e9b7).
4. Code of Conduct: Contributor Covenant 2.1 fetched from contributor-covenant.org (not retyped). Contact: "the maintainer via their GitHub profile (https://github.com/stevenpickles)". No email addresses anywhere.
5. Latency: literal "N (to be determined by spike S1, story f69926)"; transport is "lossless uncompressed".
6. SPEC.md: link it, mark "in progress"; do not create a stub.
7. CI in CONTRIBUTING: not set up yet; list the three local commands, applicable once the workspace exists.
8. External contributors need not run Skald; maintainers triage issues into stories.
9. Verification: handoff note lists `--renormalize` and `ls-files --eol` output and the link check.

## Out of scope

- Cargo.toml, rust-toolchain.toml, rustfmt.toml, deny.toml, .editorconfig
- .github/workflows/*, dependabot, CODEOWNERS, FUNDING
- CHANGELOG (owned by `skald release`), badges
- Edits to LICENSE, .gitignore, docs/PLAN.md, docs/SPEC.md, AGENTS.md, .skald/config.json
- Any GitHub repo setting

## [fable] 2026-12-01 15:15 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance replaced; decisions and out-of-scope recorded in story body. Cargo license item moved to 2c441c.

## [sonnet-hygiene] 2026-12-01 15:17 UTC · handoff
Added: README.md, CONTRIBUTING.md, CODE_OF_CONDUCT.md (Contributor Covenant 2.1 raw markdown from EthicalSource/contributor_covenant release branch; only change is the contact placeholder per decision 4 and the dropped leading blank line), SECURITY.md, CLAUDE.md (22 lines), .gitattributes, .github/ISSUE_TEMPLATE/{bug_report,feature_request,config}.yml, .github/PULL_REQUEST_TEMPLATE.md, docs/hw-report-template.md. LICENSE, .gitignore, PLAN.md, AGENTS.md untouched; no Cargo.toml.

git add --renormalize . then git status --short: only untracked new files (no modified tracked files, so no content changes beyond .gitattributes):
?? .gitattributes, .github/, CLAUDE.md, CODE_OF_CONDUCT.md, CONTRIBUTING.md, README.md, SECURITY.md, docs/hw-report-template.md

git ls-files --eol for all added files: i/lf (index LF) with attr text=auto eol=lf; existing tracked files also i/lf (working tree CRLF on this Windows checkout is from autocrlf, not index content).

Link check: all relative links resolve except docs/SPEC.md (expected, lands with d28b0b). No email addresses (regex scan clean). README has no sub-10 ms / bit-perfect / true-peak.

## [fable] 2026-12-01 15:19 UTC · decision
Gate 2 (Fable): APPROVE, no blocking findings. Non-blocking items filed as 047a1b; 29e9b7 gained an acceptance item for private vulnerability reporting. Merging PR #2.
