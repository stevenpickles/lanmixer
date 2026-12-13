---
title: "Triage: PR #79 Gate 2 nits (version helper, wake-check wording, test margins)"
status: "done"
rank: 530
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-03T03:37:47Z"
updated_at: "2026-12-13T00:22:26Z"
---
## Requirements

Gate 1 (Fable, 2026-12-12), checked against `dev` at 09f5733. Part of the one-PR batch on `feature/triage-f2/foundation-nits-2`. Items 1 to 7 are the original numbers. The SPEC goodbye-table nit went to 839bba (done).

1. **Remove `ProtocolError::goodbye_reason`.** `crates/lanmixer-protocol/src/control.rs:238-250`: the method has no production caller (the server maps in `server/session.rs:786` with the expected `Versioned`, the client in `client/session.rs`). Delete the `impl` block and its four test uses in `control_tests.rs` (lines 162, 262, 450, 853: delete those asserts, keep the rest of each test; `display_and_mapping` keeps its Display asserts). Do not add a replacement with a `Versioned` parameter: its callers would be `client/session.rs`, which PR #166 edits.
2. **Wake check wording.** The code checks "no receive has returned" (`NetStats::passes < 2`), which a datagram also satisfies. Align the two places that say "no wake":
   * `docs/SPEC.md` §5.1, the server network receive thread bullet (line 1175-1176): replace "The server warns once at start-up when no wake arrives within about 100 ms." with a sentence that says the server warns once when no receive of that thread has returned about 100 ms after start-up, and that a datagram also returns the receive, so traffic in that time hides undeliverable wakes (they are then reported at shutdown).
   * `crates/lanmixer/src/server/runtime.rs:1394`, the `warn!` text: say what was checked, for example "no receive of the network thread has returned 100 ms after start; wakes are not arriving, so stall checks and slot commands wait for traffic". Keep the `wake_send_failures` field. The module docs (lines 109-118) and `net.rs:24-26` already say it correctly.
   No change to what is checked.
3. **Test margin.** `crates/lanmixer/src/server/runtime.rs`, `shutdown_is_bounded_and_finalizes_the_wav_when_no_wake_arrives` (stopper at line 2654): raise the stopper's sleep from 300 ms to 1 s, so the host loop's 100 ms wake check has 900 ms before the stop. `took` is measured from the stop, so its bounds do not change. Add one line of comment with the reason.
4. **Heartbeat clamp log: closed, no change.** `SessionManager::new` clamps `config.heartbeat_interval_ms`, but no configuration key sets it: production passes the literal 1000 (`server/runtime/control.rs:463`). There is no "configured value" to report; only tests reach the clamp, and `session_tests.rs:719-742` pin it.
5. **`render_host.rs` "Panics" module docs** (lines 52-62): `shutdown` consumes `self`, so nothing is observable after a panic in it; and `open`'s failed-`start` branch can panic in `take_home` (the callback was not dropped). Reword: a panic inside `open` (in `Mixer::on_device_open`, the stream's `start`, or `take_home` after a failed `start`) or `device_lost` leaves the host without its `Mixer`, with the consequences listed now; a panic inside `shutdown` loses the `Mixer` with the host. Docs only.
6. **Comment.** `crates/lanmixer-dsp/tests/mixer.rs:716`: "`mixer.rs`'s unit tests" becomes "`src/mixer.rs` (`release_with_no_bind_publishes_gate_off_under_the_old_tag`)".
7. **Meter discard with a request unanswered at the rebind.** New test in `crates/lanmixer-dsp/src/telemetry/tests.rs`, next to `the_first_two_meter_readings_after_a_rebind_are_discarded`, named `an_unanswered_meter_request_at_a_rebind_costs_one_clean_reading`, with the same set-up (one slot, a metered strip, `process(x)` of one 64-frame block). Sequence:
   * g1: `telemetry(0)` (arms request A); `process(0.5)` (answers A); `process(0.9)` (starts the next window); `telemetry(0)` (reads A, arms request B). No block follows, so B is unanswered at the rebind (as with the device closed or the slot Off).
   * `release_and_free`, admit g2, `gate()` is `Bind(g2)`, `publish_telemetry`.
   * `telemetry(0)`: `meters == None` (B unanswered; nothing is discarded yet).
   * `process(0.1)`; `telemetry(0)`: `None`. This reading held g1's 0.9 block, so the discard was needed.
   * `process(0.1)`; `telemetry(0)`: `None`. This one is g2's alone: the one clean reading more than needed. A comment says so and that it is harmless.
   * `process(0.1)`; `telemetry(0)`: peak `[0.1, 0.1]`.
   Mutant: in `ControlSlots::telemetry` (`slot.rs:882`), change `Some(_) if slot.meter_discard > 0` to `_ if slot.meter_discard > 0` (an unanswered read counts as a discard): the fifth step returns a reading and the test fails. Confirm it. `meters_follow_the_render_part` kills this mutant too; the new test covers the unanswered-request path, which had no test.

## Acceptance

- [x] Item 1: `goodbye_reason` is gone from `lanmixer-protocol` (`grep -rn "fn goodbye_reason" crates` is empty); `cargo test -p lanmixer-protocol --locked` passes
- [x] Item 2: SPEC §5.1 and the `warn!` text say "no receive has returned"; `the_wake_check_needs_a_returned_receive` unchanged and passing
- [x] Item 3: the stopper sleeps 1 s; `shutdown_is_bounded_and_finalizes_the_wav_when_no_wake_arrives` passes 20 times in a row on A (debug)
- [x] Items 5 and 6: docs and comment as written; `cargo doc --workspace --no-deps --locked` with `-D warnings` clean
- [x] Item 7: the new test passes and fails under its mutant (handoff quotes the failing assert)
- [x] fmt, clippy `-D warnings`, `cargo test --workspace --locked` (debug and release), doc `-D warnings`

## [fable] 2026-12-12 23:16 UTC · decision
Gate 1 (Fable): READY, 6 of 7 items remain. Stays on 0.2.1: one dead public method removed in lanmixer-protocol, one log text, the rest docs and tests. Decisions: item 1 is a removal, not a `Versioned` parameter (no production caller exists and the new callers would be in `client/session.rs`, which PR #166 edits). Item 2 aligns the wording with the check; checking wakes specifically would be a behaviour change on the network path and is not done. Item 4 closed: the heartbeat interval is not configurable (literal 1000 in `runtime/control.rs`), so the clamp has no configured value to log. Item 7's mutant is also killed by an existing test; the new test pins the unanswered-request path, which had none. Overlap with PR #166: `server/runtime.rs` (its hunks are at lines 52, 192 and 2006-2022; ours at 1394 and 2654) and SPEC 5.1 (its hunk starts at line 1180; ours ends at 1176, four lines above): no textual conflict expected.

## [sonnet-worker] 2026-12-12 23:34 UTC · handoff
Files: lanmixer-protocol control.rs (goodbye_reason removed) and control_tests.rs (its four asserts); docs/SPEC.md 5.1 and server/runtime.rs warn! text (wording, "no receive of the network thread has returned 100 ms after start"); runtime.rs stopper sleep 300 ms -> 1000 ms with comment; render_host.rs Panics docs; lanmixer-dsp/tests/mixer.rs comment; new telemetry test an_unanswered_meter_request_at_a_rebind_costs_one_clean_reading.
Results: protocol tests pass; server::runtime lib tests pass (36); doc -D warnings clean.
Item 7 mutant (`_ if slot.meter_discard > 0`): new test FAILS at tests.rs:700 `left: Some(MeterReading { peak: [0.1, 0.1], .. }) right: None`; meters_follow_the_render_part fails too.
UNMET: acceptance item 3 (20 runs in a row of shutdown_is_bounded_and_finalizes_the_wav_when_no_wake_arrives on A) not run: it is a timing run and needs the orchestrator's go (READY FOR A). The change itself is made; it passed once in the runtime lib run.

## [sonnet-worker] 2026-12-12 23:59 UTC · handoff
Update (coordinator GO on A): shutdown_is_bounded_and_finalizes_the_wav_when_no_wake_arrives, debug lib test binary, 20 consecutive runs: 20 passed, 0 failed. Acceptance item 3 ticked.

## [orchestrator] 2026-12-13 00:22 UTC · review
Gate 2 (Fable, PR #169): round 1 CHANGES REQUIRED (c8af7c mutant (b) was hidden by the skip rule; 9ecba6 comment claimed a kill), fixed in a1f8a83 (kernel-based expected value on every fade frame; w_lag 30 run; N1-N5); round 2 APPROVE. Mutant (b) is now killed at w_lag 12 (1.2-2.1x tol) and w_lag 30 (about 660x). CI green on a1f8a83, all 14 checks.
