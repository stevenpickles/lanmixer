---
title: "Latency measurement tool"
status: "done"
rank: 690
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: ["1655a2", "c2320d"]
assignee: "opus-worker"
created_at: "2026-12-01T15:03:22Z"
updated_at: "2026-12-15T02:34:17Z"
---
## Requirements

A developer tool that measures the latency lanmixer adds between a
client's capture point and the server's output endpoint, with no extra
hardware: no cable, line-in or microphone. This story is the code and
its checks on Computer A alone. The C → A measurement and the verdict on
N (SPEC §1.2, OI-1) are story `0d662d`.

### What is measured (Gate 1 decision D1)

`L_mix`, "mix point to mix point": the time from a signal's appearance
in the engine mix of the client's captured render endpoint (the WASAPI
loopback tap the lanmixer client reads, SPEC §6.2) to its appearance in
the engine mix of the server's output endpoint (a loopback tap on
`server.output_device`). Each tap's frames are placed on a continuous
line of local time: the lower envelope of (cumulative frames at the end
of a delivered block, the block's `BlockInfo::timestamp_ns`). Both taps
are behind the same kind of engine, so everything after the mix (driver,
USB, DAC) is outside the figure on both sides, as "over local playback"
requires. `L_mix` includes the server render stream's own queue in the
WASAPI buffer (`padding / fs`, about 8.4 ms at 336 frames on A, SPEC
§6.1), which the §1.2 derivation counts as 0; story `0d662d` reports that
term separately.

### Method

* **Probe side** (the client machine): plays a train of short pulses
  into the endpoint the lanmixer client captures
  (`lanmixer_audio::win_playback::WasapiPlayback`) and detects each one
  in its own loopback of that endpoint
  (`lanmixer_audio::win_capture::WasapiCapture`). Pulse times come from
  the loopback detection, never from the write call.
* **Listen side** (the server machine): a `WasapiCapture` loopback of
  the server's output endpoint detects the same pulses after lanmixer.
* **Pulse**: band-limited, at most 2 ms long, no energy above 0.4 × the
  lower of the two rates (it must survive the ASRC and a 44.1 ↔ 48 kHz
  session), on every channel, default peak −20 dBFS (`--level-dbfs`).
  Spacing 500 ms with a seeded pseudo-random offset of up to ±50 ms, so
  the train does not lock to a device period. Detection is a matched
  filter with sub-frame interpolation.
* **Time line per tap**: slope from a least-squares fit, intercept from
  the lower envelope (wake lateness is one-sided). The fit reports its
  residuals; a run whose first-half and second-half intercepts differ by
  more than 0.1 ms, or whose capture reported a discontinuity
  (`WasapiCapture::discontinuities`), is invalid.
* **Two machines have no common clock.** The probe side sends time
  requests (20 per second for the whole run) to the listen side over
  UDP; each reply carries the listen side's receive and send times
  (`monotonic_ns`) and its most recent detections. The offset between
  the two clocks is a line fitted through the lowest-round-trip samples
  (the clocks drift by tens of ppm, 0.6 ms in 30 s at 20 ppm, so a
  constant offset is not enough). The offset uncertainty is half the
  lowest round trip; a run where that is above 0.25 ms is invalid.
* **Matching**: a listen-side detection belongs to a pulse when it lies
  in [−5 ms, +250 ms) of it after the offset is applied; a pulse with
  none or more than one candidate is unmatched. A run with fewer than
  20 matched pulses, or under 90 % matched, is invalid.
* **Quiet check**: before the first pulse each side measures its tap for
  1 s; a level that would hide the pulse (matched-filter output above
  half the expected peak) fails the run with a message to stop other
  playback.

### Where the code goes (Gate 1 decision D4)

* `crates/lanmixer-testkit/src/latency.rs` (new, declared in `lib.rs`):
  everything that needs no device or socket and is unit-tested: pulse
  synthesis, detector, time-line fit, offset estimator, matching, run
  statistics, validity rules, and the encode/decode of the two
  datagrams. No `unsafe`, portable.
* `crates/lanmixer/examples/latency.rs` (new): the command, built with
  `cargo build --release -p lanmixer --example latency`. It is not part
  of `lanmixer.exe` and is not packaged by `release.yml`. It has
  `#![forbid(unsafe_code)]`, and compiles on every PR-check OS; outside
  Windows every mode prints `not supported on this platform` and exits
  with 2.
* No change to `lanmixer-audio`, to the server or client runtimes, to
  the wire protocol of SPEC §4, or to root `Cargo.toml`. A `Cargo.lock`
  change is not expected (`clap` and `rtrb` are already dependencies of
  `lanmixer`; `lanmixer-testkit` is already its dev-dependency). If the
  existing `WasapiCapture` or `WasapiPlayback` API cannot do what is
  described, stop and file a story; do not add FFI here.

### Command line

```
latency local  --probe-device <name> --listen-device <name> [common]
latency listen --device <name> --bind <ipv4:port> --peer <ipv4> [common]
latency probe  --device <name> --bind <ipv4> --connect <ipv4:port> [common]
common: --duration <s, default 30> --level-dbfs <default -20> --seed <n> --csv <path>
```

* `local` runs both sides in one process on one clock, with no socket.
  It is the mode for Computer A alone and for the null check. Device
  names match like `server.output_device` (SPEC §3.3).
* `probe` prints the result; `listen` prints its detections and ends
  when the probe side says the run is over or after 10 s without a
  request.
* Output: one line per matched pulse at `--csv` (pulse index, probe
  time, listen time, offset, `L_mix` in ms), and a summary on stdout:
  pulses sent, detected on each side and matched; `L_mix` median,
  minimum, maximum, and half the 5th to 95th percentile range; each
  tap's rate, block size and fit residual (p99, maximum); the lowest
  round trip and the offset uncertainty (`local`: 0); `valid` or
  `invalid: <reason>`.
* Exit code: 0 for a valid run, 1 for an invalid run, 2 for a usage
  error or an unsupported platform.
* The tool never changes a volume, a mute, the default device or a
  device format. Pulses are audible on both endpoints unless the
  endpoint is muted by the user.

### Real-time rules (PLAN §6 item 11, CONTRIBUTING "Real-time rules")

The tool's capture and playback callbacks run on WASAPI audio threads.
They do not allocate, lock, block or log: the playback callback reads a
pulse table and a schedule built before `start`; a capture callback
pushes its block and timestamp into an `rtrb` ring allocated before
`start`, and counts what does not fit (a nonzero count makes the run
invalid). Detection and all arithmetic run on another thread.

### Network surface (PLAN §6 item 15, SPEC §1.3)

* The socket exists only while `listen` or `probe` runs. `listen` binds
  exactly `--bind` (unicast or loopback IPv4, not `0.0.0.0`), and
  answers only datagrams whose source IP is `--peer`; anything else is
  dropped without a reply and counted.
* Two fixed-size datagrams (request, reply) with a magic, a version and
  a kind; a datagram of any other length, magic, version or kind is
  dropped. The reply holds at most 8 detections. Decoding allocates
  nothing and cannot panic on any input. At most one reply per request,
  never larger than a small multiple of the request (no amplification).
* Nothing received from the network is written to a path or run; peer
  values reach only the arithmetic and the report, and non-finite or
  out-of-range times make the sample unused.
* The layout is documented in the module docs of `latency.rs`. It is
  not part of the lanmixer protocol and SPEC §4 does not change.

### SPEC and docs to update in the same PR

* §1.2 goal 2 and §7 M2: replace "measured as in §7 (M2)" hand-waving
  with the `L_mix` definition above and name the tool
  (`crates/lanmixer/examples/latency.rs`); say that the repeatability
  figure of ±0.5 ms applies to run medians (D3).
* §2 workspace layout: `examples/latency.rs` and `testkit/latency.rs`.
* §1.3 or §7 M2: one paragraph on the tool's socket (the rules above).
* Do not change N, OI-1 or the §1.2 table: story `0d662d` does that from
  measurements.
* `CHANGELOG.md` only if the repository's rule asks for developer tools
  to be listed; no `## Changelog` section in this story otherwise (the
  tool is not user-visible).

## Acceptance

- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `cargo doc` with `-D warnings` pass on Windows and Linux; the diff touches no file under `crates/lanmixer-audio/`, no `unsafe`, and not root `Cargo.toml`
- [x] `lanmixer-testkit` test `latency::detector_subframe`: a pulse at 20 fractional positions, at 44.1 and 48 kHz, after a windowed-sinc rate change and with −60 dBFS noise, is located within 0.1 frame
- [x] `latency::timeline_lower_envelope`: with one-sided wake lateness up to 2 ms, two blocks delivered in one wake, and a rate 50 ppm off nominal, the fitted line is within 20 µs of the true one; a 0.3 ms step in the line halfway through makes the run invalid
- [x] `latency::offset_min_round_trip`: with clocks drifting 50 ppm apart and asymmetric delay jitter, the estimated offset at any time in a 30 s run is within (half the lowest round trip + 20 µs) of the true one; half the lowest round trip above 0.25 ms makes the run invalid
- [x] `latency::simulated_runs_repeat`: 100 seeded simulated runs (true delay 35.123 ms; probe tap 480-frame blocks at 44.1 and at 48 kHz, listen tap 336-frame blocks at 48 kHz; the jitter and drift of the items above) each report a median within 0.1 ms of the true delay
- [x] `latency::matching_and_validity`: missing, duplicate and out-of-window detections are unmatched; fewer than 20 matched or under 90 % matched, a capture discontinuity, a ring overflow and a failed quiet check each give `invalid` with their own reason
- [x] `latency::datagram_codec`: both datagrams round-trip; every byte string of length 0 to 256 from a seeded generator, and every single-byte corruption of a valid datagram's magic, version, kind and length, decodes to an error or a valid value without a panic; decoding passes the `no_alloc` harness
- [x] A test of the listen side's accept rule: a datagram from an address other than `--peer` gets no reply and is counted; `--bind 0.0.0.0` is a usage error (exit 2)
- [x] The playback callback and the capture callback of the example pass the `lanmixer-testkit` `no_alloc` harness (a test that drives each with blocks of 128, 336 and 480 frames, including ring-full)
- [x] On Linux the example builds, and each of `local`, `listen`, `probe` prints `not supported on this platform` and exits with 2; `--help` lists the three modes and the common flags (tests in `crates/lanmixer/tests/` or the example's own tests)
- [x] Hardware, A alone, agent-run, null check (no lanmixer process running): `latency local --probe-device "Speakers (Mesh Card)" --listen-device "Speakers (Mesh Card)"`, three runs of 30 s: each `valid`, at least 90 % matched, |median `L_mix`| ≤ 0.1 ms
- [x] Hardware, A alone, null check through the socket: `listen` and `probe` as two processes on A, both on "Speakers (Mesh Card)", three runs: each `valid`, |median `L_mix`| ≤ 0.15 ms (this checks the clock-offset path against a true value of 0)
- [x] Hardware, A alone, through lanmixer: server on "Speakers (Mesh Card)" with `LANMIXER_WAKE_LOG`, a lanmixer client on A with `capture_device = "Speakers (Realtek(R) Audio)"`, and `latency local --probe-device "Speakers (Realtek(R) Audio)" --listen-device "Speakers (Mesh Card)"`: after the session has been Streaming for 120 s, five consecutive 30 s runs are `valid` and their medians lie within ±0.5 ms of the median of the five, with `underrun`, `rebuffers` and `restarts` unchanged and `target_ms` constant over the five (a run that overlaps a render line step by the §5.11 wake-log rule is repeated, and said so)
- [x] The three hardware checks are posted as one note in the `docs/hw-report-template.md` form, with the exact command lines, every run's summary, the server's `target_ms`, `fill_ms` and `burst_ms`, and the wake log's median `padding / fs`
- [x] SPEC §1.2, §2, §7 M2 and the socket paragraph are updated as the Requirements list; N, OI-1 and the §1.2 table are unchanged

## [fable] 2026-12-14 16:35 UTC · decision
Gate 1 (Fable), 2026-12-14: APPROVE after split and rewrite. Checked against SPEC §1.2, §3.6, §4.A.3, §4.B.1, §5.12, §6.1, §6.2, §7 M2, PLAN §6 items 1, 11, 15, and `dev` at e280ac2.

Split: this story keeps the tool (code, unit tests, checks on A alone; hw:win-c removed, model:sonnet changed to model:opus because of the timing arithmetic and the audio-thread callbacks). New story `0d662d` is the C to A measurement and the verdict on N; it is blocked by this one and holds the three questions for the human. None of them blocks this story.

What exists on `dev`: no end-to-end latency figure anywhere. The mock client makes a sine only; UDP packets carry `frame_index`, no time; `ping`/`pong` echo the client's time only, so nothing gives a clock offset; telemetry gives `fill_ms`/`target_ms` (jitter-buffer residency, one term of the latency); the wake log gives render `padding` (the render queue, another term). `WasapiCapture` gives each loopback block with its wake time, and `WasapiPlayback` can play a pulse train, so no FFI change is needed.

D1, what "added latency" means operationally: `L_mix`, from the engine mix of the endpoint the client captures to the engine mix of the server's output endpoint, each read at a WASAPI loopback tap, with frames placed on the lower-envelope line of block wake times. Everything after the mix is outside the figure on both sides. It includes the server render stream's queue (`padding / fs`, about 8.4 ms at 336 frames), which the §1.2 derivation counts as 0, so `L_mix` on C to A may come out near 42 ms against N = 40 ms. The tool reports `L_mix`; `0d662d` reports the queue term separately and the human chooses the headline (0d662d Q1).

D2, what can be measured with no extra hardware: everything needed. A has three render endpoints (Mesh Card, Realtek, the DELL monitor) and no capture endpoint; a loopback tap works on each. On A alone: client loops back the Realtek endpoint, server plays to the Mesh Card, both taps on one clock (`local` mode). C to A: one tap per machine plus a clock-offset exchange over the LAN (lowest round trip, drift fitted). Rejected: telemetry or wake log alone (a model, not a measurement; they are the cross-check in `0d662d`); time stamps in the audio packets (a protocol change); a ring through a second server on C (gives only the sum of both directions); a cable from A's DAC to a line-in on C (adds two unknown converter delays, and still needs the same arithmetic).
Limit, stated plainly: with no physical link, the C to A figure assumes a loopback block is delivered at the same point of the engine pass on both machines. Repeatability is checked; that constant is argued, not measured. The null checks on A (true value 0) check the method's noise and the socket path, not this.

D3, what ±0.5 ms repeatability needs and means: the bound applies to run medians (five 30 s runs in one locked session, each median within ±0.5 ms of the median of the five). Single pulses are not bounded, because the stream's own delay may move by the TH-10 fill error (±0.5 ms). The tool's own error is bounded separately at 0.1 ms: in simulation (100 seeded runs) and by null checks on hardware (same endpoint on both sides, true value 0). Needs: sub-frame pulse detection, a lower-envelope time line per tap, a drift-fitted clock offset with half the lowest round trip ≤ 0.25 ms, a quiet endpoint, no counter change and no render line step (§5.11) during a run.

D4, form: an example, `crates/lanmixer/examples/latency.rs`, with the arithmetic in `lanmixer-testkit` (`latency.rs`). Not a `lanmixer` flag or subcommand: it would put a new socket and a pulse generator into the shipped binary and SPEC §3.1 for a developer measurement. Not a scratch script: SPEC §7 M2 names the tool as M2 scope and the M4 soak report needs it again. Not a new crate: no root manifest or lock change. Revisit at M5 if users should have it.

D5, network: the tool opens one UDP socket for the run only; rules in Requirements (bind exactly, one peer, fixed-size datagrams, no amplification, decoder cannot panic). It is outside SPEC §4.

D6, audible effect: pulses at −20 dBFS play on the tapped endpoints (A's Mesh Card speakers in the null checks and through lanmixer; the Realtek output if something is plugged in). The tool changes no volume, mute or device.

Checkable on A alone, agent-run: every acceptance item. Needs C: nothing in this story.

## [agent] 2026-12-14 16:37 UTC · audit
paths      5 checked, 4 missing: crates/lanmixer-testkit/src/latency.rs, crates/lanmixer/examples/latency.rs, examples/latency.rs, testkit/latency.rs
changed since the story was created (2026-12-01): docs/hw-report-template.md

## [opus-worker] 2026-12-14 17:01 UTC · handoff
Progress (opus-worker), hardware pending GO. Code done in 6ec952b: crates/lanmixer-testkit/src/latency.rs (pulse, detector, lower-envelope time line, offset fit, matching, validity, datagram codec, tests latency::{detector_subframe, timeline_lower_envelope, offset_min_round_trip, simulated_runs_repeat, matching_and_validity, datagram_codec, pulse_band_limited}); crates/lanmixer/examples/latency.rs ([[example]] test = true in crates/lanmixer/Cargo.toml; tests: help, usage errors exit 2 incl. --bind 0.0.0.0, listen accept rule, capture/playback callbacks under no_alloc at 128/336/480 incl. ring-full, unsupported off Windows); SPEC 1.2, 1.3, 2, 7 M2. Windows: fmt, clippy -D warnings, cargo test --workspace, cargo doc -D warnings all pass. Linux not built here (no target installed); the non-Windows cfg path was checked by temporarily mapping it to another target_os on Windows: clippy clean, 7/7 example tests pass. So items 1 and 10 still wait on CI's Linux runner. Silent smoke of `listen` on the Mesh Card: quiet ok, fit p99 0.17 ms, step 0.007 ms, rate 48000.600 Hz. Items 11-14 are not run (they need the human's OK). Cargo.lock unchanged, no lanmixer-audio change, no unsafe. Scratch configs are in scratchpad\hw-1a0079.

## [opus-worker] 2026-12-14 21:12 UTC · handoff
Hardware report, 1a0079 items 11-13 (A alone; human OK via orchestrator 2026-12-14 after the C session).

```
Machine (hw:* tag):     hw:win-a
OS and build:           Windows 11 Pro 10.0.26300
Audio device:           Speakers (Mesh Card) (USB DAC), Speakers (Realtek(R) Audio)
Audio format:           48000 Hz, 2 ch, f32; Mesh Card loopback/render period 336, Realtek loopback 480
lanmixer commit:        6ec952b (release build of lanmixer.exe and examples/latency.exe)
Commands run:           E = target\release\examples\latency.exe, L = target\release\lanmixer.exe, H = scratchpad\hw-1a0079
  11: E local --probe-device "Speakers (Mesh Card)" --listen-device "Speakers (Mesh Card)" --seed N --csv H\n11-N.csv   (N=1..3; no lanmixer process running)
  12: E listen --device "Speakers (Mesh Card)" --bind 127.0.0.1:47123 --peer 127.0.0.1   and
      E probe --device "Speakers (Mesh Card)" --bind 127.0.0.1 --connect 127.0.0.1:47123 --seed N --csv H\n12-N.csv   (N=1..3)
  13: LANMIXER_WAKE_LOG=H\wake.log L --config H\server.toml   (bind 127.0.0.1, ports 56101/56100, output "Speakers (Mesh Card)", state_dir H\state; burst memory line points there)
      L --config H\client.toml   (loopback "Speakers (Realtek(R) Audio)", name lat-a)
      First Streaming 21:05:32 UTC; runs from 21:07:32 (120 s after):
      E local --probe-device "Speakers (Realtek(R) Audio)" --listen-device "Speakers (Mesh Card)" --seed N --csv H\l13-N.csv   (N=1..7)
Duration:               11: 3 x 30 s; 12: 3 x 30 s; 13: 7 x 30 s after 120 s Streaming

Item 11 (local null check), all valid, 100 % matched:
  run 1: sent 59, matched 59, median -0.001 ms (min -0.001, max -0.001, half 5-95 0.000); taps 48000.608 Hz, fit p99 0.146 / max 0.276 ms
  run 2: sent 60, matched 60, median -0.004 ms (min -0.005, max -0.004, half 5-95 0.000); taps 48000.580 Hz, fit p99 0.113-0.115 / max 0.255 ms
  run 3: sent 59, matched 59, median  0.000 ms (min 0.000, max 0.000, half 5-95 0.000); taps 48002.083 Hz, fit p99 1.149 / max 1.216 ms
  (run 3's 42 ppm rate and 1.1 ms p99 are shared by both taps of the same endpoint; cause not investigated, valid by every rule)
Item 12 (listen + probe on 127.0.0.1), all valid, 100 % matched, 0 datagrams dropped:
  run 1: median -0.001 ms (min -0.003, max 0.001, half 5-95 0.002); lowest round trip 0.048 ms, uncertainty 0.024 ms; listen step -0.001 ms
  run 2: median -0.006 ms (min -0.006, max -0.005, half 5-95 0.001); round trip 0.049, uncertainty 0.025; step 0.002
  run 3: median -0.002 ms (min -0.002, max -0.001, half 5-95 0.000); round trip 0.050, uncertainty 0.025; step -0.000
Item 13 (through lanmixer), all 7 runs valid:
  run 1 21:07:32 sent 59 matched 57 (96.6 %) median 31.607 (30.943-31.808, half 5-95 0.425)  REPEATED: overlaps a render line step
  run 2 21:08:04 sent 60 matched 60 median 31.536 (31.483-31.544, 0.028)                     REPEATED: overlaps a render line step
  run 3 21:08:35 sent 59 matched 59 median 31.537 (31.509-31.558, 0.024)
  run 4 21:09:07 sent 59 matched 59 median 31.546 (31.520-31.564, 0.021)
  run 5 21:09:39 sent 59 matched 59 median 31.575 (31.565-31.582, 0.008)
  run 6 21:10:52 sent 59 matched 59 median 31.534 (31.463-31.540, 0.035)
  run 7 21:11:24 sent 59 matched 58 (98.3 %) median 31.527 (31.517-31.540, 0.007)
  Probe tap (Realtek loopback) 48000.36-48000.43 Hz, block 480, fit p99 0.27-0.32 / max 0.56-0.95 ms; listen tap 48000.56-48000.59 Hz, block 336, fit p99 0.10-0.15 / max 0.24-0.43 ms.
  Render line step (SPEC 5.11 wake-log rule): one off-period wake 21:06:36 (6.01 ms interval), phase move -0.96 ms between the 5 s medians; window to 21:08:16 covers runs 1 and 2, so they were repeated (runs 6, 7). No other off-period wake after 21:05:29 (the open) through the end of the log 21:12:04.
  Five consecutive clean runs 3-7: medians 31.527 / 31.534 / 31.537 / 31.546 / 31.575, median of five 31.537 ms, all within -0.010 / +0.038 ms of it (bound +-0.5 ms).

Telemetry (server, client 0, runs 3-7 window 21:08:35-21:11:56)
  Underruns:            0 (underrun=0 on all 201 lines, unchanged from 21:05:32)
  Overruns:             0
  Buffer fill:          target_ms 23.00 constant; fill_ms 22.97-23.04 (runs 1-5 window: 22.45-23.26)
  Target and holds:     target_ms = setpoint 23.00; burst_ms 10.79 (10.28-10.79 during runs 1-2); target_capped false
  Re-buffers/re-acq.:   rebuffers 0; reacquires 0
  Restarts:             0
  Trim (ppm):           not used for this check
  Added latency:        L_mix median 31.537 ms (mix of client's captured endpoint to mix of server output, local mode, one clock); wake log median padding 402 frames = 8.375 ms (the render-queue term in L_mix)

Verdict:                PASS (items 11, 12, 13)
Notes:                  No volume, mute, default device or format changed. Server and client stopped by pid (12628, 42172). %LOCALAPPDATA%\lanmixer does not exist. Logs, CSVs and the wake log are in the scratchpad hw-1a0079 folder (not committed). L_mix here is Realtek loopback (480) to Mesh Card (336) on A over 127.0.0.1, not C to A (story 0d662d).
```

## [opus-worker] 2026-12-14 21:12 UTC · handoff
Handoff (opus-worker). Done: testkit latency.rs, example latency.rs, tests, SPEC (6ec952b); hardware items 11-13 PASS (note above). Acceptance ticked: 2-9, 11-15. Unticked, waiting on CI's Linux runner (no Linux target on A): item 1 (the Linux half: fmt/clippy/test/doc on Linux) and item 10 (the Linux build and the "not supported" exit 2). On Windows all four checks pass, and the non-Windows cfg path was checked by mapping it to another target_os: clippy clean, the 7 example tests pass, including every_mode_unsupported_off_windows. Deviations from the story text, both documented in the module docs and SPEC 7 M2: (1) the timeline slope is a least-squares fit to the lowest 10 % of each tenth of the run, refitted 4 times; a plain LS over all points was 1.6e-6 off in simulation (48 us over 30 s). (2) The halves step compares the two halves' own fits at the midpoint, because one shared slope partly absorbs a real step. Observation for 0d662d: item 11 run 3 showed 48002.08 Hz and a fit p99 of 1.15 ms on both taps of the Mesh Card (valid, not investigated).

## [opus-worker] 2026-12-14 21:31 UTC · handoff
Gate 2 round 1 fixes (opus-worker), and a CORRECTION to the hardware note above.

Fixes:
1. Line-step rule (blocking). The halves comparison is replaced by an envelope check: `TimelineFit::envelope_ns` is the largest height, above the whole-run line, of the lowest point of any tenth of the run (by frames). Over 0.1 ms the run is invalid (`Invalid::TimelineEnvelope`). `timeline_lower_envelope` now asserts 10 clean seeds (480- and 336-frame blocks) stay valid, and that steps of -1, -0.3, +0.3 and +1 ms at every 5 % from 10 to 90 % are invalid, at both block sizes (136 cases). Offline margins over 50 clean seeds (worst 4 us) and 190 cases per step size: the smallest envelope between 10 and 90 % was 0.76 ms for a -1 ms step, 0.42 ms for +1 ms, 0.22 / 0.13 ms for -/+0.3 ms, and 0.11 / 0.063 ms for -/+0.15 ms. Steps inside the first or last 5 % can escape (documented). The envelope figure is printed for both taps in every summary (local, probe) and on the listen line, and travels in the reply at offset 72 (was "step"). SPEC 7 M2 and the module docs are updated.
2. Oversize datagrams (blocking). Both sockets receive into a 64 KiB buffer, so any datagram is received whole and dropped by its length. WSAEMSGSIZE is still counted (`oversize`) rather than ending the run. New test `oversize_datagrams_are_dropped_and_counted`: 600- and 2000-byte datagrams from a non-peer are counted as foreign, and from the peer as malformed; neither gets a reply, and the next valid request is answered. The probe ignores an oversize datagram and still takes its reply.
3. listen waits up to 120 s for the first request after its quiet check; the 10 s rule applies only after the first request.
4. ProbeNet::exchange has an overall 40 ms deadline (tested with junk arriving every 5 ms: it gives up in under 150 ms).
5. The discontinuity baseline is taken at begin_quiet, where the time line starts.
6. --duration is capped at 600 s (about 86k time-line points at 336 frames, refitted every 250 ms by listen). The usage test covers 601.
7. fit_offset drift bound: windows implying |drift| > 1e-3 against the median window are unused; the fit is None if that leaves out most windows or the fitted drift exceeds 1e-3. Tested with a peer at 5e-3 (no fit) and 20 wild samples among good ones (drift still within 1e-6).
8. Items 1 and 10 ticked from CI's ubuntu-latest run (every_mode_unsupported_off_windows and latency::* ok).
fmt, clippy -D warnings, cargo test --workspace (998 passed, 0 failed) and cargo doc -D warnings pass on Windows. The non-Windows cfg path was re-checked by mapping it to another target_os: clippy clean.

CORRECTION to the hardware note (items 11 and 12 re-judged). The time-line points were not saved, so neither run can be recomputed offline. The CSVs hold only fitted-line times, and in a null check both taps carry the same step, so L_mix hides it.
- Item 11 run 3 is judged INVALID under the new rule. Both taps read 48002.083 Hz against 48000.58-48000.61 Hz in every other run on the same clock and device: +31 ppm over the 31.5 s span is about 0.99 ms absorbed into the slope. That matches a +1 ms Mesh Card render line step (SPEC 5.11), and the p99 of 1.149 ms fits it too. Every simulated 1 ms step between 10 and 90 % is caught by the new rule. Item 11 is therefore not met: 2 of 3 runs valid.
- Item 12 run 1 is UNDETERMINED. Its rates (48000.580 / 48000.576 Hz) show no absorbed slope, but the fit p99 of 1.04 ms on both taps means at least 1 % of points sit about 1 ms above the line. That fits a step in the first or last few percent of the run, which the rule can miss. Its median (-0.001 ms) is unaffected, because both taps share the step.
- Item 13 (runs 3-7) stands. The listen tap is the Mesh Card, and its render wake log shows no off-period wake from 21:06:37 to 21:12:04. The Realtek probe tap's rate varied by only 0.07 Hz (1.4 ppm) across the five runs, with p99 at most 0.32 ms. No envelope figure exists for these runs, though.
Unticked 11, 12 and 14. Needed: rerun items 11 and 12 (3 runs each, the same commands) with the new build, and optionally item 13 to get envelope figures. These play pulses, so the user's OK is needed first. Then amend item 14.

## [opus-worker] 2026-12-15 02:22 UTC · handoff
Hardware report, rerun with the Gate 2 build (opus-worker). This AMENDS item 14: the hardware note above is replaced by this one. It is the result of record for items 11-13. The earlier runs (build 6ec952b) predate the envelope rule; see the correction note above.

A first attempt at 22:05 UTC on 2026-12-14 stopped at the quiet check in every run (6 of 6): other audio (Spotify) was playing on the Mesh Card. No pulse was played, because a failed quiet check ends the run before the pulses are armed. The user stopped the playback, and these runs followed.

```
Machine (hw:* tag):     hw:win-a
OS and build:           Windows 11 Pro 10.0.26300
Audio device:           Speakers (Mesh Card) (USB DAC), Speakers (Realtek(R) Audio)
Audio format:           48000 Hz, 2 ch, f32; Mesh Card loopback/render period 336, Realtek loopback 480
lanmixer commit:        a6109c3 (release lanmixer.exe and examples/latency.exe)
Commands run:           E = target\release\examples\latency.exe, L = target\release\lanmixer.exe, H = scratchpad\hw-1a0079, R = H\r2
  11: E local --probe-device "Speakers (Mesh Card)" --listen-device "Speakers (Mesh Card)" --seed N --csv R\n11-N.csv   (N=1..3; no lanmixer process running)
  12: E listen --device "Speakers (Mesh Card)" --bind 127.0.0.1:47123 --peer 127.0.0.1   and
      E probe --device "Speakers (Mesh Card)" --bind 127.0.0.1 --connect 127.0.0.1:47123 --seed N --csv R\n12-N.csv   (N=1..3)
  13: LANMIXER_WAKE_LOG=R\wake.log L --config H\server.toml   (127.0.0.1:56101/56100, output "Speakers (Mesh Card)", state_dir H\state; the burst memory line points there)
      L --config H\client.toml   (loopback of "Speakers (Realtek(R) Audio)", name lat-a)
      First Streaming 02:16:13 UTC 2026-12-15; runs from 02:18:16 (123 s later):
      E local --probe-device "Speakers (Realtek(R) Audio)" --listen-device "Speakers (Mesh Card)" --seed N --csv R\l13-N.csv   (N=1..6)
Duration:               11: 3 x 30 s; 12: 3 x 30 s; 13: 6 x 30 s after 120 s Streaming
Saved per run:          R\s11-N.txt, R\s12-N.txt, R\l12-N.txt, R\s13-N.txt (full summaries with each tap's envelope figure), the CSVs, R\wake.log, R\server.err

Item 11 (local null check): all valid, 100 % matched
  run 1: sent 59, median -0.003 ms (min -0.003, max -0.003, half 5-95 0.000); taps 48000.596 Hz, p99 0.127/0.129 ms, envelope 0.007/0.009 ms
  run 2: sent 60, median  0.001 ms (min 0.001, max 0.001, half 5-95 0.000); taps 48000.589/.590 Hz, p99 0.133/0.129 ms, envelope 0.010/0.008 ms
  run 3: sent 59, median -0.001 ms (min -0.002, max -0.001, half 5-95 0.000); taps 48000.595/.594 Hz, p99 0.152/0.151 ms, envelope 0.004/0.006 ms
Item 12 (listen + probe over 127.0.0.1): all valid, 100 % matched, 0 datagrams dropped
  run 1: median  0.000 ms (min -0.003, max 0.004, half 5-95 0.003); lowest round trip 0.049 ms, uncertainty 0.025 ms; envelope probe/listen 0.010/0.009 ms
  run 2: median -0.005 ms (min -0.006, max -0.004, half 5-95 0.001); round trip 0.052, uncertainty 0.026; envelope 0.004/0.008
  run 3: median -0.016 ms (min -0.021, max -0.011, half 5-95 0.005); round trip 0.074, uncertainty 0.037; envelope 0.010/0.018
Item 13 (through lanmixer): all 6 runs valid
  run 1 02:18:16 matched 57/59 (96.6 %), median 32.038 (31.963-32.049, half 5-95 0.033), envelope 0.032/0.004  REPEATED: inside a render line step window
  run 2 02:18:48 matched 60/60, median 32.024 (32.009-32.038, 0.014), envelope 0.006/0.006
  run 3 02:19:20 matched 59/59, median 32.018 (32.007-32.031, 0.012), envelope 0.012/0.005
  run 4 02:19:52 matched 59/59, median 32.024 (32.011-32.031, 0.010), envelope 0.009/0.008
  run 5 02:20:24 matched 59/59, median 32.022 (32.013-32.029, 0.008), envelope 0.015/0.004
  run 6 02:21:28 matched 59/59, median 32.040 (31.970-32.044, 0.035), envelope 0.013/0.005
  Probe tap (Realtek loopback): 48000.395-48000.412 Hz, block 480, p99 0.24-0.29 ms. Listen tap (Mesh Card): 48000.595-48000.604 Hz, block 336, p99 0.09-0.17 ms.
  Render line steps (SPEC 5.11 wake-log rule): there were off-period wakes at 02:16:46, 02:17:48, 02:18:06, 02:18:29 and 02:18:51. Only 02:16:46 is a step: a single 6.02 ms wake with a phase move of -0.507 ms between the 5 s medians. Its window (to 02:18:26) covers the first 10 s of run 1, so run 1 was repeated as run 6. The others moved the phase by 0.003-0.018 ms (a late wake followed by an early one), so they are not steps. There was no off-period wake from 02:18:52 to the end of the log (02:22:06).
  Five consecutive clean runs, 2-6: medians 32.024 / 32.018 / 32.024 / 32.022 / 32.040. The median of the five is 32.024 ms, and every run is within -0.006 / +0.016 ms of it (bound +-0.5 ms).

Telemetry (server, client 0, runs 2-6 window 02:18:48-02:22:01, 193 lines)
  Underruns:            0 (underrun=0 on every line since 02:16:13)
  Overruns:             0
  Buffer fill:          target_ms 23.50 constant (it was 23.00 in the 2026-12-14 session: burst memory raised it); fill_ms 23.47-23.52
  Target and holds:     setpoint 23.50; burst_ms 11.20; target_capped false
  Re-buffers/re-acq.:   rebuffers 0; reacquires 0
  Restarts:             0
  Trim (ppm):           not used for this check
  Added latency:        L_mix median of five 32.024 ms (mix of the client's captured endpoint to the mix of the server output, local mode, one clock). Wake log median padding 402 frames = 8.375 ms (the render-queue term within L_mix)

Verdict:                PASS (items 11, 12, 13)
Notes:                  No volume, mute, default device or format changed. Server and client were stopped by pid (53860, 7196). %LOCALAPPDATA%\lanmixer does not exist. L_mix is 0.49 ms higher than on 2026-12-14 (31.537), the same as the rise in target_ms (23.00 to 23.50). Run 1 of item 13 dropped 2 pulses (probe 58 of 59 detected); no cause was found, and the run is valid (96.6 %). This is A alone over 127.0.0.1, not C to A (story 0d662d).
```

## [orchestrator] 2026-12-15 02:34 UTC · review
Gate 2 APPROVE (Fable, PR #180, round 2 by a fresh reviewer, head b98663e; CI 10/10 green). Round-1 blockers (off-centre line steps; WSAEMSGSIZE on oversize datagrams) fixed and re-probed: 0 false positives in 3,060 clean runs, 0 misses for ±0.3 ms and more inside 10-90 %. Non-blocking findings 1, 4, 5, 6, 7 are filed as 68b05b (release:0.2.1). Corrections to the rerun hardware note (finding 2): the 02:16:46.538 render line step moves the phase by 0.990 ms by the SPEC 5.11 definition (local line -1.00 ms), not -0.507 ms, and the first session's '-0.96' is 0.989 by the same method; the wake log ends at 02:22:10.99, not 02:22:06 (off-period wakes at 02:22:07.7-09.4 come after run 6 ended at 02:22:00 and are not a step, -0.036 ms); the telemetry window has 194 lines, not 193. No verdict changes. Finding 3: the Requirements text still describes the superseded halves-intercept rule and the 10 s listen end; the code, SPEC and this note are authoritative (envelope rule over tenths, 0.1 ms; listen waits 120 s for the first request, then 10 s).
