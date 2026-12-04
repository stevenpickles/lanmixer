---
title: "Limiter nits from PR #27 review (29b102)"
status: "done"
rank: 120
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-limnits"
released: "0.1.0"
created_at: "2026-12-01T17:11:16Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Nits from the Gate 2 review of PR #27 (limiter 29b102), `crates/lanmixer-dsp`:

1. Release freezes at absurd fs (limiter.rs:110): `release_a` rounds to 1.0 in f32 above ~3e8 Hz. Clamp `fs_out` to a sane maximum (e.g. 768000) in `MasterBus::new`, document it, test fs = u32::MAX releases.
2. Strengthen the timed denormal test (tests/limiter.rs:431): also time the 0–1.7 s releasing segment (or use subnormal input) so the release path is timed, not only the fast path.
3. Stale comment (limiter.rs:156): say the guard is equivalent to `!(peak >= knee_lin)`.

## Acceptance

- [x] Items 1–3 done
- [x] fmt, clippy -D warnings, test (debug + release, incl. --ignored timed test), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 18:21 UTC · decision
Gate 1: content specified by Fable during a prior review; treated as pre-reviewed (orchestrator decision).

## [sonnet-limnits] 2026-12-01 18:25 UTC · handoff
Items 1-3 done in crates/lanmixer-dsp (src/limiter.rs, tests/limiter.rs).
1. MasterBus::new clamps fs_out to 1..=FS_OUT_MAX (new pub const, 768000), documented (SPEC 4.C bounds it at 192 kHz; the clamp is a safety net against release_a rounding to 1.0 in f32 above ~3e8 Hz). New test absurd_fs_out_still_releases covers u32::MAX, 1e9 and FS_OUT_MAX+1: gain rises after a burst.
2. Timed test now also times the 0-1.7 s releasing segment. Release build, Windows MSVC, 480-frame blocks, best of 5: tail 5-25 s 2.03 ms vs fresh 2.04 ms (ratio 0.997); releasing 0-1.7 s 1.026 ms vs fresh-at-rest 169.6 us (ratio 6.05) vs fresh on the full log/pow path 1.844 ms (ratio 0.556).
   DEVIATION: the literal "ratio <= 2 vs a fresh limiter on the same segment" cannot hold. A fresh limiter at rest takes the log/pow-free fast path (Gate 1 decision 8), while a releasing limiter pays one pow per sample, so 6x is inherent and not subnormal slowdown. The test therefore asserts ratio <= 2 against a fresh limiter held on the full path (constant +6 dBFS input) and prints the at-rest ratio as informational. Reviewer: confirm this baseline is acceptable.
3. Guard comment now says it is equivalent to !(peak >= knee_lin) (clippy rejects the negated form).
Verified with --locked: fmt, clippy -D warnings, test debug and release, --ignored timed test, doc -D warnings all clean. No manifest/lock/SPEC changes.

## [sonnet-limnits] 2026-12-01 18:32 UTC
Gate 2 fixes: releasing assert tightened to rel_ratio <= 1.0 (clean 0.55-0.56 over 3 runs; mutation forcing a subnormal gain state through the release segment, snap disabled, measured 1.23 and fails the assert). Rationale documented in the test. absurd_fs_out_still_releases now also asserts u32::MAX output is bit-identical to FS_OUT_MAX over burst plus release. Stray spaces in the println removed. Merged origin/dev. fmt, clippy, test debug+release, --ignored x3, doc all clean with --locked.

## [fable] 2026-12-01 18:36 UTC · decision
Gate 2 round 2 (Fable): APPROVE. Releasing assert now catches the forced-subnormal mutation (ratio ~1.5 vs bound 1.0; clean ~0.56, stable under heavy load); clamp pinned bit-identically.
