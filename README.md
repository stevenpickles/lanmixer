# lanmixer

lanmixer streams audio over a LAN from several machines into one central
Windows host, which mixes the streams and plays them through a single
output device such as a USB DAC. It is written in Rust and licensed under
the MIT license.

**Status: pre-alpha (0.1.0, foundation release).** 0.1.0 is a git tag
with no binaries; build it from source. It contains the whole audio
pipeline, tested end to end, but **no real sound-card input or output
yet**:

* The server receives client streams over UDP, recovers each client's
  clock, resamples, mixes and limits them, and writes the mix to a **WAV
  file**.
* Clients send a **generated test tone** instead of captured system audio.

So 0.1.0 shows that several clients can stream to a server and be mixed
into one clock domain without glitches, but it is not yet something you can
listen to live. It is verified on Windows; Linux runs in CI. macOS runs
in a nightly CI job only, which does not pass yet.

### What 0.1.0 includes

* One `lanmixer` executable: `lanmixer --config <file.toml>` runs as server
  or client, chosen by the `role` key. The configuration is validated;
  unknown keys are errors.
* Network protocol: a TCP control channel (hello, welcome, ping, goodbye)
  and a UDP audio channel carrying raw 32-bit float PCM, with fuzz tests
  for both decoders.
* Server: session handling with reconnect, per-client jitter buffers, clock
  recovery and asynchronous sample-rate conversion, a per-client channel
  strip (gain, mute, pan, meter), master bus with a soft limiter, and a
  1 Hz telemetry line. Ctrl-C shuts down cleanly and finalizes the WAV.
* Client: capture-to-sender path, heartbeat and reconnect with backoff,
  clean stop.
* Tests: an end-to-end test with a server and two clients at different
  sample rates (including clients drifting ±100 ppm), and closed-loop clock
  and pipeline simulations, all in CI.

### Roadmap

| Release | Adds |
| :--- | :--- |
| 0.2.0 | Windows: WASAPI playback on the server and WASAPI loopback capture on clients; first Windows binary (zip) |
| 0.2.1 | Windows hardening: device recovery, `--list-devices`, sample-rate changes, latency measurement tool, network hardening, 1 h soak |
| 0.3.0 | Linux client: PipeWire capture |
| 0.4.0 | macOS client: CoreAudio process tap capture, signing and notarization |
| 1.0.0 | Server discovery (mDNS), a local control API and a tray UI |

## Goals

* One `lanmixer` executable per OS (macOS packaging pending spike S2). A
  TOML configuration file selects whether it runs as a server (the
  always-on mixer) or as a client (a capture-and-send node).
* Lossless uncompressed transport: raw 32-bit float PCM over UDP, with no
  codec. Sample-rate conversion, gain and limiting happen after the network.
* The server's output device is the only master clock. Each client stream
  gets its own jitter buffer and continuous asynchronous sample-rate
  conversion, so clock drift between machines does not cause clicks.
* Latency goal: lanmixer adds ≤ 40 ms over local playback at 48 kHz with
  capture and render periods of 10 ms or less on a wired LAN. This is a
  design bound computed from the S1 measurements (stories f69926 and
  9ccfe2), not yet measured end to end; the M2 latency tool (story 1a0079)
  confirms, tightens or revises it.
* Real-time safety: no allocation, no locks and no unbounded blocking on
  audio threads.

## Platform roles and minimum versions

| Platform | Role | Minimum |
| :--- | :--- | :--- |
| Windows | Server and client | Windows 10 or later |
| macOS | Client | macOS 14.2 or later |
| Linux | Client | PipeWire 0.3 |

The server runs on Windows only. Clients will capture system audio with
WASAPI loopback (Windows, 0.2.0), a PipeWire virtual sink (Linux, 0.3.0)
or a CoreAudio process tap (macOS, 0.4.0).

## Security

lanmixer is designed for a trusted LAN. See [SECURITY.md](SECURITY.md).

## Documentation

* [docs/PLAN.md](docs/PLAN.md): project plan, branching model, review
  gates and decisions.
* [docs/SPEC.md](docs/SPEC.md): technical specification.
* [CONTRIBUTING.md](CONTRIBUTING.md): how to contribute.
* [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md): community standards.

## License

MIT. See [LICENSE](LICENSE).
