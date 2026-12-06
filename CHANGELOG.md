# Changelog

## 0.2.0 (2026-12-06)

First release you can listen to, on Windows: a client captures its system audio with WASAPI loopback and sends it over the LAN, and the server mixes it and plays it on a real sound device, alongside the server's own applications. Verified on two Windows 11 machines (a server with a USB DAC and a client, over wired Ethernet) for about 40 minutes across a pause, a client restart and a server restart. The first Windows binary ships as a zip (`lanmixer.exe`, LICENSE, README, third-party notices) with `SHA256SUMS`; it is not signed.

Known issues (to be investigated in 0.2.1):

- At the first network hold of a session, before the server has learned that client's hold size, a client can drop out briefly (silences of up to about 18 ms in the test runs), and the pitch can shift by up to 0.2% for a few seconds and then settle over about 100 seconds. The server remembers the hold size while it runs, so a reconnecting client starts covered, but a server restart forgets it.
- In one test session the server played two silences of about 110 and 125 ms that a 15-minute rerun with a network capture did not reproduce.
- With a network that holds packets (here about 20-30 ms about every 30 s on the server's network card), the server's buffer for that client grew to about 43-52 ms in the test runs. By the design calculation that is about 54-63 ms of added latency, above the 40 ms design goal; added latency has not been measured yet. `server.max_target_ms` caps the buffer at the cost of dropouts.

- The 1 Hz telemetry summary no longer shows `ingest=n/a` for a streaming client when the read happened to overlap a burst of datagrams; an absent part is now rare and only under heavy host load. (8fb7d1)
- The server can now play the mix on a Windows sound device: set `output_backend = "wasapi"` and `output_device` to `"default"` or part of the device's name. It uses shared mode at the device's shortest period, so other applications keep playing through the same device. Known limits in this version: the device's mix format must be 32-bit float; unplugging or switching the device is retried every second but there is no device-change notification handling yet; there is no `--list-devices` (an unknown `output_device` lists the available devices in the error); UDP packets are already checked against the client's control-connection address, but DSCP marking and a raised network-thread priority are not in place yet. (9e27ae)
- Windows clients can now send their system audio: `capture_mode = "loopback"` (and `"auto"`, the default, on Windows) captures what plays on the render endpoint named by `capture_device` (`"default"` or part of its name), with a silent keepalive stream so capture never stalls when nothing plays. Limits in this release: the endpoint must use a 32-bit float format at a supported rate (more than two channels are downmixed to stereo); a change of default device or of the endpoint's format is not followed; a capture error ends the client with exit code 1; and the local speakers keep playing unless you mute them. (534d97)
- Brief network holds no longer cause repeated dropouts or pitch wobble. When the network holds packets for a moment, the server's buffer for that client grows by the size of the hold plus a margin, remembers that size per client name while the server runs (so a reconnecting client starts with it), and shrinks slowly about ten minutes after the holds stop. The new optional setting `server.max_target_ms` limits how far the buffer can grow, at the price of a dropout on longer holds. (c11f29)
- The Windows release zip now includes THIRD-PARTY-NOTICES.txt with the licences of the bundled third-party crates. (8e59a3)
- Milestone check: a Windows client's audio plays through the server's DAC over the LAN, mixed with the server's own audio, through a pause, a client restart and a server restart. (0db8ac, c2320d)

## 0.1.0 (2026-12-04)

Foundation release (milestones M0, the S1 and S4 spikes, and M1). Git tag only, no binaries; verified on Windows, with Linux in CI and macOS in a nightly job that does not pass yet.

- The whole audio pipeline, tested end to end: TCP control and UDP audio protocol, server and client runtimes, per-client jitter buffers, clock recovery and asynchronous sample-rate conversion, channel strips, master bus and soft limiter, and telemetry.
- Test endpoints only: the server writes the mix to a WAV file and clients send a generated test tone. Real audio devices (WASAPI, PipeWire, CoreAudio) arrive in 0.2.0 to 0.4.0.
- Latency goal: at most 40 ms over local playback, a design bound computed from the S1 measurements and not yet measured end to end.

Stories completed in this release:

- Ingest Rough Idea, Create Formal Plan (d10f08)
- Repository hygiene for open source (47cbe8)
- Write docs/SPEC.md v1 with approved amendments (d28b0b)
- Cargo workspace skeleton, toolchain and lints (2c441c)
- Triage: Gate 2 non-blocking fixes from PR #2 (47cbe8) (047a1b)
- CI matrix workflow (01a000)
- RT-safety no-alloc test harness (1d69af)
- TCP control-plane framing and messages (8edbf8)
- Config schema, validation and CLI (f504a9)
- Triage: SPEC v1 Gate 2 wording follow-ups (d28b0b) (f65934)
- Signal-analysis test utilities (FFT, THD+N) (d24d2d)
- Spike S1: WASAPI latency probe (f69926)
- UDP packet codec, sequence math and packetizer (3c3e92)
- Lock-free ring wrapper and channel strip (4b9a58)
- Audio backend traits and block-I/O mock (842a4d)
- Triage: config Gate 2 non-blocking fixes (f504a9) (17cd03)
- Triage: control framing Gate 2 non-blocking fixes (8edbf8) (5da587)
- Triage: CI workflow Gate 2 hardening (01a000) (b60a69)
- Triage: S1 probe fixes before the C run (f69926) (b09243)
- Master bus summing and soft limiter (29b102)
- Triage: ring/strip Gate 2 non-blocking fixes (4b9a58) (638d5a)
- Triage: analysis utilities Gate 2 round 3 tightening (d24d2d) (d8a2f3)
- S1 probe: last polish before the C run (b09243) (6eb280)
- Triage: UDP codec Gate 2 non-blocking fixes (3c3e92) (6b8cc2)
- Triage: audio traits/mock Gate 2 follow-ups (842a4d) (897dfc)
- Control decoder follow-ups from PR #20 review (5da587) (3aa9ea)
- Strip meter/mute test nits from PR #24 review (638d5a) (07471e)
- SPEC wording gaps collected from M1 reviews (52b81c)
- Audio mock doc/test nits from PR #30 review (897dfc) (13a5fc)
- Config test nits from PR #19 review (17cd03) (8d739b)
- Control decoder: foreign-key handling and alloc bound (3aa9ea) (e29aca)
- Spike S4: clock recovery and ASRC design note with simulation (f5826f)
- Stream ingest, network side (§5.4) (42cc2c)
- cargo-fuzz targets for protocol decoders (a7e546)
- Limiter nits from PR #27 review (29b102) (2aaff1)
- Config: server_addr must be unicast (SPEC + code) (3bd533)
- SPEC wording follow-ups round 2 (52b81c review, ingest gaps) (5bd3a9)
- Control decoder: version-first for hello/welcome + doc/test follow-ups (e29aca) (2c49b9)
- Fuzz target follow-ups from PR #34 review (a7e546) (6d6e8b)
- Control decoder alloc-bound doc/test nits (2c49b9) (7bc2be)
- Fold S4 results into SPEC (OI-4/5/6, §5.5.1, §5.6.2, §5.6.3, §5.7) (e103f6)
- PLC core: stream-state machine, fades, W_low (pure logic) (acdf5f)
- CI: macOS off required PR checks until M4 (nightly instead) (bde7e5)
- Raise slot ring to 57,600 frames (Priming fit at 192 kHz) (88fc99)
- SPEC follow-ups: post-re-phase TH-7/TH-10 exclusion, pause/resume bound (68b97d)
- Clock recovery: DLLs, burst estimator, PI and target (pure logic) (a24577)
- Configure GitHub branch protection and repo settings (29e9b7)
- Polyphase windowed-sinc resampler (0b18ec)
- SPEC follow-ups from clock core review (ρ lag, reopen, fs_in change, hint rounding) (070a65)
- Triage: PR #50 Gate 2 nits (clock ρ-lag docs, reopen fs_out, mutant tests) (8cf6ce)
- PLC core: play out a final segment from a re-buffered Priming (ed78ef)
- Clock: 2 ms minimum head and TH-7 post-lock settle window (aa635f stop-rule fix) (64caf1)
- Follow-ups: reopen/latched-fade edge cases, plc docs, flaky mock tests (5e4660)
- Clock loop closed-loop CI simulation and B.1 validation (aa635f)
- Slot lifecycle and mixer state (891428)
- Per-slot SlotRenderer (ring + ASRC + PLC + clock) (6e253b)
- Telemetry counters (a34ce8)
- SPEC follow-ups from renderer and slot-lifecycle reviews (W_low δ margin, faults, valve) (13ce22)
- Release workflow (3aea44)
- Release workflow hardening before v0.1.0 (stray draft, tag move, merge-back doc) (a2aca9)
- Mixer: per-block render loop, park/bind/release, bus and output mapping (c2fa21)
- SPEC follow-ups from Mixer review (drain/hold rule, valve wording, release cap) (ac71ec)
- Render host: device runtime and FTZ/DAZ (5380bb)
- Drift, packet-loss and NaN integration tests (2bacdb)
- Triage: PR #66 Gate 2 nits (merge-back steps, draft note, stderr capture) (045214)
- Server control session manager (sans-I/O) (0547d7)
- Server runtime: control, network and host threads, CLI server role (0a9415)
- Client runtime: capture ring, sender, control session, CLI client role (fa9678)
- Replace timed receives: Windows SO_RCVTIMEO can lose data (error 997) (eaf952)
- Harden server runtime tests (tone test under load, untested mutants) (0e1b25)
- Walking skeleton over localhost: end-to-end acceptance (9e8f77)
- Correctness fixes from the 0.1.0 triage stories (fcf759)
- Fixed a rare dropout in the first second or two after a client starts streaming, caused by the clock recovery overestimating the stream rate at start-up. (139eac)
- A client configured with `server_addr = "auto"` now says that mDNS discovery is planned for 1.0. (9d54f9)
- SPEC wording follow-ups (PR #67 nits, pipeline-sim location, TH-15 under loss) (30bf95)
- Triage: PR #68 Gate 2 nits (unsafe wording, panic-after-take, nightly check) (995537)
- SPEC accuracy sweep from the 0.1.0 triage stories (839bba)
- Run the S1 probe on Computer C and paste the report (9ccfe2)
- Fold S1 results into SPEC (OI-1/2/3, §6.1, §6.2) (29fca1)
- README status for 0.1.0 (f31af5)
