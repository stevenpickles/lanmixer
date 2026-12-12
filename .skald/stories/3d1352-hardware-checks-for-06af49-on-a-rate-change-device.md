---
title: "Hardware checks for 06af49 on A: rate change, device away, Mesh Card"
status: "ready"
rank: 570
tags: ["epic:m2-windows", "hw:win-a", "owner:human", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-06T21:34:59Z"
updated_at: "2026-12-12T22:37:40Z"
---
## Requirements

Hardware checks for 06af49 (WASAPI device invalidation recovery) not run before its merge (human decision 2026-12-06: merge now, test later). Run them on A with the merged `dev` build when the human is available (e.g. next weekend with C), using the prepared scripts and README in the orchestrator scratchpad `hw-06af49\` (copy them into the repo's hardware report if the scratchpad is gone):
- Rate change with a client streaming (06af49 acceptance 12): the endpoint's default format 48000 Hz -> 44100 Hz and back (the human changes it in mmsys.cpl, or an agent with desktop control); each time "output device lost" then "output device reopened" with the new `fs_out` within 3 s, same session generation, Streaming and locked within 15 s, no underrun/rebuffer increase after that; original format restored and confirmed.
- Device away for at least 65 s with a client streaming (06af49 acceptance 13), by unplugging the Mesh Card or by `pnp-cycle.ps1` (Disable/Enable-PnpDevice, one UAC prompt; it always re-enables): telemetry at 1 Hz throughout, the reopen-failure WARN at most once per 60 s after the first, "reopened" within 3 s of the endpoint returning, same session, Streaming and locked within 15 s.
- When the Mesh Card is back: `LANMIXER_HW_DAC="Mesh Card"` wasapi_hw tests (06af49 acceptance 9) and the 60 s smoke on it.

## Acceptance

- [ ] Rate-change check passed on A, logs and numbers in a hardware report note
- [ ] Device-away check passed on A, logs and numbers in a hardware report note
- [ ] Mesh Card wasapi_hw tests and smoke passed on A
- [ ] Any failure filed as a bug story against 06af49's code

## [fable] 2026-12-12 22:37 UTC
From e28dc3 (PR #97 Gate 2, finding 7), moved here at its Gate 1 on 2026-12-12: the hardware scripts (`hw-06af49\`, `pnp-cycle.ps1`) should, after the disable/enable cycle, confirm two things before the run counts: the endpoint is an active render endpoint again (`lanmixer --list-devices --config <server config>` lists it), and the default console render endpoint is the same as before the cycle (the `*` line of the same listing, taken before and after). Record both in the hardware report. If the default moved, stop and tell the human; do not set it back from a script.
