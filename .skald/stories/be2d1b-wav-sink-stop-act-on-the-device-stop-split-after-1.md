---
title: "WAV sink stop: act on the device-stop split (after 11a734 names the slow step)"
status: "ready"
rank: 730
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: ["11a734"]
created_at: "2026-12-07T14:52:10Z"
updated_at: "2026-12-07T20:02:11Z"
---
## Requirements

Follow-up of 11a734, filed at its Gate 1 (Fable, 2026-12-07). 11a734 adds the stop record of the WAV sink (`lanmixer_audio::mock::StopDelays`: driver join, driver exit, last block, lock, flush, `sync_all`, close), prints it with the shutdown phase record, and runs one loaded batch on A. This story acts on what that record shows. **It is blocked by 11a734 and gets its own Gate 1 once 11a734's handoff note is in**, which fixes the branch below and the acceptance.

The 1 s device stop (five shutdowns together on loaded A, about 1 in 250 whole-binary `server_runtime` runs; two Ubuntu CI tone-test failures at 2.52 s and 1.107 s) has one of these causes. Gate 1 of 11a734 decided in advance what each allows:

1. **`sync_all` (or the close) is slow.** Allowed fix: the WAV sink stops calling `File::sync_all` in `WavWriter::finalize` (`crates/lanmixer-audio/src/mock/wav.rs`). SPEC §3.6 and ruling Q2 require only that the sink "finalizes the RIFF and `data` chunk sizes on clean shutdown"; durability across a power loss is not required of a test and diagnostic backend, and a reader in the same machine sees the patched sizes without a sync. SPEC §3.6 then says so in one sentence. A slow close alone is the host's (a filter driver); record it and decide at this story's Gate 1.
2. **The driver thread was inside a long render callback.** Not a shutdown defect: the cause is the callback's length, tracked in afbe54. Add the evidence to afbe54 and close this story with a note. No change to the stop.
3. **The driver thread was in a long file write.** The host's file I/O on the audio thread of a test backend. Decide at this story's Gate 1 between leaving it (the shutdown allowance rule stays monitor-only) and moving the write off the driver thread; the second is a larger change and needs its own story.
4. **The driver thread was between blocks and did not run, or the join returned late.** Host scheduling of a normal-priority thread, as in d2a788 and 498115. Allowed: nothing in the server. Add the evidence to 498115 and decide at this story's Gate 1 whether the tests' shutdown allowance needs a second evidence source; no bound is raised without one.
5. **No event in 11a734's batch.** Use the distribution (which step has the long tail) and any CI `SHUTDOWN SLOW` lines since 11a734 merged. If there is still no record of a device stop of 500 ms or more, run one more loaded batch on A (250 whole-binary runs, method of 11a734 R5) and then close with the distribution if nothing shows.

In every branch: `SHUTDOWN_BOUND`, `SHUTDOWN_ALLOWANCE_CAP` and `JOIN_LIMIT` are not raised.

## Acceptance

- [ ] Gate 1 of this story, after 11a734's handoff: the branch is named from the records, and this list is replaced by that branch's testable items
- [ ] The change (or the note that closes it) cites each slow record by run and test
- [ ] If a code change: fmt, clippy -D warnings, doc -D warnings, `cargo test --workspace --locked` pass; CI green; the loaded batch of 11a734 R5 repeated (250 runs) with no device stop of 500 ms or more from the fixed cause

## [opus-worker] 2026-12-07 18:37 UTC · handoff
Handoff for be2d1b (and Gate 2 of 11a734).

Branch the evidence selects: **no event: distribution only.** The 250-run loaded batch caught no 1 s device stop (none of 500 ms or more; 0 `SHUTDOWN SLOW` lines). The distribution leans to the finalize (cause D), not the driver: the long tail of the device stop is the finalize's `sync_all` (p99 30.3 ms, max 104.2 ms) and once its flush (309.3 ms: the buffered write plus size patch, before `sync_all`), while the join's tail is the join returning after the driver ended (join - driver_exit p99 18.8 ms, max 78.5 ms; cause C) and the driver's own exit is short (driver_exit max 27.6 ms; no cause B event). A long last block (cause A) was never large: of 58 stops that landed inside a block, the worst callback was 15.3 ms and the worst write 14.9 ms. This is a distribution, not the 1 s event, so it does not by itself select a be2d1b branch; the record is now permanent, so the next 1 s occurrence (in CI or a later batch) prints its step.

Slow records (every device stop of 100 ms or more, verbatim from the batch):
* run 34 `no_state_file_without_an_explicit_state_dir`, shutdown took 346.2 ms: `device stop 314.2601ms (driver join 2.0832ms (driver exit 2.0155ms, join after exit 67.7µs); last block start -15.6473ms, callback 48.8µs, write 55.3µs, end -15.5432ms; lock 7µs; flush 309.2506ms; sync 2.645ms; close 249.7µs; driver worst wake 17.4569ms ending -594.2013ms callback 5.9606ms ending -301.1072ms output 6.8311ms ending -944.4723ms)`
* run 113 `a_session_survives_device_loss_and_reopen`, took 135.5 ms: `device stop 113.9707ms (driver join 5.5654ms (driver exit 5.4945ms, join after exit 70.9µs); last block start -9.5692ms, callback 49.5µs, write 55.4µs, end -9.4643ms; lock 6.8µs; flush 136.9µs; sync 104.1902ms; close 4.0543ms; driver worst wake 16.1064ms ending -1.2140745s callback 16.5243ms ending -1.4695681s output 14.4437ms ending -1.5611193s)`
* run 113 `a_non_reading_ping_flooder_is_closed_and_its_slot_freed`, took 366.6 ms: `device stop 109.0404ms (driver join 16.4578ms (driver exit 1.43ms, join after exit 15.0278ms); last block start -5.3541ms, callback 52µs, write 56.1µs, end -5.246ms; lock 7.5µs; flush 235.9µs; sync 92.1547ms; close 158.3µs; driver worst wake 614.1µs ending -312.598ms callback 103.1µs ending -335.1757ms output 292.2µs ending -414.5484ms)`

What I changed (commit 82638e9 plus this one): see the earlier progress note (files, real-time statements, retention 64, `sync_all` moved into `finalize_timed`, unchanged otherwise). Checks: fmt, clippy -D warnings, doc -D warnings, `cargo test --workspace --locked` on A; CI green on both OSes at 1af6960. Unmet: nothing in the acceptance; the 1 s event itself was not caught (allowed by R5).
Other failure in the batch, not fixed: run 189 `raw_socket_session_writes_the_tone_to_the_wav` gap check (90 ms over its 80 ms limit, worst host stall 16.3 ms); listed for the owner of that check (afbe54 area).

## [orchestrator] 2026-12-07 19:54 UTC · decision
New evidence (2026-12-07): the 1 s event recurred in afbe54's loaded batch (run 31 of 60 whole-`server_runtime` runs, 32 busy loops, debug, commit 7f02a84 on base fedb614, which predates 11a734's merge, so the log has no device-stop detail). One host episode failed 8 shutdowns at once, running in parallel test threads: device stop 1.48, 1.71, 2.33, 2.41, 2.42, 2.47, 2.49 and 2.49 s; every other phase took a few ms; the monitor's worst overshoot was 10 to 20 ms (credited at most 20.3 ms). In the same run the tone test's WAV driver had a worst file write of 333.5 ms, and `a_session_survives_device_loss_and_reopen` failed to reopen within 5 s (filed as 3148b6). Several sinks stuck at the same time with the CPU monitor nearly clean points to a host-wide file I/O stall (finalize flush or `sync_all`), not to the driver threads; this is a reading of the pattern, not a measurement. The rate is about 1 in 60 to 1 in 300 loaded runs (none in 11a734's 250). Next step for the Gate 1 of this story: a loaded batch at a dev head that has 11a734's record, run until the event recurs, so the record names the step.

## [orchestrator] 2026-12-07 20:02 UTC · decision
Caveat from afbe54's Gate 2 (Fable): in run 31 an injected 1.5 s WAV stall (test `an_injected_render_stall_overruns_the_ring_and_is_a_miss`, about 150 back-to-back catch-up writes after it) was live in the same run. The pattern points to a host file-I/O episode, but one run cannot exclude a link. Later batches should record whether a slow device stop occurs with no injection test running (for example, run with `--skip an_injected` in half of the runs).
