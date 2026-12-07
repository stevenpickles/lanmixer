---
title: "Skeleton two-client gate missed once on Windows CI after c11f29"
status: "done"
rank: 30
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-06T18:11:33Z"
updated_at: "2026-12-07T00:15:13Z"
---
## Requirements

`two_clients_mix_to_the_wav` (crates/lanmixer/tests/skeleton.rs) failed
once on windows-latest CI on 2026-12-06 (release dry run
https://github.com/stevenpickles/lanmixer/actions/runs/47682586662, first
attempt, commit c552419): "gate missed after 120.0039397s, and the worst
host stall was 13.3632ms". The rerun passed. It is the first failure of
this test seen after c11f29 (jitter buffer changes: 600 s burst window,
setpoint ramp at 0.05 ms/s, re-buffer only from Concealing, no re-acquire
after the first lock).

Rewritten at Gate 1 (2026-12-06, Fable). The log was read at Gate 1
(`gh run view 47682586662 --attempt 1 --log-failed`); the facts below are
from it and are the starting point, not the conclusion.

### What the failed run shows

1 Hz telemetry samples of the failed attempt, counted from the first:

| Samples | Observation |
| :--- | :--- |
| 2-16 | both slots Streaming at 52.0 ms (target = setpoint = 52), trim settling to about -2 ppm: a normal start |
| 17 | the render part is frozen (fill and trim identical to sample 16) while ingest `overrun` is 142 / 36: the render side has stopped consuming |
| 18 | `overrun` 772 / 729 datagrams (1 ms each), `lost` the same, `timeline_reset` 1, reported fill 341 / 334 ms: the stop lasted about a second |
| 19-29 | reported fill falls about 20 % per second through the setpoint; `underrun` rises to 4 / 3; one Priming sample (slot 1) and one Stalled sample (slot 0); `rebuffers` and `reacquires` stay 0 |
| 30-45 | Streaming at 31 ms (slot 0) and 13 ms (slot 1), far under the 52 ms setpoint; the trim slews by exactly -8 ppm per sample |
| 57 | slot 1 `underrun` 5; `burst_ms` has risen to 21.1 / 15.3 |
| about 95 | both trims reach the -500 ppm clamp ("trim frozen" for three pairs) |
| 121 (deadline) | slot 0 at 61 ms and -295 ppm (overshoot), slot 1 at 46 ms and still -500 ppm |

The gate's reasons: 90 pairs "trim off the drift" (the 16 ppm bound), and
before them "ingest counters", "render counters", "meter RMS", "not
Streaming", "not settled". `monitor_stalls` printed only
`STALL at 49126 over 13, STALL at 49139 over 11`: nothing at the time of
the stop, and nothing of [`STALL`] (20 ms), so the retry rule did not
apply.

So two things happened, and both need a cause:

* **A. The render side stopped for about a second and the stall monitor
  did not see it.** The WAV driver thread writes the file itself
  (`crates/lanmixer-audio/src/mock/wav.rs`, `BufWriter<File>`), so a
  blocked file write on the runner (disk, antivirus) is one candidate;
  starvation of that one thread is another. The monitor only measures the
  overshoot of its own 2 ms sleeps.
* **B. The streams did not come back to a clean state in the 103 s that
  were left.** Since c11f29 there is no re-acquire after the first lock,
  and a re-buffer is requested only in Concealing when the target is at
  least 1 ms above the setpoint (SPEC §5.6.3, Appendix B.1). Here the
  fill ended 20 to 39 ms under an unchanged setpoint, and the tracking
  loop removed that at the 8 ppm/s slew limit: about 70 s to the clamp,
  then an overshoot. `GATE_DEADLINE`'s comment still reasons with
  re-acquires ("a reacquire restarts the settle run ... about 62 s"),
  which c11f29 removed.

### To do

1. **Root cause of A.** Find what stopped the render side and why the
   monitor missed it. Reproduce the signature (ingest `overrun` in the
   hundreds with a frozen render part, monitor silent) on purpose, for
   example by delaying the WAV sink's write or the driver thread in a
   test build, and show that the candidate cause produces it. If the
   cause on the runner cannot be proven, say which candidates remain and
   what evidence separates them (add that evidence to the test's output
   so the next occurrence decides it).
2. **Root cause of B.** Explain samples 18 to 121 from the code: where
   the fill deficit comes from (why the streams resume 20 to 39 ms under
   the setpoint with no re-buffer), why the reported fill decays over
   10 s, and how long the tracking loop needs to return within the gate's
   16 ppm and counter conditions as a function of the deficit. Run the
   same injected stall on the parent of c11f29's merge (340f731) and on
   `dev`, and record time-to-gate for both. State whether c11f29 changed
   what the gate waits for (the Gate 1 reading is: yes, B).
3. **Product behaviour.** Whether B is a defect of the clock recovery is
   decided in a00397, not here: write the analysis into a00397 (confirm
   or correct its mechanism, or give the reason it is not a defect). No
   change to `lanmixer-dsp` or to SPEC §5 in this story.
4. **Fix the test** so that a host fault of kind A can no longer fail it
   with a single miss, and a server defect still does:
   * The one retry must be allowed by evidence of a host stall on the
     render side that a server defect cannot produce, or the analysis
     must say exactly which server defects could produce it and why that
     is acceptable. Candidates: the monitor also times a small write to
     the scratch directory (if A is file I/O); the WAV driver's own
     lateness against its frame-position deadline, reported by the mock
     driver. The monitor's doc comment ("it observes nothing of the
     server") is kept true or rewritten to what is true.
   * The retry stays a single one, on a fresh server with fresh clients;
     a second miss fails; every non-window check still runs on a missed
     gate.
   * No counter check, tolerance or window is weakened. `GATE_DEADLINE`,
     `SETTLE`, `GATE_PAIRS`, `TRIM_TOLERANCE_PPM` and `STALL` keep their
     values unless the analysis derives a new one from SPEC numbers; a
     larger deadline alone is not a fix (with B as it is, recovery from
     this stall takes longer than any reasonable deadline).
   * `GATE_DEADLINE`'s comment and the test docs are corrected for
     c11f29 (no re-acquire; what can delay the gate now and by how much).
   * The same applies to `two_clients_track_opposing_drift`, which shares
     the body.
   * When an attempt is abandoned, the test prints the evidence (which
     thread stalled, when, for how long) in the `RETRY` line and the
     GitHub warning, as today.
5. If the fix changes the mock driver or the WAV sink
   (`lanmixer-audio::mock`), it must not change the audio they produce or
   their timing in a normal run, and SPEC §3.6 is updated if their
   documented behaviour changes.

### Relation to other stories

* e00bda (Skeleton/server_runtime timing checks fail with every core
  busy): **not merged into this story.** It is about two other checks
  (the tone-gap bound in `server_runtime.rs` and the 1 s shutdown bound)
  under all-core saturation, and its first step is a scope decision and a
  failure-rate measurement. What the two share is the weakness of the
  stall signal (the monitor does not bound the stall of the threads that
  matter). e00bda is now blocked by this story and should reuse the
  signal built here.
* a00397: the product side of B (filed at this Gate 1).
* 9a7ea3 (recovery from render stalls before the first lock) and 2161ad
  (uncounted timeline restarts): related, unchanged.

## Acceptance

- [x] Analysis note on this story (`--kind decision`): the cause of A with the evidence that reproduces its signature (ingest `overrun` rising with a frozen render part, monitor silent), or the remaining candidates and the output added to tell them apart; the explanation of B sample by sample; whether c11f29 changed what the gate waits for
- [x] Time-to-gate measured with the same injected render-side stall (about 1 s, about 15 s after both slots stream) on 340f731 (before c11f29) and on `dev`, at least 5 runs each on Windows, release build; the table is in the note
- [x] a00397 updated with the mechanism (confirmed or corrected), or closed with the reason it is not a defect
- [x] A test (ignored like its siblings, run by the `skeleton` CI job, or a unit test of the new stall signal) injects the render-side stall and shows the designed outcome 10 times out of 10 on A: the attempt is abandoned with a `RETRY` line that names the render-side stall, and the fresh attempt passes
- [x] A negative check, recorded in the note: with the retry evidence absent (a miss forced without any host stall, for example by a mutant that holds the trim off the drift), the test fails on the first miss; and a second miss after a retry fails
- [x] No weakening: the diff changes none of `GATE_PAIRS`, `SETTLE`, `TRIM_TOLERANCE_PPM`, `STALL`, the counter conditions of `unclean_slot` / `unclean_client` or the window checks; `GATE_DEADLINE` is unchanged, or its new value is derived in the note from SPEC numbers; its comment no longer mentions re-acquires
- [x] Repeated runs on A (Windows, release, `--test-threads=1`, both two-client tests): 20 consecutive runs on an idle machine with 0 failures and 0 retries; 20 consecutive runs under load (16 busy loops, half of A's logical CPUs, plus a process writing 1 GiB files in a loop to the disk that holds `target`) with 0 failures, the number of retries and each retry's evidence line reported
- [x] CI: the PR's `skeleton (windows-latest)` and `skeleton (ubuntu-latest)` jobs pass on the first attempt, and so do 5 further runs started by the orchestrator (`gh workflow run release.yml --ref feature/8e80f2/skeleton-flake -f version=0.2.1`); any `skeleton retry` warning in them is quoted in the note
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` pass; no change under `crates/lanmixer-dsp` or SPEC §5

## [fable] 2026-12-06 20:24 UTC · decision
Gate 1 (Fable, 2026-12-06): APPROVED for kickoff with the rewritten Requirements and Acceptance. Split: the test and the root-cause analysis stay here; the possible product change is a00397 (Clock: fill stays far below the setpoint for minutes after a render-side stall), blocked by this story.

What Gate 1 found in the failed log (run 47682586662, attempt 1), beyond the story's original text:
1. The miss was not a slow settle. About 17 s into the attempt the server's render side stopped consuming for about a second (ingest `overrun` +772 / +729 datagrams, render part frozen, fill pinned at 341 / 334 ms), and `monitor_stalls` recorded nothing then (its only entries are 13 and 11 ms at 49 s). The WAV driver writes the file on its own thread, so a blocked write is a candidate the monitor cannot see.
2. After it, both slots resumed 20 to 39 ms under an unchanged 52 ms setpoint with no re-buffer, and the tracking loop slewed at 8 ppm/s to the -500 ppm clamp; 90 of the gate's pairs failed "trim off the drift". With c11f29's rules (no re-acquire after the first lock; re-buffer only when the target is above the setpoint) nothing shortens this, so the 120 s deadline could not be met. The original hypotheses (a ramp that outlasts the gate, a first-hold underrun) do not match the log: target and setpoint stayed at 52 ms throughout.

Decisions:
1. Acceptance requires the cause of both parts, with a reproduction by an injected stall and a before/after-c11f29 measurement, not only a passing test.
2. A larger `GATE_DEADLINE` is ruled out as the fix: the recovery seen takes longer than any deadline worth having, and it would hide a00397's question. The thresholds and counter checks are frozen by an acceptance item.
3. The fix is to let the single retry rest on evidence of a render-side host stall. The existing principle (the evidence must not be producible by a server defect) is kept as a requirement; if the chosen signal comes from the mock driver, the analysis must say what server defects it could excuse.
4. No `lanmixer-dsp` or SPEC §5 change here. Whether the slow post-lock recovery is a product defect is a00397's question; this story feeds it the analysis.
5. e00bda is not merged (different checks, different load, starts with a scope decision). It is now blocked by this story, to reuse the stall signal. Note added there.
6. Evidence is agent-runnable on A (20 idle and 20 loaded runs of both two-client tests, about 25 minutes per set) plus CI runs the orchestrator starts through the release dry run, because `ci.yml` has no `workflow_dispatch`. The disk-write load only writes and deletes scratch files under the worktree's `target` directory.
7. `model:opus` kept (timing, concurrency, clock-loop analysis).

Nothing here needs the human.

## [opus-worker] 2026-12-06 23:20 UTC · decision
Analysis (opus-worker, 2026-12-06): root cause of A and B, reproduction, and what c11f29 changed.

## Summary

* A: a single server thread, the WAV driver (which runs the render callback and then writes the block to the file), stopped for about 1.9 s. No other thread stopped. Injecting a 2 s block of that thread after a file write reproduces every part of the signature. Which host event blocked the thread on the runner cannot be proven from the old log. The test now prints the driver's own timing record, which tells the candidates apart.
* B: the stall corrupts the render DLL, not the arrival DLL. The fill that Priming uses to decide where to start is then too high by hundreds of ms, the streams restart 20 to 40 ms under the setpoint, and the slew-limited tracking loop then swings between the clamps for many minutes. The same happens on 340f731, the commit before c11f29. **Gate 1's reading is corrected: c11f29 did not change what the gate waits for in this failure.** The target never moved in the failed run, and before c11f29 only a target change could re-acquire or re-buffer after the first lock.
* Correction to the Requirements: the slot ring holds 57,600 frames (`lanmixer_dsp::ringbuf::SLOT_RING_FRAMES`), which is 1.2 s at 48 kHz and 1.31 s at 44.1 kHz, not about 341 ms. The 341 / 334 ms in sample 18 is the DLL fill estimate, not ring content. So the stall was about 1.15 s (to fill the ring) + 0.77 s (772 overrun datagrams of 1 ms), about 1.9 s, not about 1 s. A 1 s injected stall does not overrun the ring, and that attempt passed its gate at 103 s (`repro-dev-1`). The acceptance-2 measurement therefore uses a 2 s stall. That is "the same injected render-side stall" in the sense that matters here: it reproduces the failed run's signature (overrun 822 to 842 / 784 to 809 against 772 / 729).

## A: what stopped the render side

Signature to explain: ingest `overrun` rises by hundreds while the render part is frozen, and `monitor_stalls` stays silent.

* Who kept running: the network thread (it counted every overrun datagram at the 1 ms cadence), the control thread (the 1 Hz telemetry kept coming) and the test's 2 ms monitor thread (it recorded nothing around 17 s).
* Who stopped: the render part was frozen in sample 17. In this runtime the only render thread is the mock WAV driver: `crates/lanmixer-audio/src/mock/engine.rs`, `wall_thread` → `Device::fire`, which runs the render callback (`Mixer::process`) and then `WavWriter::write_block`, a `BufWriter<File>` of 64 KiB. That buffer is flushed with one `WriteFile` about every 0.17 s at 48 kHz stereo f32.
* Reproduction: `MEASURE_PLAYBACK_STALL_NS`, a scratch patch that is not committed, blocks the driver thread once for 2 s right after a WAV write, 15 s after both slots stream. Run `repro-dev-2s` (dev with the patch, `two_clients_mix_to_the_wav`, release) shows:
  * sample 20: the render part is frozen (fill, trim and counters identical to sample 19) while `overrun` is 832 / 793;
  * the next sample shows reported fill 329 / 325 ms, `timeline_reset` 0 / 1 (slot 0 restarted through Stalled, which is counted nowhere, 2161ad), then decay at about 20 % per second, underruns, and a fill far under the setpoint: the failed run's samples 17 to 45;
  * the monitor's list has nothing between 0 and 31 s (its first entry is "STALL at 31461 over 12", from load by other workers).
  The committed test `two_clients_retry_after_a_render_stall` injects the same stall through the new public hook and shows the same signature on every run (see item 4 below).
* Remaining candidates on the runner, and how the new record tells them apart. Each attempt now prints a line like `attempt mix: WAV driver: worst wake-up overshoot X ms ending T s in, longest render callback Y ms ending T s in, longest file write Z ms ending T s in; worst monitor overshoot W`. The miss message and the `RETRY` line print it too.
  1. A blocked file write: Windows cache-manager write throttling while the runner's disk flushes the build's dirty pages, or a filter driver (Defender) on the new file under `target/tmp`. This shows as a long `file write`. It is the most likely candidate: the monitor (same priority) and the network thread kept running, so the CPUs were not starved, and only a blocking call on that one thread fits. The first writes of a new WAV file took 24.1 ms on A in one run (`mutant-off-drift`, at 0.2 s), which shows that this path can block for tens of ms even on a fast desktop.
  2. The driver thread descheduled on its own, with the monitor still running. This shows as a long `wake-up overshoot` if it hits a sleep.
  3. The render callback itself: a hard page fault in server code or data, or a server defect. This shows as a long `render callback`. Preemption that falls inside the callback also lands here and cannot be told apart from a slow callback.
  The next occurrence decides between them.

## B: samples 18 to 121, from the code

Telemetry `fill_ms` is the §5.6.2 DLL fill `Ŵ(t) − (R + φ + ρ·(Ŷ(t) − Y_j))`, not ring content.

1. **Stall (samples 16 to 17).** The ring fills at 1 frame per ms of input, and after about 1.15 s `overrun` starts. Overrun datagrams update `last_accept_time` but give the arrival DLL no point (§5.4 step 8).
2. **Catch-up (sample 18).** The wall-clock driver computes deadlines from the frame position, so on waking it fires the about 190 overdue blocks back to back, each stamped with its actual wake time (`wall_thread`). The render DLL is offered 190 points within a few ms. Its mean spacing `S` (EMA 0.05 per point) collapses to about 10 ms × 0.95^190 ≈ 0.6 µs, so the min-delay window `min(16·S, 0.1 s)` closes on nearly every point. The early points of the burst, which are up to 1.9 s late against the device line, reach the loop one by one (`Dll::offer`/`step`, `k1 = K1·Δt` for a Δt of about 2 s on the first). `Ŷ` drops hundreds of ms behind the true output count, and `r_Y` hits the ±1000 ppm rate bound.
   A scratch simulation of `RenderDll` alone (10 ms blocks, one stall, overdue blocks 20/100/300 µs apart) gives `Ŷ − Y` at +1 s after the stall:

   | Stall | 20 µs | 100 µs | 300 µs | stamped at their due times |
   | :--- | :--- | :--- | :--- | :--- |
   | 0.5 s | 0 | 0 | 0 | 0 |
   | 1.0 s | 0 | −19 ms | −62 ms | 0 |
   | 1.5 s | −79 ms (at +2 s) | −180 ms | −246 ms | 0 |
   | 2.0 s | −320 ms (at +2 s) | −440 ms | −532 ms | 0 |
   | 3.0 s | −1102 ms (at +2 s) | −1286 ms | −1413 ms | 0 |

   The error then decays by about 0.81 per second (the DLL's `K1 = 0.2147 s⁻¹`), passes through 0 at about +12 s, overshoots by +3.3 ms at about +20 s and is gone after about 40 s. The failed run's reported fill decays at the same rate: 341 → 267 → 209 → 169 → 135 → 110 ms, a ratio of 0.78 to 0.81 per sample.
3. **The timeline restart.** Once the catch-up frees ring space, the next datagram shows a gap of about 770 ms > `G` (50 ms), and ingest starts a timeline (`timeline_reset` 1, `lost` 772; the arrival DLL is shifted, since the jump is plausible). Alternatively, if the slot reached Stalled first, the restart request starts it and nothing is counted. The render side plays to the `Reset`, enters Priming, and leaves through the aligned exit (§5.6.3): `skip = min(fill − target, (W − R') − W_low)`, using the too-high fill. The first exit, made while the error is hundreds of ms, skips down to `W_low` (12.7 ms at 48 kHz / 480). That leaves almost no real margin.
4. **Samples 19 to 29.** The reported fill decays onto the true fill. The PI sees a positive error and raises the trim (+7 to +19 ppm), the wrong way, but too little to matter. The true fill sits near `W_low`, so 1 ms arrival jitter causes underruns (`underrun` 3 to 4, debt-covered resumes). One slot reaches Stalled, which restarts the timeline, so it passes through Priming again; the brief Priming sample of slot 1 is that. Each later aligned exit again uses a fill that is too high by the render DLL error at that moment, so the stream restarts at about `target − E(t_exit)` of real data. The streams therefore settle 20 to 40 ms under the setpoint: the error left at the last re-prime plus the `W_low` floor of the first. In one 340f731 run (run 2, slot 1, 44.1 kHz) the true fill stayed at `W_low` long enough to underrun 465 times in 40 s.
5. **Samples 30 to 121: the tracking loop.** With `e = fill − setpoint` between −20 and −40 ms, `δ_raw = Kp·e_f + I` (Kp = 349 ppm/ms) is −7,000 to −14,000 ppm. `δ` therefore moves at the 8 ppm/s slew limit (−8 ppm per sample, as logged), `I` does not integrate (anti-windup), and after 62.5 s `δ` reaches the −500 ppm clamp (the failed run's sample 95). The fill rises at `1000·(d − δ)` ms/s: by `0.004·t²` ms while slewing (15.6 ms by the clamp), then by 0.5 ms/s. `δ` only turns back when `e` is within about `|δ|/Kp` (about 1.4 ms) of zero, and the turn back to 0 takes another 62.5 s, during which the fill gains about 15.6 ms more. So the loop overshoots by about the size of the deficit. The failed run's slot 0 shows this at sample 121 (61 ms, −295 ppm, still unwinding), while slot 1 (larger deficit) was still at the clamp.
6. **Time to the gate as a function of the deficit D.** The first zero crossing of `e` comes after `t1 = √(250·D)` s for D ≤ 15.6 ms, or `62.5 + (D − 15.6)/0.5` s for larger D (13 ms → 57 s; 21 ms → 73 s; 39 ms → 109 s). After that the fill swings around the setpoint with an amplitude close to D, a half-period of about 2·t1, and a decay of only 0.6 to 0.9 per half-cycle in the runs (slot 0 of `repro-dev-2s`: −23 → +14.7 → −12.9 → +10.4 ms). The gate needs `|δ − d| ≤ 16 ppm` for 12 consecutive pairs. With a slew of 8 ppm/s a swing passes through that band in at most 4 s, so the gate can only open once the swing is smaller than about `0.004·2²` ms, that is once it has died out. In every injected run below, that took longer than the 583 s left before the 600 s deadline (`repro-dev-2s` on dev opened at 505 s, 488 s after the stall: slot 1's swing ended at about 335 s with an underrun, a target rise to 63 ms and a re-buffer that refilled to the new target; slot 0 had re-buffered early, at about 40 s, but restarted 22 ms under its new 67 ms target and swung on). A deadline that covers this would be over 10 minutes per attempt; Gate 1's decision 2 stands.

## Did c11f29 change what the gate waits for?

No, not for this failure. Both commits run the same sequence (table below): no re-acquire and no re-buffer while the target stays put, the same 20 to 40 ms deficit, the same slew-limited swing, and no gate within 600 s. Before c11f29 a re-acquire or re-buffer after lock needed a target change (a rise re-buffered or re-acquired). In the failed run the target stayed at 52.00 / 52.02 from start to deadline, so 340f731 would have done the same. What c11f29 did change, and where it can help: an underrun with a target rise during the swing re-buffers from Concealing (`repro-dev-2s`, slot 1 at about 335 s, `burst_ms` 39 ms), and the aligned exit then refills to the target with a render DLL that has settled by then. A re-buffer made while the render DLL is still wrong does not help (slot 0, about 40 s).

The `GATE_DEADLINE` comment's old reasoning ("a reacquire restarts the settle run … about 62 s") is gone. The comment now lists what can delay the gate since c11f29 (a target rise: about 20·R s; a break of Streaming: SETTLE + 12 pairs; a stall that overruns the ring: minutes, so it is covered by the retry, not by the deadline).

## Time to the gate after an injected 2 s render stall (acceptance 2)

Each run: release build of the commit plus the scratch injection patch (`MEASURE_PLAYBACK_STALL_NS`, identical on both commits; the mock and `skeleton.rs` are the same on both apart from one line), `two_clients_mix_to_the_wav`, 2000 ms stall injected 15 s after both slots streamed (17.0 s into the gate in every run), gate deadline raised to 600 s by the patch. "Time to gate" is from the stall. Per slot: lowest reported fill from 15 s after the stall / `underrun` / `rebuffers` / `reacquires` at the end / trim at the deadline (drift 0, so `|trim|` > 16 ppm means outside the gate). The two commits ran at the same time, one run of each in parallel, on A (32 logical CPUs) while up to four other workers were building. The load sampled before each run is in the last column (3 × 1 s CPU samples, then the number of cargo and rustc processes). Over the 20 samples CPU averaged 6 % and peaked at 21 %. The deterministic loop dynamics that decide the result do not depend on that load.

| Commit | Run | Time to gate | Slot 0 (48 kHz) | Slot 1 (44.1 kHz) | Load before the run |
| :--- | :--- | :--- | :--- | :--- | :--- |
| 340f731 | 1 | no gate (> 583 s after the stall) | 20.4 ms / 2 / 0 / 0 / -41 ppm | 17.8 ms / 2 / 0 / 0 / -106 ppm | cpu%=21/7/6 cargo+rustc=2 |
| 340f731 | 2 | no gate (> 583 s after the stall) | 28.5 ms / 4 / 0 / 0 / +79 ppm | 19.0 ms / 465 / 0 / 0 / -104 ppm | cpu%=8/2/8 cargo+rustc=0 |
| 340f731 | 3 | no gate (> 583 s after the stall) | 21.2 ms / 6 / 0 / 0 / -46 ppm | 24.6 ms / 6 / 0 / 0 / +8 ppm | cpu%=9/6/2 cargo+rustc=2 |
| 340f731 | 4 | no gate (> 583 s after the stall) | 20.2 ms / 3 / 0 / 0 / -57 ppm | 20.3 ms / 3 / 0 / 0 / -36 ppm | cpu%=6/8/5 cargo+rustc=0 |
| 340f731 | 5 | no gate (> 583 s after the stall) | 20.1 ms / 4 / 0 / 0 / -59 ppm | 11.4 ms / 11 / 0 / 0 / -191 ppm | cpu%=10/0/9 cargo+rustc=0 |
| dev | 1 | no gate (> 583 s after the stall) | 20.4 ms / 2 / 0 / 0 / -43 ppm | 25.5 ms / 3 / 0 / 0 / +23 ppm | cpu%=13/1/8 cargo+rustc=4 |
| dev | 2 | no gate (> 583 s after the stall) | 32.9 ms / 5 / 0 / 0 / +131 ppm | 15.8 ms / 5 / 0 / 0 / -133 ppm | cpu%=0/6/16 cargo+rustc=2 |
| dev | 3 | no gate (> 583 s after the stall) | 19.9 ms / 4 / 0 / 0 / -72 ppm | 13.7 ms / 7 / 0 / 0 / -161 ppm | cpu%=5/8/4 cargo+rustc=4 |
| dev | 4 | no gate (> 583 s after the stall) | 20.1 ms / 4 / 0 / 0 / -64 ppm | 18.8 ms / 4 / 0 / 0 / -70 ppm | cpu%=9/0/10 cargo+rustc=2 |
| dev | 5 | no gate (> 583 s after the stall) | 24.0 ms / 4 / 0 / 0 / +13 ppm | 31.4 ms / 4 / 0 / 0 / +126 ppm | cpu%=0/5/15 cargo+rustc=2 |

Result: 0 of 5 runs on 340f731 and 0 of 5 on dev reach the gate within 583 s of the stall. The runs show the same sequence on both commits: reported fill about 290 to 330 ms right after the stall, decaying at about 0.81 per second, a deficit of 11 to 33 ms, a swing to the ±500 ppm clamp, and an overshoot peaking at 66.7 to 69.0 ms in every one of the 20 slot traces (how little the runs differ shows that the swing is deterministic). No run re-acquired or re-buffered. Outside the table: the one dev run with a 900 s deadline (`repro-dev-2s`) opened the gate at 505 s, 488 s after the stall. Each slot re-buffered once after an underrun with a target rise: slot 0 at about 40 s, while the render DLL was still wrong, so it did not help; slot 1 at about 335 s, which ended its swing. The 1 s stall (`repro-dev-1`) did not overrun the ring and opened the gate at 103 s.

## The fix (acceptance 4 to 6)

Commit 107106a.

* `lanmixer-audio::mock` (wall-clock driver only): per block it reads `monotonic_ns()` three times and keeps, in single-writer atomics, the worst sleep overshoot (`wake`), the longest render callback (`callback`) and the longest output write (`output`), each with its end time (`DriverDelays`). An in-process server's sink is reached by its path: `wav_sink_delays`, `reset_wav_sink_delays`, `inject_wav_sink_stall`. The injection is one relaxed load per block when nothing is pending, so the audio and the block schedule of a normal run are unchanged. SPEC §3.6 now describes the record and the hook.
* The retry rule (`common::host_stall`): the single retry is allowed if, during the gate, the 2 ms monitor overshot by `STALL` (20 ms, unchanged) **or** the WAV driver thread overshot one of its own sleeps by `STALL` **or** spent `STALL` in one file write. A long render callback is never evidence. The record is reset when client B starts, so it covers the gate only. This was added after the first negative run below: the first writes of a new WAV file took 24.1 ms on A.
  * What a server defect could do to this evidence: the file write runs after the callback returns and touches only the host's file I/O, so only a defect that saturates the disk or every CPU could lengthen it. The sleep overshoot is host scheduling, which a defect can lengthen only by starving the CPUs. That is the same caveat the monitor already had. Callback time, where a server defect or a lock in the render path would show, is excluded. Preemption that happens to fall inside the callback is therefore not excused either; the test then fails, as before.
  * Why that is acceptable: the evidence buys exactly one retry, on a fresh server with fresh clients, and that attempt has to pass on its own. A server defect that reproduces fails the second attempt. Only a defect that misses once *and* coincides with a real ≥ 20 ms host stall in the same attempt gets one more chance, which is the risk the 9e8f77 rule already took.
* `two_clients`: a first miss with no evidence panics with the whole record. A retry prints `RETRY <test>: gate missed after X; render-side stall: a WAV driver file write took 2000.1 ms ending 19.0 s in` (or the sleep or monitor equivalent), and the same text goes to the `skeleton retry` GitHub warning. A second miss panics with both attempts' evidence. Every attempt prints `attempt <dir>: WAV driver: worst wake-up overshoot …, longest render callback …, longest file write …; worst monitor overshoot …`, so a future miss on CI shows which of the A candidates it was. All checks outside the window still run on a missed gate. Both two-client tests share the body.
* New `two_clients_retry_after_a_render_stall` (ignored, a third step of the `skeleton` CI job on Windows and Linux, also macOS nightly): it injects 2 s, 15 s after both slots stream, and requires a retry whose reason names the WAV driver file write. Its doc comment says it must change with a00397 if recovery becomes fast. New unit test `host_stall_evidence_is_never_the_render_callback` (runs in `check`) pins the rule, the 20 ms edge included. New mock tests check that the record separates a slow callback from a stalled write, and that a virtual-clock sink records nothing.
* Not changed (acceptance 6): `GATE_PAIRS` 12, `SETTLE` 20 s, `TRIM_TOLERANCE_PPM` 16, `STALL` 20 ms, `GATE_DEADLINE` 120 s, `unclean_slot`, `unclean_client`, `check_window` and every window check. `git diff dev -- crates/lanmixer/tests/skeleton.rs` touches only the gate's injection hook, the retry body, `Mixed`/`Miss`, the `GATE_DEADLINE` comment (no re-acquire reasoning left), docs and the new tests. Nothing under `crates/lanmixer-dsp` and nothing in SPEC §5 changed.

## Negative checks (acceptance 5)

Built from this branch with a scratch mutant (env-switched, not committed), run on A, release:

* **Miss without evidence → fails at once.** `MUTANT_OFF_DRIFT`: the gate expects slot 0 at +40 ppm, as a loop held 40 ppm off the drift would show. `runs/mutant-off-drift-2`, with the reset in place: `panicked … gate missed after 120.0017845s, with no host stall of 20ms or more: WAV driver: worst wake-up overshoot 13.8 ms ending 25.0 s in, longest render callback 8.5 ms ending 25.0 s in, longest file write 0.7 ms ending 37.4 s in; worst monitor overshoot 8.7178ms`. No retry; `test result: FAILED`. This ran while I was compiling the workspace, which accounts for the 8 to 14 ms.
  The first try of this mutant, before the reset existed (`runs/mutant-off-drift`), *was* retried because of a 24.1 ms file write at 0.2 s, the creation of the WAV file before any client. That is why the record is now reset when B starts.
* **Second miss after a retry → fails.** `MUTANT_STALL_BOTH`: the retry is stalled too (`runs/mutant-stall-both`): `RETRY two_clients_retry_after_a_render_stall: gate missed after 120.0092701s; render-side stall: a WAV driver file write took 2000.4 ms ending 20.0 s in`, then `panicked … gate missed twice: after 120.0092701s (render-side stall: …2000.4 ms…), then after 120.0071908s (render-side stall: a WAV driver file write took 2000.3 ms ending 19.0 s in; …)`, `test result: FAILED`.

## Runs on A (acceptance 4 and 7)

Release, `--test-threads=1`, the test binary of commit 107106a run directly. The background load sampled before each run is given as CPU % (3 × 1 s samples) and the number of cargo and rustc processes (other workers' builds).

* **Acceptance 4: `two_clients_retry_after_a_render_stall`, 10 consecutive runs: 10 of 10 passed with the designed outcome.** Each first attempt was abandoned after 120.0 s with `RETRY two_clients_retry_after_a_render_stall: gate missed after 120.00…s; render-side stall: a WAV driver file write took 2000.2 to 2000.5 ms ending 19.0 to 20.0 s in`, and each fresh attempt opened the gate after 33 to 34 s. Load: CPU 0 to 8 %, no cargo or rustc.
* **Acceptance 7, idle: both two-client tests, 20 consecutive runs, 40 attempts: 20 of 20 passed, 0 failures, 0 retries.** Gate after 33 s (18 attempts) or 34 s (22). Worst over all 40 attempts: monitor 2.76 ms, driver wake-up 2.5 ms, render callback 0.3 ms, file write 3.6 ms. Load: CPU mean 3.6 %, max 14 %, no cargo or rustc. The idle runs were not disturbed by other workers.
* **Acceptance 7, loaded: 16 busy loops (half of A's 32 logical CPUs) plus a `dd` loop writing and deleting a 1 GiB file with fsync under this worktree's `target` (about 1.07 GB/s measured). 20 consecutive runs, 40 attempts: 20 of 20 passed, 0 failures, 0 retries, so no retry evidence lines.** Gate after 33 s (28 attempts) or 34 s (12). Worst over all 40 attempts: monitor 9.9 ms, driver wake-up 9.7 ms, render callback 0.6 ms, file write 47.0 ms. 5 of the 40 attempts had a file write of 20 ms or more under the disk load. None of them missed its gate, but each would have allowed the retry if it had. That is the intended rule: a real host stall, on the host's I/O. Load: CPU mean 58 % (55 to 69 %). Only processes this script started were used, and all were stopped afterwards (checked: no `dd`, loop or test process left, load file removed).
* A first idle batch and 4 retry runs were made by mistake with a stale binary from before the delay-record reset (20 of 20 and 4 of 4 passed). They were discarded, and everything above was rerun with the rebuilt binary.

Not done here: acceptance 8 (CI and release dry runs) is the orchestrator's. The removed worktrees of 340f731 and dev (measurement only) are gone. The scratch patches and run logs are under the session scratchpad (`measure.patch`, `runs/`).

## [opus-worker] 2026-12-06 23:20 UTC · handoff
Handoff (opus-worker, 2026-12-06). The story is ready for Gate 2. The analysis with all numbers is in the decision note above.

Files changed (commit 107106a):
* `crates/lanmixer-audio/src/mock/engine.rs`, `mock.rs`: the wall-clock driver's delay record (`DriverDelays`: worst sleep overshoot, longest render callback, longest output write, each with its time); `wav_sink_delays`, `reset_wav_sink_delays`, `inject_wav_sink_stall` (WAV sinks by path); docs.
* `crates/lanmixer/tests/common/mod.rs`: `host_stall` (the retry evidence rule) and `driver_text`; monitor doc comment extended (still true).
* `crates/lanmixer/tests/skeleton.rs`: the retry rests on `host_stall` (monitor, or WAV driver sleep or file write ≥ `STALL` during the gate; never the callback); the record is reset when B starts; each attempt prints the record; RETRY/warning/second-miss messages carry the evidence; `GATE_DEADLINE` comment rewritten (no re-acquire); new ignored `two_clients_retry_after_a_render_stall`; new unit test `host_stall_evidence_is_never_the_render_callback`.
* `crates/lanmixer-audio/tests/mock.rs`: 2 new tests (record separates a slow callback from a stalled write; virtual clock records nothing).
* `.github/workflows/ci.yml`, `macos-nightly.yml`: third skeleton step for the new test, first step skips it and expects 6 passed; job timeout 25 → 35 min.
* `docs/SPEC.md` §3.6, `CONTRIBUTING.md` (skeleton job description).
* No change under `crates/lanmixer-dsp` or in SPEC §5; no threshold, window or counter check changed.

Results: fmt, clippy -D warnings, doc -D warnings clean; `cargo test --workspace` 723 passed, 0 failed; skeleton release non-ignored 5 passed. A: retry test 10/10 as designed; idle 20/20 with 0 retries; loaded 20/20 with 0 retries; negative checks fail as required; 340f731 vs dev 5 + 5 runs, no gate within 583 s on either.

Unmet / for others:
* Acceptance 8 (PR CI and 5 release dry runs) is the orchestrator's: unticked. The new CI step adds about 2.5 min per OS (the first attempt waits the full 120 s by design).
* Root cause A on the runner is not proven; the next occurrence's `attempt …` line decides between a blocked write, starvation and the callback.
* a00397 updated (decision note; title no longer says "since c11f29"); it is a defect, so left open. Its fix will change `two_clients_retry_after_a_render_stall` (documented in the test).
* e00bda can reuse `common::host_stall` and the driver record.
* Gate 1's "about 1 s" stall is corrected to about 1.9 s (ring 1.2 s); measurements used 2 s, and a 1 s stall does not overrun the ring.

## [fable] 2026-12-06 23:34 UTC · decision
Gate 2 (fresh Fable, PR #100 head c32f833, 2026-12-06): APPROVE, no blocking findings. Checked: `host_stall` never reads the render-callback time (wake is recorded only around the driver's own sleep; output only around the WAV write), so a slow server earns no retry; the evidence record resets after client B starts; a second miss and an unexcused first miss both fail. Test counts (6 + 1 + 1) and the 35 min timeout match in ci.yml and macos-nightly.yml. The mock instrumentation adds a few clock reads and relaxed atomics per block on the wall-clock mock driver only; nothing under lanmixer-dsp or SPEC §5 changed. PR CI green on the first attempt. Non-blocking findings went to a triage story (line continuations in workflows, a 60 ms host-timing assertion in the default suite, unrecorded lock wait, `inject_wav_sink_stall` visibility); the evidence-size point (a 20 ms write grants a retry though only a ring overrun explains the slow recovery) is noted on e00bda, and the retry test's dependence on the slow recovery on a00397.

## [claude] 2026-12-07 00:15 UTC · context
Acceptance 8 (orchestrator, 2026-12-07): PR #100 CI passed on the first attempt. Release dry runs on feature/8e80f2/skeleton-flake: 47716384004, 47716411624, 47717876324, 47718698444, 47719394064 all success (three more started at the same time were cancelled by the `release-<ref>` concurrency group, which keeps one pending run, and do not count). The only `RETRY` lines in them are the designed ones in `two_clients_retry_after_a_render_stall` (one per OS per run, each naming a WAV driver file write of 2000.1-2000.5 ms); no `two_clients` attempt retried. A sixth run (47720168459) was started by the sequential script.
