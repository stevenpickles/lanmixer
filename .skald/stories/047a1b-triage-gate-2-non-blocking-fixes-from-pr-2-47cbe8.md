---
title: "Triage: Gate 2 non-blocking fixes from PR #2 (47cbe8)"
status: "in_progress"
rank: 10
tags: ["epic:m0-project", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-triage"
created_at: "2026-12-01T15:19:12Z"
updated_at: "2026-12-01T15:22:39Z"
---
## Requirements

Non-blocking findings from the Gate 2 review of PR #2 (story 47cbe8).

1. `CODE_OF_CONDUCT.md`: delete the trailing blank line at EOF (`git diff --check` flags it).
2. `README.md` latency sentence is garbled and uses `<=`. Replace with: "lanmixer adds ≤ N ms over local playback, where N is to be determined by spike S1 (story f69926)."
   Keep the "Latency goal:" bullet prefix and the following sentence "No latency figure is claimed until that spike has measured it."; replace only the first sentence. Save README.md as UTF-8 without BOM.
3. `docs/hw-report-template.md`: the example `skald note <id> - --kind handoff` must include `--as <your-name>`.
4. `README.md`: qualify "One `lanmixer` executable per OS" with "(macOS packaging pending spike S2)".

## Acceptance

- [ ] `git diff --check` is clean for CODE_OF_CONDUCT.md
- [ ] README latency sentence reads as specified, using ≤
- [ ] hw-report-template example includes `--as`
- [ ] Verified with `git diff --check` and reading the diff (no cargo checks apply)
- [ ] README single-binary statement qualified for macOS

## [fable] 2026-12-01 15:22 UTC · decision
Gate 1: APPROVE with one clarification (README edit scope, no BOM).
