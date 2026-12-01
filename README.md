# lanmixer

lanmixer streams audio over a LAN from several machines into one central
Windows host, which mixes the streams and plays them through a single
output device such as a USB DAC. It is written in Rust and licensed under
the MIT license.

**Status: pre-alpha. There is no code and there are no binaries yet.** The
repository currently holds the project plan, the backlog and the
repository scaffolding. Nothing described below is implemented, and
nothing here should be read as a feature you can use today.

## Goals

* One `lanmixer` executable per OS (macOS packaging pending spike S2). A TOML configuration file selects
  whether it runs as a server (the always-on mixer) or as a client (a
  capture-and-send node).
* Lossless uncompressed transport: raw 32-bit float PCM over UDP, with no
  codec. Sample-rate conversion, gain and limiting happen after the network.
* The server's output device is the only master clock. Each client stream
  gets its own jitter buffer and continuous asynchronous sample-rate
  conversion, so clock drift between machines does not cause clicks.
* Latency goal: lanmixer adds ≤ N ms over local playback, where N is to be
  determined by spike S1 (story f69926). No latency figure is claimed
  until that spike has measured it.
* Real-time safety: no allocation, no locks and no unbounded blocking on
  audio threads.

## Platform roles and minimum versions

| Platform | Role | Minimum |
| :--- | :--- | :--- |
| Windows | Server and client | Windows 10 or later |
| macOS | Client | macOS 14.2 or later |
| Linux | Client | PipeWire 0.3 |

The server runs on Windows only. Clients capture system audio with
WASAPI loopback (Windows), a CoreAudio process tap (macOS) or a PipeWire
virtual sink (Linux).

## Security

lanmixer is designed for a trusted LAN. See [SECURITY.md](SECURITY.md).

## Documentation

* [docs/PLAN.md](docs/PLAN.md): project plan, branching model, review
  gates and decisions.
* [docs/SPEC.md](docs/SPEC.md): technical specification (in progress; it
  lands with story d28b0b).
* [CONTRIBUTING.md](CONTRIBUTING.md): how to contribute.
* [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md): community standards.

## License

MIT. See [LICENSE](LICENSE).
