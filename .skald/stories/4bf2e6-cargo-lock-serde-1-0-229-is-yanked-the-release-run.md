---
title: "Cargo.lock: serde 1.0.229 is yanked; the release run fails at deny"
status: "in_progress"
rank: 10
tags: ["epic:m0-project", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-12T22:02:29Z"
updated_at: "2026-12-12T22:02:29Z"
---
## Found by

Gate 2 of PR #162 (2026-12-12). The release dry run 49030720832 failed at `ci / deny`: `Cargo.lock` pinned serde, serde_core and serde_derive 1.0.229, which are now yanked upstream. Runs called from `release.yml` treat yanked crates as an error (`deny.toml`), so the v0.2.1 tag run would fail the same way. The PR `deny` job only warns.

## Requirements

`cargo update -p serde` (moves serde_derive and serde_core too); no other lock change. Then a release dry run on the branch.

## Acceptance

- [x] `Cargo.lock`: serde, serde_core and serde_derive 1.0.229 -> 1.0.230, nothing else changed
- [x] `cargo deny check advisories` ok locally
- [ ] `ci-ok` green on the PR
- [ ] Release dry run (`gh workflow run release.yml --ref <branch> -f version=0.2.1`) passes `ci / deny` and reaches `build`
