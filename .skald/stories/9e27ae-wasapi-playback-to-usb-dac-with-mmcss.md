---
title: "WASAPI playback to USB DAC with MMCSS"
status: "ready"
rank: 270
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.0"]
blocked_by: ["897dfc", "9e8f77", "f69926"]
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-04T14:28:16Z"
---
## Requirements

IAudioClient3 event-driven shared-mode render in device mix format (incl. >2 ch /
WAVEFORMATEXTENSIBLE), fallback to IAudioClient, MMCSS Pro Audio, Drop cleanup.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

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
