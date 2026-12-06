---
title: "Triage: PR #98 Gate 2 nits (list-devices literals, CLI test body, SPEC wording)"
status: "backlog"
rank: 350
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-06T20:48:51Z"
updated_at: "2026-12-06T20:48:51Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #98 (632685 (--list-devices on Windows), 2026-12-06):
1. `crates/lanmixer-audio/src/wasapi_core.rs` `format_listing` and `crates/lanmixer/tests/config_cli.rs` (list-devices tests) embed literal line breaks in string literals where `\n` was meant, with stray indentation inside TOML strings; use `\n` escapes or `writeln!`.
2. `list_devices_lists_render_endpoints_on_windows` asserts only the heading on exit 0; also assert the body is `  (none)` or groups of name, `    id: `, `    mix format: ` and a period line.
3. `win_devices.rs` falls back from IAudioClient3 on any activation error, not only E_NOINTERFACE; narrow it or comment why.
4. A failed mix format repeats its error on the period line; print `unavailable (no mix format)`.
5. SPEC §3.1 says the PCM-in-container form applies when valid bits are "fewer"; code uses "differ". Align.
6. `crates/lanmixer/src/config.rs` `list_devices`: the client `Auto | Loopback` arm sets an unused value; restructure.
7. `RawFormat` and `Extensible` are now public for `EndpointInfo.format`; consider a listing-specific struct.

## Acceptance

To be written at Gate 1.
