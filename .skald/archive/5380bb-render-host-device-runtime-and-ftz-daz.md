---
title: "Render host: device runtime and FTZ/DAZ"
status: "done"
rank: 320
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: ["c2fa21"]
assignee: "opus-host"
released: "0.1.0"
created_at: "2026-12-02T03:00:34Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Split from c2fa21 at its Gate 1 (Fable). The device runtime around `lanmixer_dsp::mixer::Mixer`:

- `lanmixer_audio::denormals` (the only `unsafe`; `lanmixer-dsp` forbids it): FTZ/DAZ enable/is_enabled, called at the top of every callback.
- `lanmixer::server::render_host`: build from `ServerConfig`, the callback hand-off (`Box<Mixer>` returned over a channel on drop), open validation, device loss → 10 ms service passes → reopen, KernelSet build/reuse on the host thread, shutdown returning the `Mixer`.

## Acceptance

Re-checked at Gate 1 (Fable) against the merged `Mixer`; this list replaces the draft. Gaps found: `lanmixer` does not depend on `lanmixer-audio`; the mock rejects rates outside its six and periods over 40 ms (cannot exercise open rejection); `AudioPlayback` has no loss signal; `Mixer` cannot hand its `KernelSet` back (`KernelSet` is `Clone`); `_mm_setcsr`/`_mm_getcsr` are deprecated (fail clippy).

- [x] `lanmixer_audio::denormals::{enable, is_enabled}` using `core::arch::asm!` (x86-64 MXCSR bits 15 and 6; aarch64 FPCR.FZ), each `unsafe` block with a SAFETY comment. Other architectures: no-op, and `is_enabled()` returns false
- [x] The callback body is `denormals::enable()` then `mixer.process(info.timestamp_ns, out)`. Tests on the virtual mock and the wall-clock mock assert, inside the callback, `is_enabled()` and `black_box(f32::MIN_POSITIVE) * 0.5 == 0.0`. The virtual test runs on a spawned thread that first asserts `!is_enabled()`. `process` runs under `assert_no_alloc`
- [x] `lanmixer::server::render_host::RenderHost` has no thread of its own: `new(RenderSlots, &ServerConfig)` returns the host and the `Vec<MeterReader>`; `open(Box<dyn AudioPlayback>)`, `device_lost()`, `service()`, `shutdown() -> Box<Mixer>`
- [x] Open is rejected, and the host stays no-device with the `Mixer` kept, for a rate outside §4.C or `period_frames() > floor(0.040·fs)`. Tested with a stub `AudioPlayback`; the mock at 1920 frames / 48 kHz is accepted
- [x] Mock loss and reopen: stream A (48 kHz) → `device_lost()` stops it and the `Mixer` returns over the channel → `on_device_lost` → explicit `service()` passes → stream B (44.1 kHz). The tone has the correct pitch after reopen
- [x] `KernelSet` is built on the host thread before `on_device_open`. When `fs_out` is unchanged, the Mixer's current set is cloned instead of rebuilt (a build counter proves it). The returned set is dropped on the host thread. Report `KernelSet::new` time; flag it if over 50 ms
- [x] `shutdown` returns the `Mixer` in both the open and the no-device state
- [x] `lanmixer` gains the `lanmixer-audio` dependency; `Cargo.lock` is updated
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`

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

## [opus-host] 2026-12-02 04:53 UTC · handoff
Handoff (opus-host). Not pushed.

API
- `lanmixer_audio::denormals::{enable, is_enabled}`. x86-64: MXCSR FTZ (bit 15) and DAZ (bit 6), read with `stmxcsr` and written with `ldmxcsr` through `core::arch::asm!`. `enable` writes only when a bit is missing. aarch64: FPCR.FZ (bit 24), read with `mrs` and written with `msr`. Other targets: `enable` does nothing and `is_enabled()` returns false. Each `unsafe` block has a SAFETY comment. These are the only `unsafe` blocks in the crate. `lanmixer-audio` did not forbid `unsafe`, so no `allow` was needed. The deprecated `_mm_*csr` intrinsics are not used.
- `lanmixer::server::render_host`:
  - `RenderHost::new(RenderSlots, &ServerConfig) -> (RenderHost, Vec<MeterReader>)`. Its `MixerConfig` comes from `mixer_config(&ServerConfig)`, which is public: the initial `fs_out` is `wav.sample_rate` for the wav backend and 48 kHz otherwise, with `target_latency_ms`, the ceiling and the master gain.
  - `open(Box<dyn AudioPlayback>) -> Result<(), OpenError>`.
  - `device_lost() -> Result<(), AudioError>`. It returns the stream's `stop` error. The host is in the no-device state with its Mixer either way.
  - `service() -> bool`. It returns false and does nothing while a stream is open.
  - `shutdown(self) -> Box<Mixer>`. With a stream open it stops it and runs `on_device_lost`, so `device_open` is false.
  - Probes: `is_open()`, `mixer() -> Option<&Mixer>` (no-device state only) and `kernel_builds()`.
  - Also public: `max_period_frames(fs) = floor(0.040·fs)` and `MAX_PERIOD_MS`.
  - `OpenError` variants: `AlreadyOpen`, `UnsupportedRate`, `NoChannels`, `PeriodTooLong { period_frames, max_frames }` and `Start(AudioError)`. On any error the stream is dropped. Except for `AlreadyOpen`, the host stays in the no-device state with its Mixer. After a failed start, `on_device_lost` has run again.
- Callback: a `CallbackMixer` wrapper owns `Option<Box<Mixer>>` and the `SyncSender` of a 1-slot channel created per open. Its body is `denormals::enable()` then `mixer.process(info.timestamp_ns, out)`; the `None` arm is unreachable and writes zeros. Its `Drop` does `try_send` of the Mixer. The trait contract drops the callback on the thread that calls `stop` or drops the stream, or on the thread whose `start` failed, so the Mixer never drops on the audio thread. After stop, the host takes the Mixer with `try_recv`. A backend that breaks the contract (callback still alive, or dropped without sending) panics on the host thread with a message. It does not hang.
- Open order: validate (rate in `KERNEL_RATES` = §4.C, channels ≥ 1, `period_frames() ≤ floor(0.040·fs)`). Then build the `KernelSet` on the host thread, or clone the Mixer's current set when its `fs_out` equals the new rate. Then `on_device_open` (the returned old set is dropped right there on the host thread), then `start`. `device_open` is true before the first block.
- Field order: dropping an open `RenderHost` drops the stream before the receiver, so the Mixer still drops on the host thread.

Contract for 9e8f77 (walking skeleton)
- The owner drives `RenderHost` from one host thread. It has no thread or timer.
- The owner calls `device_lost()` when it detects loss. Detection itself is 06af49; until then nothing calls it on its own.
- While `!is_open()`, the owner calls `service()` every 10 ms. A `true` return means a pass ran.
- The owner retries `open(new stream)` about every 1 s (SPEC §6.1, the reopen timer). An `OpenError` leaves the host serviceable, so the 10 ms tick continues.
- At exit, `shutdown()` returns the Mixer. Drop it off the audio thread; the bundles drop with it.
- The caller builds and splits the `SlotTable` and passes `RenderSlots`. It hands the returned `MeterReader`s to `ControlSlots::set_meter_reader`.

KernelSet::new time (6 kernels, Windows x86-64, `kernel_set_build_time` is an ignored test)
- Release: 44.1k 17.0 ms, 48k 18.8 ms, 88.2k 11.9 ms, 96k 10.7 ms, 176.4k 7.9 ms, 192k 7.6 ms.
- Debug: 20 to 46 ms (48k is the worst).
- None is over 50 ms. Nothing to flag.

Tests
- `lanmixer-audio` `denormals::tests`: on a spawned thread, `!is_enabled()` first, then `enable()`. It checks the FTZ product `MIN_POSITIVE * 0.5 == 0`, the DAZ input `from_bits(1) * 2 == 0`, and that a second `enable()` changes nothing.
- `crates/lanmixer/tests/render_host.rs`. Sessions are fed through the real ingest path, so `lanmixer-protocol` is a new dev-dependency of `lanmixer` (see Notes).
  - `virtual_callback_sets_ftz_daz_and_does_not_allocate`: on a spawned thread, asserts `!is_enabled()` before and after `open`. Every `clock.run_until` (the callback with `Mixer::process` streaming a 1 kHz session, plus the tap) runs under `assert_no_alloc`. Checks the pitch.
  - `wall_clock_callback_sets_ftz_daz_on_the_driver_thread`.
  - `open_rejects_unsupported_rates_and_periods_over_40_ms`. Stub cases: 32 kHz, 48k/1921, 44.1k/1765, 192k/7681, 0 channels. The stub at 44.1k/1764 is accepted, as is the mock at 1920/48k. Also covers `AlreadyOpen`.
  - `a_failed_start_returns_the_mixer_with_no_device`.
  - `loss_service_and_reopen_at_44k1_keeps_the_pitch`. Stream A at 48 kHz: 1 kHz. Then `device_lost`: the Mixer returns over the channel, `device_open` is false and A stops. Then 5 explicit `service()` passes under `assert_no_alloc`, with the renderer kept in Priming. Then stream B at 44.1k/441: builds == 2, pitch 1 kHz ±1 Hz, level 0.25, `render_faults` 0.
  - `reopen_at_the_same_rate_reuses_the_kernel_set`. Sequence 48k, 48k, 44.1k, 44.1k, 48k gives builds 1, 1, 2, 2, 3, and the set held is full.
  - `shutdown_returns_the_mixer_with_no_device`, `shutdown_returns_the_mixer_while_open` and `dropping_an_open_host_stops_the_stream`.
  - About "inside the callback": the FTZ/flush checks run in the mock's output tap. The tap runs on the callback's thread right after the callback returns, so it sees the floating-point environment the callback left. Checking inside the body itself would need a test hook in the callback. A mutant that moves `enable` out of the callback is caught: the wall-clock test fails, and so does the virtual test's assertion right after `open`.

Mutants (each caught; script runs `-p lanmixer --test render_host --no-fail-fast`)
- `denormals::enable` dropped: caught by the virtual and wall-clock FTZ tests.
- Any period accepted, and the off-by-one `> max + 1`: caught by `open_rejects_...`.
- KernelSet rebuilt when `fs_out` is unchanged: caught by `reopen_at_the_same_rate_reuses_the_kernel_set`.
- Mixer dropped in `CallbackMixer::drop` instead of sent: 7 tests fail, each panicking with "render callback dropped without returning the Mixer".

Verified with `--locked`: fmt, clippy `--workspace --all-targets -D warnings`, `test --workspace` in debug and release, `doc --workspace --no-deps` with `RUSTDOCFLAGS=-D warnings`.

Notes
- The aarch64 path (FPCR.FZ) was not built here: only the x86_64 Windows targets are installed. It is compiled and tested only by the `macos-nightly` CI job.
- New dev-dependency: `lanmixer-protocol` (a workspace path crate, no external crate) for `lanmixer`'s tests. The tone test encodes and decodes real datagrams, as the dsp mixer rig does. `Cargo.lock` adds `lanmixer-audio` and `lanmixer-protocol` to `lanmixer`'s list. No other dependency was added.
- FTZ/DAZ stays set on the virtual-mock test thread after the callback (accepted out of scope). The virtual test runs on a spawned thread so the runner thread is not affected.
- `cargo` warns that `socket2` is unused in `lanmixer`. That warning comes from dev and is not from this story.
- SPEC follow-up for the ac71ec batch: §5.2 / §2 say "the backend module that owns the thread" sets FTZ/DAZ. Here it lives in `lanmixer_audio::denormals` and the render host's callback wrapper calls it.

## [opus-spec4] 2026-12-02 04:39 UTC
From ac71ec (SPEC follow-ups from Mixer review): SPEC now states the render host's contract normatively. (1) §5.2: FTZ/DAZ are set by the render host's callback wrapper at the top of EVERY device callback, before Mixer::process (lanmixer_audio::denormals); lanmixer-dsp never sets them. (2) §6.1 + Appendix B.1 (row closed): a device period above floor(0.040 x fs_out) frames is rejected at open and the host stays without a device (service loop); the mixer still splits longer callbacks at MIXER_MAX_BLOCK = 7680 frames. No change to the acceptance already in this story.

## [steven] 2026-12-02 11:38 UTC · decision
HUMAN DECISION (2026-12-01): accept FTZ/DAZ in the render callback as SPEC §5.2 requires. Rust assumes the default floating-point environment (the `_mm_setcsr` docs call changing the denormal or rounding flags immediate UB), and MXCSR control bits are callee-saved under the Win64 and SysV ABIs. `lanmixer_audio::denormals` deviates from this deliberately: `asm!` sets MXCSR FTZ/DAZ (x86-64) or FPCR.FZ (aarch64) and leaves the flags set on the callback thread, on purpose. It is accepted as industry practice for real-time audio. The practical exposure is that compile-time folding of subnormal constants may differ from the flushed run-time result. This is the project's first `unsafe`; it is recorded in the module docs, the SAFETY comments and PLAN §6 item 17.

## [opus-host] 2026-12-02 11:38 UTC · handoff
Gate 2 round 1 fixes (opus-host), PR #68. Merged origin/dev first (9fbf9e0, clean).

BLOCKING
- B1: the denormals tests now tell the two bits apart. The FTZ check is `(black_box(f32::MIN_POSITIVE) * 0.5).to_bits() == 0`. The DAZ check is `(black_box(f32::from_bits(0x007F_FFFF)) * black_box(4.0)).to_bits() == 0`: without DAZ the result is normal, so FTZ cannot mask it. The unit test also asserts both values are non-zero before `enable()`. The tap in `tests/render_host.rs` uses the same `to_bits()` form for both checks. Mutants `FTZ = 1 << 14` and `DAZ = 1 << 5` each now fail the denormals unit test and both FTZ tests in render_host.
- B2: the module docs have a new section, "Deliberate deviation from Rust's floating-point model". It covers Rust's UB statement, that MXCSR control bits are callee-saved, and that `asm!` does not avoid the UB. It gives the reasons for accepting it (owner decision, SPEC §5.2, real-time audio practice) and the practical exposure (compile-time folding of subnormals). It also says the flags are left set on the callback thread on purpose. Both `write` SAFETY comments say the same. The misleading line about the deprecated intrinsics is gone. The decision is recorded as a `steven` note. PLAN §6 has a new item 17.

NON-BLOCKING
- N2: `open` now validates and builds or clones the kernels while the Mixer is still in `state`, by borrowing it through `mixer()`. It takes the Mixer out only after that, so a panic during the build cannot lose it.
- N3: the `take_home` docs now cover the `Empty` case. The still-live callback's later `try_send` fails and the Mixer drops wherever the backend drops the callback. Only a backend that breaks the contract reaches this.
- N4: the `open` docs now say that when `start` fails, `device_open` was briefly true between `on_device_open` and the failure, with no block rendered.
- N5: the test tap takes no lock when the log has no capacity (`TapLog::record`).

Mutants (all killed; script runs the `lanmixer-audio` and `lanmixer` lib tests plus `render_host`): FTZ bit 14, DAZ bit 5, `enable` dropped, any period accepted, KernelSet rebuilt at the same fs_out, Mixer dropped instead of sent home.

Verified with `--locked`: fmt, clippy `-D warnings`, test in debug and release, doc `-D warnings`.

## [fable] 2026-12-02 11:45 UTC · decision
Gate 2 round 2 (Fable): APPROVE. 7/7 mutants die incl. FTZ/DAZ wrong-bit; UB deviation documented per human decision; N2 verified. Non-blocking: 995537.
