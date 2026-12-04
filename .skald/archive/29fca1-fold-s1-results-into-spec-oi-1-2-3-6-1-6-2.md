---
title: "Fold S1 results into SPEC (OI-1/2/3, §6.1, §6.2)"
status: "done"
rank: 470
tags: ["epic:spikes", "model:opus", "release:0.1.0"]
blocked_by: ["9ccfe2", "f65934"]
assignee: "opus-worker"
released: "0.1.0"
created_at: "2026-12-01T15:53:38Z"
updated_at: "2026-12-04T15:04:22Z"
---
## Requirements

Using the A report and proposed text on f69926 and the C report on its human run story, set final values for OI-1/OI-2/OI-3 (latency headline N, WASAPI periods/loopback chunk/target defaults, render timestamp source) and update SPEC §6.1 and §6.2 and Appendix B.

## Acceptance

Scope: `docs/SPEC.md` only, plus this story file. No code, no `spikes/`, no `docs/PLAN.md`, no `README.md` (README's latency sentence is owned by f31af5). Data sources: the A report, decision note and Gate 2 note on `f69926` (hw:win-a, 2026-12-01), the C report on `9ccfe2` (hw:win-c, 2026-12-04), and the Gate 2 caveat note on this story. Every figure written into SPEC must be traceable to one of those notes and cite the story id and machine. A's proposed replacement text is a starting point only: it predates C, the `δ` margin `M` (13ce22) and the 2 ms head (64caf1).

- [x] **OI-1 / N.** §1.2 goal 2, §7 M2 verification, Appendix A row 1 and Appendix B OI-1 state N = 40 ms as a computed design bound for the reference setup (48 kHz, capture and render engine periods ≤ 10 ms, wired LAN), to be confirmed or tightened by the M2 latency tool (1a0079) and soak (7793e1). No `TBD (spike S1)` remains for N. The derivation is given once (in §1.2 or a short note it points to) and recomputed with the current §5.5.1 and §5.6.4 formulas (H = 32, `M`, 2 ms head): capture ≤ one loopback period (10 ms on C) + `target_frames` + 1 ms network, render path taken as 0. It shows at least these cases at 48 kHz: B = 336 → 1090 frames (22.71 ms) → 33.71 ms; B = 480 → 1235 frames (25.73 ms) → 36.73 ms; and the same two with C's largest host-side inter-packet interval (10.816 ms) → 34.54 ms and 37.56 ms. The worker recomputes these with exact integer arithmetic and reports any difference instead of copying them.
- [x] The derivation names its unmeasured assumptions: render path = 0, 1 ms network allowance, the server-side `observed_burst_ms` for C → A not measured, and no load. It says the M2 latency tool (1a0079) and the soak (7793e1) confirm N.
- [x] §5.6.4 worked examples gain one row for 48 kHz in and out, 10 ms bursts, B = 336 (`W_low` = 466, `required_frames` = 994, `target_frames` = 1090), consistent with the existing rows' format. Existing rows are unchanged.
- [x] **OI-2 / §6.1.** The "Typical engine periods ... `TBD (spike S1)`" bullet is replaced with measured values, each labelled with its machine: A's USB DAC engine period default 480 / fundamental 1 / min 336 / max 480 frames at 48 kHz; C's endpoints fixed at 480 (min = default = max), so `IAudioClient3` gives no shorter period there; render buffer 738 frames at 336 and 1056 frames at 480; `GetStreamLatency` returns 0 on both and MUST NOT be used for latency accounting; render wake jitter p99 and max for A (336 and 480) and C (480); no 2 × period wait timeout in 60 s; the engine keeps a minimum period for about 10 s after the stream closes (A). The text says these are per-device measurements, not guarantees.
- [x] §6.1 includes the `AUDCLNT_E_ENGINE_PERIODICITY_LOCKED` fallback to `GetCurrentSharedModeEnginePeriod` (documented API behaviour), labelled "not measured by S1". The "prefill about one period" SHOULD is left out; only the observed padding at wake (402 and 576 frames) is recorded, as a note for 9e27ae and the latency tool.
- [x] **OI-2 / §6.2.** The keepalive bullet no longer claims unconditionally that the keepalive shrinks the loopback period: loopback packets are one engine period; with the keepalive they follow the endpoint's minimum period (336 on A's DAC, 480 on C, where it changes nothing). The silence stall is stated with data: 0 packets in 20 s without the keepalive (C's default endpoint and A's idle Realtek endpoint), steady 480-frame packets with it. Also recorded: keepalive silence is not flagged `SILENT`; the first packet of a stream carries `DATA_DISCONTINUITY`; event-driven loopback worked on build 26300; `client_hello.capture_block_frames` is the keepalive-on packet size (480 on C). The `TBD (spike S1)` sentence is gone.
- [x] **Volume and mute.** §6.2 records C's result (loopback RMS constant at −43.0 dBFS through a −16.94 dB endpoint change and through mute, one endpoint) as measured on C and possibly device-dependent, and states that lanmixer does not follow the client's endpoint volume or mute: the stream level is controlled on the server's channel strip. SPEC text only; no new normative client requirement.
- [x] **OI-3.** (Revised after Gate 2 round 1, human decision 2026-12-04.) The §5.6.2 "Timestamp source (OI-3)" bullet, the §4.D OS-timestamp sentence and Appendix B OI-3 state that the render timestamp is the wake-up time (as before S1), closed with S1 data from both machines (wake-up QPC residual rms A: 115 / 125 µs, C: 49 µs; p99 within S4's ≤ 1 ms). The §5.6.2 Render DLL `Y_j` definition is the cumulative output frame count, as on dev. `IAudioClock::GetPosition` (residual rms A: 41 / 82 µs, C: 22 µs) is recorded only as an option 9e27ae may evaluate, with the caveat that using it in the fill removes the first-order cancellation of render-wake jitter. The three places agree with each other.
- [x] **Appendix B.** OI-2 is closed as "measured on A and C; values are per-device, not guarantees"; OI-3 is closed per the item above; OI-1 is "decided (computed, 40 ms); confirmation by the M2 latency tool". Each names `f69926` and `9ccfe2` and contains no `TBD (spike S1)`. `grep -n "TBD (spike S1)" docs/SPEC.md` returns nothing, or only lines the handoff lists with a reason.
- [x] No other normative change: thresholds (§5.11), formulas (§5.5.1, §5.6.4), wire format and config schema are untouched. A needed change outside the sections above is filed as a new story, not made here.
- [x] Follow-ups filed, not done here: (1) a note on 9e27ae that the `BlockInfo::timestamp_ns` doc comment in `crates/lanmixer-audio/src/lib.rs` and the render backend must follow the OI-3 ruling (GetPosition SHOULD), plus the §6.1 fallback and the padding note; (2) a note on 534d97 with C's values (fixed 480-frame period, pre-volume and pre-mute loopback, stall data); (3) a note on f31af5 with the exact README latency sentence that matches the new §1.2.
- [x] Quality: `git diff --stat dev` shows only `docs/SPEC.md` and `.skald/stories/`. Every section reference added or touched (§ numbers, story ids, OI ids, TH ids) resolves to an existing heading or story. SPEC style is kept (existing table formats, RFC 2119 keywords as used elsewhere, no email addresses). No code changed, so fmt, clippy and tests are not affected; say so in the handoff instead of running them.
- [x] Handoff note (`--kind handoff`) lists: sections changed with line ranges, the final N and its arithmetic, each human decision applied (Q1 to Q5 of 2026-12-04), every figure's source note, what stays unmeasured, and the follow-up notes filed. Story file changes are in the same commit as the SPEC change, with the `Skald-Story: 29fca1` trailer. Move to Review; do not push.

## [claude] 2026-12-01 16:23 UTC
From f69926 Gate 2: N = 35 ms has almost no worst-case margin (12.9 ms burst was max over 20 s idle; >13 ms breaches 35 ms at H=48) and the sum is conservative on average; 'render path = 0' is an assumption for the M2 latency tool to confirm. The proposed PERIODICITY_LOCKED fallback and 'SHOULD prefill ~one period' rules were not measured; treat as proposals. DAC-vs-QPC ppm on A ≈ +8 ±1 ppm.

## [claude] 2026-12-04 14:23 UTC · decision
Gate 1 (Fable, 2026-12-04): APPROVE WITH CHANGES; Acceptance replaced. README's latency sentence moves to f31af5 (its 2026-12-03 human decision owns README wording); this story hands f31af5 the exact sentence.

Human decisions made directly in the orchestrator session (AskUserQuestion, 2026-12-04):
- Q1 N: 40 ms, a computed design bound for 48 kHz, periods ≤ 10 ms, wired LAN; confirmed or tightened by the M2 latency tool (1a0079). Rejected: 35 ms (under 0.5 ms margin, wrong at B = 480), per-configuration figures, leaving N open.
- Q2 OI-3: render timestamp SHOULD come from IAudioClock::GetPosition with its QPC stamp, falling back to the wake-up time on failure; implemented in 9e27ae.
- Q3 volume/mute: document only. SPEC §6.2 records C's pre-volume, pre-mute loopback as possibly device-dependent; lanmixer does not follow local volume or mute; level is set on the server strip. No follow-up story.
- Q4: include the PERIODICITY_LOCKED fallback labelled "not measured by S1"; leave out the prefill SHOULD.
- Q5: close OI-2 (per-device values) and OI-3; OI-1 decided (computed), confirmation by the M2 latency tool.

## [opus-worker] 2026-12-04 14:28 UTC · handoff
Handoff (opus-worker): S1 folded into docs/SPEC.md. Docs only; no code changed, so cargo fmt/clippy/test are unaffected and were not run.

Sections changed (line numbers in the new docs/SPEC.md)
- §1.2 goal 2: N = 40 ms, computed design bound, confirmed or tightened by 1a0079 and 7793e1 (57-65).
- §1.2 "Derivation of N (OI-1)" paragraph, list, table and assumptions (78-108).
- §4.D time-base bullet: OS timestamp sentence now names GetPosition's QPC stamp as the only OS timestamp, wake-up fallback (959-962).
- §5.6.2 Render DLL: `Y_j` definition now "device position at t_j, or cumulative frames before block j" (2093-2095), needed so the OI-3 bullet is consistent.
- §5.6.2 "Timestamp source (OI-3)" bullet rewritten: SHOULD GetPosition; Y_j and t_j definitions; QPC → monotonic_ns() mapping; differences of Y only; failure fallback; residuals (2131-2155).
- §5.6.4 worked examples: lead-in says M = 2 at B = 336; new last row 48 kHz, 10 ms bursts, B = 336 (2430-2431, 2442). Appended at the end so the "third row"/"fourth row" references below the table stay right. Existing rows unchanged.
- §6.1: PERIODICITY_LOCKED fallback, "not measured by S1" (2975-2981); "Typical engine periods ... TBD" bullet replaced with a per-machine table and three sub-bullets (GetStreamLatency MUST NOT, 10 s period linger, padding note) (2998-3017).
- §6.2: keepalive bullet rewritten; new "Measured loopback behaviour" and "Endpoint volume and mute" bullets (3026-3054).
- §7 M2 verification (3263-3264), Appendix A row 1 (3345), Appendix B OI-1/OI-2/OI-3 (3368-3370).
`grep -n "TBD (spike S1)" docs/SPEC.md` returns nothing.

Final N and arithmetic (exact, 48 kHz in and out, H = 32; script in the worker's scratchpad, Fraction arithmetic)
- B = 336: D = (2·48000 + 1000·336)·48000/(1000·48000) = 432 exactly; M = ceil(432·2000/10^6) + 1 = ceil(0.864) + 1 = 2; W_low = 432 + 2 + 32 = 466.
- B = 480: D = 576; M = ceil(1.152) + 1 = 3; W_low = 611.
- 10 ms bursts, B = 336: plan = 10+7+2 = 19 ms → 912; floor = 480 + 466 + 48 = 994; required 994; head 2 ms → 96; target 1090 = 22.708 ms; N = 10 + 22.708 + 1 = 33.708 → 33.71 ms.
- 10.816 ms, B = 336: burst_frames = ceil(519.168) = 520; plan = ceil(19.816·48) = ceil(951.168) = 952; floor = 520 + 466 + 48 = 1034; excess = 0.816 ms → head = ceil(4·max(2, 1.224))/4 = 2 ms → 96; target 1130 = 23.542 ms; N = 34.54 ms.
- 10 ms bursts, B = 480: plan 22 ms → 1056; floor 480 + 611 + 48 = 1139; target 1235 = 25.729 ms; N = 36.73 ms.
- 10.816 ms, B = 480: plan = ceil(22.816·48) = ceil(1095.168) = 1096; floor 520 + 611 + 48 = 1179; target 1275 = 26.5625 ms; N = 37.5625 → 37.56 ms.
All eight Acceptance figures (1090/22.71/33.71, 1235/25.73/36.73, 34.54, 37.56) match; no difference. W_low 466 / required 994 / target 1090 for the new §5.6.4 row also match.
- Added (derived, not in the Acceptance): with period_ms = 10 ms, the 40 ms bound first breaks at observed_burst_ms ≈ 12.021 ms at B = 480 and ≈ 13.292 ms at B = 336 (1 µs sweep; target ≤ 29 ms = 1392 frames; above 11.333 ms the head grows as 1.5 × excess). SPEC states the safe values 12.0 ms and 13.2 ms. E.g. B = 480 at 12.03 ms: burst 578 + 611 + 48 + head 3.25 ms (156) = 1393 > 1392.

Human decisions applied (2026-12-04)
- Q1: N = 40 ms computed design bound for 48 kHz, periods ≤ 10 ms, wired LAN; confirmed by 1a0079 (§1.2, §7 M2, App A row 1, App B OI-1).
- Q2: render timestamp SHOULD come from GetPosition + QPC, wake-up fallback (§5.6.2, §4.D, App B OI-3).
- Q3: volume/mute documented only; lanmixer does not follow it; level on the server strip (§6.2). No follow-up story.
- Q4: PERIODICITY_LOCKED fallback included, "not measured by S1"; prefill SHOULD left out; only observed padding recorded (§6.1).
- Q5: OI-2 and OI-3 closed; OI-1 decided (computed), confirmation by the M2 latency tool (App B).

Figure sources
- f69926 opus-s1 hw:win-a note (2026-12-01 16:15): A's engine periods 480/1/336/480; buffers 738/1056; GetStreamLatency 0; wake p99/max 7298.5/7985.0 µs (336) and 10330.9/11339.5 µs (480); 0 timeouts; padding 402/576; GetPosition residual rms 41.0/82.3 µs vs wake 115.3/124.5 µs; GetPosition offset p50 −708/−937 frames; 10 s linger; Realtek stall 0 packets/0 events in 20 s, keepalive-on 480-frame packets at −195.2 dBFS, SILENT 0; DATA_DISCONTINUITY 1; A's DAC keepalive-on 336-frame packets; f_dev 384000; build 26300.
- 9ccfe2 context note (2026-12-04 14:10, hw:win-c): C's periods 480 everywhere; buffer 1056; GetStreamLatency 0; wake p99/max 10165.4/10855.4 µs (IAudioClient3 run); 0 timeouts; padding 576; GetPosition residual 22.3/21.5 µs vs wake 48.6/49.4 µs; offset p50 −473 frames; stall 0 packets in 20 s, keepalive-on 480-frame packets, digital silence; largest GetBuffer-QPC inter-packet 10816.0 µs (loopback ka-on, playing); volume −43.0 dBFS constant through −16.94 dB and mute; DATA_DISCONTINUITY once per stream; capture_block_frames 480.
- f69926 Gate 2 caveat / 29fca1 caveat note: render path = 0 and the not-measured fallback status.

Still unmeasured
- Render path = 0; 1 ms network allowance; server-side observed_burst_ms for C → A; behaviour under CPU or network load; PERIODICITY_LOCKED fallback; how much render queue lanmixer needs (padding); volume/mute on other endpoints. 1a0079 and 7793e1 confirm N.

Choices I made (for Gate 2 to check)
- OI-3 fallback: the proposed text on f69926 used wake-up QPC + cumulative frames written per failed block. That mixes two series whose offset is the queued audio (473 to 937 frames, 10 to 20 ms), which would enter the render DLL as a phase step. I wrote instead: a failed block uses its wake-up time for t_j, offers no point to a GetPosition-fed DLL and computes its fill with Y_j = Ŷ(t_j); if the call fails on the first block after the device opens, the whole device stream uses wake-up time + cumulative frames.
- QPC mapping: t_j = m_now − 100 × (q_now − qpc_stamp) ns, reading QPC and monotonic_ns() right after the call, so it does not depend on how `Instant` is built.
- §5.6.2 Render DLL `Y_j` definition sentence changed (not named in the Acceptance) so it agrees with the OI-3 bullet. The §5.6.4 lead-in "M = 2 at B = 336" is wording only. No thresholds, formulas, wire format or config schema changed.

Follow-up notes filed (context, opus-worker): 9e27ae (OI-3 ruling, lib.rs doc comments around lines 100 and 333, fallback, PERIODICITY_LOCKED, padding); 534d97 (C's fixed 480 period, capture_block_frames 480, pre-volume/pre-mute loopback, stall data, DATA_DISCONTINUITY, interval data); f31af5 (exact README sentence). No new stories filed.
Diff vs dev: docs/SPEC.md and .skald/stories/ only (the 9ccfe2 story diff comes from the earlier commit 7711577 on this branch).

## [claude] 2026-12-04 14:36 UTC · decision
Gate 2 round 1 (Fable, PR #83): CHANGES REQUIRED. B1: feeding the render DLL and the fill from IAudioClock::GetPosition removes the first-order cancellation of render-wake jitter in the §5.6.2 fill (Ŵ(t_j) and Ŷ(t_j) − Y_j no longer move together), so fill noise of about 0.12 ms rms on A could delay or prevent lock (§5.6.3). A fix needs a seed offset O with a static bias and is unsimulated.

Human decision made directly in the orchestrator session (AskUserQuestion, 2026-12-04), revising Q2 of the same day: keep the wake-up time as the render timestamp. The current simulated design is unchanged. S1 data (wake-up residual p99 0.35-0.40 ms on A, 0.16-0.18 ms on C, unloaded; meets S4's ≤ 1 ms p99) closes OI-3. GetPosition and its lower residuals are recorded only as an option 9e27ae may evaluate, with the B1 caveat. Q-B (bound on consecutive GetPosition failures) is moot.

## [opus-worker] 2026-12-04 14:38 UTC · handoff
Round 1 handoff (Gate 2, PR #83), opus-worker. Docs only; no code changed.

- B1 / revised OI-3 (human decision 2026-12-04): §5.6.2 Render DLL `Y_j` sentence restored to origin/dev (cumulative output frames). "Timestamp source (OI-3)" bullet rewritten: wake-up time, OS device positions not mixed in, closed with S1 data (wake-up residual rms A 115.3 / 124.5 µs, C 48.6 µs; p99 0.35–0.40 ms A, 0.16–0.18 ms C, unloaded, within S4's ≤ 1 ms p99); GetPosition (A 41.0 / 82.3 µs, C 22.3 µs) recorded as an option for 9e27ae with the fill-cancellation caveat. QPC mapping and failure-fallback text removed. §4.D now says render timestamps are the wake-up time and OS-reported device positions and timestamps are not mixed in. Appendix B OI-3 is "Decided", citing f69926 and 9ccfe2, with the same figures. `grep GetPosition docs/SPEC.md` now hits only the §5.6.2 option sentence and Appendix B OI-3.
- Figure sources: A p99 abs residual 352.0 / 396.1 µs (f69926 hw:win-a report, series (a)); C 160.1 / 176.2 µs (9ccfe2, series (a), min and default runs).
- N1: §1.2 adds "A's dry-run loopback showed host-side maxima of 12.9 and 13.1 ms (`f69926`), above the B = 480 limit." Checked in the f69926 note: 12873.6 µs (DAC, keepalive off) and 13110.4 µs (Realtek, keepalive on), both under "Dry run on A: NON-AUTHORITATIVE".
- N3: "confirms, tightens or revises" in §1.2 goal 2, the §1.2 derivation's last sentence, §7 M2 and Appendix A row 1; f31af5 sentence re-filed.
- N5: §5.6.4 worked-examples lead-in reflowed (and §1.2 goal 2 reflowed after the N3 edit).
- N7: §6.2 "336 frames (480 without the keepalive; dry run)"; the f69926 note labels A's DAC loopback a dry run.
- 9e27ae: new context note that supersedes my earlier one (wake-up time stays; GetPosition is an option with the B1 caveat and unmeasured right after Start; lib.rs doc comments need no behaviour change, only stale "OI-3 open/TBD" wording; PERIODICITY_LOCKED fallback kept with the unverified MATCH_FORMAT condition; padding note kept).
- OI-3 acceptance item re-ticked. Story stays in Review. N figures and the §5.6.4 row are unchanged.

## [claude] 2026-12-04 14:39 UTC · decision
Gate 2 round 2 (Fable, PR #83, f9394ca): APPROVE WITH NITS. B1 resolved; the three OI-3 places agree; no GetPosition mechanism left in SPEC. Both round 2 nits applied in the Done commit: §5.6.2 OI-3 bullet says `monotonic_ns()` (§4.D) instead of "(QPC on Windows)"; Appendix B OI-1 uses "confirm, tighten or revise". No triage story: round 1 nits N1, N3, N5, N7 were applied in f9394ca, N4 and N6 are on 9e27ae, N2 became moot with the revised OI-3 decision.
