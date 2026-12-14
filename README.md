# lanmixer

lanmixer streams audio over a LAN from several machines into one central
Windows host, which mixes the streams and plays them through a single
output device such as a USB DAC. It is written in Rust and licensed under
the MIT license.

**Status: pre-alpha (0.2.0).** The first release you can listen to, on
Windows only:

* **Server:** plays the mix on a Windows sound device (WASAPI shared mode,
  `output_backend = "wasapi"`), so the host's own applications keep playing
  through the same device.
* **Client:** captures what plays on a Windows machine (WASAPI loopback,
  `capture_mode = "loopback"`) and streams it to the server as raw 32-bit
  float PCM over UDP.
* The server recovers each client's clock, resamples, mixes and limits the
  streams, and rides through brief network holds by growing that client's
  buffer.

0.2.0 is verified on two Windows 11 machines over wired Ethernet. Linux runs
in CI; macOS runs in a nightly CI job only, which does not pass yet. Download
`lanmixer-v0.2.0-x86_64-pc-windows-msvc.zip` from the GitHub release (check it
against `SHA256SUMS`; the exe is not code-signed; releases after 0.2.0 also
carry a build-provenance attestation, see "Verify a download" in
[CONTRIBUTING.md](CONTRIBUTING.md)), or build from source. Known issues
are listed in [CHANGELOG.md](CHANGELOG.md).

### Quick start (Windows)

One `lanmixer` executable runs as server or client, chosen by the `role` key:
`lanmixer --config <file.toml>`. Unknown keys are errors, and
`lanmixer --validate-config --config <file.toml>` checks a file. On the
server machine (allow TCP 55101 and UDP 55100 through the firewall):

```toml
role = "server"

[network]
bind_ip = "192.168.1.10"   # the server's LAN address
control_port = 55101
audio_port = 55100
mdns_enabled = false

[server]
output_backend = "wasapi"
output_device = "default"  # or part of the device's name
```

On each client machine:

```toml
role = "client"

[network]
bind_ip = "192.168.1.20"            # this machine's LAN address
server_addr = "192.168.1.10:55101"

[client]
name = "living-room-pc"
capture_mode = "loopback"
capture_device = "default"
```

The client's own speakers keep playing; mute them if you only want the
sound from the server. Ctrl-C stops either side cleanly. The server prints a telemetry line every
second. On Windows, `lanmixer --list-devices --config <file>` lists the device
names that `output_device` and `capture_device` accept. See
[docs/SPEC.md](docs/SPEC.md) section 3 for every setting.

`network.dscp_ef` (on by default) asks for DSCP EF priority marking on the
control and audio traffic. In one measurement between two Windows 11 PCs
on one switch (one on build 10.0.26300, the other's build not recorded),
the packets carried the EF mark (TOS `0xB8`) without any QoS policy; other
Windows setups were not measured, and switches and routers may re-mark or
ignore it. lanmixer works the
same either way.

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

The server runs on Windows only. Clients capture system audio with WASAPI
loopback (Windows, since 0.2.0); a PipeWire virtual sink (Linux, 0.3.0) and
a CoreAudio process tap (macOS, 0.4.0) are planned.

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
