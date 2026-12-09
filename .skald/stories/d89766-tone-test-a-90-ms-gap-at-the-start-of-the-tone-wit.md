---
title: "Tone test: a 90 ms gap at the start of the tone with one underrun counted and no restart (3 loaded records)"
status: "ready"
rank: 770
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-08T13:12:30Z"
updated_at: "2026-12-09T01:20:46Z"
---
## Requirements

Filed at 7fd335's Gate 1 (Fable, 2026-12-08) under its stop rule: a gap that the counters do not explain is a finding of its own and the limit is left alone. Low priority: all three records are from load heavier than specified (be2d1b's block 3 and regression batch, 1.6 to 1.9 times slower per run); none in the 200 runs under the specified load.

`raw_socket_session_writes_the_tone_to_the_wav` (`crates/lanmixer/tests/server_runtime.rs`), longest gap 90 ms against a limit of 80 ms, starting 10 to 60 ms after the first loud window, with one underrun and no restart or re-buffer counted by the first sample after it:

* be2d1b batch run 207, `tone_retry`: `longest gap 90 ms at 60 ms (limit 80.0 ms); ... before the gap none, after it [+0.8 s, Streaming, target 22.5 ms, burst 2.7 ms, fill 23.3 ms, underrun 1, rebuffers 0, restarts 0] (mapping error 125.1 ms)`; worst monitor overshoot 33.2 ms, worst sender pause 32.5 ms, WAV driver worst wake 47.2 ms.
* regression run 20, `tone_retry`: 90 ms at 30 ms; after it +0.8 s, target 22.5, burst 2.6, fill 23.5, underrun 1.
* regression run 141, `tone`: 90 ms at 10 ms; after it +0.6 s, target 22.5, burst 2.7, fill 18.2, underrun 1.

~~One underrun that ends without a restart is at most 50 ms of debt (SPEC §5.5.2 check 4), plus the fades and the two edge windows: 80 ms at most as the test counts it. So 90 ms needs another silent stretch that no counter shows.~~ *Superseded by 7fd335's R4 decision note (opus-worker, 2026-12-08; pointer note below): a drained stream that stalls on 50 ms of debt and primes again counts one underrun and no restart, and its silence is not bounded at 50 ms of debt (90 ms for a 100 ms hold in pipeline_sim). The first candidate to check is therefore that path.* Candidates, none measured: the first loud window is a short blip before the stream's real start (the gap is then part of the start, not a break); the WAV driver's late blocks (the driver's worst wake was 47 ms in run 207's retry, and the gap is measured in the driver's blocks, not in wall time); an uncounted path. Related, also uncounted: in 7fd335's chain records the fill is at the target one sample after the chain with `rebuffers` and `restarts` unchanged (noted on dcf2fb).

1. Reproduce without the host in `pipeline_sim` (or at renderer level): an unseeded session at its first target (22 ms), a sender pause of 30 to 50 ms within the first 100 ms of Streaming, render blocks late by up to 50 ms and caught up back to back. Measure the silence in 10 ms windows and the counters.
2. If one underrun gives 90 ms there, name the terms from SPEC and propose the test rule (a story with its own Gate 1; 7fd335's formula is the model). If not, say what the reproduction lacks and leave the records here for the next loaded batch (7fd335 prints the gap's kind and the samples' `delta_ppm` and `setpoint_ms`).

## Acceptance

- [ ] Gate 1 decision at claim time (the records may have grown by then)
- [ ] The reproduction is a committed test or a manual run with its table in the handoff
- [ ] Outcome: the terms named and a rule story filed, a server defect filed with the reproduction, or a closing note with what is still missing

## [opus-worker] 2026-12-08 13:28 UTC
Pointer from 7fd335 (opus-worker, R4): a counted underrun does not bound the silence at 50 ms of debt. A stream that drains, conceals past 50 ms of debt, stalls and primes again on the restart Reset counts one underrun and no restart (SPEC §5.5.3; restarts counts only a Reset in Streaming). In pipeline_sim, a 100 ms hold at the idle fill gave +underrun 1, no restart or re-buffer, and 90 ms of silence. The 90 ms start gaps with one underrun may be this path; see 7fd335's R4 decision note and table.

## [opus-worker] 2026-12-08 20:11 UTC
R6 of dcf2fb (opus-worker, 2026-12-08). This confirms in `pipeline_sim` that the "fill jump with `rebuffers` and `restarts` unchanged" (be2d1b runs 29, 129, 184, 271) is the uncounted `Reset`-in-Concealing re-prime.

Setup: `prelock_chain_is_bounded`, printed cadence; real ingest + `Mixer`; 48k +100 ppm, C128 B480, unseeded, 30 s. The sender is held in 17 ms naps with a pause of 30–70 ms every 100–300 ms; each pause's backlog is sent at once. Every Priming entry is listed with its cause and the counters across it (seeds 1–3, without the pre-lock refill / with it):
- re-buffer: 0 / 1–2 per seed;
- `Reset` taking effect in Concealing: 26, 18, 17 / 26, 17, 16. A pause over 50 ms ends the timeline through the inter-arrival timer while the stream is silent;
- Stalled restart (debt past 50 ms, then the restart `Reset`): 0 in every seed;
- restart in Streaming (the only `Reset` that counts `restarts`): 32, 29, 44 / 32, 30, 44;
- no entry with any other cause.

Each `Reset` in Concealing gains exactly one `underrun` and no `rebuffers` or `restarts` (except where a Streaming restart falls in the same bracket), and the fill is on the target 1 s later, e.g. seed 1 at 1.361 s: fill 64.28 ms under a target of 66.46 ms, then 71.96 ms at 69.73 ms. `timeline_reset` stays 0 (only a forced timeline counts it).

So a 1 Hz sampler sees the fill jump to the target with `underrun` +1 and nothing else, which is how SPEC §5.5.3 and §5.12 define it. Whether that re-prime should be countable is this story's question. The Stalled path did not occur in this cadence: the timer ended the timeline first. No Priming entry fell outside the three causes, so no defect story is filed.

## [fable] 2026-12-09 01:20 UTC
From 10ae96's Gate 1 (Fable, 2026-12-08): this story stays separate from 10ae96's part (a). Part (a) is after the first lock and goes through the fill bound of §5.6.3: a re-prime on a fill reading that is above the ring, then about 25 underruns a second until the next re-prime 10 s later. The records here are at the start of the tone, before the lock (no fill bound, Limits (3)), with one underrun and no re-buffer; the candidate from 7fd335 R4 (a stall on 50 ms of debt, then priming again) is a counting question, not that chain.

One thing is shared: render blocks late by up to 50 ms and caught up back to back. 10ae96 builds `clock_sim` cases for that (`rebuffer_chain.rs`: stalls of 30 to 115 ms with sender holds), and its result says whether such a stall can leave the DLL fill above the ring. If it can, the "first loud window is a short blip" candidate here gets a second reading (a start on a fill that was not there), so read 10ae96's decision note before step 1. No dependency is set: step 1 here can run first.
