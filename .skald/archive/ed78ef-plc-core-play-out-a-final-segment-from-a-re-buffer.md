---
title: "PLC core: play out a final segment from a re-buffered Priming"
status: "done"
rank: 220
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: ["68b97d"]
assignee: "opus-plc2"
released: "0.1.0"
created_at: "2026-12-01T20:02:43Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

SPEC §5.3.4 (Priming row exception) and §5.5.3 ("Final segment after a re-buffer"), added by 68b97d, change the PLC core: an `EndOfStream{at}` or same-generation `Reset{at}` that reaches a Priming entered by a re-buffer no longer discards the buffered tail (about 70 ms in the PR #45 review probe). The tail is played out to `at`.

Change `crates/lanmixer-dsp/src/plc.rs` (`PlcCore`):

1. Add a flag (for example `rebuffered_priming: bool`). Set it where a re-buffer enters Priming: `conceal_checks` (re-buffer branch) and `finish_fade` (`Pending::Rebuffer`). Clear it in `enter_streaming` and `apply_event` (any `Reset` or `EndOfStream` applied).
2. In `block()`, for `StreamState::Priming` with the flag set, before popping events: if `front()` is an `EndOfStream{at}`, or a `Reset{at}` with `is_bound(generation)`, and `at > r + phi`, then do not pop it. If `inp.w >= at`, call `enter_streaming` with a new, distinct `Cause::FinalSegment` (Gate 2 of 68b97d: do not reuse `Resumed`). The consumer must NOT apply `prime_skip` or the Start-of-Streaming loop rules on it (SPEC §5.6.3: not a Start of Streaming; no skip, no mode change, no loop-state reset, ρ from the held δ). `clocks_ready` and `target_frames` are not required. `stream()` then latches the fade-out to `at` as it does for any front event. If `inp.w < at`, stay in Priming, and keep the ordinary Priming exit (`avail >= target_frames`, `clocks_ready`) available. Do not discard past `R` while the flag holds and such an event is at the front.
3. A foreign-generation `Reset`, or an event with `at <= r + phi`, keeps today's behaviour.
4. Tests (table style, under `assert_no_alloc`):
   * a re-buffer from Streaming, then EOS: the frames `R..at` are rendered, fade-in then fade-out to 0 at `at`, then Idle;
   * a re-buffer from Concealing, then a same-generation Reset: play out, then rebind and Priming;
   * EOS while the re-buffer fade is latched: a 2 ms dip, then play-out;
   * `W < at` at first: holds Priming until `W >= at`;
   * a foreign Reset after a re-buffer: discards, as today;
   * TH-14 holds across fade-in/fade-out overlap (minimum of ramps);
   * the ordinary Priming exit taken while `W < at` (avail already ≥ target): Streaming then plays through to `at`;
   * an EOS with a `Reset` queued behind it: play out to the EOS `at`, go Idle, then the Reset primes;
   * an event with `at ≤ R + φ` after a latched re-buffer fade: handled as in any Priming (discard, no play-out);
   * `run_random` invariants updated for the new exit (cause `FinalSegment` only from a re-buffered Priming, never with `rebind`; the flag cleared on every Priming exit and on every applied event).
5. Update the module docs and the `Cause` docs.

The consumer (6e253b) keeps the clock loop frozen in this play-out (final segment pending, §5.6.3).


## Additions from 6e253b Gate 1 (Fable)

ed78ef lands before 6e253b. Also deliver:

1. `PlcCore::on_device_open(fs_out)`: updates `fs_out` and `F` (fixed at `new()` today); moves Streaming/Concealing to an **ordinary** Priming (SPEC §5.6.2 Device (re)open, §5.3.4 rows): R kept, debt and fades cleared, level 0, re-buffer flag cleared; not counted in `rebuffers`. Tests from each state.
2. A test for a Primed block taken with a final-segment event still at the front (ordinary exit with `zero_from.is_some()`), asserting the fade is latched from the pre-skip position (6e253b applies no prime skip on such a plan).
3. Check `silent_exit`/`stream`: on a Primed block whose `discard_to` moves R to the floor, `stream()` still receives the pre-discard `r`/`phi`; add a test.
4. Overlap with 8cf6ce (clock fixes, in parallel) is one PlcCore getter (latched re-buffer fade); merge `origin/dev` before handoff and keep that getter's name if 8cf6ce merged first.

## Acceptance

- [x] plc.rs implements the §5.3.4/§5.5.3 final-segment exit after a re-buffer; the tests above pass; `cargo clippy` and `cargo test -p lanmixer-dsp` pass

## [claude] 2026-12-01 21:43 UTC · decision
Gate 1: authored at 68b97d and extended by Fable at 68b97d Gate 2 and 6e253b Gate 1; treated as pre-reviewed (PLAN §3).

## [opus-plc2] 2026-12-01 22:13 UTC · handoff
Handoff (opus-plc2): final segment after a re-buffer is implemented in crates/lanmixer-dsp/src/plc.rs.

API additions
- `Cause::FinalSegment`: Priming -> Streaming from a Priming entered by a re-buffer, when an EndOfStream{at} or same-generation Reset{at} with at > R + phi is at the front and the snapshot W >= at. It never carries `rebind` or `discard_to`; it sets `refill_history` and `zero_from = Some(at)`. It is not a Start of Streaming: the consumer applies no prime_skip and no start-of-Streaming loop rules. clock.rs already calls start_streaming only on `Primed`, and `final_segment_pending()` keeps the loop frozen. A segment that ends inside its entry block reports the event's cause (the last change), with before = Priming and render_frames > 0. The `Cause` docs say this.
- `Cause::Primed` docs: when a Primed plan has `zero_from` set (the ordinary exit taken while W < at after a re-buffer), the fade-out was latched from the pre-skip (R, phi). 6e253b must apply no skip on such a plan.
- `PlcCore::on_device_open(fs_out)` and `rebuffer_fade_latched()` came from 8cf6ce (merged here, no conflict). ed78ef only adds `rebuffered_priming = false` to `on_device_open` and extends its docs. No other public API.
- Private: the `rebuffered_priming` flag is set in `conceal_checks` (re-buffer) and `finish_fade` (`Pending::Rebuffer`). It is cleared in `enter_streaming`, `apply_event` and `on_device_open`. New helper `held_final_segment(r)`. `silent_exit` now takes `&mut r`/`&mut phi` and moves them to the discarded position, so `stream()` sees the post-discard read position (Gate 1 addition 3). This was unobservable before, because the front is empty after the pops unless the flag holds, and the flag implies floor <= R. It is a defensive fix.
- In the hold branch (flag set, qualifying event at the front, W < at), the core sets floor = min(floor, R), so nothing past R is discarded, and only the ordinary exit is tried.

Tests (plc.rs, all under assert_no_alloc)
- final_segment_after_rebuffer_from_streaming_plays_out_eos (B 48/480/128/1024, several rho values; every frame R..at is rendered, fade-in then 0 at at, Idle)
- final_segment_after_rebuffer_from_concealing_plays_out_reset (play-out, rebind, Priming, then an ordinary Primed exit)
- eos_during_latched_rebuffer_fade_dips_then_plays_out (2 ms dip, silence, fade-in at a block start)
- final_segment_waits_for_w_to_reach_at
- foreign_reset_after_rebuffer_discards
- short_final_segment_after_rebuffer_uses_min_of_ramps (peak 75, TH-14)
- ordinary_priming_exit_while_w_below_at_plays_through
- primed_exit_latches_the_final_segment_from_the_pre_skip_position (Gate 1 addition 2)
- eos_then_reset_after_rebuffer_plays_out_then_primes
- event_at_or_below_position_after_rebuffer_fade_discards (also at = R with phi > 0, and at = R + 1)
- primed_exit_to_the_floor_streams_from_the_discarded_position (Gate 1 addition 3)
- rebuffer_then_device_open_then_eos_discards_the_tail (coordinator item 3; covers the EOS pushed after the reopen and the EOS already held before it)
- device_open_during_a_latched_final_segment_discards_it
- run_random: random device reopens (also at new fs_out). New invariants: FinalSegment only with the flag set before the block, from Priming, never with a rebind or discard. The flag only in Priming, never after a rebind or an applied EOS. The level is 0 after a reopen. FinalSegment and device-open coverage are required.

Mutation check: 13 mutants (no hold, no is_bound check, at >= r, each flag clear and set removed, no r update in silent_exit, on_device_open without the flag clear, and others). All are killed except `no_floor_clamp`, which is unobservable because floor <= R always holds after a re-buffer. The clamp is kept as a guard.

Verification (--locked): fmt; clippy -D warnings; workspace tests in debug and release; doc -D warnings; th14 with LANMIXER_PLC_SEED = 3, 7, 99, 123456789 and u64::MAX.

SPEC notes (no edits)
- SPEC 5.6.2 says slots already in Priming "keep their state". `on_device_open` also turns a re-buffered Priming into an ordinary one, because the held tail is a stale backlog after the reopen. This follows the coordinator's instruction and the "ordinary Priming" wording, but the SPEC does not state it for a slot that was already in Priming. Worth one sentence in the SPEC.
- SPEC 5.5.3 does not say which cause a final segment reports when it ends inside its entry block. The core reports the last change (EndOfStream or Reset), as for every other multi-change block.

## [fable] 2026-12-01 22:30 UTC · decision
Gate 2 (Fable): APPROVE. Every path traced; flag set/cleared exactly; silent_exit change correct; clock stays frozen; TH-14 holds; 6/6 mutants killed. Non-blocking items added to 5e4660.
