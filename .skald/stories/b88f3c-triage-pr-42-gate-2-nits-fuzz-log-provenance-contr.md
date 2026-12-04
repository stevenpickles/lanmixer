---
title: "Triage: PR #42 Gate 2 nits (fuzz log provenance, CONTRIBUTING wording)"
status: "backlog"
rank: 10
tags: ["epic:m0-project", "model:sonnet", "release:0.2.0", "triage"]
blocked_by: []
created_at: "2026-12-01T19:23:39Z"
updated_at: "2026-12-02T20:49:38Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #42 (6d6e8b, fuzz follow-ups), Fable round 2:

1. Fuzz logs do not identify themselves. CONTRIBUTING's recipe should echo `git rev-parse HEAD` and `rustc -V` after the START line so evidence is self-identifying.
2. `CONTRIBUTING.md` ~198: rewrap the ~115-char line ("with the variable unset (only the exact value `1` regenerates) ...").
3. `CONTRIBUTING.md` ~200-203: the fuzz workflow also runs on pushes to `dev` (and when `fuzz.yml` changes); say so.
4. `fuzz/fuzz_targets/control_frames.rs` header: mention that all-zero size lists feed the input in one piece.
5. Put the recipe's multi-line `sh -c '...'` on one line so a CRLF PowerShell paste cannot break it.

## Acceptance

- [ ] Items 1-5 applied; fuzz crate fmt/clippy clean; CI green

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Moves to 0.2.0.
