---
title: "Hardware: measure C to A added latency with the latency tool; confirm or revise N"
status: "ready"
rank: 920
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "model:opus", "release:0.2.1"]
blocked_by: ["1a0079"]
created_at: "2026-12-14T16:34:54Z"
updated_at: "2026-12-14T16:35:57Z"
---
## Requirements

Measure the latency lanmixer adds from Computer C to Computer A with the
latency tool of story `1a0079 (Latency measurement tool)`
(`crates/lanmixer/examples/latency.rs`), show that the measurement
repeats within ±0.5 ms, and confirm, tighten or revise N = 40 ms (SPEC
§1.2 goal 2, OI-1, §7 M2). No extra hardware: A has no capture endpoint
and no cable joins the machines; the tool uses a WASAPI loopback tap on
each machine and a clock-offset exchange over the LAN.

What is measured is `L_mix` as `1a0079` defines it: from the engine mix
of the endpoint C's client captures to the engine mix of A's
"Speakers (Mesh Card)".

### Setup

* The same commit of `dev` (with `1a0079` merged) on both machines.
  On C: `cargo build --release -p lanmixer --example latency` in the
  checkout C already uses for `lanmixer.exe`, or copy
  `target\release\examples\latency.exe` from A.
* A: `lanmixer.exe` server as in the M2 runs (Mesh Card, 48 kHz), with
  `LANMIXER_WAKE_LOG` set, stderr kept. Then
  `latency listen --device "Speakers (Mesh Card)" --bind <A's bind_ip>:55103 --peer <C's bind_ip>`.
* C: `lanmixer.exe` client as in the M2 runs. Then
  `latency probe --device <C's capture endpoint> --bind <C's bind_ip> --connect <A's bind_ip>:55103`.
* Nothing else plays on C or on A's Mesh Card during a run (the tool's
  quiet check fails the run otherwise).
* The pulses (−20 dBFS by default, two per second) are audible on A's
  speakers, and on C unless its endpoint is muted (C's loopback is taken
  before volume and mute, SPEC §6.2, so muting C does not change the
  measurement). The tool changes no volume, mute or device setting.
* Machine change that needs the human's consent first (Q3): an inbound
  Windows Firewall rule on A for UDP 55103 from C's address, removed
  after the runs.

### Runs

1. Session 1: after the session has been Streaming for 120 s, five
   consecutive runs of 30 s.
2. Restart the client on C (a new session), wait 120 s, five more runs.
3. A run is repeated, and the repeat is recorded, if `underrun`,
   `rebuffers`, `restarts` or `target_ms` changed during it, or if it
   overlaps a render line step by the §5.11 wake-log rule.

### Report

For each session: every run's summary line; the median `L_mix` of the
five; `target_ms`, `setpoint_ms`, `fill_ms` and `burst_ms` from the
server's 1 Hz summary; `R_A` = the wake log's median `padding / fs`
(the server render stream's own queue); `L_mix − R_A`; and the
difference between `L_mix` and the §1.2 model for the measured
`burst_ms` and render period (capture delivery + `target_frames` +
1 ms network).

### SPEC

A docs-only PR updates §1.2 ("Unmeasured assumptions" and the sentence
on the render path), OI-1 in Appendix B and §7 M2 with the measured
figures, and states N as the human decides under Q1 below.

## Acceptance

- [ ] Both machines run the same commit; the exact command lines and the commit are in the report
- [ ] Session 1: five valid runs whose medians lie within ±0.5 ms of the median of the five; every run has at least 90 % of pulses matched and an offset uncertainty (half the lowest round trip) of at most 0.1 ms
- [ ] Session 2 (client restarted): the same, and the difference between the two session medians is reported (no bound: a new session may settle at another target)
- [ ] No `underrun`, `rebuffers` or `restarts` during a counted run, and `target_ms` constant across the five of a session; excluded runs are listed with the reason
- [ ] The report gives `L_mix`, `R_A`, `L_mix − R_A`, the telemetry figures and the difference from the §1.2 model, in the `docs/hw-report-template.md` form ("Added latency" filled in with the method)
- [ ] Verdict against N = 40 ms by the definition the human chose (Q1); if the figure is above N, a `--kind question` note asks the human to revise N or to file a story that shortens the path, and this story waits
- [ ] SPEC §1.2, OI-1 and §7 M2 carry the measured figures (docs-only PR, Gate 2)
- [ ] The firewall rule added for the runs is removed, and its removal is in the report

## Found by

Gate 1 of `1a0079 (Latency measurement tool)`, 2026-12-14: the coarse
story split into the tool (code, checked on A alone) and this C → A
measurement.

## [fable] 2026-12-14 16:35 UTC · decision
Gate 1 (Fable), 2026-12-14: filed by the split of `1a0079`; requirements and acceptance written at Gate 1, APPROVE. Needs `1a0079` merged, both machines, and the human's answers to Q1 to Q3. The method, the definition of `L_mix` and its stated limit (the same loopback delivery point on both machines is assumed, not measured) are in the `1a0079` decision note. Expected from SPEC §1.2 and §6.1: about 34 ms from the model plus about 8.4 ms of render queue at 336 frames, so `L_mix` near 42 ms; that is a prediction to test, not a result.

## [fable] 2026-12-14 16:35 UTC · question
Which figure is the headline "added latency" that N = 40 ms is judged by? (a) `L_mix`, mix point on C to mix point on A, which includes the server's own render queue (about 8.4 ms at 336 frames) that SPEC §1.2 counts as 0; (b) `L_mix` minus that queue, which matches the §1.2 derivation. Recommended: (a). A player on A corrects for its own buffer, and nothing corrects for lanmixer's, so (a) is what a listener gets. The report gives both either way. With (a) the figure may exceed 40 ms, and N is then revised or a story shortens the render queue.

## [fable] 2026-12-14 16:35 UTC · question
Extra hardware: none is needed for this story, and none is requested. Without a physical link the C to A figure rests on one assumption (a loopback block is delivered at the same point of the engine pass on A and on C). Do you have a line-in or microphone input on C and a 3.5 mm cable from the Mesh Card output, and do you want a physical cross-check filed as a later story? Recommended: no for 0.2.1; proceed with the loopback-tap method and state the assumption in SPEC §1.2.

## [fable] 2026-12-14 16:35 UTC · question
Two things on the machines during the runs. (1) An inbound Windows Firewall rule on A: UDP port 55103, remote address C only, for `latency.exe`; added before and removed after the runs (needs an elevated prompt). May the agent add and remove it, or will you? Recommended: the agent adds it scoped to C's address and that port, and removes it in the same session. (2) The tool plays pulses at −20 dBFS, two per second, for about 30 s per run, heard on A's speakers (and on C unless C's endpoint is muted; muting C does not change the measurement). Recommended: accept, with C muted by you; say if a lower level is wanted (`--level-dbfs`).
