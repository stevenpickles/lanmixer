---
title: "Third-party licence notices in the release zip"
status: "ready"
rank: 120
tags: ["epic:m0-project", "model:sonnet", "release:0.2.0"]
blocked_by: []
created_at: "2026-12-02T03:10:57Z"
updated_at: "2026-12-02T03:10:57Z"
---
## Requirements

Generate third-party licence notices for the dependencies linked into lanmixer.exe (for example with cargo-about, driven by deny.toml's allow list) and include them in the release zip next to LICENSE and README. Deferred from 3aea44.

## Acceptance

Provisional; rewritten at Gate 1.

- [ ] The release build job generates the notices for every crate linked into lanmixer.exe (including the `windows` crate added in 0.2.0) and puts them in the zip next to LICENSE and README
- [ ] A `workflow_dispatch` dry run of release.yml shows the notices file in the `dist` artifact
- [ ] Any new tool is pinned and passes cargo-deny where applicable; CONTRIBUTING's release section mentions the file
