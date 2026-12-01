---
title: "Limiter nits from PR #27 review (29b102)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-limnits"
created_at: "2026-12-01T17:11:16Z"
updated_at: "2026-12-01T18:21:44Z"
---
## Requirements

Nits from the Gate 2 review of PR #27 (limiter 29b102), `crates/lanmixer-dsp`:

1. Release freezes at absurd fs (limiter.rs:110): `release_a` rounds to 1.0 in f32 above ~3e8 Hz. Clamp `fs_out` to a sane maximum (e.g. 768000) in `MasterBus::new`, document it, test fs = u32::MAX releases.
2. Strengthen the timed denormal test (tests/limiter.rs:431): also time the 0–1.7 s releasing segment (or use subnormal input) so the release path is timed, not only the fast path.
3. Stale comment (limiter.rs:156): say the guard is equivalent to `!(peak >= knee_lin)`.

## Acceptance

- [ ] Items 1–3 done
- [ ] fmt, clippy -D warnings, test (debug + release, incl. --ignored timed test), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 18:21 UTC · decision
Gate 1: content specified by Fable during a prior review; treated as pre-reviewed (orchestrator decision).
