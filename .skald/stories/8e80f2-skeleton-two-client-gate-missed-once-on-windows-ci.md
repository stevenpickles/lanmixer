---
title: "Skeleton two-client gate missed once on Windows CI after c11f29"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-06T18:11:33Z"
updated_at: "2026-12-06T20:26:08Z"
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

- [ ] Analysis note on this story (`--kind decision`): the cause of A with the evidence that reproduces its signature (ingest `overrun` rising with a frozen render part, monitor silent), or the remaining candidates and the output added to tell them apart; the explanation of B sample by sample; whether c11f29 changed what the gate waits for
- [ ] Time-to-gate measured with the same injected render-side stall (about 1 s, about 15 s after both slots stream) on 340f731 (before c11f29) and on `dev`, at least 5 runs each on Windows, release build; the table is in the note
- [ ] a00397 updated with the mechanism (confirmed or corrected), or closed with the reason it is not a defect
- [ ] A test (ignored like its siblings, run by the `skeleton` CI job, or a unit test of the new stall signal) injects the render-side stall and shows the designed outcome 10 times out of 10 on A: the attempt is abandoned with a `RETRY` line that names the render-side stall, and the fresh attempt passes
- [ ] A negative check, recorded in the note: with the retry evidence absent (a miss forced without any host stall, for example by a mutant that holds the trim off the drift), the test fails on the first miss; and a second miss after a retry fails
- [ ] No weakening: the diff changes none of `GATE_PAIRS`, `SETTLE`, `TRIM_TOLERANCE_PPM`, `STALL`, the counter conditions of `unclean_slot` / `unclean_client` or the window checks; `GATE_DEADLINE` is unchanged, or its new value is derived in the note from SPEC numbers; its comment no longer mentions re-acquires
- [ ] Repeated runs on A (Windows, release, `--test-threads=1`, both two-client tests): 20 consecutive runs on an idle machine with 0 failures and 0 retries; 20 consecutive runs under load (16 busy loops, half of A's logical CPUs, plus a process writing 1 GiB files in a loop to the disk that holds `target`) with 0 failures, the number of retries and each retry's evidence line reported
- [ ] CI: the PR's `skeleton (windows-latest)` and `skeleton (ubuntu-latest)` jobs pass on the first attempt, and so do 5 further runs started by the orchestrator (`gh workflow run release.yml --ref feature/8e80f2/skeleton-flake -f version=0.2.1`); any `skeleton retry` warning in them is quoted in the note
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` pass; no change under `crates/lanmixer-dsp` or SPEC §5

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
