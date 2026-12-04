---
title: "WASAPI playback to USB DAC with MMCSS"
status: "ready"
rank: 270
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.0"]
blocked_by: ["897dfc", "9e8f77", "f69926"]
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-04T15:56:56Z"
---
## Requirements

Fast-path 0.2.0 scope (human decision 2026-12-04): the smallest server change that plays the mix on A's DAC.

`output_backend = "wasapi"` renders the mixer output with event-driven shared-mode WASAPI on the endpoint named by `server.output_device` ("default" or a friendly-name substring), in the device mix format (float, any channel count via the existing §5.10 output mapping; refuse other sample formats with a clear error; the SPEC §6.1/§5.10 16/24/32-bit PCM mix formats are 0.2.1, 06af49). Log the opened endpoint's friendly name; when `output_device` matches nothing, the error lists the available render endpoint names (this stands in for `--list-devices` during 0db8ac setup). IAudioClient3 at the minimum period when available, else IAudioClient at the default period. MMCSS "Pro Audio" on the render thread, reverted on stop. Render timestamps are the wake-up time (SPEC §5.6.2, OI-3). Includes the server wiring that used to be in 1655a2 (CLI `output_backend = "wasapi"` no longer fails with "not implemented"); 1655a2 keeps only the network hardening (source-IP check, thread priority, DSCP) for 0.2.1.

Out of scope (0.2.1): device invalidation recovery (06af49; on device loss the server may log and use the existing 1 s reopen), `--list-devices`, format changes.

Inputs: SPEC §6.1 and the S1 data on f69926 and 9ccfe2 (archived), and the context notes on this story from 29fca1. Computer A is the orchestrator's machine, so the pre-merge smoke runs here with the human listening.

## Acceptance

- [ ] Renders mixer output to the DAC in its mix format
- [ ] MMCSS registered and reverted on drop
- [ ] Pre-merge hw smoke report from A

## [claude] 2026-12-01 17:11 UTC
From 29b102 Gate 2: the limiter passes subnormal signal samples through unchanged on its fast path by design (FTZ/DAZ belongs to lanmixer-audio). The WASAPI render backend MUST set FTZ/DAZ on the render thread (§5.2).

## [opus-worker] 2026-12-04 14:28 UTC · context
From 29fca1 (S1 fold into SPEC, 2026-12-04). The OI-3 ruling and §6.1 changes affect this story:

- OI-3 is closed. SPEC §5.6.2 "Timestamp source (OI-3)": on WASAPI, `t_j` and `Y_j` SHOULD come from one `IAudioClock::GetPosition` call per render block, after the wake-up. `Y_j = position × fs_out / f_dev` (f_dev from `GetFrequency`, 384,000 on A and C), f64 output frames. `t_j` = the call's QPC stamp (100 ns units) mapped into `monotonic_ns()`: right after the call read QPC in 100 ns units (`q_now`) and `monotonic_ns()` (`m_now`); `t_j = m_now − 100 × (q_now − qpc_stamp)` ns. Only differences of `Y` are used (offset to frames written: ~473 frames on C at 480, ~708 at 336 and ~937 at 480 on A).
- Fallback: a failed call uses the wake-up time for `t_j`; a render DLL fed from GetPosition never takes a wake-up point (the offset would be a phase step), so that block offers no point and computes its fill with `Y_j = Ŷ(t_j)`. If the call fails on the first block after the device opens, that device stream uses wake-up time + cumulative frames written for every block. §4.D now says this is the only OS-reported timestamp mixed into the time base.
- So the `BlockInfo::timestamp_ns` doc comment in `crates/lanmixer-audio/src/lib.rs` (module doc around line 100, and the item doc around line 333, both still say OI-3 is open / wake-up time) and the render backend must follow this ruling. Note `Y_j` is no longer necessarily the cumulative frames written; if `BlockInfo` has no field for the device position, this story needs one (or the Gate 1 review of this story decides how it is carried).
- §6.1 now has the `AUDCLNT_E_ENGINE_PERIODICITY_LOCKED` fallback: initialize at `GetCurrentSharedModeEnginePeriod`. Documented API behaviour, not measured by S1.
- Padding note (§6.1, not a requirement): the S1 probe kept the render buffer full; at each wake 402 frames (8.4 ms) were still queued at 336 (A; buffer 738) and 576 frames (12 ms) at 480 (A and C; buffer 1056). How much to keep queued is for this story and the latency tool (1a0079) to decide; the "prefill about one period" SHOULD was deliberately left out of SPEC (human decision Q4, 2026-12-04).
- Also measured (§6.1 table): GetStreamLatency = 0 on both (MUST NOT be used for latency accounting); engine keeps a min period ~10 s after a min-period stream closes (A); 0 bounded-wait timeouts in 60 s.

## [opus-worker] 2026-12-04 14:38 UTC · context
From 29fca1, Gate 2 round 1 (PR #83). This note SUPERSEDES my earlier 29fca1 context note on this story (2026-12-04, "The OI-3 ruling and §6.1 changes affect this story"); ignore its OI-3 part.

- OI-3 revised (human decision 2026-12-04 after Fable's B1): the render timestamp stays the wake-up time (`monotonic_ns()` read when the render thread wakes), as before S1. OS-reported device positions are not mixed in. SPEC §5.6.2 "Timestamp source (OI-3)", §4.D and Appendix B OI-3 say so. `Y_j` stays the cumulative output frame count.
- S1 data closing it: wake-up residual rms A 115.3 / 124.5 µs (B = 336 / 480), C 48.6 µs; p99 0.35–0.40 ms on A, 0.16–0.18 ms on C, unloaded; within S4's ≤ 1 ms p99.
- `IAudioClock::GetPosition` with its QPC stamp (residual rms A 41.0 / 82.3 µs, C 22.3 µs) is only an option this story may evaluate. Caveat (B1): feeding it into the §5.6.2 fill removes the first-order cancellation of render-wake jitter (Ŵ(t_j) and Ŷ(t_j) − Y_j no longer move together; S1's "GetPosition minus frames consumed" sd of 5.7 / 6.5 frames on A and 2.2 on C is that jitter), giving fill noise of about 0.12 ms rms on A. Using it would need a separate design and a SPEC change. Also unmeasured: GetPosition right after Start (S1 excluded the first 1 s of each run).
- `BlockInfo::timestamp_ns` / `monotonic_ns` doc comments in `crates/lanmixer-audio/src/lib.rs` (around lines 99-102 and 333-336): the behaviour they describe (stamp with `monotonic_ns()` at wake, no OS timestamps) is already correct, so no change is required. Only their wording that OI-3 is "TBD" / "open" is stale; update it to "decided: wake-up time (SPEC §5.6.2)" if this story touches the file.
- Still valid from the earlier note: §6.1 `AUDCLNT_E_ENGINE_PERIODICITY_LOCKED` fallback (initialize at `GetCurrentSharedModeEnginePeriod`), documented API behaviour, not measured by S1. Unverified: the documented PERIODICITY_LOCKED condition may apply only when `AUDCLNT_STREAMOPTIONS_MATCH_FORMAT` is set; check the Microsoft docs for `IAudioClient3::InitializeSharedAudioStream` before relying on it.
- Still valid: padding note (§6.1, not a requirement). The probe kept the buffer full; at each wake 402 frames (8.4 ms) were queued at 336 (A; buffer 738) and 576 frames (12 ms) at 480 (A and C; buffer 1056). How much to keep queued is for this story and the latency tool (1a0079); the prefill SHOULD was left out of SPEC (Q4).
- Also in §6.1: GetStreamLatency = 0 on both (MUST NOT be used for latency accounting); engine keeps a min period about 10 s after a min-period stream closes (A); 0 bounded-wait timeouts in 60 s.

## [claude] 2026-12-04 15:56 UTC · decision
Human decision made directly in the orchestrator session (AskUserQuestion, 2026-12-04): reach "sound from C plays through A's DAC" as fast as possible and tag that as 0.2.0. A's own apps mix with it in the Windows shared-mode engine. 0.2.0 = 8fb7d1 (CI flake), this story (WASAPI playback on A plus server wiring), 534d97 (loopback on C plus client wiring), 8e59a3 (licence notices for the first binaries) and the human C → A milestone check. Everything else formerly 0.2.0 moved to 0.2.1. Requirements rescoped accordingly; acceptance is rewritten at Gate 1.
