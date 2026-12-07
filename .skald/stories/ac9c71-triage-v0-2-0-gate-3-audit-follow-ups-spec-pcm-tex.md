---
title: "Triage: v0.2.0 Gate 3 audit follow-ups (burst-seed decay, comments)"
status: "done"
rank: 30
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "claude"
created_at: "2026-12-06T18:38:08Z"
updated_at: "2026-12-06T23:46:29Z"
---
## Requirements

Non-blocking findings from the v0.2.0 Gate 3 code audit (2026-12-06), for 0.2.1. Gate 1 (Fable, 2026-12-06) checked the line references against `dev` at d390e75 (after 06af49 and 1655a2): they still hold. This is a documentation and comment change; no behaviour changes.

R1. Burst seed that sustains itself: decided as intended (Gate 1 decision D1), so say so in SPEC.
- Mechanism: at a new generation the seed is recorded as one interval of the cleared 600 s window (`crates/lanmixer-dsp/src/clock.rs`, `on_pre`, `self.burst.seed(self.burst_seed_ns)`, line 999), so `observed_burst_ms >= seed` until 600 s of active time have passed. The control thread writes the session's `burst_ms` back to the burst memory about once a second and at the session's end (`crates/lanmixer/src/server/session.rs`, `remember`, lines 427-460). A session that ends before its seed has left the window therefore writes back a value that is at least its own seed, and a client that never keeps a session for 600 s of active time never lowers its entry.
- SPEC §5.6.5, "Lifetime" bullet: add that an entry falls only through a session of that name that outlasts the window: the seed counts in `observed_burst_ms` for the session's first 600 s of active time (§5.6.4), so a shorter session writes back at least its seed, and a name whose sessions are all shorter keeps its value (at most 50 ms, and the applied target never above `max_target_ms`); once a session has 600 s of active time without an interval that long, the entry follows the lower value within about a second. State that this follows from "no time expiry" (D8) and the seed (D9) and is accepted; a server restart clears it.
- Appendix B.1, "Burst memory" row: one clause with the same statement and this story's id.
- `crates/lanmixer/src/server/session.rs`, doc comment of `remember`: one sentence that the reading includes the session's own seed until it leaves the window (SPEC §5.6.5).

R2. Comments in `crates/lanmixer-audio/src/win_common.rs`.
- Line 62, the `Ctx` trait doc ("Allocation-free on both paths (the error keeps only the HRESULT), so it is usable on the audio thread"): the success path is allocation-free; on the error path the returned `OsError` is `Copy` and holds only the call name and HRESULT, but dropping the `windows::core::Error` may release the error-info object the `windows` crate attached to it. Reword to say exactly that, and that an error ends the audio loop anyway (the stream faults), so the error path is not part of the steady-state real-time path. Check the claim against `windows` 0.101.0 (`windows::core::Error`) and word it to match what the type does.
- Line 352, the SAFETY comment in `friendly_name` ("PropVariantClear releases what `pv` owns, once"): `PropVariantClear` runs twice, once explicitly (its result is checked) and once more when `pv` is dropped (the `windows` crate's `PROPVARIANT` clears itself in `Drop`); the second call sees an empty variant and does nothing. Reword; keep the explicit call.

Moved to 06af49 (WASAPI device invalidation recovery) at its Gate 1 (2026-12-06), and no longer part of this story: the SPEC §6.1 integer PCM text (06af49 R4) and the device reopen blocking the host thread (06af49 R1).

Out of scope: any change to the seed, the window or the burst memory's update rule; ageing the seed across sessions (not wanted, D1); 9c2f1b (state file).

## Acceptance

- [x] SPEC §5.6.5 "Lifetime" states when an entry falls (only through a session with 600 s of active time), that shorter sessions write back at least their seed, the bounds (50 ms, `max_target_ms`), and that this is accepted; the Appendix B.1 "Burst memory" row has the matching clause naming `ac9c71`
- [x] The existing tests that pin the mechanism pass unchanged and are named in the handoff note: `burst_seed_counts_as_one_window_interval_only` (`crates/lanmixer-dsp/src/clock/tests.rs`: the seed holds `observed` for 600 s of active time, then it falls) and `admission_seeds_from_the_burst_memory_by_name` (`crates/lanmixer/src/server/session_tests.rs`)
- [x] The doc comment of `remember` (`session.rs`) mentions the seed
- [x] `win_common.rs`: the `Ctx` doc no longer claims an allocation-free error path without qualification, and the `friendly_name` SAFETY comment says `PropVariantClear` runs twice (explicit, then in `Drop` on an empty variant); the handoff note says what was checked in `windows` 0.101.0
- [x] `git diff --stat` shows only `docs/SPEC.md`, `crates/lanmixer/src/server/session.rs`, `crates/lanmixer-audio/src/win_common.rs` and this story file; no code line changes outside comments
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS=-D warnings` pass

## [fable] 2026-12-06 20:22 UTC · decision
06af49 (WASAPI device invalidation recovery) Gate 1, 2026-12-06: two of the four items moved to 06af49 and were removed from the requirements here. (1) SPEC §6.1 PCM text against the float-only `wasapi_core.rs`: 06af49 R4 aligns SPEC §6.1 and §5.10 with float-only; implementing integer PCM is the backlog story 8e4b9c (Integer PCM (16/24/32-bit) WASAPI render mix formats), which carries a question for the human. (2) The reopen in `crates/lanmixer/src/server/runtime.rs` blocking the host thread for up to the 10 s open timeout: 06af49 R1 (non-blocking begin/poll reopen). What stays here: the burst-seed decay decision (SPEC §5.6.5) and the two `win_common.rs` comments. The title was shortened to match. Note for the worker here: 06af49 also edits `win_common.rs` (`active_endpoints`), so rebase on it if it merges first.

## [fable] 2026-12-06 23:37 UTC · decision
Gate 1 verdict (Fable, 2026-12-06): APPROVED as a documentation and comment story; requirements and acceptance written; retagged model:sonnet (no design work is left). No question for the human.

Line references checked on `dev` at d390e75, after 06af49 and 1655a2 changed `win_common.rs`: `clock.rs` 999 (`self.burst.seed`), `session.rs` 427-460 (`remember`; the audit's "about 457" is its `bursts.update` call), `win_common.rs` 62 (`Ctx` doc) and 352 (`friendly_name` SAFETY comment) are all still where the story says.

D1. Burst-seed decay: the self-sustaining seed is intended behaviour and is documented, not changed. SPEC and the recorded human decisions are enough to decide:
- Human decision D8 (2026-12-06, SPEC §5.6.5 and Appendix B.1): the burst memory has "no time expiry" and keeps the last value per name. An entry already survives any time without a session. The loop adds only that it also survives a chain of sessions shorter than 600 s of active time; that is the same policy, not a new one.
- Human decision D9: a reconnecting client starts with the target its path needed. Ageing the seed across sessions would make a client that reconnects often lose the protection first, which is the case D9 was made for (the "reconnect" run: 1 to 5 underruns without the seed, none with it).
- The cost is bounded and already stated in §5.6.5 (Trust): at most 50 ms of `observed_burst_ms`, never above `max_target_ms`. It ends by itself in any session that streams for 600 s without such an interval (pinned by `burst_seed_counts_as_one_window_interval_only`), and a server restart clears it.
- A fix would need an age carried in the table and a seed recorded at a nonzero window age: new state on the network thread and new `clock_sim` runs, for a latency saving only short-session clients would see. Not justified for 0.2.1. If the human wants entries to age, that is a new story with its own simulation; 9c2f1b (state file) would then persist the age too.

D2. Comments: both audit findings are correct as stated; the fixes are wording only. The explicit `PropVariantClear` stays because its result is checked.

D3. No new test: the mechanism is already pinned on both sides (window expiry of the seed in `clock/tests.rs`, seeding at admission in `session_tests.rs`), and the write-back is the plain `remember` path. The acceptance restricts the diff to comments and SPEC.

## [sonnet-worker] 2026-12-06 23:44 UTC · handoff
Files changed: docs/SPEC.md (5.6.5 Lifetime bullet; Appendix B.1 Burst memory row names ac9c71), crates/lanmixer/src/server/session.rs (remember doc comment mentions the seed), crates/lanmixer-audio/src/win_common.rs (Ctx doc, friendly_name SAFETY comment), this story file. Comments and SPEC only.
Pinning tests, unchanged and passing: burst_seed_counts_as_one_window_interval_only (lanmixer-dsp clock/tests.rs) and admission_seeds_from_the_burst_memory_by_name (lanmixer server/session_tests.rs).
Checked in windows 0.101.0 (windows-result 0.101.0 error.rs): Error holds a NonZeroI32 code plus, unless windows_slim_errors, an optional IErrorInfo COM pointer taken with GetErrorInfo (ErrorInfo::from_thread); dropping the Error releases it. So the Ctx error path is not strictly allocation/COM-free; reworded accordingly. PROPVARIANT has `impl Drop` calling PropVariantClear (extensions/Win32/System/StructuredStorage.rs:32), so friendly_name clears twice; second is a no-op.
Results: cargo fmt --check, clippy -D warnings, doc with -D warnings, test --workspace all pass (slow, other build running). Nothing unmet.

## [fable] 2026-12-06 23:46 UTC · decision
Gate 2 (fresh Fable, PR #101, 2026-12-06): APPROVE. SPEC §5.6.5 Lifetime and the B.1 row match `clock.rs` (seed recorded as one window interval at active time 0, capped 50 ms; 600 s window) and `session.rs` `remember` (write-back of the window maximum; single `burst.clear()` site; duplicate live names refused). Both pinning tests exist and assert the behaviour. The `win_common.rs` comments are accurate for windows/windows-core/windows-result 0.101.0 (Error holds an optional IErrorInfo; PROPVARIANT's Drop calls PropVariantClear). Two non-blocking wording nits were applied by the orchestrator in the PR instead of a triage story: §5.6.5 now says the cap applies when `max_target_ms` is set (as in §5.6.4), and the `Ctx` doc notes that taking the error info calls `GetErrorInfo`.
