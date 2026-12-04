---
title: "SPEC follow-ups from Mixer review (drain/hold rule, valve wording, release cap)"
status: "done"
rank: 310
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-spec4"
released: "0.1.0"
created_at: "2026-12-02T04:30:52Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

SPEC follow-ups from the PR #65 (c2fa21, Mixer) Gate 2 reviews. SPEC-only.

1. §5.3.4: the expected-generation / drain rule — after Bind(g) the renderer parks, drops Gap/EOS/frames until `Reset{g}`; a popped `Reset{g′}` whose generation equals the live `state_gen` is held (including while parked) and delivered after Bind(g′); otherwise dropped.
2. §5.3.4 valve wording (Fable ruling): "never runs the release sequence (fade, ack) for the old generation; it drops the binding at once (the renderer's park, an instant silent cut)". Replace the current "never fade, park or ack".
3. §5.3.4 near line 1119: "frames left in the ring are discarded by the next session's Reset" — now done by bind plus the drain filter.
4. §5.5: the release cap (renderer-level, min-combined with plan and gap levels; parks when the cap reaches 0 or the plan leaves Streaming; fade length `last_level + 1` frames incl. the zero frame).
5. §5.5 / TH-14: hold-while-synced instant cut as an exception (reachable only after the valve with no device open).
6. Appendix B.1: close the 40 ms render-period row (host rejects periods > 40 ms at open; mixer splits callbacks at `MIXER_MAX_BLOCK = 7680`).
7. §5.2: FTZ/DAZ is set by the callback wrapper (5380bb).
8. §5.12: a Release(g) the gate never bound publishes `gate_off = true` under the previous generation's tag (invisible to the reader).

## Acceptance

- [x] Items 1-8 applied; §4.D numbering and TH IDs stable; notes on 5380bb/9e8f77 if their contract changes

## [claude] 2026-12-02 04:35 UTC · decision
Gate 1: Fable-authored follow-ups (PR #65 Gate 2); pre-reviewed.

## [opus-spec4] 2026-12-02 04:39 UTC · handoff
Handoff (opus-spec4). SPEC-only change to docs/SPEC.md; no code touched. Line numbers are in the new file.

- Item 7, §5.2 L934-939: FTZ/DAZ set by the render host's callback wrapper at the top of every callback, before the mixer (5380bb, lanmixer_audio::denormals); lanmixer-dsp does not set them (mixer.rs has no FTZ code).
- Items 1-3, §5.3.4:
  - L1120-1131 "Render-side release": bound release fades (release cap) then parks and acks in the block it parked; silent slot parks+acks in the first block; Release(g) never bound parks and acks (MixerSlot::gate Release arm, Mixer::sub_block / Mixer::service ack after is_parked, SlotRenderer::release). Old ring frames/events dropped by Bind + drain filter (replaces "discarded by the next session's Reset").
  - L1133-1157 "Expected generation and the drain filter": parked / draining / synced modes (SlotRenderer::park, ::bind, ::drain, ::render !synced branch, ::service !synced branch, drain_limit); ring skip never past Reset{g}.at.
  - L1159-1175 "Live-generation hold": one live state_gen load after the pop; held also while parked and while synced; drain stops while held; next Bind(g') delivers first; otherwise dropped; park drops a held Reset (SlotRenderer::drain, ::bind, drain_limit). Hold-while-synced and bind-while-audible are instant cuts reachable only after the valve.
  - L1177-1186 "After the safety valve": Fable wording verbatim ("never runs the release sequence (fade, ack) for the old generation; it drops the binding at once (the renderer's park, an instant silent cut)"); Off parks (MixerSlot::gate Off arm).
- §5.5 step 2 L1353-1355: drain goes through the filter; parked/draining stops there (SlotRenderer::render).
- §5.5 render faults L1423-1425: "the one exception" -> "an exception ... the other is the session cut".
- Item 4, §5.5 L1433-1449 "Release cap": renderer-level cap, zero frame at t + last_level, cap min(F, zero_at - t) min-combined with plan, gaps, fault ramp; L+1 frames incl. zero (<= F+1); parks at the zero-frame block or the first block leaving Streaming / ending silent; parks at once if last level 0, unsynced or not Streaming; device open/loss parks (SlotRenderer::release, ::apply_gains, ::render park check, ::on_device_open).
- Item 5, §5.5 L1451-1456 "Session cut after the safety valve" + TH-14 row L2727: second TH-14 exception.
- §5.5.3 foreign-Reset bullet L1678-1685: one added sentence: through the drain filter a new generation's Reset reaches the PLC only after Bind parked the slot, so the core's foreign-Reset fade is not reached (it would otherwise contradict the new §5.3.4).
- Item 8, §5.12 L2777-2782: gate Off and Release-without-bind publish gate_off = true; the latter under the tag of the generation the gate bound last, so invisible to a reader of g (MixerSlot::publish, RenderGate::poll does not set bound on Release).
- Item 6, §6.1 L2814-2816 (new bullet: reject period > floor(0.040 x fs_out) at open, stay no-device) and B.1 row L3172 closed (5380bb rejects; mixer splits at MIXER_MAX_BLOCK = 7680, Mixer::process chunks_mut).

Stable: §4.D untouched, §5.4 step numbers untouched, §5.5 step numbers unchanged, TH IDs and headings unchanged (new bold paragraphs only).
Notes added: 5380bb (FTZ/DAZ per callback; 40 ms rejection now in §6.1/B.1), 9e8f77 (§5.12 release-without-bind telemetry is absent for g).
Not done: §2 L179 still says FTZ/DAZ lives "in the backend module that creates the render thread"; it is consistent enough with lanmixer-audio but could be tightened to "the render host's callback wrapper" if a reviewer wants.

## [fable] 2026-12-02 04:43 UTC · decision
Gate 2 (Fable): APPROVE. Every new sentence verified against mixer.rs/render.rs/slot.rs/telemetry.rs; no contradictions. Non-blocking wording: 30bf95.
