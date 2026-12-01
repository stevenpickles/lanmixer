---
title: "PLC core: play out a final segment from a re-buffered Priming"
status: "backlog"
rank: 20
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: ["68b97d"]
created_at: "2026-12-01T20:02:43Z"
updated_at: "2026-12-01T20:02:43Z"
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

## Acceptance

- [ ] plc.rs implements the §5.3.4/§5.5.3 final-segment exit after a re-buffer; the tests above pass; `cargo clippy` and `cargo test -p lanmixer-dsp` pass
