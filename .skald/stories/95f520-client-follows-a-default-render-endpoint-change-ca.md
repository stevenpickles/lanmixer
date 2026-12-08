---
title: "Client follows a default render endpoint change (capture_device = default)"
status: "done"
rank: 360
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: ["e89c32", "fc1f21"]
assignee: "opus-worker"
created_at: "2026-12-06T23:36:38Z"
updated_at: "2026-12-08T22:00:17Z"
---
## Requirements

Rewritten at Gate 1 (Fable, 2026-12-08, `dev` at ded8456). Split from fc1f21 at its Gate 1 (2026-12-06); both blockers are done. fc1f21 (PR merged) gave the client a capture thread that re-inits a faulted capture and announces it with `format_update`; e89c32 (merged) gave `lanmixer-audio` the notifier, `device_watch::{DeviceSignal, DeviceWatch}`, which the server uses. This story connects the two on the client: SPEC §6.2's missing half, following a change of the default render endpoint when `client.capture_device = "default"`, and ending the capture retry wait on a device notification. One worker (Opus), one PR. No COM code, no `unsafe`, nothing on an audio thread changes.

State on `dev`: a default change does not fault the loopback stream, so the client keeps capturing the old endpoint (`crates/lanmixer/src/client/supervisor.rs`, `Supervise::run` polls only `is_faulted`). While the capture is away the client waits 1 s, then 5 s between attempts, whatever the OS reports.

### API (fixed here)

R1. **`CaptureWatch`** (`crates/lanmixer/src/client/supervisor.rs`, public):

```rust
#[derive(Clone)]
pub struct CaptureWatch {
    /// Written by a `DeviceWatch` (or by a test with `DeviceSignal::notify`).
    pub signal: Arc<DeviceSignal>,
    /// `client.capture_device` is `"default"`.
    pub follow_default: bool,
}
```

`spawn_supervisor` takes one more argument, `watch: Option<CaptureWatch>`. New `Client::start_supervised_watched(params, opener, watch: CaptureWatch)` (public: `run_role` and the tests use it); `Client::start_supervised` keeps its signature and passes `None`, and with `None` the capture thread behaves exactly as today. The capture thread is the signal's only reader on the client: `events()` and `default_changes()` (atomic loads) at every fault poll and every step of a retry wait, `default_render_id()` (the signal's mutex) only when a comparison is due. The open stream's endpoint ID is `DeviceInfo::id()` of the `Box<dyn AudioCapture>` the opener returned (for `WasapiCapture` the endpoint ID the watch reports too). The capture callback, the capture ring, the sender and the session thread do not change: the session thread sees the same `CaptureEvent::Lost` and `CaptureEvent::Ready` as after a fault.

R2. **Who starts the watch** (`crates/lanmixer/src/client/mod.rs`, `run_role`). For the loopback backend only (Windows): create the `DeviceSignal`, call `DeviceWatch::start` before the first capture open, keep the `DeviceWatch` until after `client.stop()` returns, and pass `CaptureWatch { signal, follow_default: client.capture_device == "default" }` (the config's `DEFAULT_DEVICE`, as the server's `follow_default`) to every `start_supervised_watched` call of `run_client` (its startup format retry starts the client again). If the watch cannot start: one WARN naming the error and what is lost (a default change is then followed only after a capture fault; the retry wait is by the timer only), and the client runs with `None`. One INFO field or line at start says `device_watch=ok|failed|unsupported|off` (`off`: the mock). The mock backend and the other OSes get no watch. `DeviceWatch` is used as it is; if it needs a change, that is a decision note first.

### Behaviour

R3. **Follow the default** (only with `follow_default`, while a capture runs). At each fault poll (at most 50 ms apart), when `default_changes()` has grown since the last look, and once after every completed open (the first one included): read `default_render_id()`.
   * `None` (no default endpoint), or equal to the open capture's `id()`: keep capturing.
   * Different, and equal to the ID the thread last left a capture for with no open landing on the default since: keep capturing (an open of `"default"` that lands on another endpoint is not left again for the same default; a later, different default is followed). This is the server's `WatchCursor::followed` rule (`crates/lanmixer/src/server/runtime.rs`); share the type or mirror it, the worker's choice, stated in the handoff.
   * Different otherwise: leave the capture. Stop and drop it as on a fault, log `default capture device changed; reopening` at INFO (key `client.capture_device`, the old endpoint's name and the new default's ID), count the new `ClientStats::capture_default_follows`, send `CaptureEvent::Lost`, and enter the existing reopen loop (first attempt at once). A stop error here is logged at WARN and is not a fault: `capture_faults` does not move.
   * A fault seen in the same poll wins: the fault path runs alone (one `Lost`), and the default is checked after the reopen.
   So the session does what fc1f21 specified for a re-init: the old timeline ends with `END_OF_STREAM` and the EOS marker, the control session stays (no `goodbye`, no reconnect), and on `Ready` a live session sends `format_update` with the next epoch, even when the format is unchanged.

R4. **A named `capture_device` never follows the default** (`follow_default = false`): a default change stops nothing and sends nothing.

R5. **A notification ends the retry wait** (with a watch, for a named device too). In the reopen loop, the wait before an attempt ends early when `events()` differs from its value when the previous attempt began and at least `NOTIFY_REOPEN_GAP` (100 ms; the server's constant, one definition for both roles, moved to a shared module if needed) has passed since that attempt began. The wait checks at most `RetryTiming::poll` (50 ms) apart. A notification during an attempt, or inside the gap, begins the next attempt once the attempt has failed and the gap has passed. The timed schedule is unchanged and stays the fallback: a failed attempt, however it began, is followed by the next timed one after `first_retry` (after the first failure) or `retry`. A stop request still ends every wait at once.

R6. **Log.** The `capture reopened` line gains `trigger=default|notification|poll` (`default`: the attempt begun by R3; `notification`: begun early by R5; `poll`: every other attempt, the at-once attempt after a fault included). `open_loopback` already logs the endpoint's name and `default=` at every open.

R7. **Nothing else changes**: the fault path and its schedule, `RetryTiming`'s values, the session and sender code, the mock capture, the server, the wire format. Real-time rules (PLAN §6 item 11): no code on the capture callback or the sender's hot path is touched; the signal's mutex is taken on the capture thread only, which is not an audio thread.

R8. **SPEC and docs.**
   * §6.2: replace "Following a default-endpoint change that does not fault the stream is not implemented yet (story `95f520`)." with two bullets in the form of §6.1's: *Device notifications* (the client's watch, what a failed start costs, the retry wait rule with `NOTIFY_REOPEN_GAP`) and *Following the default endpoint* (R3, R4, the log line, `trigger=`).
   * Appendix B.1: the "Notification reopen gap" row names the client's capture retry too.
   * §3's source tree line for `device_watch` if it names only the server; the config table row of `client.capture_device` already says `"default"` follows the default: check it reads true now.
   * Module docs of `client/mod.rs` (threads, API) and `client/supervisor.rs` (steps 2 to 4), and `crates/lanmixer-audio/src/win_capture.rs` lines 68 to 72 ("is not followed yet (story 95f520)": the stream still never follows by itself; the client's capture thread does).
   * A `## Changelog` section in this story (user-visible).

### Hardware (A, agent-run, before the merge)

R9. **H1: the capture follows a real default change.** Needs the default playback device of A switched twice. It is specified as e89c32's H2 was and stays inside what the human approved for it: the same two named endpoints (Speakers (Realtek(R) Audio), `{0.0.0.00000000}.{7aa2c978-ca3c-471a-8b14-4c737c13c8e2}`, and Speakers (Sonic Studio Virtual Mixer), `{0.0.0.00000000}.{2bcfd70c-26c3-4a81-96ed-bda9dabe4739}`), the same scratch script (`hw-e89c32/defdev.ps1` in the session scratchpad: `IPolicyConfig::SetDefaultEndpoint` for roles 0, 1 and 2; not in the repo), the original read first (stop without switching if it is not Realtek for all three roles), Realtek restored in `finally` and read back at the end, no other setting touched. The orchestrator runs it (or hands it to the worker) after confirming with the human that the e89c32 approval covers this story (question Q1 below). No human action at the machine.
   * Release build of the branch. Server on A: `output_backend = "wav"` to a scratch file (not WASAPI: a server playing into the endpoint the client loops back would feed its own output back, and its output would follow the default too), `state_dir` a fresh scratchpad directory, `bind_ip = "127.0.0.1"`, INFO log. Client on A: `capture_mode = "loopback"`, `packet_duration_ms = 1.0`, INFO log. Nothing needs to play: the keepalive's silence is captured as ordinary packets (§6.2). Runner as `hw-e89c32/h2.ps1` (start, 25 s, switch to Sonic Studio, 25 s, switch to Realtek, 25 s, stop; switch times logged in UTC).
   * Arm a, `capture_device = "default"`. Expected at each switch: `default capture device changed; reopening`, then `capture opened` naming the new endpoint with `default=true`, then `capture reopened` with `trigger=default`, within 1.0 s of the switch script's start (e89c32 measured 0.55 to 0.76 s for the server, PowerShell start-up included); on the server one `format_update` per switch (epochs 1 and 2) for the same client and generation, no new admission, no `goodbye`; on the client `connect_attempts` 1 for the whole run. After the return to Realtek: the slot is Streaming within 5 s and `underrun` does not rise in the last 15 s.
   * Arm b, `capture_device = "Realtek"`: the same two switches; no `capture opened` after the first, no `format_update`, Streaming throughout.
   * **The Sonic Studio leg of arm a is judged on the follow only** (the three log lines, the `format_update`, the session kept). What the stream does while capturing Sonic Studio is reported, not judged: the keepalive opens that endpoint at its 128-frame minimum period, which over-consumes on the render side (e96666), and its effect on loopback is unmeasured: story 36d3c4. Report the client's captured frames per second on that leg (from `capture_block_frames` in the open line and the server's `delta_ppm`, `lost`, `late`, `underrun` rows) and add it as a note on 36d3c4. e96666's output period check does not run here (the server is on the WAV backend).
   * The R5 path (a notification while the capture is away) has no agent-runnable hardware check without removing or disabling a device; it is covered by the unit tests only. Not a human step in this story.
   * Report with `docs/hw-report-template.md`: the original and restored defaults, the switch times, the lines above with their times, leftovers (no `lanmixer` process left).

## Acceptance

Unit tests in `crates/lanmixer/src/client/tests.rs`, on the existing scripted opener (`Script`, `ScriptCapture`, extended so each scripted open has an endpoint ID) and fake server, with a `DeviceSignal` the test writes (`notify`); they run on all three CI OSes.

- [x] `default_change_reinits_the_capture_and_sends_format_update`: `follow_default`, capture open on ID "A", live session; `notify(Some("B"))` gives, within 500 ms, the fc1f21 capture-lost ending (`assert_capture_lost_ending`: `END_OF_STREAM`, EOS marker), then `format_update` with the next epoch and new-epoch datagrams, on the same connection (`connect_attempts` 1, `sessions` 1); `capture_default_follows` 1, `capture_reopens` 1, `capture_faults` 0
- [x] `named_device_ignores_a_default_change`: `follow_default = false`; after `notify(Some("B"))` nothing in 300 ms: no EOS, no `format_update`, the opener called once, every capture counter unchanged
- [x] `an_equal_or_missing_default_keeps_the_capture`: `notify(Some("A"))` and `notify(None)` with the capture on "A": nothing in 300 ms
- [x] `a_reopen_that_misses_the_default_is_not_left_again`: default "B", the scripted reopen lands on "A" again: exactly one re-init (one `format_update`) in 500 ms; then `notify(Some("C"))` is followed
- [x] `a_default_change_while_the_capture_is_away_is_checked_after_the_reopen`: fault, opens failing, `notify(Some("B"))`; a reopen that lands on "B" gives one `format_update` in all; one that lands on "A" is left once for "B"
- [x] `a_fault_and_a_default_change_together_reinit_once`: both in one poll: one capture-lost ending, `capture_faults` 1, `capture_default_follows` 0
- [x] `a_notification_ends_the_retry_wait`: `first_retry` and `retry` of 30 s, fault, first reopen fails; an event (`notify` with the same default) makes the opener run again between 100 ms and 400 ms after the failed attempt began (not at 30 s); also with `follow_default = false`
- [x] `notifications_begin_at_most_one_attempt_per_gap`: 10 events in 50 ms while opens fail: at most 4 opener calls in the next 350 ms, each at least 100 ms after the previous began (from the script's call times); an event during a slow (150 ms) failing open begins one attempt after it
- [x] `no_watch_keeps_the_fc1f21_schedule`: `start_supervised` (no watch): every existing fc1f21 test in `client/tests.rs` passes unchanged, and a stop request still ends a 30 s retry wait within 200 ms with a watch
- [x] `capture_reopened_names_its_trigger`: the trigger is `default`, `notification` or `poll` in the three cases above (asserted on the value the log line is built from)
- [x] `capture_callback_does_not_allocate` passes unchanged; `git diff origin/dev --stat` shows no change to `client/capture.rs`, `client/sender.rs` or `crates/lanmixer-audio/src/win_*.rs` beyond the doc comment of R8
- [x] SPEC §6.2 has the two bullets and no "not implemented yet (story `95f520`)"; Appendix B.1's gap row names the client; the module docs of R8 are updated; the story has a `## Changelog` section
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` and `cargo test --workspace --locked` pass on A; CI green
- [x] H1 arm a (hw:win-a, agent-run, after Q1 is answered): at both switches the three client lines appear within 1.0 s of the switch script's start, the server logs one `format_update` per switch for the same client and generation, `connect_attempts` stays 1; after the return to Realtek the slot is Streaming within 5 s and `underrun` does not rise in the last 15 s
- [x] H1 arm b (named `capture_device`): the two switches cause no capture open and no `format_update`
- [x] H1 hygiene: the default was Realtek for roles 0, 1 and 2 before, and is read back as Realtek for all three after; scratch `state_dir`; no `lanmixer` process left; the report (hw-report-template) is a note here, and the Sonic Studio leg's figures are a note on 36d3c4

## Changelog

On Windows, a loopback client with `capture_device = "default"` now follows a change of the default playback device: it re-opens the capture on the new default and keeps its session (the server sees one `format_update`). A device notification also ends the client's wait between capture re-open attempts early, so a capture comes back as soon as its device does.

## [fable] 2026-12-08 14:07 UTC
From the e89c32 Gate 1 (Fable, 2026-12-08): e89c32 will deliver the notifier as a public `lanmixer-audio` API, `device_watch::{DeviceSignal, DeviceWatch}`: an `events` counter (any endpoint notification), a `default_changes` counter and `default_render_id()` (the default console render endpoint's ID, looked up on the watch thread, `None` when there is none). The test seam is `DeviceSignal`'s writer (a stub notifier is a signal the test drives). This story's Gate 1 should build on that: compare `default_render_id()` with the open capture's endpoint ID when `capture_device = "default"`, and end the retry wait when `events` grows. No COM code here.

## [fable] 2026-12-08 21:22 UTC · decision
Gate 1 (Fable, 2026-12-08, `dev` at ded8456): **APPROVE as rewritten.** One worker (Opus), one PR, finishable on A this week. No split and no new story. One question for the human (Q1: the default switch on A, under e89c32's approval).

What was checked: SPEC §6.1 (the server's notification and follow rules), §6.2, §4.B.5; `crates/lanmixer-audio/src/device_watch.rs`; the server's `WatchCursor` and follow code in `server/runtime.rs`; `client/mod.rs` (`run_role`, `run_client`, `start_supervised`), `client/supervisor.rs`, the fc1f21 tests and their `Script` opener in `client/tests.rs`; e89c32's H2 note and scripts; e96666's handoff; story 36d3c4.

Decisions:

1. **The API** is `CaptureWatch { signal: Arc<DeviceSignal>, follow_default: bool }`, an optional argument of the capture thread (`spawn_supervisor`, `Client::start_supervised_watched`). The capture thread polls the signal in the 50 ms fault poll it already has and in its retry wait. No channel, no callback, no second COM implementation: e89c32's `DeviceSignal` is the seam, and a test's stub notifier is the signal itself (the e89c32 Gate 1 note on this story). The story's first text allowed "an atomic or a bounded channel"; the atomics are already there.
2. **The follow reuses the fault path's two events** (`Lost`, then `Ready`), so the session thread, the sender and the wire sequence are fc1f21's, unchanged and already tested. What differs is on the capture thread only: an INFO line instead of a WARN, `capture_default_follows` instead of `capture_faults`.
3. **The server's rules are mirrored**, so both roles behave alike and §6.2 can cite §6.1: compare at a default change and once after every completed open; no default or the same ID keeps the stream; the loop guard (`followed`) for an open of `"default"` that lands elsewhere; a named device never follows; a notification begins a retry early, at most one attempt per `NOTIFY_REOPEN_GAP` (one constant for both roles).
4. **Detection latency** is one fault poll (50 ms) plus the watch thread's lookup. No unpark from the watch: the signal has no waker for the client, and adding one is API work in `lanmixer-audio` that 50 ms does not justify.
5. **A watch that cannot start is not fatal**: one WARN, and the client runs as on `dev` today. The mock and the other OSes get no watch (their `DeviceWatch::start` is `Unsupported`), so nothing changes there.
6. **Tests are unit tests on all three OSes** with the scripted opener and the fake server; the acceptance names ten. No new no-alloc test: no audio-thread code changes, and the acceptance pins that with the diff stat.
7. **Hardware H1 is agent-run on A and reuses e89c32's approved scope**: the same two endpoints, the same scratch `IPolicyConfig` script, restore in `finally`, read back. The server runs on the **WAV backend**: with WASAPI on the default it would follow the same switch and play into the endpoint the client loops back. Two arms (default, named). Nothing has to play: the keepalive's silence is captured.
8. **Relation to e96666 and 36d3c4.** e96666's period check is in the server's playback open only and plays no part here. 36d3c4 (the loopback keepalive on an endpoint whose minimum period over-consumes, unmeasured) is exactly the endpoint H1 switches to. So the Sonic Studio leg is judged on the follow alone, its stream figures are reported and noted on 36d3c4 (they are a free first measurement for it), and the "Streaming, no new underruns" check is on the Realtek leg. 95f520 is not blocked by 36d3c4 and does not fix it; if 36d3c4 later adds a fallback to the keepalive, the follow path picks it up through the same opener.
9. **No C step.** C has one endpoint; nothing here needs it. The human hardware story c7b228 (fc1f21 on A: rate change, device away) is separate and unchanged. R5's path (a notification while the capture is away) has no agent-runnable hardware check without disabling or removing a device, so it rests on the unit tests; no human step is added for it.
10. Stale text removed from the body: "Gate 1 (at claim time) fixes the API" (done here), the reference to e89c32 as future work.

## [fable] 2026-12-08 21:22 UTC · question
For the human (Gate 1, Fable): 95f520's hardware check H1 (R9) needs A's default playback device switched Realtek -> Sonic Studio Virtual Mixer -> Realtek, twice (two arms, about 3 minutes in all), by an agent with the scratch `IPolicyConfig` script used for e89c32's H2 (`hw-e89c32/defdev.ps1`), with Realtek restored in `finally` and read back. Same two named endpoints, same roles (0, 1, 2), no other setting touched. Does your approval for e89c32 ("Agent does it") cover this run too? If not, the alternative is that you switch the default in Sound settings twice while the client runs; the code PR does not wait on the answer, only the two H1 acceptance items do.

## [human] 2026-12-08 21:23 UTC · decision
Answers Q1 [fable] 2026-12-08 21:22 UTC · For the human (Gate 1, Fable): 95f520's hardware check H1 (R9) needs A's default playback device switched Realtek -> Sonic Studio Virtual Mixer -> Realtek, twice (two arms, about 3 minutes in all), by an agent with the scratch `IPolicyConfig` script used for e89c32's H2 (`hw-e89c32/defdev.ps1`), with Realtek restored in `finally` and read back. Same two named endpoints, same roles (0, 1, 2), no other setting touched. Does your approval for e89c32 ("Agent does it") cover this run too? If not, the alternative is that you switch the default in Sound settings twice while the client runs; the code PR does not wait on the answer, only the two H1 acceptance items do.
Yes, same approval: the orchestrator switches A's default playback device Realtek -> Sonic Studio -> Realtek twice with the e89c32 script, restores Realtek for all roles in finally and reads it back. (The human's choice in the orchestrator session, 2026-12-08, recorded by the orchestrator.)

## [opus-worker] 2026-12-08 21:41 UTC · handoff
Handoff (opus-worker, code done; H1 prepared, not run; story stays in progress until H1).

Files changed:
* `crates/lanmixer/src/client/supervisor.rs`: `CaptureWatch` (R1, as specified); `spawn_supervisor(.., watch: Option<CaptureWatch>)`; the capture thread's poll (`Supervise::supervise`) checks a fault first, then (follow_default only) `default_changes()` and, once after every completed open, `default_render_id()` against the capture's `DeviceInfo::id()`; `Leave::Default` stops/drops the capture (stop error = WARN, not a fault), logs `default capture device changed; reopening` (key, `device` = old name, `new_default` = ID), counts `capture_default_follows`, sends `Lost`, re-opens at once. `wait_attempt` ends the retry wait on `events()` != value at the previous attempt's begin once `NOTIFY_REOPEN_GAP` has passed since it began, looking at most `poll` apart (with a watch only; without one the wait is the old park-until-deadline). `capture reopened` gains `trigger=`.
* Follow rule: mirrored, not shared, as `DefaultFollow` (pub(crate)) in supervisor.rs. It follows the story text: the guard clears only when an open lands on the default (equal IDs). The server's `WatchCursor` also clears it after any non-default-triggered reopen; the client does not (a fault-triggered reopen that lands on the old endpoint is not left again for the same default). Unit test `default_follow_guard`.
* `crates/lanmixer/src/reopen_log.rs`: `NOTIFY_REOPEN_GAP` and `ReopenTrigger` moved here (one definition for both roles); `server::runtime` re-exports both, so its public paths are unchanged; no server behaviour change.
* `crates/lanmixer/src/client/mod.rs`: `ClientStats::capture_default_follows`, `ClientStats::capture_reopen_trigger` (AtomicU8 code; snapshot `last_capture_reopen_trigger: Option<ReopenTrigger>`, the value the log line is built from); `Client::start_supervised_watched` (public), `start_supervised_full` (crate); `start_supervised` / `start_supervised_with` unchanged (None). `run_role` starts the `DeviceWatch` for the loopback backend before the first open, holds it until `run_client` returns (after `client.stop()`), passes the watch to every `run_client` start; failure = one WARN + `device_watch=failed|unsupported`; INFO line `client device watch device_watch=ok|failed|unsupported|off follow_default=..` (`off` for the mock).
* Docs: SPEC §6.2 (two bullets, the "not implemented yet" sentence removed), Appendix B.1 gap row (both roles, §6.1, §6.2), §3 tree line for device_watch.rs (§6.1, §6.2); module docs of client/mod.rs, client/supervisor.rs (steps 2-4), win_capture.rs (doc comment only). `## Changelog` added.
* No change to client/capture.rs, client/sender.rs, client/session.rs, the mock, the wire format.

Tests added (client/tests.rs; `Script` gained `Step::OpenOn(id)` and `Step::SlowOsError`, `ScriptCapture` an id): the 10 named acceptance tests plus `default_follow_guard`. Timings seen on A (debug): format_update 23 ms after the default change; notification-begun attempt 107 ms after the failed one began (both follow modes); burst: attempts at +0 and +105 ms; after a 150 ms slow failing open the next attempt at +150.07 ms; stop during a 30 s wait 77-87 us. Item 5 note: when the reopen lands on "A" and is left at once for "B", the two re-inits follow within one poll and the session (fc1f21, unchanged) may announce only the latest capture generation, so the test asserts 1 or 2 `format_update`s and the capture counters (reopens 2, default_follows 1, faults 1, opener calls 4).

Results on A: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, `cargo test --workspace --locked`: all pass (lanmixer lib 202 passed). Release build done. Item 13 left unticked (CI not run).

H1 kit (scratchpad `hw-95f520`, not in the repo): server.toml (WAV backend to out.wav, scratch state_dir `hw-95f520\state`, 127.0.0.1:55121/55120), client-a.toml (`capture_device = "default"`), client-b.toml (`"Realtek"`), both loopback, 1 ms packets; start-session.ps1, stop-session.ps1 (client first, then server), h1.ps1 (refuses if a lanmixer runs; reads the original default and stops unless Realtek for roles 0,1,2; per arm start, 25 s, Sonic Studio, 25 s, Realtek, 25 s, stop; restore Realtek in finally and read back; `-NoSwitch` smoke), analyze.py. A `-NoSwitch` smoke of both arms ran (no device setting touched): server burst-memory line in the scratch state_dir, client `device_watch="ok"` with follow_default true/false, Realtek capture default=true, one session per arm, clean exits, no leftover process. Unexplained in the smoke: arm b's Realtek loopback faulted twice with AUDCLNT_E_DEVICE_INVALIDATED at 21:39:47.417Z and 47.899Z (re-opened in 56 and 30 ms, trigger=poll, server got format_update epochs 1 and 2, underrun 0 -> 1), with no switch made by anything I ran; arm a's 75 s had none. If it recurs during H1 arm b, the fault lines (trigger=poll, a fault WARN before them) tell it apart from a follow.

## [opus-worker] 2026-12-08 21:45 UTC
H1 hardware report (R9). Run by the orchestrator under the human's Q1 answer (2026-12-08 21:23 UTC: the e89c32 approval covers this run), with the worker's runner `hw-95f520/h1.ps1` (scratchpad, not in the repo; switches by `hw-e89c32/defdev.ps1`, IPolicyConfig::SetDefaultEndpoint for roles 0,1,2, nothing else touched). Logs verified by the worker with `hw-95f520/analyze.py`.

```
Machine (hw:* tag):     hw:win-a
OS and build:           Windows 11 Pro build 26300
Audio device:           client loopback on Speakers (Realtek(R) Audio) {..7aa2c978..} and Speakers (Sonic Studio Virtual Mixer) {..2bcfd70c..}; server on the WAV backend (no device)
Audio format:           48 kHz, 2 ch, f32; capture block 480 frames on Realtek, 128 on Sonic Studio (keepalive at its minimum period); 1 ms packets
lanmixer commit:        d41cada (release build of feature/95f520/client-follows-a-default)
Commands run:           pwsh -NoProfile -File hw-95f520\h1.ps1 ; python -I hw-95f520\analyze.py hw-95f520 h1
Duration:               2 arms x 78 s (start, 25 s, switch to Sonic Studio, 25 s, switch to Realtek, 25 s, stop)

Telemetry (client 0, both arms)
  Underruns:            0 in both arms, whole run
  Overruns:             0
  Buffer fill:          Realtek: 44.5 ms (arm a), 56.9 ms (arm b), steady; arm a's Sonic Studio leg: -1334 .. +912 ms (not judged, see notes)
  Target and holds:     not judged here
  Re-buffers/re-acq.:   0 / 0
  Restarts:             not judged here
  Trim (ppm):           Realtek 2 .. 9; Sonic Studio leg (arm a) -23 .. +32
  Added latency:        not measured (not in scope)

Verdict:                PASS (items 14, 15, 16)
```

Defaults: original Realtek for roles 0, 1, 2 (21:42:03.580Z); restored in finally and read back as Realtek for all three (21:44:46.489Z). Scratch state_dir: both servers loaded `scratchpad\hw-95f520\state\burst-memory.toml`. Client and server exited 0 in both arms; no lanmixer process left.

Arm a (`capture_device = "default"`, `device_watch="ok" follow_default=true`):
* Switch to Sonic Studio at 21:42:31.791Z (script returned +0.691 s): `default capture device changed; reopening` +0.700 s (device=Realtek, new_default={..2bcfd70c..}); `capture opened` device=Sonic Studio default=true +0.720 s; `capture reopened` capture_block_frames=128 away_ms=20 trigger="default" +0.720 s; server `format_update accepted conn=0 client_id=0 epoch=1` +0.724 s.
* Switch to Realtek at 21:42:57.492Z (returned +0.700 s): the three lines at +0.704, +0.730, +0.730 s (away_ms=25, capture_block_frames=480, trigger="default"); server `format_update accepted conn=0 epoch=2` +0.736 s.
* One admission (conn 0, generation 1), no goodbye before the stop; client `session started` x1, no connect failure or reconnect (connect_attempts 1); session end: capture_faults=0 capture_reopens=2 format_updates=2.
* After the return to Realtek: Streaming at +1.28 s (fill back to 44.5 ms); last 15 s underrun 0 -> 0, all Streaming.
* The delay is dominated by the switch script itself (it returns 0.69-0.70 s after its start); the client followed within 10-40 ms of the script's return.

Arm b (`capture_device = "Realtek"`, follow_default=false): no `capture opened` after the first, no `format_update`, capture_faults=0, Streaming throughout, underrun 0. The spurious DEVICE_INVALIDATED seen in the worker's no-switch smoke (arm b, 21:39:47Z) did not recur.

Sonic Studio leg of arm a (reported, not judged; figures also noted on 36d3c4): capture_block_frames=128 (keepalive 128 / buffer 280, IAudioClient3); estimated capture rate about 63,800 frames/s (+33 % over 48 kHz) from the datagram count; server fill climbed to 912 ms in 5 s, then swung -1334 .. +912 ms; lost 0 -> 4858 in 25 s; late 0; underrun 0; delta_ppm -23 .. +32.

## [opus-worker] 2026-12-08 21:45 UTC · handoff
Handoff (opus-worker): code, docs and H1 done; to review. Only item 13's CI part is open (CI not run yet; fmt, clippy, doc and test --workspace --locked pass on A).

H1 (orchestrator-run under Q1, worker-verified logs; report note above): arm a followed both switches (three client lines +0.700 to +0.730 s after the switch script's start, which itself returns at +0.69 to +0.70 s; format_update epochs 1 and 2 on conn 0; one admission, no goodbye, connect_attempts 1; Streaming +1.28 s after the return, underrun 0 -> 0 in the last 15 s). Arm b: no open, no format_update. Defaults Realtek before and after for roles 0, 1, 2; scratch state_dir; no process left. Sonic Studio leg figures (about 63,800 frames/s at 128-frame blocks, lost 4858 in 25 s) are a note on 36d3c4.

For the reviewer: (1) the follow guard mirrors the server's rule as the story text states it (cleared only when an open lands on the default), not the server's extra clear after a non-default reopen; (2) test 5's "lands on A" case asserts 1 or 2 format_updates because fc1f21's session may coalesce two re-inits within one tick, and checks the capture counters; (3) `NOTIFY_REOPEN_GAP` and `ReopenTrigger` moved to `reopen_log.rs`, re-exported by `server::runtime`. Earlier handoff note has the file list and unit-test timings.

## [fable] 2026-12-08 21:51 UTC · review
Gate 2 (Fable, fresh reviewer) on PR #154, head 5b615c0: APPROVE, conditional on CI. No blocking findings.

**Checks the reviewer ran in the worktree:** fmt, clippy, doc and `cargo test -p lanmixer` all pass (lib 202; the 10 named tests and `default_follow_guard` exist and pass).

**Checked and sound:**
- **Follow logic:** fault first, then stop, then default. The compare runs on every entry and on every `default_changes()` move, and the ID is stored before the counter.
- **Loop guard difference from the server:** not a bug. The client clears the guard only on an open that lands on the default. It matches R3 and SPEC §6.2, and every recovery path works.
- **Retry wait and `NOTIFY_REOPEN_GAP`:** correct.
- **Session and wire sequence:** fc1f21's, unchanged (`session.rs`, `capture.rs` and `sender.rs` have no diff).
- **Test 5 accepting 1 or 2 `format_update`s:** acceptable. The session coalesces re-inits within one tick, which is fc1f21 behaviour.
- **The move to `reopen_log.rs`:** a pure move.
- **Watch lifetime:** correct.
- **Audio threads:** no change.
- **SPEC:** matches the code.
- **H1 note:** checked against the logs line by line.

**Corrections to the H1 report table** (findings 2 and 3; the judged items stand):
- Re-buffers and re-acquires were 0 / 0 on the Realtek legs and in arm b. During arm a's Sonic Studio leg (not judged), the server counted `rebuffers` 0 → 3 and `restarts` 0 → 5.
- The trim of "Realtek 2 .. 9 ppm" is for the settled rows. The first seconds of each arm show −75 to +37 ppm (arm a) and −109 ppm (arm b).

**Non-blocking findings:**
1. The WARN string at `client/mod.rs:728` had about 18 literal spaces from a lost line continuation. Fixed by the orchestrator (one line).
4. The `supervisor.rs` docs said the server's guard rule is "mirrored". The orchestrator reworded both places to state the difference. SPEC §6.2 is in the triage story.
5. The `session ended` line does not print `capture_default_follows`. Triage story.
6. The 36d3c4 figure of 63,800 frames/s assumes 3 datagrams per 128-frame block; with plain 48-frame datagrams it would be about 71,800. Noted on 36d3c4; that story should measure it directly.
7. Item 13 waits for CI. The hardware ran on d41cada, and the head since adds only story commits, a dev merge and the orchestrator's string and doc fixes.

## [orchestrator] 2026-12-08 21:59 UTC · decision
CI green on Ubuntu and Windows for dfb5f70 (PR #154): check, clock-sim, pipeline-sim, skeleton on both OSes, deny, ci-ok.
