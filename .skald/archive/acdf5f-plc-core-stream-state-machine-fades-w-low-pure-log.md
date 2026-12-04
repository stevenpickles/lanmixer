---
title: "PLC core: stream-state machine, fades, W_low (pure logic)"
status: "done"
rank: 150
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["42cc2c"]
assignee: "opus-plc"
released: "0.1.0"
created_at: "2026-12-01T17:34:46Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Split from 42cc2c at Gate 1. Implement in `crates/lanmixer-dsp/src/plc.rs` the render-side concealment logic of SPEC §5.5 as pure, allocation-free logic that moves no audio:
- fade envelope with `F = round(fs_out × 0.002)` frames and the min-of-two-ramps rule for overlapping fades;
- `W_low` in the §5.5.1 integer form, with `H` as a parameter;
- the stream-state decision machine (Priming / Streaming / Concealing / Stalled / Idle) with the §5.5.2 per-block check order, setting `restart_request` when entering Stalled;
- EOS/Reset handling per §5.5.3 (including Priming and the watermark exemption up to a pending `at`).

Inputs per render block: `rho`, `target_frames`, `H`, `B` (block size), available frames, pending events. Owns TH-14 and the "2 ms ramp" and "stall fades out / resume fades in" acceptance from the original 42cc2c.

Gate 1 for this story runs at claim time (it should incorporate the S4 outcome if available).

## Acceptance

- [x] Only `crates/lanmixer-dsp/src/plc.rs` changes; no manifest, `ingest.rs` or `ringbuf.rs` edits
- [x] `fade_frames(fs_out)` gives 88 / 96 / 192 / 384 (44.1/48/96/192 kHz)
- [x] `w_low_frames(fs_in, fs_out, B, H)` in the u64 integer form gives 608, 256, 562, 1216, 2432 (192 k → 48 k, B 480), and 611 for 48 k → 44.1 k, B 441, H 35 (exact product must not round up)
- [x] TH-14 holds structurally: over seeded random event/command sequences (B ∈ {48, 128, 480, 1024}, all four F), consecutive gains differ by ≤ 1/F (checked on integer numerators), and gain is 0 in every non-Streaming state
- [x] §5.5.2 order table tests: late burst tail + EOS resumes (check 1 before check 2); EOS with `at ≤ R + debt` → Idle; Reset → Priming; debt > G → Stalled, discards to W, reports `restart_request = generation` exactly once, incl. while frames keep arriving
- [x] Final-segment exemption: no Concealing while `R < at`; fade reaches 0 at `at`; a segment shorter than 2F uses the min of the two ramps and never reaches unity
- [x] EOS and Reset handled in all five states; a foreign-generation Reset rebinds; the EOS-marker timeline in Priming goes Idle
- [x] Re-buffer input: Streaming → fade → Priming and Concealing → Priming, R kept, counted once; ignored in other states and during a final segment
- [x] Priming exit needs `avail ≥ target_frames` and `clocks_ready`
- [x] Every public entry point runs under `assert_no_alloc` and never panics for any input (non-finite or ≤ 0 `rho`, `at < R`, full pending buffer)
- [x] Handoff lists differences against the merged e103f6 SPEC text (re-read §5.5 and §5.3.4 before Gate 2)

## Gate 1 decisions (Fable)

1. Do not wait for e103f6: implement against `docs/design/clock-asrc.md` plus the binding corrections in story e103f6 (`skald show e103f6`). The re-buffer predicate stays outside this module as a boolean input.
2. API: `PlcCore::push_event(IngestEvent)` into a fixed buffer of `SLOT_EVENT_CAPACITY`, and `block(&BlockInput) -> BlockPlan`. Input: `w` (snapshot taken before the drain, per 42cc2c decision 13), `r`, `phi`, `rho`, `b`, `target_frames`, `h`, `clocks_ready`, `rebuffer`; `W_low` computed inside. Plan: `discard_to: Option<u64>` before rendering with `refill_history`; `render_frames` then `silent_frames` (prefix and suffix suffice); `discard_after`; state before/after with cause; `underrun`, `rebuffered`, `restart_request: Option<u32>`; `rebind: Option<(generation, fs_in, channels, epoch)>`; untouched `Gap`s passed through. Gains via `gains(&mut [f32])` or a per-frame call. The module is pure; 6e253b calls `StreamShared::request_restart`.
3. Position mapping: one canonical `out_frames_until(r, phi, rho, x)` = smallest k with `r + floor(phi + rho·k) ≥ x`. 6e253b proves the ASRC agrees.
4. Fade envelope: integer level 0..=F, gain = level/F; `fade_in`, `fade_out`, `fade_out_by(deadline)`; gain = min of up and down ramps; a started fade-out is latched (never re-timed when `rho` changes); no instant cut — a foreign-generation Reset, or an event with `at ≤ R` while audible, fades over F first. When B < F the fade spans blocks; Concealing or Priming begins when the level reaches 0.
5. Debt: f64, `+= rho × silent frames`. G reuses `ingest::gap_limit_frames`.
6. `StreamState` (five variants) lives in `plc.rs`. Clock freeze/resume is derived by 6e253b from reported transitions. Provide pure helper `prime_skip(fill_minus_target, avail, w_low)`.
7. Tests in-module only, local seeded PRNG, a model consumer advancing `R` by `floor(phi + rho·n)`. No new dependencies.

## Out of scope

- Gap fade alignment, ASRC history refill, ring/queue I/O (6e253b); the re-buffer predicate, target and DLLs (a24577); atomic telemetry (a34ce8); Releasing and device loss (891428); 5 ms strip ramps.

## [fable] 2026-12-01 18:39 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance and decisions in body; implement now against the S4 note + e103f6 binding corrections.

## [opus-plc] 2026-12-01 19:00 UTC · handoff
Handoff (opus-plc): PLC core in `crates/lanmixer-dsp/src/plc.rs` (only file changed; origin/dev merged).

## API
- Pure helpers: `fade_frames(fs_out)`; `w_low_frames(fs_in, fs_out, b, h) -> u64` (exact integer form, u128 intermediate so no u32 input overflows, saturating); `out_frames_until(r, phi, rho, x)` (canonical mapping: smallest k with r + floor(phi + rho*k) >= x; closed form plus predicate fix-up, brute-force checked); `prime_skip(fill_minus_target, avail, w_low) -> f64`.
- `StreamState` (5 variants), `Cause` (Primed, Resumed, LowWatermark, Rebuffer, EndOfStream, Reset, DebtLimit), `Seek {to, phi}`, `Rebind {generation, fs_in, channels, epoch, new_session}`, `Pushed`.
- `PlcCore::new(fs_out)` starts Idle and unbound (silence, consumes nothing until the first Reset). `push_event(IngestEvent) -> Pushed`: Reset/EOS go into a fixed ring of `SLOT_EVENT_CAPACITY`. If it is full, an EOS is dropped and a Reset replaces the newest entry (never the front); both are counted in `dropped_events()`.
- `block(&BlockInput) -> BlockPlan`. Input: `w` (snapshot before drain), `r`, `phi`, `rho`, `b`, `target_frames`, `h`, `clocks_ready`, `rebuffer`. Plan, executed in order: `discard_to: Option<Seek>` + `refill_history` (set on every entry to Streaming); `render_frames` then `silent_frames` (render prefix, silent suffix); `zero_from` (inputs >= this read as zeros, final segment); `discard_after` (skip to x if R < x, phi = 0). Also `before`/`after`/`cause` (last change), `underrun` (entry to Concealing), `rebuffered`, `restart_request: Option<u32>`, `rebind`, `rho` (sanitized; render with it). Gains: `plan.level(k)` (integer numerator), `plan.gain(k)`, `plan.gains(&mut [f32])`.
- Fade envelope: integer level = min(up ramp, down ramp). The down ramp is latched as an absolute output frame `zero_at = max(deadline, now + current level)`. It never cuts instantly and is never re-timed by rho. The state leaves Streaming in the block that contains the first level-0 frame, so a non-Streaming plan always ends silent. Debt is f64, `+= rho * silent frames`; G = `ingest::gap_limit_frames`.

## Behaviour notes for 6e253b
- Streaming acts only on the front pending event. A same-generation Reset or EOS fades to 0 at `z = out_frames_until(R, phi, rho, at)` (final segment: watermark and re-buffer ignored, `zero_from = at`). A foreign-generation Reset fades out now from the current level, then goes to Priming. An event with at <= R also fades over the current level first.
- In silent states (Priming/Stalled/Idle), all pending events are applied in order. Discards are clamped to the `w` snapshot and repeated in later blocks (e.g. a Reset.at beyond W).
- Concealing order: final-segment resume; re-buffer (-> Priming, R kept, debt dropped); watermark resume (`avail - debt >= W_low`); EOS -> Idle / Reset -> Priming; debt > G -> Stalled. Stalled seeks to w and sets `restart_request = generation` once, on entry.
- A resume seeks to `R + floor(phi + debt)` and puts the fraction in phi. A final-segment resume may seek past the `w` snapshot: the frames before `at` are physically in the ring, because the event is pushed after them, and the consumer's ring skip saturates.
- Priming exit: `clocks_ready && start <= w && w - max(R, Reset.at) >= target_frames`. The plan seeks to the timeline start, and 6e253b applies `prime_skip` on top (the core has no fill input).
- At the end of a final segment, R may overshoot `at` by up to ceil(rho) frames; `zero_from` keeps the next timeline out of the ASRC.

## Tests (in-module; every core call is under assert_no_alloc)
There are 24 tests:
- fade_frames table.
- W_low values: 608/256/562/1216/2432, the exact 611, and totality.
- out_frames_until against brute force, 20k cases.
- prime_skip clamps.
- Idle-equivalent start.
- Priming exit needs both target and clocks_ready.
- Discard up to a future Reset.at.
- W_low fade over exactly F, with debt; multi-block at B=48.
- Concealing resume: seek and fade-in.
- debt > G -> Stalled: seek to W, exactly one restart request while a trickle keeps arriving, then Reset -> Priming.
- Late burst tail + EOS resumes (check 1 before check 2).
- EOS at <= R+debt -> Idle.
- Reset from Concealing -> Priming.
- Final segment exempt: level 1 at z-1 and 0 at z, for 4 B/rho combinations.
- Short segment peaks at 75 < F (min of the ramps).
- Event at <= R fades over F.
- EOS and Reset (same and foreign generation) in all five states; no instant cut for a foreign Reset in Streaming.
- EOS-marker timeline in Priming -> Idle.
- Re-buffer from Streaming and from Concealing (R kept, counted once); ignored in Priming/Stalled/Idle and in final segments.
- Hostile inputs: NaN/inf/<=0 rho, bad phi, r > w, u64::MAX indices, b = 0 and u32::MAX, fs_in 0.
- Full pending buffer.

TH-14 property test:
- Matrix: seeds {1, 2, 42, 0x5EED_0001} x fs_out {44.1, 48, 96, 192 kHz} x B {48, 128, 480, 1024}, 1500 blocks each.
- The random writer produces bursts, stalls, gaps, EOS, epoch and rate Resets, new sessions, EOS-marker timelines, events drained after the snapshot, and restart handling.
- The model consumer advances R by floor(phi + rho*n).
- Checked per frame: |dlevel| <= 1 on integer numerators, including across blocks; level 0 in silent frames and at the end of every non-Streaming block; f32 gains equal level/F; plus structural invariants.
- Coverage asserts every state and cause, restarts, new sessions and multi-block fades.
- `LANMIXER_PLC_SEED=<u64>` adds a 5000-block matrix. 41 extra seeds (1000..1040) passed in release, and 3 more in debug (including u64::MAX).

## SPEC differences
e103f6 is NOT merged yet (status ready). origin/dev, including 5bd3a9's SPEC round 2, was merged here; §5.3.4 and §5.5 are unchanged by it. Differences against the current SPEC §5.5 plus the e103f6 binding corrections and S4 §8:
1. §5.5.3 "peeks at the event queue": replaced by snapshot W, then drain into a pending buffer (42cc2c decision 13). Gaps are not stored: `push_event` returns them untouched (`Pushed::Gap`) rather than the plan listing them. This deviates from Gate 1 decision 2, but keeps BlockPlan Copy and fixed-size. Since `at` is absolute, 6e253b drops gaps below a discard.
2. Re-buffer (S4 §8.9; binding "re-buffer only when needed"): the predicate is an input. The SPEC does not give its place in the Concealing order. Here it comes after the final-segment arm of check 1 and before the watermark arm. e103f6 should state this.
3. Priming exit (S4 §8.9): `avail >= target_frames && clocks_ready`, with avail measured from max(R, Reset.at). The excess discard is `prime_skip`, applied by the caller. §5.3.4 still says only "available frames >= target frames".
4. No instant cut (Gate 1 decision 4): §5.5.3 says a foreign-generation Reset discards and goes to Priming. Here it first fades over the current level when audible, as does an event with at <= R in Streaming. §5.5.3 should say so.
5. "Fade-out reaching 0 at at" is implemented as: the first output frame whose position (canonical mapping) is >= at has level 0. Because the fade is latched, a later rho change can leave R slightly before or after `at`; `discard_after` and `zero_from` cover both cases.
6. §5.5.2 check 1, final-segment arm: compares `at > R + phi + debt` (the fractional position), not `R + debt`.
7. Re-buffering before first lock: not decided here (input predicate, a24577).
8. Full pending buffer (the SPEC is silent; practically unreachable): the newest Reset is kept and an EOS is dropped.

## [opus-plc] 2026-12-01 19:13 UTC
Gate 2 fixes (opus-plc), after merging origin/dev:
- B1: Priming never exits in a block that rebound (`plan.rebind.is_some()`). The caller's rho/target/H/clocks_ready belong to the old binding, so Priming holds for at least one block after any Reset (Idle/Stalled/Priming/Concealing -> Reset). Table test `rebind_block_never_exits_priming` fails without the fix. The TH-14 property test now asserts that no plan has `Primed` with `rebind`, and that `rebind` implies `after != Streaming`.
- N1: a re-buffer during a latched low-watermark fade switches the target Conceal -> Rebuffer and keeps the fade timing (`rebuffer_during_latched_watermark_fade_retargets_it`, B = 48).
- N2: the re-buffer arm (Concealing, and the N1 retarget) applies only when the front pending event is absent or a foreign-generation Reset (`rebuffer_in_concealing_only_without_a_known_end`).
- N3: new tests `rebuffer_is_tested_before_the_watermark_in_streaming` and `checks_2_and_3_run_before_the_debt_limit`. The property test's model consumer now asserts that rendering never passes the `w` snapshot outside a final segment (no clamp).
- N4: `rho` is clamped to nominal x [0.5, 2]; a non-finite or non-positive rho uses the nominal ratio (documented on `BlockPlan::rho`; test `absurd_rho_is_clamped_to_half_and_double_nominal`).
- N5 (corrects the earlier handoff): when the fade cannot end exactly at `at` (a foreign-generation Reset, or an event seen with less than a fade's notice, including at <= R), it runs over the current level. R can then pass `at` by up to F*rho frames, not ceil(rho): up to 2 ms of the next timeline's head is consumed as zeros (documented on `BlockPlan::zero_from`).

For 6e253b:
- Gap ramps must combine with `plan.level(k)` by taking the min of the integer levels, never by multiplying gains.
- Apply `prime_skip` in the Primed block, between `discard_to` and the render.

Verified with --locked: fmt, clippy -D warnings, test (debug and release), doc -D warnings. Results: 31 plc tests. TH-14 passed with the built-in seeds plus 42 extra seeds in release (2000..2040 and u64::MAX) and 2 in debug.

## [opus-plc] 2026-12-01 19:22 UTC
S4-fold review follow-ups (opus-plc). origin/dev was merged before this; it brought nothing new.
1. Re-buffer counting is now the same in Streaming and Concealing. A foreign-generation Reset at the front of the pending list does not block the re-buffer input. In Streaming, the fade still starts from the current level (zero_from = at), but its target becomes Rebuffer: the plan counts rebuffered = true and goes to Priming with R kept, and the foreign Reset is applied in the next block (rebind, discard before at). A re-buffer arriving during an already latched foreign-Reset fade retargets it the same way. A same-generation Reset or an EOS still blocks re-buffer. Covered by the test foreign_reset_does_not_block_rebuffer_in_streaming, which fails without the fix.
2. Fixed the comment for check 2: at <= R + phi + debt.
3. Priming hold is unchanged in code. The docs (silent_exit and BlockPlan::rebind) now say there is no Priming exit in the block that applies a rebind.
4. Front-only handling is unchanged.
5. dropped_events is documented as SPEC §5.12 pending_overflow. Gap-drop-on-overflow is the consumer's (6e253b) rule.
Verified with --locked: fmt, clippy -D warnings, test (debug and release), doc -D warnings. The TH-14 test passed with 5 extra seeds in release. There are 32 plc tests.

## [fable] 2026-12-01 19:31 UTC · decision
Gate 2 round 2 (Fable): APPROVE. B1, N1-N5 fixed; foreign-Reset+re-buffer path traced and probed; conforms to final §5.5/§5.3.4 (d6c4625); 7/7 mutations caught. Non-blocking: 99844c (tests/docs), notes on 6e253b and 68b97d.

## [opus-s4fold] 2026-12-01 18:51 UTC
From e103f6 (S4 fold): SPEC §5.5.1 now fixes H = ceil(64·max(1, fs_in/fs_out)/2) (examples: W_low 608 / 256 / 562 / 1216); §5.3.4 adds Re-buffer → Priming (tested first) to the Streaming and Concealing rows and the Priming exit condition (both DLLs have a point, aligned start per §5.6.3); §5.5.2 specifies the re-buffer test and action (predicate PROVISIONAL, Appendix B.1); §5.5.3 drains events into a pending list instead of peeking. Implement against them.

## [opus-s4fold] 2026-12-01 19:10 UTC
From e103f6 Gate 2 fix round 1: SPEC §5.5 now opens with the per-block order (drain, target, fill, re-buffer test, state checks, PI, render). §5.5.2's re-buffer test in Streaming also requires the arrival DLL to have a point. The Priming exit (§5.3.4) checks the published `has_point` flag of both DLLs.

## [opus-s4fold] 2026-12-01 19:11 UTC
From e103f6 fix round 1 (items from the acdf5f Gate 2 review), now in SPEC:
- §5.5.2 check 1: the final-segment test uses R + φ + debt; check 2 matches.
- §5.5.2 re-buffer: the test also runs during a low-watermark fade-out. A pending EOS or same-generation Reset excludes it in both Streaming and Concealing. A foreign-generation Reset at the front of the pending list does not.
- §5.5.3 pending-list overflow: EOS dropped, Gap dropped, newest Reset kept (it replaces the newest entry), counted as `pending_overflow`.
- §5.5.3 canonical position: P_k = R + φ + ρ·k. Fades are latched, and R may pass `at` by up to F·ρ frames, consumed as zeros.
- §5.5.3 envelopes are integer levels 0…F combined by minimum, never multiplied.
- §5.5.3 a foreign-generation Reset, or a late event (at ≤ R) while audible, fades out over F from the current level; there is no instant cut.
- §5.3.4/§5.5.3: Priming is held for at least one block after any Reset rebind.
