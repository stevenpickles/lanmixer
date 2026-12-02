---
title: "Render host: device runtime and FTZ/DAZ"
status: "ready"
rank: 620
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: ["c2fa21"]
created_at: "2026-12-02T03:00:34Z"
updated_at: "2026-12-02T04:39:32Z"
---
## Requirements

Split from c2fa21 at its Gate 1 (Fable). The device runtime around `lanmixer_dsp::mixer::Mixer`:

- `lanmixer_audio::denormals` (the only `unsafe`; `lanmixer-dsp` forbids it): FTZ/DAZ enable/is_enabled, called at the top of every callback.
- `lanmixer::server::render_host`: build from `ServerConfig`, the callback hand-off (`Box<Mixer>` returned over a channel on drop), open validation, device loss → 10 ms service passes → reopen, KernelSet build/reuse on the host thread, shutdown returning the `Mixer`.

## Acceptance

- [ ] `denormals::enable()` and `is_enabled()`: x86-64 MXCSR bits 15 and 6, aarch64 FPCR.FZ. Called at the top of every callback. Test inside the mock callback (virtual and wall-clock): `is_enabled()`, and `black_box(f32::MIN_POSITIVE) * 0.5 == 0.0`
- [ ] Mock loss/reopen: stream A (48 kHz) stopped → the `Mixer` returns to the host → service passes → stream B (44.1 kHz). Tone is correct after reopen. `KernelSet` is rebuilt on the host thread and reused when `fs_out` is unchanged; report `KernelSet::new` time (flag if > 50 ms, valve is 100 ms)
- [ ] Open is rejected, and the host stays no-device, for a rate outside §4.C or `period_frames > floor(0.040·fs)`
- [ ] Shutdown returns the `Mixer` and drops it on the caller's thread
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`

Gate 1: decisions are those of c2fa21 (6 hand-off, 8 service loop, 9 period policy); a short Gate 1 re-check at claim time against the merged `Mixer` API.

## [opus-spec4] 2026-12-02 04:39 UTC
From ac71ec (SPEC follow-ups from Mixer review): SPEC now states the render host's contract normatively. (1) §5.2: FTZ/DAZ are set by the render host's callback wrapper at the top of EVERY device callback, before Mixer::process (lanmixer_audio::denormals); lanmixer-dsp never sets them. (2) §6.1 + Appendix B.1 (row closed): a device period above floor(0.040 x fs_out) frames is rejected at open and the host stays without a device (service loop); the mixer still splits longer callbacks at MIXER_MAX_BLOCK = 7680 frames. No change to the acceptance already in this story.
