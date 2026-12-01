---
title: "Render-side stream consumer wiring (ring + ASRC + PLC + clock)"
status: "ready"
rank: 540
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["0b18ec", "8cf6ce", "a24577", "acdf5f", "ed78ef"]
created_at: "2026-12-01T17:34:46Z"
updated_at: "2026-12-01T21:38:01Z"
---
## Requirements

Split from 42cc2c at Gate 1. Wire the per-slot render-side consumer: frame ring + event queue drain (no peek: snapshot available frames, then drain events into a fixed pending buffer) + ASRC (0b18ec) + PLC core + clock recovery (a24577). Covers gap-window alignment to the ASRC window (H, φ), ASRC history refill after Reset, and concealment debt advancing at ρ.

Gate 1 for this story runs at claim time.

## Acceptance

- [ ] To be set at Gate 1 (claim time)

## [claude] 2026-12-01 19:31 UTC · context
From PR #45 Gate 2 (Fable): (a) a Concealing re-buffer can go Concealing->Priming->Streaming in one plan; key re-prime (prime_skip, clock resume) on cause/rebuffered, not before/after. (b) target_frames passed to PlcCore must be >= W_low (the Primed entry block skips the watermark), or clamp. (c) refill_history may be set on a plan not ending in Streaming.

## [opus-s4fold] 2026-12-01 18:51 UTC
From e103f6 (S4 fold): the render-side wiring is now specified in SPEC §5.3.4 (Priming exit needs both DLLs to have a point and uses the aligned start; Streaming and Concealing rows test Re-buffer → Priming first), §5.5.1 (W_low with H = 32/35/64/128), §5.5.2 (re-buffer test at block start, before the low watermark and Concealing check 1; fade-out in Streaming, debt dropped in Concealing, R kept, `rebuffers` counted, loop resumes in tracking), §5.5.3 (events are drained into a pending list each block), §5.6.3 (Start of Streaming alignment; target-change effects by state) and §5.6.4 (target_frames hysteresis updated every render block before the §5.5 state checks). Implement against them.

## [opus-s4fold] 2026-12-01 19:10 UTC
From e103f6 Gate 2 fix round 1: SPEC §5.5 now has an explicit per-block order: render DLL point, then per slot drain, target (skipped while Idle), fill, re-buffer test, state checks, PI, render. §5.3.4's Priming exit uses the arrival DLL's published `has_point` flag (§5.6.2). §5.6.3: the loop is frozen in Streaming while a known final segment is pending or either DLL has no point; a target change while frozen or Concealing leaves a pending re-acquire that is cancelled on entry to Priming or Idle. §5.5.2: the re-buffer test in Streaming also needs the arrival DLL to have a point.

## [claude] 2026-12-01 19:28 UTC · context
Depends on 88fc99 (slot ring raised to 57,600 frames) landing first.

## [claude] 2026-12-01 19:59 UTC · context
From 0b18ec Gate 1: AsrcKernel is built off the render thread; 6e253b (with 891428) owns kernel caching. Keep ring read index == Asrc::next_input(); map discard_to/refill_history to Asrc::seek, foreign Reset/format change/Stalled to Asrc::reset; check max_out against WASAPI periods. From a24577 Gate 1: use SlotClock::pre_block/post_block and RenderDll::on_block; ingest gains an ArrivalSink hook.

## [opus-spec] 2026-12-01 20:03 UTC
From 68b97d: SPEC §5.5.3 'Final segment after a re-buffer' (with the §5.3.4 Priming-row exception) adds a Priming -> Streaming exit after a re-buffer, when an EOS or a same-generation Reset is at the front of the pending list. The PLC change is story ed78ef. On that exit the consumer must NOT apply prime_skip or the Start-of-Streaming loop rules. The loop stays frozen, because a final segment is pending. The §7 M1 pause/resume resume delay is now bounded by target_ms + 2 render periods, measured to the first nonzero-gain frame of the new timeline.

## [claude] 2026-12-01 21:08 UTC · context
From PR #50 Gate 2 (Fable): (a) ρ returned by SlotClock::post_block applies to the NEXT block (one-block lag). (b) On device reopen, force a re-prime of Streaming slots rather than in-place restart (stale backlog takes ~100 s to burn off at the clamp). (c) Call ArrivalClock::set_capture_block_frames on the network thread before the first datagram of each generation. (d) After a Primed block apply plc::prime_skip and pass the adjusted read position to post_block. (e) Render side must load W and drain events before reading the DLL tuple/burst word. (f) From PR #49: re-read Asrc::next_input() after every process/seek and discard the ring to it; handle/count SeekBackward.

## [opus-spec2] 2026-12-01 21:18 UTC
From 070a65 (SPEC clock follow-ups), contract changes for the render wiring. Lines are on branch feature/070a65/spec-clock-followups.
- §5.5 step 7 and "One-block ρ lag" (~1265-1290): the ρ that `post_block` returns is used for the NEXT block (ASRC, Concealing virtual advance, event timing in PlcCore). Before a slot's first step 7, pass ρ_nom, not `SlotClock::rho()`, which starts at 1.0. The PI error uses the fill at the read position the block renders from, after discard_to, the prime skip and the Concealing-resume debt discard. Pass that R/φ to `post_block`.
- §5.6.2 "Device (re)open" (~1740-1760) and §5.3.4 (~1091): on a (re)open, any slot still in Streaming or Concealing re-primes. It enters Priming with R kept and debt dropped, with no `rebuffers` count. Do not restart the loop in place. `fs_out` may change: rebuild ρ_nom, T_block and W_low, and call `RenderDll::on_device_open(fs_out)` and `SlotClock::on_device_open(fs_out)` (the new signature from 8cf6ce).
- §5.6.4 (~1936): call `set_capture_block_frames` from the session's client_hello before the first datagram of each generation is processed.
- §5.6.2 "Reader bound" (~1722): the seqlock reader makes 5 attempts at most, then keeps the previous block's tuple. The burst word is separate.

## [opus-spec2] 2026-12-01 21:29 UTC
From 070a65 Gate 2 round 1 (supersedes the ρ-lag part of my earlier note). Lines refer to post-change docs/SPEC.md.
- §5.5 "One-block δ lag" (~1276-1305): compose ρ for each block as ρ_nom·(1+δ). Take δ from the previous step 7, ρ_nom from the fs_in bound at the block start, and the current fs_out. Never use a ρ built from the old rates after an fs_in rebind or a reopen at another fs_out. δ = 0 after a new generation or a reopen. Unless 8cf6ce makes `SlotClock::rho()` do this itself, compose from `delta_ppm()`/δ.
- Reopen re-prime (§5.6.2 ~1764-1783; §5.3.4 rows ~1029-1030): this is an ORDINARY Priming, not one entered by a re-buffer. The final-segment exit does not apply: a pending EOS or Reset discards as in Priming, and the stale tail is dropped. It is not counted in `rebuffers`.
- §5.6.3 (~1884-1893): no re-acquire while a re-buffer fade is latched. 8cf6ce fixes the clock side, but the consumer may need to pass the latched state through.
