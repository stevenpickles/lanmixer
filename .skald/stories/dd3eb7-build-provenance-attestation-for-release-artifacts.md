---
title: "Build-provenance attestation for release artifacts"
status: "backlog"
rank: 110
tags: ["epic:m0-project", "model:sonnet", "release:0.2.0"]
blocked_by: []
created_at: "2026-12-02T03:10:57Z"
updated_at: "2026-12-02T03:10:57Z"
---
## Requirements

Add GitHub build-provenance attestation (actions/attest-build-provenance) for the release zip and SHA256SUMS in release.yml, and document how to verify with gh attestation verify. Needs attestations: write and id-token: write on the release job only. Deferred from 3aea44 (decision 7: no signing or attestations there).
