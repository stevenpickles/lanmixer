---
title: "Spike S1: WASAPI latency probe"
status: "in_progress"
rank: 10
tags: ["epic:spikes", "hw:win-a", "model:opus", "release:0.1.0"]
blocked_by: ["2c441c"]
assignee: "opus-s1"
created_at: "2026-12-01T15:03:18Z"
updated_at: "2026-12-01T15:53:39Z"
---
## Requirements

Throwaway probe binary (spikes/, not shipped) that measures on real hardware: shared-mode
engine periods (GetSharedModeEnginePeriod) of the USB DAC and of C's endpoint; loopback chunk
sizes with and without a silent IAudioClient3 render keepalive; whether endpoint volume/mute
affects loopback data; callback jitter histogram. Output decides the latency headline and
buffer-target defaults (PLAN §6.1, §6.5).

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] `spikes/s1-wasapi-probe/` builds in release on A with fmt and clippy clean, every HRESULT checked, and no root `Cargo.toml`, `deny.toml` or SPEC edits
- [ ] Probe run on A's USB DAC; raw report attached as a Skald note in hw-report header format (`hw:win-a`)
- [ ] Report covers mix format, `GetDevicePeriod` (default/min), `GetSharedModeEnginePeriod` (default/fundamental/min/max frames), and post-init `GetBufferSize`, `GetStreamLatency`, `GetCurrentSharedModeEnginePeriod`
- [ ] Render jitter for 60 s at the minimum and at the default period: inter-wake interval p50/p99/max plus histogram
- [ ] OI-3 data: QPC-at-wake jitter versus `IAudioClock::GetPosition` (position + its QPC stamp), as residuals against a linear fit
- [ ] Loopback matrix {keepalive off/on} × {silent/playing}: frames per `GetBuffer` (min/mode/max), flags, event count per 10 s (stall check), inter-packet jitter
- [ ] Volume/mute phase reports loopback RMS at ≥ 2 human-set volume levels and at mute (implemented; run on C)
- [ ] A static-CRT x64 release exe and `spikes/s1-wasapi-probe/RUN-ON-C.md` are delivered with exact commands, expected duration and paste-back instructions; the exe is not committed
- [ ] Decision note gives provisional N and target defaults derived from §5.6.4 with `H` symbolic, and proposed replacement text for OI-1/2/3, §6.1 and §6.2, marked "pending C"

## Gate 1 decisions (Fable)

1. Location: standalone crate `spikes/s1-wasapi-probe/` with its own empty `[workspace]` table and its own committed `Cargo.lock` (out of root members, root cargo-deny and CI).
2. Dependency: the `windows` crate only, pinned exactly (MIT/Apache).
3. One exe, subcommands `list`, `render`, `loopback`, `all`; default render endpoint unless `--device`; `--label win-a|win-c`.
4. Output: markdown report + CSV next to the exe. Never record hostname or username.
5. Loopback capture event-driven, falling back to polling if init fails; report which was used. Loopback on A allowed as a dry run, labelled non-authoritative.
6. Volume phase is interactive and run on C: prompt the human to change volume/mute; read `IAudioEndpointVolume` read-only.
7. Test signal: opt-in `--tone` at ≤ −40 dBFS with a 50 ms fade, or the human plays music.
8. The worker may run only the silent phases unattended on A.
9. f69926 closes on A's data plus the C kit; it does not wait for C (C's run is a separate owner:human story).

## Safety (hard rules)

- Shared mode only; never exclusive.
- Never set the default device, endpoint or session volume, mute, or the device format.
- The keepalive writes `AUDCLNT_BUFFERFLAGS_SILENT`.
- No admin, registry or network access.
- Total runtime ≤ 5 minutes, clean release on Ctrl+C.

## Out of scope

- Exclusive mode, production backend code in `crates/`, the latency measurement tool, load/stress jitter, editing `hw-report-template.md`, SPEC edits.

## [fable] 2026-12-01 15:53 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance, decisions, safety rules recorded in body. Split: C run is a separate owner:human story; SPEC fold stories created for S1 and S4. hw:win-c removed.
