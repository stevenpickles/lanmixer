# Security policy

## Threat model

lanmixer is designed for a trusted local network. In version 1.0 there is
no authentication and no encryption on the control or audio channels. Any
host that can reach the server's ports can connect to it and send audio.
Do not expose lanmixer to the internet or to an untrusted network.

Within that model the project still defends against malformed input:
random session IDs, bounds-checked client IDs, UDP source addresses
matched to the control peer, size-capped control frames with read
timeouts, and Host/Origin checks on the local HTTP API (see
[docs/PLAN.md](docs/PLAN.md) section 6, item 15).

Pre-shared-key authentication (PSK with HMAC) is planned for after 1.0.

## Supported versions

Only the latest release is supported. There are no releases yet.

## Reporting a vulnerability

Report vulnerabilities privately through GitHub private vulnerability
reporting. This is the only supported channel:

<https://github.com/stevenpickles/lanmixer/security/advisories/new>

Please do not open a public issue or pull request for a suspected
vulnerability. Include the affected version or commit, a description of
the impact, and steps to reproduce.
