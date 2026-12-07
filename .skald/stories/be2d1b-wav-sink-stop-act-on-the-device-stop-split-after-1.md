---
title: "WAV sink stop: act on the device-stop split (after 11a734 names the slow step)"
status: "ready"
rank: 730
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: ["11a734"]
created_at: "2026-12-07T14:52:10Z"
updated_at: "2026-12-07T14:52:10Z"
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
