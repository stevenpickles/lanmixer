---
title: "One rebuffer per run on A with a local mock client (also v0.2.0)"
status: "ready"
rank: 570
tags: ["epic:m2-windows", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-06T21:11:00Z"
updated_at: "2026-12-06T21:11:00Z"
---
## Requirements

Found in the 1655a2 (Network thread priority (MMCSS) and DSCP EF marking) smoke on A (2026-12-06): a server on A (WASAPI, "Speakers (Realtek(R) Audio)", the Mesh Card was absent) with one `capture_mode = "mock"` client on A over A's LAN address shows **one underrun and one rebuffer** in most runs, 44 to 112 s after the stream starts, with `lost=0`, `late=0`, `dropped_frames=0`, `send_errors=0`. The fill steps from about 26-28 ms to 35-56 ms and `burst_ms` doubles at the same second (an arrival hold of about 13-20 ms). The v0.2.0 release binary shows the same: 1 of 1 five-minute runs and 2 of 3 two-minute runs. Other local UDP traffic (another worker's tests) was running on A at the same time.

Find the cause: an arrival hold on A (scheduler, timer, the other load) or a jitter-buffer rule (compare dcf2fb (Hold before the first lock on an unseeded session), which covers holds before the first lock). Logs: the 1655a2 smoke context note has the run tags and numbers.

- From the 1655a2 Gate 2 (2026-12-06): a 10 s junk-datagram flood (about 100k/s) on the audio port provokes one rebuffer in about 2 of 3 runs, on both v0.2.0 and the 1655a2 binary (all inside the flood window). The two 1655a2 S1 holds were larger (25.4, 32.7 ms) than the v0.2.0 one (19.7 ms): compare hold sizes on an idle A.

## Acceptance

- [ ] Reproduced or ruled out on an idle A with the Mesh Card, and the cause recorded
- [ ] If it is a lanmixer rule, a fix or a story for one; if it is the host, a note in the hardware report
