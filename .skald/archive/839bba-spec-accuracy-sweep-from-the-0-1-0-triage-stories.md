---
title: "SPEC accuracy sweep from the 0.1.0 triage stories"
status: "done"
rank: 450
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0", "triage"]
blocked_by: ["0e1b25", "9d54f9", "fcf759"]
assignee: "sonnet-spec"
released: "0.1.0"
created_at: "2026-12-02T20:49:15Z"
updated_at: "2026-12-04T15:04:22Z"
---
## Requirements

SPEC accuracy items collected from the 0.1.0 triage stories (human decision 2026-12-02: only items that affect correctness or the SPEC's accuracy stay in 0.1.0). Full text of each item is in the source story. SPEC, PLAN and doc comments only; blocked by the correctness story because they overlap.

1. 30bf95 items 1-6 (items 4-5 adjusted to the merged code).
2. ba6bfb items 1-3, plus both context notes; not item 4.
3. 901ac0 item 4 (SPEC §5.7); 017cf5 item 3 (§5.5.3; may already be partly covered, check first); 8e90fc item 2 (§7 TH-7); e20c97 items 4-5.
4. 4fa500 items 6-9 (§1.3, §3.2/§5.3.4, §4.A.5/§4.A.6).
5. 995537 items 1, 2, 5; ddd8e7 item 3 (§5.12 counter for receive error 997).
6. 2f1cdd item 1 (PLAN CI wording). Only the PLAN line.
7. PR #76 (0e1b25), checked against the merged code: §4.A.6 closing cap (64, oldest dropped); a `goodbye` can be lost when a connection is dropped 200 ms into the stop.

Style-only rewraps are left out.

## Acceptance

Human decisions (AskUserQuestion, 2026-12-03): README goes to a separate 0.1.0 story; §2 tree included (item 30); the burst-step TH-14 claim is fixed in the SPEC wording (item 31). Orchestrator defaults on Gate 1 Q2-Q4: 995537 item 5 no change; only the three named "M5" places change; `recv_io_pending` is documented as it is. Gate 1 candidates C3-C6 are included (items 32-35); C7 is replaced by item 36.
Worker: Sonnet, in the worktree, branched from dev AFTER PR #81 (139eac) merged; do not push.
Wording fixes only: no code behaviour change. If an item seems to need one, stop and file a story.
Locate every passage by its quoted text (line numbers are fdf6d20 and have shifted).
Do not touch: the §5.12 "Meters" bullet and the §5.1 "warns once at start-up" clause (fcf759);
the §5.6.2 "Rate bound" and "Long gaps" bullets (except items 36-37), the §5.11 "Warm-up is the first 10 s…" note,
the §7 M1 item 5 "Loss-free runs" bullet and the B.1 "DLL rate bound" row (PR #81; except item 38); §6 and
OI-1/2/3 (29fca1); §4.D; step numbers; TH IDs. Wrap changed prose at the file's width; no other rewraps.
Commits carry `Skald-Story: 839bba`.

SPEC §1-§4
- [x] 1. §1.3 (L84-85): replace "Reads time out, and the number of connections that have not yet
  sent `client_hello` is capped (§4.A.6)." with: "Reads time out. The number of connections that
  have not yet sent `client_hello` is capped, at most one admission per slot is parked after a
  `replaced`, and closing connections are capped (§4.A.5, §4.A.6)."
- [x] 2. §2 (L179-182): replace the FTZ/DAZ sentences with: "Setting FTZ/DAZ (§5.2) needs `unsafe`
  (`core::arch::asm!`). It lives in `lanmixer-audio` (`denormals`), called by the render host's
  callback wrapper at the top of every device callback (§5.2)." Keep the `lanmixer-dsp` sentence.
  (Code: `lanmixer-audio/src/denormals.rs:16-17`, `lanmixer/src/server/render_host.rs:403`.)
- [x] 3. mDNS wording: §3.3 `network.server_addr` row (L250): "`"auto"` uses mDNS discovery
  (planned for 1.0). Until it lands, `"auto"` passes validation but fails at runtime with a clear
  error." §3.5 example (L336) and `config/client.example.toml:5`, identically:
  `# "IPv4:port", or "auto" (mDNS, planned for 1.0)`. Nothing else is renamed (Q3).
- [x] 4. §3.2 (L219-222), after "…a config that loaded never fails that check." add: "If it did,
  the session is admitted with the neutral strip (the one used when the client name has no saved
  entry) and a warning is logged." §5.3.4 Free→Active row, step (3): append "(the neutral strip,
  with a warning, if they fail the backstop, §3.2)". (Code: `server/session.rs:826-836`.)
- [x] 5. §4.A.3 goodbye table. `version_mismatch` row "When": "The awaited handshake message
  carries a `protocol_version` that is a JSON integer in 0–2⁶⁴−1 other than 1 (§4.A.2):
  `client_hello` at the server in AwaitHello, `server_welcome` at the client in AwaitWelcome. Any
  other invalid `protocol_version`, and a bad version in any other message or state (a
  `server_welcome` as the server's first frame; a hello or welcome inside a session), is a
  `protocol_error`." `replaced` row: append "; also sent, without `session_id`, to a parked
  admission that a newer `client_hello` with the same `client_uuid` supersedes (§4.A.5)".
  (Code: `server/session.rs:639-650`, `client/session.rs:292-308`.)
- [x] 6. §4.A.5 server step 2, at the end of the "same `client_uuid`" bullet add: "A `client_hello`
  whose `client_uuid` matches a parked admission supersedes it: the parked connection gets
  `goodbye replaced` without a `session_id` (it never had a welcome), and the newcomer parks on
  the same slot with a fresh 200 ms deadline. At most one admission per `client_uuid`, and per
  slot, is therefore parked. A complete frame from a connection whose admission is parked is a
  `protocol_error`." Client step 2, add: "Between `client_hello` and `server_welcome` the client
  sends nothing of its own accord (no `ping`, and no `goodbye` on shutdown or on the welcome
  timeout: it just closes); it sends a `goodbye` only in answer to an invalid frame from the
  server." (Code: `server/session.rs:731-779`, `:689-708`; `client/session.rs:247-258`.)
- [x] 7. §4.A.6 table. AwaitHello row value: "≤ 4, counting only connections that have not yet
  sent a complete frame; a parked admission (§4.A.5) does not count. Further connections are
  accepted and closed at once, without a `goodbye`." Add rows: "Parked admissions | At most one
  per `client_uuid` and per slot, so ≤ `max_clients`; each for ≤ 200 ms." "Closing connections
  (after a `goodbye`, until the peer closes or 1 s passes) | ≤ 64. One more drops the oldest
  closing connection at once." "Server stop | `goodbye shutdown` to every connection, then at most
  200 ms for the render acks and for the peers to close; a connection still open then is dropped.
  If the peer sends around that drop the close can become a reset, which on Windows can destroy
  a `goodbye` the peer has received but not yet read. `goodbye shutdown` is therefore best
  effort; a peer treats a connection that ends without one as an ordinary close." Appendix B.1:
  add a row after "Connections in AwaitHello at once": "Closing connections kept at once | 64 |
  §4.A.6". (Code: `server/session.rs:393-398`, `runtime/control.rs:15-34`, `:66-73`.)

SPEC §5
- [x] 8. §5.3.4 (L1151): "While parked or draining, every block (and every service pass) is
  silent, and the ring is skipped…" becomes "While parked or draining, the slot is silent, and
  in every block it is rendered in (gate not Off) and in every service pass the ring is skipped
  to the `W` snapshot." (A gate-Off device block parks and does not render: `mixer.rs:388-407`;
  the service pass always runs: `mixer.rs:333-346`.)
- [x] 9. §5.5 one-block δ lag, second bullet (L1407-1411): drop the vacuous reopen clause. New
  text: "After an `fs_in` rebind within a generation, the held `δ` (a fraction, independent of
  the rates) is combined with the new `ρ_nom`; after a reopen at another `fs_out`, `δ = 0`
  (above) and `ρ` is the new `ρ_nom`. A `ρ` left over from the old rates is never used: …" (rest
  unchanged).
- [x] 10. §5.5 "Render faults", last sentence, and the TH-14 row's last sentence (§5.11): scope to
  renderer level: "every test at renderer level or above (`SlotRenderer`, `Mixer`, the pipeline
  simulation) that asserts TH-14 also asserts `render_faults == 0`; PLC-level tests have no such
  counter." (`plc.rs` has TH-14 tests and no `render_faults`.)
- [x] 11. §5.5 "Session cut after the safety valve" (L1460-1465): list every park without the
  release cap: "Any park of an audible slot without the release cap is an instant cut, the
  second exception to TH-14: gate Off while bound (the valve freed the slot and nothing was
  admitted), a `Release(g′)` while the renderer is bound to another generation, a `Bind` while
  bound to an audible generation, and a live-generation hold while synced (§5.3.4). All are
  reachable only after the safety valve…" (rest unchanged). Mirror the list in the TH-14 row.
  (Code: `mixer.rs:432`, `:454-459`.)
- [x] 12. §5.5.3 "Canonical position and fade latching", last sentence: "…that fade keeps its
  timing, and the frames from the event's `at` on are consumed as zeros (`R` can pass `at` by up
  to `F·ρ` frames, as above)."
- [x] 13. §5.5.3 Gap "Fade-out latch", last sentence: replace "which exceeds anything the clock
  can apply (§5.6.3)" with "which covers what the clock can apply (§5.6.3): the slew limit allows
  at most 800 ppm per block (20000 ppm/s at a 40 ms block), and a lock switch can step `δ` by up
  to the bound (from the ±2000 ppm acquisition clamp to a `d̂` clamped to ±500 ppm)."
- [x] 14. §5.5.3 "No Priming exit in a rebind block": "…and so does `ρ_nom` in that block's
  `ρ = …`" becomes "…in the exit block's `ρ = …`".
- [x] 15. §5.6.3 "Acquisition wobble": add one sentence, marked as measured, not a threshold:
  "Heard as noise rather than pitch, a steady tone recorded while the loop was still in
  acquisition measured roughly −65 to −80 dB THD+N in the end-to-end tests (stories `9e8f77`,
  `9d54f9`), against −100 dB or better once locked; the loop-driven TH-1/TH-2 limits apply only
  after lock (§5.11)." Check the figures against those two stories' notes before writing them.
- [x] 16. §5.6.4 "Latency cost": replace from "or `required_frames` can fall…" to "…5.0 ms at
  1.0 ms p99" so that it says: a gap of up to twice the head (`2 × max(held, fresh)`) stands
  indefinitely, because the fall timer does not run; a larger gap, as after a burst decrease,
  lasts until the timer's 20 s expire. The standing gap is about 4.0 ms at arrival jitter 0.6 ms
  p99 (twice the 2 ms head; S4, run with the former 1 ms minimum, measured 3.9 ms) and about
  5.0 ms at 1.0 ms p99 (unchanged parenthesis). Do not call it "the largest gap".
- [x] 17. §5.7. (a) Phases: "(L + 1) × 2H f32 coefficients (`2H` taps per row, `H` below):
  64.25 KiB for `fs_in ≤ fs_out`, up to 281 KiB for 192 → 44.1 kHz". (b) Cutoff scaling: add the
  row formula: with `s = min(1, fs_out/fs_in)`, row `q` holds `s·h((j + 1 − H − q/L)·s)` for
  `j = 0 … 2H − 1`, the table renormalised to unit mean DC gain over the `L` phases. (c) New
  bullet "Unsupported conversions": a rate of 0, `min(fs_in, fs_out) ≤ 40 kHz`, or
  `fs_in/fs_out > 192/44.1` gives no kernel (a render fault if rendered, §5.5). (d) Interface:
  `ρ` is guarded inside the processing call (§5.5 guard); a seek only moves forward; the next
  expected input index may jump forward. (e) Measurement, TH-4 row: the test adds an in-band
  pilot (3 kHz, −20 dBFS) that is excluded from the alias search; a test tone's alias
  `fs_out − f_tone` must not coincide with the pilot. (Code: `asrc.rs:6-17`, `:94-103`,
  `:333-337`, `:502-511`, `:544-545`; `tests/asrc.rs:175-204`.)
- [x] 18. §5.11 "Validation scope" (L2711): `a24577` becomes `aa635f`. Appendix B.1 labels
  "validated by story `a24577`" / "validated by `a24577`" on the rows "Re-buffer predicate",
  "Arrival DLL at a timeline start" (label and the inner "Validated by `a24577` with the §7 M1
  pause/resume run"), "Resume in tracking…" and "Pause freeze" become `aa635f`. Leave "review of
  (story) `a24577`" mentions (history).
- [x] 19. §5.12 "Gate Off and a release with no bind": "…the tag of the generation the gate bound
  last, an older one" becomes "…bound last, an older one (or 0, no generation)".
  (`slot.rs:1229-1233`.)
- [x] 20. §5.12: add a bullet: "**Receive error 997.** The server also counts `recv_io_pending`
  (global, cumulative since server start): receives that failed with Windows error 997
  (`WSA_IO_PENDING`), each of which may have lost a datagram; 0 in normal operation. It is not
  part of the 1 Hz summary; the server warns once at shutdown if it is nonzero." (Code:
  `runtime/net.rs:234-236`, `runtime.rs:195-197`, `:638-643`.)

SPEC §7 M1 and PLAN
- [x] 21. §7 M1 item 5 heading: replace "(`crates/lanmixer/tests/`, mock backend, deterministic by
  seed…" with "(`crates/lanmixer-dsp/tests/`: `clock_sim`, the closed-loop simulation with a
  modelled ASRC, and `pipeline_sim`, the real ingest and `Mixer` path; deterministic by seed…".
- [x] 22. §7 M1 burst-step bullet: after "TH-9 and TH-14" add "and TH-7 with the 15 s post-refill
  recovery window (§5.11)". (`tests/clock_sim/scenarios.rs:697-701`.)
- [x] 23. §7 M1 pause/resume bullet: "inside the window the §5.11 report-and-stop rule applies"
  becomes "the §5.11 report-and-stop rule tests `δ` and `e_f` at the window's end".
- [x] 24. §7 M1 pause/resume derivation: "(measured with the former 1 ms minimum head, §5.6.4; the
  2 ms head puts them 48 frames higher)" becomes "(measured with the former 1 ms minimum head,
  §5.6.4; with the 2 ms head the low end is 48 frames higher, 1232, and the top end, where the
  head already exceeded 1 ms, moves by less)".
- [x] 25. §7 M1 "Loss and injection runs" (keep PR #81's wording): add "Under random loss, TH-15
  is judged from the first accepted datagram after the last loss." (`pipeline_sim/checks.rs:254-258`.)
  §7 M1 item 6: add "They are measured at the `Mixer` output of the pipeline simulation, with
  the strip at −6 dB." (`pipeline_sim/checks.rs:22-23`.)
- [x] 26. PLAN §4 (L118): "CI runs on `windows-latest` and `ubuntu-latest` for every PR.
  `macos-latest` (arm64) runs nightly and on demand (`macos-nightly.yml`) until M4; it returns
  to the PR checks before story `7fcbfa`." (`.github/workflows/ci.yml:29`.)
- [x] 27. PLAN §6 item 17 heading: "FTZ/DAZ is the first `unsafe` in a shipping crate."
  (`lanmixer-testkit/src/no_alloc.rs:84` already has `unsafe`.)
- [x] 28. PLAN "Test durations" (L247): "CI simulates 60 s per scenario, except the pause/resume
  run (at least 120 s, SPEC TH-16)."

Doc comments
- [x] 29. `crates/lanmixer/src/server/session.rs:32-48`: the list "Interpretations where SPEC is
  silent" now names the SPEC sections for the bullets items 4, 6 and 7 put in the SPEC (cap
  excludes parked, supersede, frame from parked, neutral strip); the `session_id` bullet stays
  under "silent". No code change.
- [x] 30. §2 tree (human decision: included): add the existing modules (list in the Gate 1
  note, C1) and say the §7 item 5 simulations live in `crates/lanmixer-dsp/tests/`.


Added after Gate 1 (human decisions and PR #81 Gate 2)
- [x] 31. §7 M1 burst-step bullet and the B.1 "Burst-step run extras" row: they say the burst-step run asserts TH-14. The `clock_sim` burst-step (`tests/clock_sim/scenarios.rs`, burst-step scenario) has a modelled ASRC and no TH-14 check; TH-14 across a re-buffer is asserted at renderer level in `crates/lanmixer-dsp/tests/render_continuity.rs` (~242-282). Reword both to say so. (Human decision: fix the wording, no new test.)
- [x] 32. §4.A.3/§4.A.4: when every `session_id` draw (`SESSION_ID_ATTEMPTS`) collides, the hello gets `server_full` (`server/session.rs` module docs and the draw site). Say so in §4.A.4 and in the `server_full` row's "When".
- [x] 33. §4.A.6: after shutdown began, `accept` also refuses new connections (close, no `goodbye`) (`server/session.rs:441-444`). Add it to the "Server stop" row.
- [x] 34. `crates/lanmixer-dsp/src/mixer.rs:75-77` module doc: "the only instant cut" becomes a reference to the four park cases in SPEC §5.5 (item 11). Comment only.
- [x] 35. `crates/lanmixer/src/config.rs:250` doc comment: "mDNS discovery (M5)" becomes "mDNS discovery (planned for 1.0)". Comment only.
- [x] 36. §5.6.2 "Long gaps": the stale sentence "A bound is decided after story `aa635f` probes…" (aa635f is done): state what was decided, or remove it, keeping PR #81's "caps the rate itself, not the step" sentence.
  - [x] 36b. B.1 row "DLL gain `k2 = K2·Δt` after a long gap": label and value reworded to match item 36 (no bound needed; aa635f probe figures).
- [x] 37. §5.6.2 "Rate bound" (PR #81): add that clock offsets beyond ±1000 ppm against the server clock are unsupported: the DLL rate is pinned at the bound and the fill estimate carries a constant bias (measured on the arrival DLL at 48 kHz, 10 ms points: 0.23-0.27 ms at +1050 ppm, 0.92-0.97 ms at ±1200 ppm, 4.7 ms at +2000 ppm); such offsets are also outside the ±500 ppm tracking clamp (TH-9). Source: Fable's PR #81 Gate 2 note on 839bba.
- [x] 38. B.1 "DLL rate bound" row (PR #81): (a) the 32,000- and 56,000-run figures come from the `clock_sim_startup` target, not `clock_sim`; (b) after "the simulation does not discriminate", add that the render-start sweep's TH-11 minimum falls to 3.556 ms at 10,000 ppm against 4.227 ms at 1000 ppm (weak evidence for the smaller bound).

PR #82 Gate 2 round 1 (wording only; labels are Fable's blocker B1 and the nit numbers, since 39-46 are the checks below)
- [x] B1. SPEC 4.A.6 "Server stop": after shutdown began no connection is accepted; one that arrives is left unaccepted and ends, without a `goodbye`, when the listener closes (`runtime/control.rs` stop_sequence calls `tick(false)`).
- [x] n1. SPEC 2 tree: `server/mod.rs` comment says it declares the server modules.
- [x] n2. SPEC 2 tree: `lanmixer-dsp/tests/` names `clock_sim_startup` and `render_continuity.rs`.
- [x] n3. Changed prose rewrapped (SPEC 5.3.4, 5.5, 7 M1; PLAN 6 item 17 heading).
- [x] n4. SPEC 7 burst-step bullet: "The `clock_sim` run also asserts".
- [x] n5. SPEC 4.A.3 `version_mismatch` row: "received by the server as a connection's first frame".
- [x] n6. SPEC 5.6.3 acquisition sentence names the skeleton test tones (997/440 Hz) and its locked runs.
- [x] n7. SPEC 5.5 session cut: the four cases are with a device open; a device (re)open or loss during a release parks the slot inaudibly.
- [x] n8. SPEC 5.3.4 "Both need a generation change": references the four instant cuts of 5.5.
- [x] n9. SPEC 5.6.4: "at most about 4.0 ms" and "at most about 5.0 ms".
- [x] n10. `asrc.rs` doc comment "64.25 KiB".
- [x] n11. SPEC B.1 DLL rate bound row: "barely discriminates".
- [x] n13. `session.rs` doc comment: the all-draws-fail `server_full` part moved to the "SPEC now states" list; only the draw count (16) stays under "silent".
- Nit 12 skipped (human decision: only the three named M5 places).

Not done here (record in the handoff): 30bf95 item 4 (already in B.1 and §6.1); 995537 item 5
(Q2: no change); ba6bfb §5.6.2 wrap and the other rewraps (style); `recv_io_pending` in the
1 Hz summary (behaviour; 0.2.0 if wanted).

Checks
- [x] Every changed sentence re-read against the cited code; a mismatch is reported, not papered over.
- [x] `git diff --stat dev` lists only `docs/SPEC.md`, `docs/PLAN.md`, `config/client.example.toml`,
  `crates/lanmixer/src/server/session.rs`, `crates/lanmixer/src/config.rs` and `crates/lanmixer-dsp/src/mixer.rs` (comment lines only) and the story file.
- [x] `git diff dev -- docs/SPEC.md` shows no change in the fcf759 sentences, the PR #81 passages (except items 36-38),
  §4.D or §6; `grep -c "^| TH-"` and the heading list (`grep -n "^#"`) are unchanged against dev.
- [x] Every new `§x.y` reference names an existing heading; table rows keep their column count;
  no email addresses.
- [x] `cargo test -p lanmixer --locked --test config_examples --test config_cli` (the example
  must equal §3.5).
- [x] `cargo fmt --check` and `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`
  (item 29 changes a doc comment).
- [x] Handoff note lists each item as applied / not applied with the reason; story moved to
  Review; nothing pushed.
- [x] (Orchestrator, at merge) 30bf95 and 995537 moved to Done (995537's other items are in fcf759).

## [claude] 2026-12-03 02:47 UTC · context
From PR #78 Gate 2 round 1 (Fable, nit 7): SPEC 5.6.3 describes acquisition only as pitch wobble; as noise it measures -73 to -80 dB THD+N on a quiet host (lock-switch-disabled mutant: -77.6 to -82.3 dB on Linux). Add a line.

## [claude] 2026-12-03 03:37 UTC · context
From PR #79 Gate 2 (Fable, nit 2): docs/SPEC.md:501, the goodbye-reason table says version_mismatch applies to protocol_version in hello or welcome for either side; per 4.A.2 and fcf759 it applies only to the message being awaited (client_hello at the server in AwaitHello, server_welcome at the client while awaiting welcome); in a session it is protocol_error. Fix the table row.

## [claude] 2026-12-03 03:52 UTC · context
From 9d54f9 Gate 1 (Q2): SPEC lines ~250 and ~336 and config/client.example.toml say mDNS discovery arrives in 'M5'; use the public roadmap wording 'planned for 1.0' (mDNS story e3cfe2 is release:1.0). The client error text is changed in 9d54f9.

## [claude] 2026-12-03 13:12 UTC · context
From PR #81 Gate 2 (Fable), SPEC accuracy, to apply after #81 merges (these touch PR #81 passages, which is allowed for these three only): (1) SPEC 5.6.2 'Rate bound': add that clock offsets beyond +-1000 ppm against the server clock are unsupported; the rate is pinned at the bound and the fill estimate carries a constant bias (measured 0.23-0.27 ms at +1050 ppm, 0.92-0.97 ms at +-1200, 4.7 ms at +2000; arrival DLL, 48 kHz, 10 ms points); also outside the 500 ppm tracking clamp (TH-9). (2) B.1 'DLL rate bound' row: the rationale 'the simulation does not discriminate' should mention that the sweep TH-11 minimum falls to 3.556 ms at X = 10,000 against 4.227 ms at 1000 (weak evidence for the smaller bound). (3) Same row: the 32,000- and 56,000-run figures come from the clock_sim_startup target, not clock_sim.

## [claude] 2026-12-03 14:12 UTC · decision
Gate 1 (Fable): READY WITH CHANGES; acceptance replaced (start after PR #81 merged; it has). Human decisions made directly in the orchestrator session (AskUserQuestion, 2026-12-03): README goes to a separate story (f31af5); the SPEC 2 workspace tree is included (item 30); the burst-step TH-14 claim is fixed in the wording (item 31). Orchestrator defaults: 995537 item 5 no change (not an error); only the three named M5 places change; recv_io_pending documented as it is (adding it to the 1 Hz summary would be 0.2.0 behaviour). Items 32-35 are Gate 1 candidates C3-C6; items 36-38 come from PR #81 Gate 2. Gate 1 candidate C1 (for item 30), modules missing from the SPEC 2 tree: lanmixer-dsp mixer.rs, render.rs, telemetry.rs; lanmixer-audio denormals.rs; lanmixer server render_host.rs, runtime.rs with runtime/{control,net}.rs, session.rs, telemetry.rs; lanmixer client capture.rs, sender.rs, session.rs, uuid.rs; and line ~110 says integration tests live in crates/lanmixer/tests/ while the 7 item 5 simulations are in crates/lanmixer-dsp/tests/ (PLAN 6 item 16 has the same sentence). Verify the list against the tree at claim time. Already fixed or not an error: 30bf95 item 4 (in B.1 and 6.1).

## [sonnet-spec] 2026-12-03 14:19 UTC
Handoff (sonnet-spec). Items 1-38 all applied, wording only; nothing pushed.

Applied: 1-38, each located by its quoted text. Notes on the ones that deviated:
- 29: session.rs module doc now splits "Interpretations that the SPEC now states" (cap excludes parked, supersede, frame from parked, neutral strip, each with its section) from "Interpretation where SPEC is silent" (the session_id draw count). SPEC 4.A.4 says only that the draws are bounded, not 16, so the bullet stays honest.
- 30: tree gains the missing modules (dsp telemetry/render/mixer and a tests/ line, audio denormals, server runtime/{control,net}, session, render_host, telemetry, client capture/sender/session/uuid); tests sentence added in SPEC 2 and, to match, in PLAN 6 item 16 (same sentence there).
- 31: burst-step bullet in 7 M1 and the B.1 "Burst-step run extras" row now say clock_sim models the ASRC and has no TH-14 check (verified: no TH-14 in tests/clock_sim) and that TH-14 across a re-buffer is asserted in render_continuity.rs.
- 32/33: server_full row and 4.A.4 (draws bounded, all collide -> server_full); "Server stop" row says accept refuses new connections after shutdown began (session.rs accept: shutting_down).
- 36: the stale sentence was replaced by what aa635f measured (outages up to 30 s, largest rate step 25.7 ppm, TH-15 within 0.03 s, from the B.1 row), i.e. no bound on dt in k2 is needed. The B.1 row "DLL gain k2 after a long gap (open, decided after story aa635f)" still says "not bounded yet / open"; it is outside this acceptance, so left; worth a follow-up wording fix.
- 38(b): the quoted phrase "the simulation does not discriminate" is not in the row; the row says "not by the simulation". I inserted the 3.556/4.227 ms sentence there as a parenthesis. The 3.556 figure comes from Fable's PR #81 note; I could not check it in code.
- 37: figures taken from Fable's PR #81 note, not re-measured.
- 15: figures checked against 9e8f77 (worst -64.47 dB, Docker round) and 9d54f9 (lock-switch mutant -78.88/-73.09 dB); locked runs -101 dB or better. Stated as roughly -65 to -80.
- 18: also the "If story `a24577`" sentence in 5.11 Validation scope; "review of a24577" mentions left.

Not applied (as listed): 30bf95 item 4, 995537 item 5, ba6bfb 5.6.2 wrap and other rewraps, recv_io_pending in the 1 Hz summary.
Checks: config_examples + config_cli pass (--locked); cargo fmt --check clean; cargo doc -D warnings clean; heading list identical to dev; 16 "| TH-" rows as on dev; table column counts unchanged; no email addresses. The dev diff also lists .skald/stories/f31af5 (created in the claim commit 0399966, not by me).

## [sonnet-spec] 2026-12-03 14:20 UTC
Addendum (coordinator request): item 36b applied. The B.1 row 'DLL gain k2 after a long gap' no longer says open / not bounded yet; it now says aa635f decided no bound is needed (largest rate step 25.7 ppm, TH-15 within 0.03 s), matching 5.6.2 Long gaps. Column count unchanged.

## [sonnet-spec] 2026-12-03 14:27 UTC
PR #82 Gate 2 round 1: B1 and nits 1-11, 13 applied (wording and doc comments only); nit 12 skipped per human decision. B1 verified against runtime/control.rs (stop_sequence -> tick(false), accept only when accepting). Story items labelled B1, n1-n13 because 39-46 were already the checks. Re-ran: fmt, doc -D warnings, config_examples/config_cli pass; headings same as dev, 16 TH rows.

## [claude] 2026-12-03 14:33 UTC · decision
Gate 2 approved by Fable (PR #82): round 1 REQUEST CHANGES (B1: the 4.A.6 server-stop accept sentence was false against runtime/control.rs; fixed in 4920c73 with 12 wording nits); round 2 APPROVE on 4920c73, CI green. The orchestrator applied Fable's two exact round 2 wording fixes in this Done commit (5.3.4: 'need the bound generation to end without a release seen'; 5.5: 'the device is gone or starts silent'). Remaining cosmetic nits in triage e81a87 (0.2.0). Story-checklist wording for n7 differs slightly from the SPEC edit (the SPEC is right). Orchestrator item: 30bf95 and 995537 moved to Done (their remaining items are covered by fcf759 and this story).
