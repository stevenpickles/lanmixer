---
title: "Render host: device runtime and FTZ/DAZ"
status: "in_progress"
rank: 10
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: ["c2fa21"]
assignee: "opus-host"
created_at: "2026-12-02T03:00:34Z"
updated_at: "2026-12-02T04:41:57Z"
---
## Requirements

Split from c2fa21 at its Gate 1 (Fable). The device runtime around `lanmixer_dsp::mixer::Mixer`:

- `lanmixer_audio::denormals` (the only `unsafe`; `lanmixer-dsp` forbids it): FTZ/DAZ enable/is_enabled, called at the top of every callback.
- `lanmixer::server::render_host`: build from `ServerConfig`, the callback hand-off (`Box<Mixer>` returned over a channel on drop), open validation, device loss → 10 ms service passes → reopen, KernelSet build/reuse on the host thread, shutdown returning the `Mixer`.

## Acceptance

Re-checked at Gate 1 (Fable) against the merged `Mixer`; this list replaces the draft. Gaps found: `lanmixer` does not depend on `lanmixer-audio`; the mock rejects rates outside its six and periods over 40 ms (cannot exercise open rejection); `AudioPlayback` has no loss signal; `Mixer` cannot hand its `KernelSet` back (`KernelSet` is `Clone`); `_mm_setcsr`/`_mm_getcsr` are deprecated (fail clippy).

- [ ] `lanmixer_audio::denormals::{enable, is_enabled}` using `core::arch::asm!` (x86-64 MXCSR bits 15 and 6; aarch64 FPCR.FZ), each `unsafe` block with a SAFETY comment. Other architectures: no-op, and `is_enabled()` returns false
- [ ] The callback body is `denormals::enable()` then `mixer.process(info.timestamp_ns, out)`. Tests on the virtual mock and the wall-clock mock assert, inside the callback, `is_enabled()` and `black_box(f32::MIN_POSITIVE) * 0.5 == 0.0`. The virtual test runs on a spawned thread that first asserts `!is_enabled()`. `process` runs under `assert_no_alloc`
- [ ] `lanmixer::server::render_host::RenderHost` has no thread of its own: `new(RenderSlots, &ServerConfig)` returns the host and the `Vec<MeterReader>`; `open(Box<dyn AudioPlayback>)`, `device_lost()`, `service()`, `shutdown() -> Box<Mixer>`
- [ ] Open is rejected, and the host stays no-device with the `Mixer` kept, for a rate outside §4.C or `period_frames() > floor(0.040·fs)`. Tested with a stub `AudioPlayback`; the mock at 1920 frames / 48 kHz is accepted
- [ ] Mock loss and reopen: stream A (48 kHz) → `device_lost()` stops it and the `Mixer` returns over the channel → `on_device_lost` → explicit `service()` passes → stream B (44.1 kHz). The tone has the correct pitch after reopen
- [ ] `KernelSet` is built on the host thread before `on_device_open`. When `fs_out` is unchanged, the Mixer's current set is cloned instead of rebuilt (a build counter proves it). The returned set is dropped on the host thread. Report `KernelSet::new` time; flag it if over 50 ms
- [ ] `shutdown` returns the `Mixer` in both the open and the no-device state
- [ ] `lanmixer` gains the `lanmixer-audio` dependency; `Cargo.lock` is updated
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`

## Gate 1 decisions (Fable)

1. c2fa21 decisions 6 (callback owns `Box<Mixer>` in a wrapper whose `Drop` sends it back over a channel; `stop()` drops it on the caller's thread), 8 (`Mixer::service()` is one pass; the 10 ms tick is the owner's) and 9 (host rejects periods > 40 ms at open) stand.
2. The owner calls `device_lost()`; detection is 06af49. The 10 ms service tick and 1 s reopen timer are 9e8f77.
3. The host takes `RenderSlots`; the caller builds and splits the table.
4. Channels come from `format().channels`.
5. No changes to `lanmixer-dsp`.

## Out of scope

- Threads and timers, WASAPI, MMCSS, sockets, telemetry runtime, SPEC edits. The aarch64 path is compiled and tested only by `macos-nightly` (say so in the handoff); FTZ/DAZ stays set on a virtual-mock test thread after the callback.

## [fable] 2026-12-02 04:41 UTC · decision
Gate 1 (Fable): READY. Acceptance and decisions in the body; 5380bb and 2bacdb run in parallel (disjoint files); 9e8f77 follows both.
