---
title: "Control decoder alloc-bound doc/test nits (2c49b9)"
status: "done"
rank: 140
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-allocnits"
released: "0.1.0"
created_at: "2026-12-01T18:44:26Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Doc/test follow-ups from the Gate 2 review of PR #40 (2c49b9), `crates/lanmixer-protocol/src/control.rs` / `control_tests.rs`:

1. Module doc: the growing buffer is serde_json's scratch buffer, which also grows for escaped keys and escaped retained strings — not only for deep nesting. Fix the sentence.
2. Module doc: '3 to 5 allocations for a non-hello frame' is wrong for goodbye (reason + message + deep nesting measures 8/16). Correct the bound.
3. `hostile_frames_allocate_little`: add an escaped-unknown-key hello shape (reviewer measured 14 allocs / 27 reallocs vs the asserted 24) and a goodbye shape; set honest asserted bounds for each.
4. If the fuzz seed-sync test or seeds are affected by the version-first change, regenerate per CONTRIBUTING.

## Acceptance

- [x] Items 1–4 done
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 18:47 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).

## [sonnet-allocnits] 2026-12-01 18:51 UTC · handoff
Items 1-4 done in control.rs / control_tests.rs; no manifest, lock or SPEC changes. Gates (all --locked, Windows MSVC): fmt --check, clippy --workspace --all-targets -D warnings, test --workspace debug and --release, RUSTDOCFLAGS=-D warnings doc --no-deps all clean.
1-2: module doc now says the scratch buffer also grows for escaped keys and escaped retained strings, and lists per-shape bounds (ping 3/0 to 5/16, goodbye 8/16, hello 14/24) instead of the wrong "3 to 5 for non-hello".
3: hostile_frames_allocate_little gains hello_esc (valid hello + one ~3 KiB unknown key of 500 \u0041 escapes) and goodbye (BYE + 1900-deep unknown field), each with its own bound; the shared fallback is now unreachable!().
Measured allocs/reallocs (identical debug and release, 4096 B frames) and asserted bounds: deep 5/16 (<=5/16), wide 3/0 (<=3/0), keys 5/0 (<=5/0), dupes 3/0 (<=3/0), foreign 3/0 (<=3/0), hello 14/24 (<=14/24), hello_esc 14/18 (<=14/18), goodbye 8/16 (<=8/16). Note my hello_esc shape differs from the reviewer's (14/27), so its reallocs are 18.
4: tests/fuzz_seeds.rs runs and passes; seeds unaffected, nothing regenerated.

## [sonnet-allocnits] 2026-12-01 18:58 UTC · handoff
Gate 2 fixes: merged origin/dev; hostile_frames_allocate_little now asserts the reviewer's worst case (hello + key of 513 escaped newlines, 512 literals, one more escape, 1024 literals). Measured allocs/reallocs: hello_esc 14/27, welcome_esc 7/27, goodbye_esc 8/18, ping_esc 5/18, format_esc 5/18 (plus earlier deep 5/16, wide/dupes/foreign 3/0, keys 5/0, hello 14/24, goodbye 8/16). Module doc has the worst-case table, 9 reallocs per pass max (8 from nesting), accepted vs rejected-frame figures; goodbye comment fixed; exact-bounds-change-on-bump comment added. All gates clean --locked. Story stays in review.

## [fable] 2026-12-01 19:02 UTC · decision
Gate 2 round 2 (Fable): APPROVE. Every asserted bound equals the measured worst case; doc table and rejected-frame figures re-measured and correct. Minor nits (pong unasserted; ping rejected figure needs last_rtt_us as string) accepted.
