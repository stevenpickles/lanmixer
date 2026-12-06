---
title: "Loopback downmix: FLC, FRC, BC and top speakers (SPEC 4.C)"
status: "ready"
rank: 590
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-06T23:36:39Z"
updated_at: "2026-12-06T23:36:39Z"
---
## Requirements

Split from fc1f21 (FormatUpdate and sample-rate change handling) at its Gate 1 (2026-12-06); found at the 534d97 (WASAPI loopback capture) Gate 2. The SPEC §4.C downmix of more than 2 channels names only FL, FR, FC, SL, SR, BL and BR. The loopback converter (`crates/lanmixer-audio/src/wasapi_core.rs`, the `Downmix` coefficient table near `MINUS_3_DB`) drops every other speaker like LFE, so 6.1 loses its back centre, "wide" 7.1 (FLC/FRC instead of side channels) loses two full channels, and Atmos-style beds lose the height channels.

Gate 1 decision (Fable, fc1f21 D7; the Q4 ruling of `d28b0b` fixed side and back at 0.7071 with no normalization and did not cover these speakers): extend the formula, keep it mask-driven and unnormalized.

```text
k = 0.7071
L = FL + k·(FC + SL + BL + FLC + TFL + TBL) + 0.5·(BC + TC + TFC + TBC)
R = FR + k·(FC + SR + BR + FRC + TFR + TBR) + 0.5·(BC + TC + TFC + TBC)
```

- A term whose speaker is absent from the channel mask is omitted. LFE (0x8) is still discarded. Mask bits above `SPEAKER_TOP_BACK_RIGHT` (0x20000) are discarded.
- Windows mask bits: FLC 0x40, FRC 0x80, BC 0x100, TC 0x800, TFL 0x1000, TFC 0x2000, TFR 0x4000, TBL 0x8000, TBC 0x10000, TBR 0x20000.
- Unchanged: 1 and 2 channels pass through; a format without a mask takes channels 0 and 1; no normalization (the server's ±4.0 ingest clamp and the limiter cover the headroom); the scratch buffer is allocated at open and the per-packet conversion does not allocate.
- SPEC §4.C: replace the formula and its paragraph; add a row to Appendix B.1 ("Downmix of speakers outside the Q4 ruling", provisional, this story). Update the `win_capture.rs` and `wasapi_core.rs` doc comments that quote the old formula.

Out of scope: any change to the 5.1 and 7.1 (side + back) results; normalization; LFE.

## Acceptance

- [ ] `downmix_5_1_back`, `downmix_5_1_side` and `downmix_7_1` (`wasapi_core.rs` tests) pass unchanged
- [ ] New test `downmix_6_1_back_centre`: mask 0x70F (FL FR FC LFE SL SR BC), a unit impulse on BC gives L = R = 0.5, and one on SL gives [0.7071, 0]
- [ ] New test `downmix_7_1_wide`: mask 0xFF (FL FR FC LFE BL BR FLC FRC), unit impulses on FLC and FRC give [0.7071, 0] and [0, 0.7071]
- [ ] New test `downmix_height_channels`: a 7.1.4 mask (0x2D63F), unit impulses on TFL, TFR, TBL, TBR give 0.7071 on their own side only; a mask with TC, TFC, TBC gives 0.5 on both sides for each
- [ ] `downmix_drops_speakers_outside_the_spec_formula` is rewritten: only LFE and bits above 0x20000 are dropped
- [ ] SPEC §4.C shows the new formula; Appendix B.1 has the provisional row
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `cargo doc` with `-D warnings` pass
- [ ] A `## Changelog` section in this story (one sentence for users)
