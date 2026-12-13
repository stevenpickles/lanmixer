---
title: "Hardware verification: C → A 1 h soak"
status: "ready"
rank: 350
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "owner:human", "release:0.2.1"]
blocked_by: ["06af49", "1a0079", "632685", "66ca91", "fc1f21"]
created_at: "2026-12-01T15:03:22Z"
updated_at: "2026-12-13T16:59:58Z"
---
## Requirements

Milestone exit verification per SPEC §7 M2 using docs/hw-report-template.md.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] 1 h with zero underruns per telemetry
- [ ] Silence handling verified
- [ ] DAC unplug/replug recovery verified
- [ ] Measured added latency recorded
- [ ] hw:win-c (moved here from 632685 at its Gate 1, C being unavailable until about 2026-12-12; agent-run, read-only): on C, `lanmixer --list-devices` with the client config lists the same render endpoint names and default as `Get-PnpDevice -Class AudioEndpoint -Status OK` / Sound settings, and each endpoint's mix format and engine periods equal the S1 probe's (`spikes/s1-wasapi-probe`, expected 480 / 480 / 480 / 480 at 48 kHz per SPEC §6.1); output recorded in the hardware report. A mismatch is filed as a bug story against 632685's code
- [ ] hw:win-a (from 632685 Gate 2; the Mesh Card was absent on 2026-12-06, so 632685 was checked on Realtek): with the Mesh Card connected, `lanmixer --list-devices` with the server config on A lists it with the same name, id and default as `Get-PnpDevice -Class AudioEndpoint -Status OK`, and its mix format and periods equal the S1 probe's; output recorded in the hardware report
