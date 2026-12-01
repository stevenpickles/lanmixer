---
title: "Write docs/SPEC.md v1 with approved amendments"
status: "backlog"
rank: 10
tags: ["epic:m0-project", "model:opus", "release:0.1.0"]
blocked_by: []
created_at: "2026-12-01T15:03:17Z"
updated_at: "2026-12-01T15:03:17Z"
---
## Requirements

Turn the preliminary spec in story d10f08 into `docs/SPEC.md`, folding in every
amendment from docs/PLAN.md §6 that the human approved (see answered questions on d10f08)
and the numeric thresholds. This is the contract every Gate 1 review checks against.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] SPEC.md contains all sections of the preliminary spec, revised per approved §6 amendments
- [ ] Every [D] amendment reflects the human's recorded answer on d10f08
- [ ] UDP header table, control messages and config schema are internally consistent (field sizes sum to 24 B; example TOMLs match schema)
- [ ] Numeric thresholds from PLAN.md §6 appear as testable requirements in §5/§7
- [ ] Fable review recorded as a decision note
