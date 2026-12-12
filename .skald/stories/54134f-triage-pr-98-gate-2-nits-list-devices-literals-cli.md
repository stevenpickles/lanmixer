---
title: "Triage: PR #98 Gate 2 nits (list-devices literals, CLI test body, SPEC wording)"
status: "done"
rank: 470
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-06T20:48:51Z"
updated_at: "2026-12-12T23:11:41Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #98 (632685, 2026-12-06), re-checked at Gate 1 on 2026-12-12 against `dev` 644bb14. One worker does this in one PR with 47e5b3, e28dc3, a567ca and 9b69fc (branch `feature/triage-m2/windows-nits`). Original item 7 is closed (see the Gate 1 note). 36d3c4, 95f520 and e96666 did not touch the listing; every other item is still as filed.

What remains:

1. **Literal line breaks in string literals (original item 1).**
   * `crates/lanmixer-audio/src/wasapi_core.rs` `format_listing` (lines 571-614): every `format!` and `push_str` literal there ends with a real line break inside the quotes. Rewrite with `\n` escapes (or `writeln!` into the `String`, ignoring the infallible result with `let _ =`). The output must not change by one byte.
   * `crates/lanmixer/tests/config_cli.rs`: every string literal that spans lines through a real line break (the TOML texts ending at lines 197, 217, 235, 325, 353 and 439, and any other in the file), some with stray indentation before `[server]`, `[client]` or `output_backend` inside the TOML. Rewrite with `\n` escapes and `\` line continuations, as the file already does at lines 144 and 402. The TOML each test writes keeps the same keys and values; leading whitespace inside it goes.
   * Other files have the same pattern (`config.rs:2003`, `server/burst_memory.rs`, `lanmixer-dsp` tests). Out of scope; do not touch them.
2. **Listing body in the CLI test (original item 2).** `list_devices_lists_render_endpoints_on_windows` (`config_cli.rs:259-284`) asserts only the heading on exit 0. Also assert the body: after the heading, either the single line `  (none)`, or one or more groups of exactly four lines: a name line that starts with `* ` or two spaces and is not empty after it, a line starting with `    id: `, a line starting with `    mix format: `, and a line starting with `    engine period (frames): ` or `    device period: `. At most one group starts with `* `.
3. **IAudioClient3 fallback (original item 3).** `crates/lanmixer-audio/src/win_devices.rs` `describe` (line 60, `Err(_) => device_period_fallback(...)`) falls back to `IAudioClient` on any activation error, not only `E_NOINTERFACE`. Keep the behaviour (Gate 1 decision: a listing should show what it can, and if `IAudioClient` fails too its error is printed) and add a comment at that arm that says so, and that the `IAudioClient3` error is dropped when the fallback succeeds.
4. **One error on two lines (original item 4).** In `win_devices.rs` three places put the same error text into both `format` and `period` (lines 58, 78 and 82: `(Err(text(e)), Err(text(e)))`). The period line then repeats the mix format line's error. Add to `wasapi_core.rs` a public constant `NO_MIX_FORMAT: &str = "no mix format"` and use it for the period field in all three: the mix format line keeps the error, the period line reads `    engine period (frames): unavailable (no mix format)`. SPEC §3.1 (the "A failure on one endpoint" bullet, lines 328-329) gets: when the mix format is unavailable, the period line says `unavailable (no mix format)`.
5. **SPEC §3.1 "fewer" (original item 5).** `docs/SPEC.md:322` says the `<valid>-bit PCM in <bits>-bit` form applies "when the valid bits are fewer"; `mix_format_text` (`wasapi_core.rs:532`) uses `x.valid_bits != f.bits`. Change the SPEC to "when the valid bits differ from the container bits". No code change.
6. **Unused values in `list_devices` (original item 6).** `crates/lanmixer/src/config.rs` `list_devices` (lines 1332-1364) builds a `(key, value, heading)` tuple whose `key` and `value` are unused whenever `heading` is `Some` (the `Wasapi` arm and the client `Auto | Loopback` arm). Restructure so no arm sets a value nobody reads: for example a local enum with `NoDevice { key, value }`, `Render(heading)` and `Unsupported`, matched once. Output and exit codes unchanged.

No hardware beyond what CI and `cargo test` on A already run (the listing is read-only: nothing is initialized, SPEC §3.1). Do not change a default device or a device setting.

## Acceptance

- [x] `grep -nE '^"[,;)]*$' crates/lanmixer/tests/config_cli.rs` prints nothing, and the same grep over lines 560-620 of `crates/lanmixer-audio/src/wasapi_core.rs` (`format_listing`) finds nothing; the three existing `format_listing` unit tests in `wasapi_core.rs` (the full-text comparison at about line 2658, the failed-endpoint test, `empty_list_prints_none`) pass with their expected text unchanged
- [x] `list_devices_lists_render_endpoints_on_windows` checks the body as in item 2; run on A (`cargo test -p lanmixer --locked --test config_cli list_devices`), where it takes the exit 0 branch with at least one endpoint; the handoff quotes the listing's line count
- [x] New unit test in `wasapi_core.rs`, `a_missing_mix_format_is_not_repeated_on_the_period_line`: an `EndpointInfo` with `format: Err("X")` and `period: Err(NO_MIX_FORMAT.to_owned())` prints `    mix format: unavailable (X)` then `    engine period (frames): unavailable (no mix format)`; `grep -c "Err(text(e)), Err(text(e))" crates/lanmixer-audio/src/win_devices.rs` prints 0
- [x] `win_devices.rs` has the fallback comment of item 3; `docs/SPEC.md` §3.1 says "differ" (no "valid bits are fewer") and names `unavailable (no mix format)`
- [x] `list_devices` in `config.rs` has no tuple arm with an unread key or value; `list_devices_with_test_backends_uses_no_device`, `list_devices_prints_the_stub_off_windows` and `list_devices_still_validates_the_config_first` pass unchanged in what they assert
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo doc --workspace --no-deps --locked`, `cargo test --workspace --locked`; `ci-ok` green on the PR

## [fable] 2026-12-12 22:37 UTC · decision
Gate 1 (Fable, 2026-12-12, dev 644bb14): PASS, stays on 0.2.1, model:sonnet. Read-only listing code, one test, SPEC wording. No hardware beyond the by-name test run on A; no device is opened.

- Items 1 to 6 are all current; 36d3c4, 95f520 and e96666 changed nothing in `format_listing`, `win_devices.rs`, `list_devices` or the CLI tests.
- Item 1: scope is `format_listing` and the whole of `config_cli.rs` (the pattern is in tests beyond the list-devices ones there). The same pattern in `config.rs:2003`, `burst_memory.rs` and `lanmixer-dsp` tests is left alone. The repository is `eol=lf`, so no CRLF reaches the strings today; this is tidiness.
- Item 3: decided to keep the fallback on any activation error and comment it. Narrowing to `E_NOINTERFACE` could only make a listing show less, and cannot be tested without a driver that fails that way.
- Item 4: extended to all three places where one error fills both fields (the nit named the mix format failure; the `IAudioClient` activation failure repeats the same way). The constant makes it testable off Windows.
- Item 5: the SPEC follows the code ("differ"); valid bits above the container bits are not a valid format, so the two only differ in wording.
- Item 7 closed, not done: `RawFormat` and `Extensible` stay public for `EndpointInfo.format`. The crate is not published, a listing-specific struct would copy five fields, and `mix_format_text` would need both.

Size: small (about 2 hours).

## [sonnet-worker] 2026-12-12 23:00 UTC · handoff
Handoff (sonnet-worker), commit 5e23846.
Files: lanmixer-audio wasapi_core.rs (format_listing with \n escapes; NO_MIX_FORMAT; new test a_missing_mix_format_is_not_repeated_on_the_period_line), win_devices.rs (fallback comment; three Err(NO_MIX_FORMAT) uses; `grep -c "Err(text(e)), Err(text(e))"` = 0), lanmixer config.rs (list_devices matches a local enum Listing), tests/config_cli.rs (six multi-line literals rewritten; body check `check_listing_body`), docs/SPEC.md §3.1 ("differ"; `unavailable (no mix format)`).
Greps: `grep -nE '^"[,;)]*$'` prints nothing for config_cli.rs and wasapi_core.rs. The three format_listing tests pass with their text unchanged.
list_devices_lists_render_endpoints_on_windows on A: exit 0 branch for both examples, listing is 9 lines each (heading plus 2 endpoints, 4 lines each).
Results: fmt, clippy, doc, workspace tests green.
Unmet: nothing.

## [orchestrator] 2026-12-12 23:11 UTC · review
Gate 2 (Fable, PR #166): APPROVE, no blocking findings; mutants re-checked (set_elevate removed; reopen window count forced off); Linux CI ran the unix-only binary pins. CI green on 4c3a4a5. Non-blocking findings filed as fabce7 (release:0.2.1, mainly the reopen-log cap wording: windows start at a logged line, so up to 8 lines can come in a row across a boundary).
