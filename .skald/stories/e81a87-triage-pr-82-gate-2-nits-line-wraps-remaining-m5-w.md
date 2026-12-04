---
title: "Triage: PR #82 Gate 2 nits (line wraps, remaining M5 wording)"
status: "backlog"
rank: 280
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-03T14:33:06Z"
updated_at: "2026-12-04T15:56:35Z"
---
## Requirements

Non-blocking Gate 2 round 2 findings from PR #82 (839bba), Fable; cosmetic. (The two wording inaccuracies, §5.3.4 and §5.5, were fixed in the Done commit.)

1. Overlong lines left by the rewrap: `docs/SPEC.md` about line 3062 (116 chars, "§5.11 jitter budget with the committed seed set): …") and about 3091 (82 chars); PLAN item 17's second line (100 chars); the §2 tree `tests/` line (105 chars).
2. The other "M5" mentions (SPEC ~142, ~269, ~319; `config/server.example.toml:7`) still say M5 for 1.0 features (human decision kept them for 0.1.0); align with the roadmap wording.

## Acceptance

- [ ] Lines rewrapped at the file width with no content change (`git diff --word-diff` empty of words)
- [ ] "M5" wording aligned, with `config_examples` still passing
