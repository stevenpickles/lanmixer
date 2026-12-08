---
title: "Loopback downmix: FLC, FRC, BC and top speakers (SPEC 4.C)"
status: "done"
rank: 50
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1"]
blocked_by: []
assignee: "claude"
created_at: "2026-12-06T23:36:39Z"
updated_at: "2026-12-08T04:34:46Z"
---
## Requirements

Split from fc1f21 (FormatUpdate and sample-rate change handling) at its Gate 1 (2026-12-06); found at the 534d97 (WASAPI loopback capture) Gate 2. Gate 1 of this story (Fable, 2026-12-06) checked it against `dev` at 4969dd2 and SPEC §4.C, §5.2, §5.9 and Appendix B.

The SPEC §4.C downmix of more than 2 channels names only FL, FR, FC, SL, SR, BL and BR. `Downmix::new` (`crates/lanmixer-audio/src/wasapi_core.rs`, the `match speaker` table after `MINUS_3_DB`) gives every other speaker `[0.0, 0.0]`, so 6.1 loses its back centre, "wide" 7.1 (FLC/FRC, mask 0xFF) loses two full channels, and 7.1.4-style beds lose the height channels.

The ruling this extends: Q4 on `d28b0b` (SPEC Appendix B.2), "7.1 downmix sums side and back channels at 0.7071 each, no normalization (the ±4.0 clamp and the limiter cover headroom)". It is silent on FLC, FRC, BC and the top speakers. The extension (fc1f21 D7, confirmed at this Gate 1) changes no result of the ruled formula and stays mask-driven and unnormalized:

```text
k = 0.7071
L = FL + k·(FC + SL + BL + FLC + TFL + TBL) + 0.5·(BC + TC + TFC + TBC)
R = FR + k·(FC + SR + BR + FRC + TFR + TBR) + 0.5·(BC + TC + TFC + TBC)
```

### Code (`crates/lanmixer-audio/src/wasapi_core.rs` only, plus one doc comment)

- Add the `SPEAKER_*` constants: FLC 0x40, FRC 0x80, BC 0x100, TC 0x800, TFL 0x1000, TFC 0x2000, TFR 0x4000, TBL 0x8000, TBC 0x10000, TBR 0x20000, and a named constant for the 0.5 coefficient next to `MINUS_3_DB`.
- In `Downmix::new`, add the match arms: FLC, TFL, TBL → `[k, 0]`; FRC, TFR, TBR → `[0, k]`; BC, TC, TFC, TBC → `[0.5, 0.5]`. LFE (0x8) and every mask bit above 0x20000 keep `[0, 0]`, and so does a channel beyond the mask's set bits.
- Unchanged, and the diff must not touch them: `Converter::deliver` (the per-packet loop), `Converter::new`, the pass-through of 1 and 2 channels, the no-mask rule (channels 0 and 1), `classify_capture_format`. The gain table is still built once at open; nothing new runs on the capture thread, so the real-time rules (PLAN §6 item 11) are met by construction. No clamp and no normalization in the client.
- Update the doc comments that quote the old formula or its drop rule: `Downmix::new`, the `MINUS_3_DB` constant if its wording needs it, and the `# Format` paragraph of `win_capture.rs` (it stays correct, "LFE dropped, no normalization"; touch it only if the wording becomes wrong).

### SPEC (`docs/SPEC.md`)

- §4.C: replace the formula with the one above and rewrite the paragraph after it. It must say: a term whose speaker is absent from the channel mask is omitted; LFE and any speaker above `SPEAKER_TOP_BACK_RIGHT` are discarded; the FL, FR, FC, SL, SR, BL, BR terms are *Ruled (Q4)* and the FLC, FRC, BC and top-speaker terms are *Provisional* (Appendix B.1); there is no normalization.
- §4.C headroom sentence: the present text ("the server's ±4.0 ingest clamp (§5.2) and the limiter (§5.9) cover the headroom") was written for at most 7.1, whose largest per-side gain sum is 1 + 3k = 3.12 (+9.9 dB), below the clamp. State the new bounds: 7.1.4 sums to 1 + 5k = 4.54 (+13.1 dB) per side and a mask with every speaker of the formula to 1 + 6k + 4·0.5 = 7.24 (+17.2 dB), so a layout with more than 7.1's speakers can exceed ±4.0 when its channels are near full scale and in phase; the ingest clamp then hard-limits that sample at ±4.0 before the limiter. Below ±4.0 the limiter alone handles the level, as before.
- Appendix B.1: add a row "Downmix of speakers outside the Q4 ruling (**PROVISIONAL**; story `04d651`, fc1f21 D7)" with the coefficients, the two gain sums above, and section §4.C. The B.2 Q4 row is a record of the ruling and is not edited.

Out of scope: any change to the 5.1 and 7.1 (side + back) results; normalization or a client-side limiter; LFE; a NaN or Inf on a discarded channel (it already reaches the output as NaN through `s × 0.0`, and the server's §5.2 sanitize zeroes it); hardware runs (machine A's endpoints are stereo, so this story is unit-tested only).

## Acceptance

All tests are unit tests in the `wasapi_core.rs` test module, using `downmix_frame`. `k` = `FRAC_1_SQRT_2`.

- [x] `downmix_5_1_back`, `downmix_5_1_side`, `downmix_7_1`, `downmix_without_a_mask_takes_channels_0_and_1` and `downmix_stereo_pass_through_and_mono` pass with no change to their bodies
- [x] New test `downmix_6_1_back_centre`: mask 0x70F, 7 channels in mask order FL FR FC LFE BC SL SR; a unit impulse on BC (index 4) gives [0.5, 0.5], one on SL (index 5) gives [k, 0], one on LFE gives [0, 0]; and mask 0x13F (FL FR FC LFE BL BR BC) with `[1, 2, 4, 100, 8, 16, 50]` gives [1 + 4k + 8k + 25, 2 + 4k + 16k + 25]
- [x] New test `downmix_7_1_wide`: mask 0xFF, 8 channels FL FR FC LFE BL BR FLC FRC; unit impulses on FLC (index 6) and FRC (index 7) give [k, 0] and [0, k]
- [x] New test `downmix_height_channels`: mask 0x2D63F, 12 channels FL FR FC LFE BL BR SL SR TFL TFR TBL TBR; unit impulses on TFL and TBL give [k, 0], on TFR and TBR give [0, k]; and mask 0x12803, 5 channels FL FR TC TFC TBC; unit impulses on TC, TFC and TBC each give [0.5, 0.5]
- [x] New test `downmix_7_1_4_full_scale_is_not_normalized`: mask 0x2D63F with all 12 channels at 1.0 gives L = R = 1 + 5k (4.5355, within 1e-5): the client neither normalizes nor clamps
- [x] `downmix_drops_speakers_outside_the_spec_formula` is rewritten: mask 0x4000B (FL FR LFE and bit 0x40000), 4 channels `[1, 2, 100, 50]` gives [1, 2]; only LFE and bits above 0x20000 are dropped
- [x] `git diff dev -- crates/` shows changes only in `wasapi_core.rs` (constants, the `Downmix::new` match and its docs, tests) and at most a doc comment in `win_capture.rs`; `Converter::deliver` is not changed
- [x] SPEC §4.C shows the new formula, marks the new terms *Provisional*, and states the 3.12, 4.54 and 7.24 gain sums and what happens above ±4.0; Appendix B.1 has the provisional row; the B.2 Q4 row is unchanged
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` pass
- [x] A `## Changelog` section in this story (one sentence for users, for example: "Loopback capture of 6.1, wide 7.1 and height-channel layouts now keeps the back centre, front-centre pair and top speakers in the stereo downmix instead of dropping them.")

## Changelog

Loopback capture of 6.1, wide 7.1 and height-channel layouts now keeps the back centre, front-centre pair and top speakers in the stereo downmix instead of dropping them.

## [fable] 2026-12-07 00:47 UTC · decision
Gate 1 (Fable, 2026-12-06): APPROVE for kickoff. No split (one small PR: a coefficient table, tests, SPEC text). Model stays sonnet. Checked against dev 4969dd2.

D1. The earlier ruling is Q4 on d28b0b (answered 2026-12-01; SPEC Appendix B.2 and the "Ruled (Q4)" mark in §4.C): "7.1 downmix sums side and back channels at 0.7071 each, no normalization (the ±4.0 clamp and the limiter cover headroom)". It names FL, FR, FC, SL, SR, BL, BR and LFE only. The extension (fc1f21 D7: FLC, FRC, TFL, TFR, TBL, TBR at 0.7071 to their side; BC, TC, TFC, TBC at 0.5 to both; LFE dropped; no normalization) changes no ruled coefficient and no 5.1 or 7.1 result, and keeps the ruling's two principles (surround members at −3 dB, no normalization). It does not contradict the ruling. The new terms are Provisional in B.1; the ruled terms keep their Ruled (Q4) mark.

D2. Headroom. The ruling's reason holds in a weaker form for the new layouts, and the SPEC must say so. Per-side gain sums: 5.1 2.41, 7.1 3.12 (+9.9 dB), 7.1.4 4.54 (+13.1 dB), every formula speaker 7.24 (+17.2 dB). Up to 7.1 the sum is below the server's ±4.0 ingest clamp (§5.2), so only the limiter (§5.9) acts. Above 7.1 a sample can pass ±4.0 only when the channels of one side are in phase and near full scale (7.1.4 needs all six at 0.88 or more); the ingest clamp then hard-limits it, and the limiter and final clamp still bound the output at the ceiling. That is bounded and safe, the ruling names the clamp as part of the cover, and real programme material does not do this, so it is accepted as provisional rather than adding normalization (which the ruling excludes and which would change 5.1/7.1 levels). The client does nothing to samples above 1.0: no clamp in the capture converter or the sender; f32 goes on the wire as is. Recorded as Q1 for the human, not blocking.

D3. Real-time. The change is confined to `Downmix::new`, which runs at open and already allocates the gain table there. `Converter::deliver` (the capture-thread loop) is not touched: same per-frame multiply-add over the gain table, no allocation, lock or branch added. Acceptance pins this with a diff check.

D4. Tests are unit-level only (machine A's endpoints are stereo; no multi-channel hardware). Corrections to the split text: mask 0x70F orders its channels FL FR FC LFE BC SL SR (BC is bit 0x100, before SL 0x200), not "... SL SR BC"; the TC/TFC/TBC case gets a concrete mask (0x12803); the dropped-bits case gets a concrete mask (0x4000B); a full-scale 7.1.4 test (1 + 5k) pins "no normalization, no client clamp"; the 0x13F case of the old drop test moves into the 6.1 test with BC at 0.5.

D5. Out of scope, noted: a NaN or Inf on a dropped channel (LFE) already becomes NaN on both outputs (`s × 0.0`); the server's ingest sanitize zeroes it. Not changed here.

## [fable] 2026-12-07 00:47 UTC · question
Downmix of speakers the Q4 ruling did not cover (provisional, work proceeds on it): FLC, FRC, TFL, TFR, TBL, TBR at 0.7071 to their own side; BC, TC, TFC, TBC at 0.5 to both sides; LFE dropped; no normalization. Consequence: a 7.1.4 source can sum to 4.54 per side (every speaker: 7.24), above the server's ±4.0 ingest clamp, so in-phase near-full-scale content on all channels of a side is hard-limited at ±4.0 before the limiter (7.1 and smaller stay below the clamp at 3.12). Accept the coefficients and that headroom behaviour, or prefer something else (for example height channels at 0.5, or normalization for layouts above 7.1)?

## [sonnet-worker] 2026-12-07 00:54 UTC · handoff
Files: crates/lanmixer-audio/src/wasapi_core.rs (10 SPEAKER_* constants, MINUS_6_DB, Downmix::new arms and docs, tests), docs/SPEC.md (4.C formula, paragraph, headroom bounds 3.12/4.54/7.24; B.1 provisional row; B.2 untouched). Converter::deliver, Converter::new, classify_capture_format and win_capture.rs untouched.
Tests: new downmix_6_1_back_centre, downmix_7_1_wide, downmix_height_channels, downmix_7_1_4_full_scale_is_not_normalized; downmix_drops_speakers_outside_the_spec_formula rewritten; the five named existing tests unchanged. cargo test --workspace all green (lanmixer-audio 156 passed), fmt, clippy -D warnings and doc -D warnings clean.
Unmet: none. Q1 (coefficients and headroom) still open for the human; coefficients implemented as written and marked provisional.

## [fable] 2026-12-07 01:02 UTC · decision
Gate 2 (fresh Fable, PR #104 head 0b1ae7c, 2026-12-07): APPROVE, no blocking findings. Checked: the ten new speaker bits against ksmedia.h; `Downmix::new` still walks mask bits in ascending order, only match arms added; every test mask decoded by hand (0x70F, 0x13F, 0xFF, 0x2D63F, 0x12803, 0x4000B, full-scale 7.1.4 = 4.5355); the five existing tests untouched; Q4 row and "Ruled (Q4)" mark unchanged, new terms marked Provisional in §4.C, B.1 and the code; SPEC sums 3.1213, 4.5355, 7.2426 correct; the ±4.0 statement matches `SAMPLE_LIMIT` and `sanitize` in `lanmixer-dsp/src/ingest.rs`; nothing on the capture-thread path changed. CI green; local fmt, clippy, doc and workspace tests pass. Non-blocking, no change needed: the branch was behind dev by PR #103 (trial merge clean; merge watcher updates it and CI reruns), and no test puts an impulse on FC or the ruled channels within the new masks (a mis-indexed table is still caught by `downmix_7_1` and the full-scale test). Q1 (coefficients) stays open for the human; the values ship marked provisional.

## [orchestrator] 2026-12-08 04:34 UTC · decision
Human answer to Q1 (2026-12-07): accept as is. The provisional coefficients stand (FLC, FRC and the four side heights at 0.7071 to their own side; BC, TC, TFC, TBC at 0.5 to both; LFE dropped; no normalization), including that an all-channel near-full-scale 7.1.4 source can reach the ±4.0 ingest clamp. The "provisional" marking in SPEC 4.C and B.1 can be dropped by a later doc change.
