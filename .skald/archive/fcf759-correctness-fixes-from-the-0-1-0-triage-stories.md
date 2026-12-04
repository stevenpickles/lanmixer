---
title: "Correctness fixes from the 0.1.0 triage stories"
status: "done"
rank: 410
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0", "triage"]
blocked_by: []
assignee: "opus-correctness"
released: "0.1.0"
created_at: "2026-12-02T20:49:15Z"
updated_at: "2026-12-04T15:04:22Z"
---
## Requirements

Correctness items collected from the 0.1.0 triage stories (human decision 2026-12-02: only items that affect correctness or the SPEC's accuracy stay in 0.1.0). Full text of each item is in the source story.

1. 4fa500 item 3: a non-hello first frame with a bad version must be `protocol_error`, not `version_mismatch` (SPEC §4.A.5 step 1).
2. 4fa500 item 4: already `debug!` on dev, except the `info!` on the parked-supersede path (`session.rs` ~738). Demote that one when the replaced holder is parked.
3. 4fa500 item 5: clamp `SessionConfig.heartbeat_interval_ms` to 100..=10000 (0 times every session out).
4. 65d9b3 item 2: discard the first meter reading after a rebind (it can hold the previous session's audio).
5. 65d9b3 item 3: `NetSlots::into_slots` drops `DropCounters`; remove or deprecate it.
6. 65d9b3 item 5: generation-0 slot reports `Some(zeros)`; document or return `None`.
7. 901ac0 items 1-2: `drop_front` at `to == u64::MAX` is one frame early; add the monotonicity assert.
8. c8af7c item 6: `wrapping_add` for `underrun`/`rebuffers` (hardening; a u64 cannot overflow in practice).
9. 995537 items 3-4: Mixer lost on a panic after `take()` (restore or document); increment `kernel_builds` after success. Item 6: confirm `macos-nightly` is green.
10. ddd8e7 item 2: start-up self-check that passes advance within about 100 ms, else warn.

## Acceptance

Worker: Opus, in the worktree; do not push. One commit per item or small group, each with a `Skald-Story: fcf759` trailer. No scope beyond these items; file anything else as a new story. SPEC edits are limited to the two sentences named in items 4 and 10.

- [x] 1. Version mismatch only for `client_hello`. Make the decoder's version error say which message carried it (`crates/lanmixer-protocol/src/control.rs:199` and `:859-882`; e.g. a second field on `ProtocolError::VersionMismatch`). In `crates/lanmixer/src/server/session.rs:629-634`, map to `GoodbyeReason::VersionMismatch` only for AwaitHello + `client_hello`; a `server_welcome` with a bad version is `protocol_error` (SPEC §4.A.2, §4.A.5 step 1). Mirror it in the client (`crates/lanmixer/src/client/session.rs:292`): only a `server_welcome` version error is `AttemptEnd::VersionMismatch`; a `client_hello` with a bad version takes the ordinary protocol-error path. Tests: (a) in `session_tests.rs`, first frame `{"type":"server_welcome","protocol_version":2}` gives `goodbye protocol_error` with no message, then Close; (b) the existing `client_hello` version 2 test still gives `version_mismatch`; (c) a client test: `client_hello` version 2 while awaiting welcome ends the attempt as a failure, not `VersionMismatch`. Update `control_tests.rs` for the new error shape. In a session (no message awaited) the client closes a version error with `protocol_error`, as the server does; test: a bad-version `server_welcome` and a bad-version `client_hello` in an established session each get `goodbye protocol_error`.
- [x] 2. `session.rs:738`: keep `info!` when the replaced holder is a live session; use `debug!` when it is parked. No test (log level only; no log capture in the repo); say so in the handoff.
- [x] 3. `SessionManager::new` (`session.rs:334`) clamps `config.heartbeat_interval_ms` to 100..=10000 (SPEC §4.A.3) using named constants; document it on the field. Test: a config with 0 gives a welcome carrying 100, the session survives a poll at 299 ms without a frame and gets `goodbye timeout` at 300 ms; a config with 20000 gives 10000.
- [x] 4. Meter readings after a rebind (`crates/lanmixer-dsp/src/telemetry.rs:576-595`, `slot.rs` `ControlSlot` and `ControlSlots::telemetry`). Keep per-slot state in `ControlSlot` and discard the first two readings the `MeterReader` returns after the slot's generation changes (two, not one: a reading lags its request by one read, so the second still starts before the rebind). The existing "only with a render part of this generation" rule stays. Change the sentence at `docs/SPEC.md:2794-2796` to say "first two meter readings" and align the doc comments in `telemetry.rs` and `channel.rs`. Test in `telemetry/tests.rs`: session g1 with a metered strip; read (arms); process a 0.5 block; process a 0.9 block; release, ack and free; admit g2, bind, publish; read gives `None`; process a 0.1 block; read gives `None`; process a 0.1 block; read gives peak 0.1. The test must fail when only one reading is discarded. Update `meters_follow_the_render_part` and confirm `crates/lanmixer/tests/server_runtime.rs` and `skeleton.rs` still pass. (Human decision 2026-12-02: discard the first two.)
- [x] 5. Remove `NetSlots::into_slots` (`slot.rs:1075-1081`); `slot/tests.rs:93` uses `into_parts().0`. No test (compile-time).
- [x] 6. `SlotTelemetrySnapshot::read` returns `ingest`, `render` and `meters` as `None` when `generation == 0` (SPEC §5.12: an absent part is never zero counts); update the field docs. Test: a fresh table's `telemetry(0)` has all three `None` (today `Some` of zeros). Adjust the tail of `publish_and_read_paths_do_not_allocate` so it does not read a generation-0 slot.
- [x] 7. `crates/lanmixer-dsp/src/asrc.rs:534`: `start = to.saturating_sub(H - 1)` with `H = b.h as u64` (guard `H = 0` with `saturating_sub`). In `tests/asrc.rs` `positions_near_u64_max_saturate_without_panic`: assert `next_input() == u64::MAX - H + 1` after `reset(&k, 0, 0.0); seek(u64::MAX, 0.0)` (fails today), and assert in `check`/`run` that `next_input()` never decreases within one `Asrc`. Temporarily replace `.max(start)` with a plain assignment, confirm the monotonicity assert fails, restore it, and record this in the handoff.
- [x] 8. `crates/lanmixer-dsp/src/render.rs:1144-1145`: `wrapping_add` for `underrun` and `rebuffers` (SPEC §5.12: counters wrap). No test (unreachable; no seam); say so in the handoff.
- [x] 9a. `crates/lanmixer/src/server/render_host.rs`: do not restore; document. Add a "Panics" paragraph to the module docs and to the `state` field: a panic inside `open` (in `Mixer::on_device_open` or the stream's `start`), `device_lost` or `shutdown` leaves the host without its `Mixer`, and every later call panics; release builds abort on panic and runtime threads abort (0a9415 decision 10), so this is reachable only under `catch_unwind` in a debug build. Correct the comment at line 221-222, which claims more than it delivers. No test.
- [x] 9b. `render_host.rs:232-233`: increment `kernel_builds` after `KernelSet::new(fs)` returns. Existing `kernel_builds` assertions in `tests/render_host.rs` stay green. No new test.
- [x] 9c. (Orchestrator, not the worker.) macOS nightly: red on dev (run 47020955871, `render_host.rs:277`, "allocation in no-alloc scope"). Human decision 2026-12-02: tracked in b1a48d (0.4.0), does not block 0.1.0. Satisfied by a Skald note linking b1a48d.
- [x] 10. Start-up wake check (`crates/lanmixer/src/server/runtime.rs`, the `Server::run` host loop; nothing on the network thread). Once, at the first host tick at least 100 ms after `run` began: if `NetStats.passes < 2` (no receive has returned), `warn!` once that the network thread is not being woken, so stall checks and slot commands wait for traffic, with `wake_send_failures` as a field, and latch a new `RuntimeStats::wake_check_failed: bool` (an `AtomicBool` in `Shared`). Send failures alone do not warn. Put the threshold in a pure function and unit-test both sides (1 fails, 2 passes). In `shutdown_is_bounded_and_finalizes_the_wav_when_no_wake_arrives`, assert `stats.wake_check_failed`. Do not add a test that asserts the flag is false on real threads. Add one clause to `docs/SPEC.md:921-924` saying the server warns once at start-up when no wake arrives within about 100 ms, and update the module docs of `runtime.rs` and `runtime/net.rs`.
- [x] Every new test was seen to fail before its fix (list the exemptions: 2, 5, 8, 9a, 9b).
- [x] `cargo fmt --check`
- [x] `cargo clippy --workspace --all-targets --locked -- -D warnings`
- [x] `cargo test --workspace --locked` and `cargo test --workspace --release --locked`
- [x] `cargo test --release --locked -p lanmixer --test skeleton -- --include-ignored --test-threads=1` (item 4 delays the meter readings these tests wait for)
- [x] `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`
- [x] `cargo deny check`
- [x] Linux: `docker run --rm -v "<worktree>:/work" -w /work rust:1.100 cargo test -p lanmixer --locked` (items 1-3 and 10 touch sockets and threads)
- [x] Handoff note lists per-item evidence and the exemptions; story moved to Review; nothing pushed

## [claude] 2026-12-03 03:03 UTC · decision
Gate 1 (Fable): READY WITH CHANGES; acceptance replaced. All 10 items still apply on b6e3e1a. Item 1 includes the mirror client fix (client/session.rs:292). Human decisions made directly in the orchestrator session (AskUserQuestion, 2026-12-02): Q1 macOS nightly red (run 47020955871, render_host.rs:277 no-alloc failure) is tracked in b1a48d (0.4.0) and does not block 0.1.0; Q2 meters: discard the first two readings after a generation change and change the SPEC 5.12 sentence. 839bba must not re-edit the two SPEC sentences this story changes (5.12 meters, 5.1 wake). Also filed 9d54f9 (end-to-end drift test, 0.1.0, human decision), blocked by this story.

## [opus-correctness] 2026-12-03 03:26 UTC · handoff
Worker handoff (opus-correctness). Branch feature/fcf759/correctness-fixes, 10 commits on 571781c (7059118..ed60caa), nothing pushed. Logs in the session scratchpad, fcf759-logs/.

Per item:
1. 7059118. `ProtocolError::VersionMismatch { message: Versioned, version }` (new `Versioned::{ClientHello, ServerWelcome}`; Display names the message). Server: `version_mismatch` only for AwaitHello + ClientHello; client: only ServerWelcome is `AttemptEnd::VersionMismatch`. New tests `bad_version_in_a_first_frame_other_than_hello_is_a_protocol_error` (server) and `bad_version_in_a_hello_from_the_server_is_an_ordinary_failure` (client: goodbye protocol_error, next attempt within 1.5 s, so not the 5 s cap). Both seen failing before the fix (server got version_mismatch + message; client got VersionMismatch). `version_mismatch_wins_over_every_other_field` and `version_mismatch_in_welcome_gets_goodbye_and_cap_backoff` still pass; `control_tests.rs` updated for the new shape (welcome cases now expect `Versioned::ServerWelcome`).
2. 4a5d383. `info!` for a live holder, `debug!` for a parked one. EXEMPT: no test (log level only; no log capture in the repo).
3. 98871e5. `HEARTBEAT_INTERVAL_MIN_MS`/`MAX_MS`, clamp in `SessionManager::new`, documented on the field. Test `heartbeat_interval_is_clamped_to_the_wire_range` (0 -> welcome 100, quiet at 299 ms, goodbye timeout at 300 ms; 20000 -> 10000); before the fix it failed ("expected a welcome, got [Close]").
4. 777b2cd. `ControlSlot` gains `meter_generation`/`meter_discard`; `ControlSlots::telemetry` discards the first `METER_DISCARD_AFTER_REBIND` = 2 readings the reader returns after the slot generation changes; `SlotTelemetrySnapshot::read` now takes the reading (render-part rule unchanged). SPEC §5.12 meters sentence says "first two meter readings"; docs in telemetry.rs (module + field) and channel.rs (MeterReader latency) aligned. Test `the_first_two_meter_readings_after_a_rebind_are_discarded` per the script: failed before the fix (first read after g2 gave peak 0.5) and, with the constant temporarily set to 1, failed at the second read (peak 0.9), restored to 2. `meters_follow_the_render_part` updated (two discarded reads after 0 -> g). server_runtime.rs and skeleton.rs pass (skeleton in release with --include-ignored, 5/5, 54.5 s).
5. 59c07b7. `NetSlots::into_slots` removed; callers (slot/tests.rs, tests/render_host.rs, tests/mixer_rig, tests/pipeline_sim) use `into_parts().0`. EXEMPT: compile-time.
6. 7521e97. Generation 0 reports `ingest`/`render` (hence `meters`) as None; field docs updated. Test `a_never_used_slot_reports_no_parts` failed before (Some of zeros). Adjusted: `parts_tagged_with_another_generation_read_as_none` (gen-0 slot now None), tail of `publish_and_read_paths_do_not_allocate` (admits slot 1 and publishes for its generation), and `tests/mixer.rs` `telemetry_publishes_after_the_gate_and_starts_each_generation_at_zero` (its first check read an Off gen-0 slot; now asserts None; the gate_off encoding stays covered by mixer.rs unit test `release_with_no_bind_publishes_gate_off_under_the_old_tag`).
7. 2a386e8. `start = to.saturating_sub(h.saturating_sub(1))`. `positions_near_u64_max_saturate_without_panic` asserts `next_input() == u64::MAX - H + 1` after reset 0 + seek MAX (failed before: ...551 vs ...552) and that `next_input()` never decreases (per-Asrc `last` in check/run). Mutation: `.max(start)` replaced with plain assignment -> monotonicity assert failed ("blocks from near MAX: next_input went back"); restored. So the `max` is load-bearing where positions saturate; the comment says so.
8. e9caa19. `wrapping_add` for underrun and rebuffers. EXEMPT: no test (unreachable; no seam).
9a. 3e74913 + db4e346. "Panics" section in the module docs and on `state`; comment in `open` corrected. Deviation for accuracy: the docs do not say "every later call panics" because that is not what happens: after a lost Mixer, `device_lost`/`shutdown` panic, `open` returns `OpenError::AlreadyOpen`, `service` does nothing and `mixer()` is None; the docs say exactly that. EXEMPT: no test.
9b. 3e74913. `kernel_builds` incremented after `KernelSet::new` returns; tests/render_host.rs green. EXEMPT: no new test.
9c. Not mine (orchestrator); left unticked.
10. ed60caa. `WAKE_CHECK_AFTER` = 100 ms, pure `wakes_arrived(passes) = passes >= 2`, `Server::check_wakes` on the host loop (warn once with `wake_send_failures`, latch `RuntimeStats::wake_check_failed` from an `AtomicBool` in `Shared`); module docs of runtime.rs ("Wake check") and runtime/net.rs updated; SPEC §5.1 gains one clause. The shutdown test's new `wake_check_failed` assert failed before the check existed (field added first, always false). `the_wake_check_needs_a_returned_receive` failed with an off-by-one stub (`>= 1`: "assertion failed: !wakes_arrived(1)"), then passes with `>= 2`. No test asserts the flag false on real threads.

Exemptions from "seen to fail": 2, 5, 8, 9a, 9b.

Checks (all with --locked where applicable): cargo fmt --check OK; clippy --workspace --all-targets -D warnings OK; cargo test --workspace OK (38 test binaries ok) and --release OK (38); skeleton release --include-ignored --test-threads=1 5/5 OK (nothing else building); RUSTDOCFLAGS=-D warnings cargo doc OK; cargo deny check OK; Linux docker rust:1.100 `cargo test -p lanmixer --locked` OK (lib 126 passed); run with CARGO_TARGET_DIR=/tmp/target inside the container so the Windows target dir was not touched; container --rm, confirmed gone.

Filed: 9a5119 (render_faults and the PLC dropped counter saturate instead of wrapping; 0.2.0).
Reported to the orchestrator, not filed: the client's in-session `Recv::Protocol(e)` path (client/session.rs, `close_with(e.goodbye_reason(), ...)`) still sends `version_mismatch` for a bad-version welcome or hello received mid-session, where SPEC §4.A.2 limits it to the awaited message; outside this story's item list.

## [opus-correctness] 2026-12-03 03:30 UTC · handoff
Addendum to item 1 (coordinator request): the client's in-session Recv::Protocol path now closes every protocol error, a version error included, with goodbye protocol_error (SPEC 4.A.2: no message is awaited in a session; matches the server). New test client::tests::bad_version_in_session_is_a_protocol_error (bad-version server_welcome and client_hello in an established session) failed before the fix for each payload separately (got VersionMismatch), passes after. Re-run: fmt --check, clippy -D warnings, cargo test -p lanmixer --locked debug and release, Linux docker rust:1.100 cargo test -p lanmixer --locked (lib 127 passed); all green; skeleton not re-run (not requested).

## [claude] 2026-12-03 03:31 UTC · decision
Item 9c (orchestrator): macOS nightly is red on dev, run https://github.com/stevenpickles/lanmixer/actions/runs/47020955871 (render_host.rs:277, allocation in no-alloc scope, tests loss_service_and_reopen_at_44k1_keeps_the_pitch and virtual_callback_sets_ftz_daz_and_does_not_allocate). Tracked in b1a48d (0.4.0) per the human decision of 2026-12-02. Also: the in-session version_mismatch fix (6402139) was added to item 1 by the orchestrator, as the same SPEC 4.A.2 rule.

## [claude] 2026-12-03 03:37 UTC · decision
Gate 2 approved by Fable (PR #79, round 1, head c572efc): no blockers; 12 mutations each caught by a named test; CI green. Nits in triage b81df8 (0.2.0); SPEC goodbye-table nit to 839bba.
