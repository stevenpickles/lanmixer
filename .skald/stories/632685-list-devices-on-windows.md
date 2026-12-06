---
title: "--list-devices on Windows"
status: "done"
rank: 10
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1"]
blocked_by: ["9e8f77"]
assignee: "sonnet-worker"
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-06T20:49:07Z"
---
## Requirements

`lanmixer --list-devices` on Windows prints the audio endpoints that the
role's device key can select, with what a user needs to write the config
and to read a format or period problem. Rewritten at Gate 1 (2026-12-06,
Fable); the decisions are in the Gate 1 note.

State on `dev` (v0.2.0): the flag exists (`Cli::list_devices`,
`crates/lanmixer/src/config.rs`); `execute()` loads and validates the
config, runs the platform check, then prints the M1 stub `not supported on
this platform/backend` (SPEC §3.1). `crates/lanmixer-audio/src/win_common.rs`
already has `ComApartment::init_mta`, `device_enumerator`,
`active_endpoints` (id, friendly name, default console flag), `activate`,
`MixFormat::of` / `raw()`, and the `GetSharedModeEnginePeriod` call inside
`init_shared_event`. Nothing new is needed from the OS.

### What is listed

1. On Windows both roles select a **render** endpoint
   (`server.output_device`, SPEC §3.3 and §6.1; `client.capture_device` is
   the render endpoint to loopback, §6.2). So the listing is the active
   render endpoints (`eRender`, `DEVICE_STATE_ACTIVE`), in enumeration
   order. Capture endpoints (microphones) are not listed: no key selects
   one.
2. The behaviour by config, after the existing load, validation and
   platform check (unchanged; exit 2 on their errors):

   | Config | Output |
   | :--- | :--- |
   | server, `output_backend = "wasapi"` (Windows) | the listing, headed `render endpoints (server.output_device):` |
   | client, `capture_mode` `"auto"` or `"loopback"` (Windows) | the listing, headed `render endpoints (client.capture_device, loopback):` |
   | server `output_backend = "wav"`, client `capture_mode = "mock"` (any OS) | one line: `no audio devices: <key> = "<value>" uses no device`, exit 0 |
   | any other backend that passes the platform check (Linux `pipewire_sink`, macOS `process_tap`) | the stub line, unchanged, exit 0 (stories of M3/M4 replace it) |

3. Per endpoint, on stdout (two-space indents; `*` marks the default
   console endpoint, a space otherwise):

   ```
   render endpoints (server.output_device):
   * Speakers (Mesh Card)
       id: {0.0.0.00000000}.{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}
       mix format: 48000 Hz, 2 ch, 32-bit float
       engine period (frames): default 480 (10.000 ms), fundamental 1, min 336 (7.000 ms), max 480 (10.000 ms)
     Realtek Digital Output (Realtek(R) Audio)
       id: ...
       mix format: 48000 Hz, 2 ch, 16-bit PCM
       engine period (frames): default 480 (10.000 ms), fundamental 480, min 480 (10.000 ms), max 480 (10.000 ms)
   ```

   * The name line is the friendly name exactly as the config matches it
     (`match_endpoint`), with nothing after it.
   * `mix format`: `nSamplesPerSec`, `nChannels`, then `<bits>-bit float`
     or `<bits>-bit PCM`; when the extensible valid bits differ from the
     container bits, `<valid>-bit PCM in <bits>-bit`; an encoding that is
     neither prints `format tag 0x<hex>`. For more than 2 channels append
     `, mask 0x<hex>` when the format is extensible.
   * `engine period`: `IAudioClient3::GetSharedModeEnginePeriod` for the
     mix format (the four values of SPEC §6.1's table; ms to 3 decimals at
     the mix rate). If `IAudioClient3` cannot be activated, print
     `device period: default <frames> (<ms> ms) (IAudioClient3 unavailable)`
     from `IAudioClient::GetDevicePeriod`.
   * A failure on one endpoint (activate, format or period) prints
     `<field>: unavailable (<OsError text>)` on that field's line and the
     listing continues. No endpoint: `  (none)` under the heading.
   * Nothing is opened or initialized: no `Initialize*`, no stream, no
     MMCSS. The listing must not change the engine period or interrupt
     playing audio.
4. Exit codes (SPEC §3.1): 0 when the enumeration ran (also with no
   endpoint, and with per-endpoint failures); 1 with `error: <text>` on
   stderr when COM initialization or the enumeration itself fails (for
   example no audio service); 2 as today for config, platform and usage
   errors. `--list-devices` still conflicts with `--validate-config`.

### Where

* `crates/lanmixer-audio`: a public, platform-independent description of
  one endpoint (name, id, default flag, format fields or error text,
  periods or error text) and its text formatter in `wasapi_core.rs`
  (no `unsafe`, unit-tested on every OS); a public Windows-only function
  that returns the list, in `win_common.rs` or a small new `win_devices.rs`
  (`pub`, `#[cfg(target_os = "windows")]`). It creates its own
  `ComApartment` and runs on the calling thread.
* The `GetSharedModeEnginePeriod` call is moved out of `init_shared_event`
  into one helper that both callers use, so the story adds no new kind of
  FFI call; every `unsafe` block keeps a `SAFETY` comment
  (`clippy::undocumented_unsafe_blocks`). `init_shared_event`'s behaviour
  must not change.
* `crates/lanmixer/src/config.rs` (`execute`): replace the stub branch
  with the table of item 2. No new CLI flag and no new config key.
* Not real-time code: allocation and blocking are fine here; nothing on a
  render or capture thread changes (PLAN §6 item 11).
* Security (PLAN §6 item 15): read-only local enumeration; the output
  holds device names and endpoint ids only.

### Documents

* SPEC §3.1: replace the `--list-devices` row's stub sentence and add the
  output format, the per-config table and the exit codes (a short
  subsection after the flag table). SPEC §7 M2 scope already names the
  flag.
* README: one sentence where the config is described (run
  `lanmixer --list-devices --config <file>` to see the names
  `output_device` / `capture_device` accept).
* Add a `## Changelog` section to this story (user-visible change).

### Out of scope

Linux and macOS listings (M3/M4), capture endpoints, inactive or unplugged
endpoints, a "usable by lanmixer" verdict, JSON output, running without a
config file. File a story if one of these turns out to be needed.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md §3.1,
§3.3, §6.1, §6.2.

## Acceptance

- [x] Formatter unit tests in `lanmixer-audio` (run on every CI OS): float and PCM formats, valid bits below container bits, more than 2 channels with a mask, an unknown tag, the `IAudioClient3`-unavailable period line, a per-field `unavailable (...)` line, the default marker, and the empty list (`(none)`)
- [x] `crates/lanmixer/tests/config_cli.rs`: `--list-devices` with `output_backend = "wav"` and with `capture_mode = "mock"` prints the `no audio devices: ...` line and exits 0 on every OS; a bad config still exits 2; the conflict with `--validate-config` still exits 2
- [x] Windows CI test (not ignored): with `config/client.example.toml` and with `config/server.example.toml` the command exits 0 with the heading as its first stdout line, or exits 1 with `error:` on stderr when the runner has no audio service (as `open_unknown_device_fails_promptly` allows); it never prints the old stub on Windows. Off Windows the stub test stays for the backends that still print it
- [x] `init_shared_event` unchanged in behaviour: the existing `lanmixer-audio` tests pass and, on A, `cargo test -p lanmixer-audio -- --ignored wasapi_hw_default_endpoint_renders_silence` passes
- [x] hw:win-a (agent-run, read-only, merge gate): on A, for the server example and the client example, the names and the `*` default of the listing equal an independent source read in the same minute: the active render endpoints from `Get-PnpDevice -Class AudioEndpoint -Status OK` (instance ids containing `{0.0.0.00000000}`) and the default from Sound settings' backing data or the S1 probe (`spikes/s1-wasapi-probe`); the mix format and the four period values of every endpoint equal the S1 probe's report for it. The DAC ("Mesh Card") line is quoted in the handoff note with the two listings and the reference output
- [x] hw:win-a: the listing run while a `lanmixer` server is rendering to the DAC (or while the hw render test runs) does not stop that stream and does not change its period (telemetry or test output quoted)
- [x] SPEC §3.1 and README updated as in Requirements; `## Changelog` section added
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo doc` with `-D warnings` pass on Windows; CI green on windows-latest and ubuntu-latest

## Changelog

- `lanmixer --list-devices` on Windows now lists the active render endpoints that `server.output_device` and `client.capture_device` can select: name (`*` marks the default), endpoint id, mix format and the engine periods. Test backends (`wav`, `mock`) print `no audio devices: ...`.

## [fable] 2026-12-06 20:23 UTC · decision
Gate 1 (Fable, 2026-12-06): APPROVED for kickoff with the rewritten Requirements and Acceptance. Not split: one worker, one PR.

Checked against SPEC and `dev` at 5aa5268 (v0.2.0): SPEC §3.1 only says "list the audio devices relevant to the role" and that M1 ships a stub; no output format existed. `win_common.rs` already enumerates (`active_endpoints`), reads the mix format (`MixFormat`) and calls `GetSharedModeEnginePeriod` (inside `init_shared_event`).

Decisions:
1. Render endpoints only, for both roles. The old text said "render/capture endpoints", but on Windows `client.capture_device` selects the render endpoint to loopback (SPEC §3.3, §6.2) and no key selects a capture endpoint, so listing microphones would mislead.
2. The output format is fixed in the story and goes into SPEC §3.1 (names exactly as `match_endpoint` sees them, `*` for the default, id, mix format, the four engine periods). Per-endpoint failures do not abort the listing.
3. The config is still loaded and validated first (the role decides what is relevant; the existing test relies on it). Test backends (`wav`, `mock`) print a "no audio devices" line; Linux/macOS keep the stub until M3/M4.
4. Exit 1 when the enumeration itself fails, so CI runners without an audio service are a defined case.
5. The listing must not initialize a stream (no engine-period change, no interruption): the period query needs only `Activate` and `GetMixFormat`.
6. `model:sonnet` kept although the code sits beside WASAPI FFI: the one FFI call needed already exists and is moved into a shared helper; no new kind of `unsafe`. Gate 2 must still read that refactor (the render and capture open paths use it).
7. "Output matches Sound settings on A and C" is replaced by an agent-runnable, read-only comparison on A against two independent sources (PnP endpoint list and the S1 probe); that is the merge gate. The C check is moved to 7793e1 (Hardware verification: C → A 1 h soak), which is already blocked by this story and needs C anyway; no new story. Nothing here needs a human.
8. Out of scope items are listed in the story; none is filed as a story now (none is required by SPEC §7 M2).

## [sonnet-worker] 2026-12-06 20:42 UTC · handoff
Implemented; acceptance 1-7 met, 8 locally (CI not run; no push).

Files: `crates/lanmixer-audio/src/wasapi_core.rs` (pub `EndpointInfo`, `PeriodInfo`, `format_listing`; `RawFormat`/`Extensible` made `pub`; 9 unit tests in `listing_tests`), `lib.rs` (re-exports, `pub mod win_devices`), new `win_devices.rs` (`list_render_endpoints`, own `ComApartment`, read-only: Activate, GetMixFormat, GetSharedModeEnginePeriod / GetDevicePeriod fallback), `win_common.rs` (only: `GetSharedModeEnginePeriod` moved into `shared_mode_engine_period`, used by `init_shared_event`), `crates/lanmixer/src/config.rs` (`list_devices` per the story table), `crates/lanmixer/tests/config_cli.rs` (wav/mock "no audio devices", bad config exit 2, conflict exit 2, off-Windows stub test, Windows listing test), SPEC §3.1 (new "`--list-devices` output" subsection), README sentence, story Changelog.

Results (Windows, A): fmt, clippy -D warnings, `cargo test --workspace` (all ok), `cargo doc` with -D warnings: green. `cargo test -p lanmixer-audio --release -- --ignored wasapi_hw_default_endpoint_renders_silence`: 1 passed (5.04 s). Linux build not run here; no cfg(windows) intra-doc links added.

Acc 5 (hw:win-a). The Mesh Card DAC is absent this week, so the Realtek line is quoted instead. Active render endpoints from `Get-PnpDevice -Class AudioEndpoint -Status OK` ({0.0.0.00000000}): Speakers (Realtek(R) Audio) 7AA2C978-..., Speakers (Sonic Studio Virtual Mixer) 2BCFD70C-.... The S1 probe (`list`, built with a short CARGO_TARGET_DIR because the worktree path made link.exe fail) reports Realtek as default. The listing (server and client example give identical endpoint text, differing only in heading):
  * Speakers (Sonic Studio Virtual Mixer) / id {0.0.0.00000000}.{2bcfd70c-26c3-4a81-96ed-bda9dabe4739} / 48000 Hz, 2 ch, 32-bit float / default 480 (10.000 ms), fundamental 1, min 128 (2.667 ms), max 480 (10.000 ms)
  * (default) Speakers (Realtek(R) Audio) / id {0.0.0.00000000}.{7aa2c978-ca3c-471a-8b14-4c737c13c8e2} / 48000 Hz, 2 ch, 32-bit float / default 480 (10.000 ms), fundamental 480, min 480 (10.000 ms), max 480 (10.000 ms)
Probe: Sonic mix 48000/2/32 F32, GetSharedModeEnginePeriod 480/1/128/480; Realtek 48000/2/32 F32, 480/480/480/480. Names, ids, default and all period/format values equal.

Acc 6 (hw:win-a): a temporary example (not committed) rendered a 440 Hz tone at -30 dBFS on Realtek for 25 s (period_frames 480, buffer 1056). Server and client listings (exit 0) and an S1 probe `list` ran during it. Callbacks stayed at 100 per second throughout (2502 in 25 s), `faulted false` before and after stop, GetCurrentSharedModeEnginePeriod 480 frames during. Stream not stopped, period unchanged.

Unmet / notes: CI (windows-latest, ubuntu-latest) not run. The Windows CLI test accepts exit 1 + `error:` for no audio service. Merge note: only the helper block in `win_common.rs` (around init_shared_event) and one new function next to `current_engine_period` changed, for conflict with 06af49.

## [claude] 2026-12-06 20:48 UTC · decision
Human decision (2026-12-06, AskUserQuestion): the Mesh Card is not present on A this week; the A checks run on "Speakers (Realtek(R) Audio)" instead. Acceptance 5 was therefore met with the Realtek line, not the DAC line; a Mesh Card re-check of `--list-devices` on A is added to 7793e1 beside the C check.

## [fable] 2026-12-06 20:48 UTC · decision
Gate 2 (Fable) on PR #98 at 67775a4: APPROVE, no blocking findings; CI green on all checks. Reviewer re-ran fmt, clippy, doc, lanmixer-audio tests (44 passed) and config_cli (18), and `--list-devices` with both examples on A (Realtek and Sonic Studio Virtual Mixer listed, ids equal to Get-PnpDevice). `unsafe` audit: one new block (GetDevicePeriod) sound; COM apartment released after all interfaces; no Initialize on the listing path. Merge-tree with PR #97 clean.
Non-blocking findings (filed as one triage story): literal line breaks in string literals (format_listing, config_cli tests); acceptance 5 met on Realtek (decision note recorded); Windows CLI test asserts only the heading; IAudioClient3 activation error discarded for any failure; repeated mix-format error on the period line; SPEC §3.1 "fewer" vs code "differ"; unused client match-arm value; RawFormat/Extensible now public.
