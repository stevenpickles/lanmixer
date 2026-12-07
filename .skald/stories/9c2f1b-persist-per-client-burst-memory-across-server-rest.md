---
title: "Persist per-client burst memory across server restarts"
status: "done"
rank: 40
tags: ["epic:m2-windows", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "claude"
created_at: "2026-12-06T15:13:09Z"
updated_at: "2026-12-07T00:41:43Z"
---
## Background

Follow-up from c11f29 (human decision 2026-12-06): the per-client burst memory lives only in the server process, so a server restart forgets it and the first hold after a restart costs one dropout. Persist it to a small state file so it survives a restart: a fixed path under the server's data directory (never built from client names), a versioned format, atomic writes from the control thread, validation on load (bounded table, values <= 50 ms, unknown or corrupt file ignored with a warning).

## Requirements

Rewritten at Gate 1 (Fable, 2026-12-06) against `dev` at d390e75 (SPEC §5.6.5 with ac9c71's "Lifetime" text). One PR, no hardware. The table's behaviour while the server runs (64 entries, update, replacement, seed at admission) does not change; this story only adds load at startup and save while running.

### R1. Config key `server.state_dir` (`crates/lanmixer/src/config.rs`)

* New optional key `server.state_dir`, string, default `"default"`, 1-1024 chars, server role only (under `role = "client"` it is an error with the full key path, like the other server keys). An empty or over-long value is a validation error; nothing is clamped.
  * `"default"`: the per-user state directory below.
  * `"none"`: no state file is read or written (the v0.2.0 behaviour).
  * anything else: a directory path, used as given (a relative path is relative to the working directory, like `server.wav.path`). A directory really named `none` or `default` is written `./none`.
* The state file is always `<state_dir>/burst-memory.toml`. The file name is a constant. No part of any path comes from a client name or from the network.
* Default directory, a pure function over `LookupEnv` (add the fields it needs), tested per OS without touching the real environment:
  * Windows: `%LOCALAPPDATA%\lanmixer`
  * macOS: `~/Library/Application Support/lanmixer`
  * Linux and others: `$XDG_STATE_HOME/lanmixer` when that variable is an absolute path, else `~/.local/state/lanmixer`
  * If the needed variable is missing the result is "no directory": the server logs one warning and runs without a state file. It is never a startup error.
* `"default"` is resolved only on the CLI path (`config::execute` -> `run_cli`), which has the `LookupEnv`. The runtime takes the resolved file path as an explicit input (`Option<PathBuf>`). The library entry points `Server::start(&Config)` / `Server::bind*(&Config)` persist only when the config holds an explicit directory; with `"default"` or `"none"` they do not read or write any file. Say so in their rustdoc. This keeps every test out of the user's profile: no test may read or write the per-user default directory.
* `--validate-config` and `--list-devices` do not touch the state file.

### R2. File format (pure encode/decode in `server/burst_memory.rs`, no I/O there)

TOML, UTF-8, written with the `toml` crate's serializer (no hand-built strings, no new dependency), read with `serde` structs that use `deny_unknown_fields`:

```toml
version = 1

[[entry]]
name = "win-c"
burst_ns = 23500000
```

* `version` is required and must be 1.
* `entry` is optional (absent means an empty table), at most 64 items.
* `name` follows the client-name rule of SPEC §3.3 (reuse the existing validator; do not write a second one). Names are unique within the file.
* `burst_ns` is an integer in 0..=50_000_000.
* Entries are written least recently updated first. Loading keeps that order as the recency order, so replacement after a restart picks the same victim as before it.

### R3. Load at startup (untrusted input, PLAN §6 item 15)

Done once, before the control thread starts, on the thread that binds the server. The outcome is a typed value (for example `Loaded(n)`, `Missing`, `Ignored(reason)`) so tests do not have to read logs.

* Missing file: empty table, logged at `info`/`debug`, no warning.
* The path must be a regular file (`metadata().is_file()`), checked before opening, so a directory or a FIFO is not opened. Otherwise: ignored.
* Size limit: read through `Read::take(BURST_STATE_MAX_BYTES + 1)` with `BURST_STATE_MAX_BYTES = 16 * 1024`; more bytes than the limit means the file is ignored. The limit is enforced on the bytes read, not on the metadata length. (A full table of 32-character names encodes to about 5 KiB.)
* Any I/O error, invalid UTF-8, TOML error, unknown key, wrong or missing `version`, more than 64 entries, a name that fails the client-name rule, a duplicate name, or a `burst_ns` outside 0..=50_000_000 (or not an integer): **the whole file is ignored**. Values are rejected, never clamped, and there is no partial load.
* An ignored file means: one `warn!` naming the path and the reason, an empty table, and the server starts normally. A bad state file is never a startup error or a nonzero exit code. The file is left in place and is replaced by the next save.
* No `unwrap()`, `expect()`, indexing that can panic, or allocation sized from the input beyond the 16 KiB read, anywhere on this path.
* A successful load logs the path and the entry count at `info`.

### R4. Save while running (control thread only)

* Only the control thread writes: from the 1 Hz summary (`runtime/control.rs` `summary`, after `note_telemetry`) and once in `stop_sequence` after `SessionManager::shutdown()` has ended the sessions (their end-of-session updates must be in the file). Nothing is added to the network or render thread, and the 5 ms tick path does no file I/O (SPEC §5.1, PLAN §6 item 11).
* A save happens when the table's encoding differs from the last one saved (after a successful load: from the loaded table's encoding), and not more often than once per `BURST_STATE_SAVE_PERIOD = 10 s`; the save at shutdown ignores the period. With no file found at startup and an empty table, nothing is created. The decision ("is a save due?") is a small pure function or struct with the time passed in, so it is tested without sleeping.
* Atomic replace: write the whole encoding to `burst-memory.toml.tmp` in the same directory (create + truncate), flush, close, then `std::fs::rename` over `burst-memory.toml`. No `fsync`: the file is advisory, a torn or empty file after a power loss is caught by R3, and the control thread is not held up by a disk flush.
* The directory is created (`create_dir_all`) at the first save if it is missing. On Unix, directories this code creates get mode 0700 and the file mode 0600 (`std::os::unix` extension traits, no `unsafe`). On Windows the file inherits the directory's ACL (`%LOCALAPPDATA%` is per-user); no ACL code.
* A failed save (directory cannot be created, write or rename fails) logs one `warn!` when saving starts to fail (not once per attempt), is retried at the next period, and never stops the server or changes its exit code.
* A server killed without a clean stop loses at most the last 10 s of updates. Two server processes that share a state directory overwrite each other's file (last writer wins; the file stays well formed). Both are accepted and go into SPEC.

### R5. Wiring (`server/session.rs`, `server/runtime.rs`, `runtime/control.rs`)

* `SessionManager` is built with the loaded table (a constructor argument or a `with_burst_memory` builder); admission seeding (`self.bursts.lookup` in the admit path) and `remember` are unchanged.
* The control thread owns the saver; `burst_memory()` (or a small accessor) gives it the table to encode.

### R6. SPEC and docs (same PR)

Keep the edits to these places. PR #102 (fc1f21) edits §4, §5.6.4, §6.2 and other rows of Appendix B.1; do not touch those.

* §1.3, burst memory bullet: replace "never written to disk" with the state file: a fixed file name under `server.state_dir`, never built from a name; the file is untrusted input at startup (size limit, whole-file rejection, never fatal); a peer still changes only table entries, so through the file it can cause at most 64 names of at most 32 characters and values of at most 50 ms to be stored.
* §2 workspace tree: any new source file.
* §3.1: a short "State directory" paragraph (the default directory per OS, the file name, `"none"`). §3.3: the `server.state_dir` row. §3.4: a commented `# state_dir = "default"` line in the server example.
* §5.6.5: the intro ("in the server process only") and the **Lifetime** bullet now say the table is saved and restored (keep ac9c71's text about seeds and the 600 s window; "a server restart clears it" becomes "deleting the state file, or `state_dir = "none"`, clears it"); a new **State file** bullet with the format, limits, load rules, save rules, the 10 s loss bound and the shared-directory note; one sentence in **Real-time rules** (file I/O only on the control thread and before it starts) and in **Trust**.
* Appendix B.1, the "Burst memory" row only: "no state file" becomes the state file with its provisional values (16 KiB, 10 s) and story `9c2f1b`.
* Module docs of `burst_memory.rs` ("No time expiry and no state file") and `session.rs` where they say the memory lasts only as long as the process.
* A `## Changelog` section in this story (one or two sentences for users).

### Out of scope

Time expiry of entries, a CLI command to clear the file, persisting anything else (strip state, targets), file locking between processes, Windows ACL changes.

## Acceptance

Unit tests, `crates/lanmixer/src/server/burst_memory.rs` (and the store module, if separate):

- [x] `state_round_trips_and_keeps_recency_order`: a table of several names encodes and decodes to the same names and values; after the round trip a 65th name on a full table replaces the same entry it would have replaced before.
- [x] `state_decode_rejects_the_whole_file`: a table of cases, each returning an error and no entries: invalid TOML, empty input, missing `version`, `version = 2`, an unknown top-level key, an unknown entry key, 65 entries, names `""`, 33 characters, `../x`, `a b` and a non-ASCII name, a duplicate name, `burst_ns` of 50_000_001, -1, 1.5 and `"1"`.
- [x] `state_decode_never_panics_on_mutated_input`: at least 10 000 deterministic mutations (fixed-seed PRNG: byte flips, truncations, insertions) of a valid full file; each call returns `Ok` or `Err`, and every `Ok` holds at most 64 unique names that pass the client-name rule with values <= 50 ms.
- [x] `a_full_table_fits_the_size_limit`: 64 entries with 32-character names and 50 ms encode to no more than `BURST_STATE_MAX_BYTES`.
- [x] `load_of_a_missing_file_is_empty_and_not_a_warning`: outcome `Missing`.
- [x] `load_ignores_an_oversized_file`: a syntactically valid file of `BURST_STATE_MAX_BYTES + 1` bytes and a 1 MiB file both give `Ignored`, empty table.
- [x] `load_ignores_a_directory_and_non_utf8`: a directory at the file path and a file of invalid UTF-8 both give `Ignored`.
- [x] `save_replaces_atomically_and_leaves_no_temp_file`: save over an existing file; the result decodes to the new table and `burst-memory.toml.tmp` does not exist; a missing directory is created.
- [x] `a_failed_save_is_reported_and_not_fatal`: a state directory whose parent is a regular file gives an error value, no panic; a later save to a good directory works.
- [x] `saves_are_rate_limited_and_only_when_changed`: with the time injected, no save for an unchanged table, one save for a changed one, none again before 10 s, and the shutdown save ignores the period; no file is created for an empty table when none existed.
- [x] `#[cfg(unix)] the_state_file_is_0600_and_a_created_directory_0700` (runs on the ubuntu CI job).

Config tests, `crates/lanmixer/src/config.rs`:

- [x] `state_dir_key`: absent means default; `"none"`, `"default"` and a path parse; `""` and a 1025-character value are errors naming `server.state_dir`; the key under `role = "client"` is an error naming it.
- [x] `default_state_dir_per_os`: Windows uses `LOCALAPPDATA`; macOS `~/Library/Application Support/lanmixer`; Linux uses an absolute `XDG_STATE_HOME`, ignores a relative one, falls back to `~/.local/state/lanmixer`; missing variables give no directory.
- [x] `tests/config_examples.rs` still passes with the §3.4 example carrying the commented `state_dir` line.

Session and runtime tests:

- [x] `session_tests.rs` `a_loaded_burst_memory_seeds_admission`: a manager built with a table holding `win-c` = 23.5 ms stores seed 23_500_000 with the hint for a `win-c` hello and 0 for another name.
- [x] `tests/server_runtime.rs` `burst_memory_survives_a_server_restart`: server 1 (WAV backend, `state_dir` = a fresh temp directory) runs a session that raises `burst_ms` to >= 30 ms (as `burst_memory_seeds_the_next_session_with_the_same_name` does) and is shut down; the file exists and decodes; server 2 with the same directory gives a session of the same name a first Streaming `burst_ms` at least as large, and a session with another name a smaller one.
- [x] `tests/server_runtime.rs` `a_corrupt_state_file_is_ignored_and_replaced`: with garbage (and, as a second case, a 1 MiB file) at the path the server starts, a session of a name gets no seed, and after shutdown the file decodes.
- [x] `tests/server_runtime.rs` `no_state_file_without_an_explicit_state_dir`: `Server::start` with `"none"` and with `"default"` ends a session, shuts down, and has loaded no entries; with `"none"` no `burst-memory.toml` exists in the test's directory. Every existing test config is `"none"` or a temp directory.
- [x] The existing shutdown-bound tests (`shutdown_is_bounded_and_finalizes_the_wav_when_no_wake_arrives` and the `server_runtime` shutdown tests) pass unchanged with a state directory configured in at least one of them.

Review items:

- [x] `grep` shows file I/O for the state file only in the load path (before the control thread starts) and in `summary` / `stop_sequence` on the control thread; no change under the network or render thread code.
- [x] No `unwrap`/`expect` on the load path outside tests; no path is built from a client name.
- [x] SPEC §1.3, §2, §3.1, §3.3, §3.4, §5.6.5 and the Appendix B.1 burst-memory row are updated as in R6, and nothing in §4, §5.6.4 or §6.2 is touched.
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass on machine A; CI is green on Windows and Ubuntu.
- [x] Smoke on machine A, run by an agent, no audio hardware (WAV backend server and a `capture_mode = "mock"` client on 127.0.0.1, `state_dir` left at its default): after at least 15 s `%LOCALAPPDATA%\lanmixer\burst-memory.toml` exists and holds the client's name; the server process is then killed (no clean stop) and started again, and its startup log reports one entry loaded from that path. The command lines and the log lines go into a story note. This creates that file in the user's profile on A; the agent deletes it afterwards if it did not exist before.

## Changelog

The server now saves the hold size it has learned for each client to `burst-memory.toml` in a per-user state directory, so after a server restart a reconnecting client still starts covered. The new `server.state_dir` key moves the file or, with `"none"`, turns it off.

## [fable] 2026-12-07 00:11 UTC · decision
Gate 1 verdict (Fable, 2026-12-06): APPROVED with the requirements and acceptance rewritten in the story body. Not split: config key, codec, load/save, wiring, SPEC and tests fit one PR and need no hardware. Checked against dev at d390e75 (SPEC §1.3, §3, §5.6.5 with ac9c71's Lifetime text; `burst_memory.rs`, `session.rs`, `runtime/control.rs`, `config.rs`). No question for the human.

Decisions:

D1. Location. SPEC and PLAN define no data directory; the only convention is the config lookup of §3.1 (`%APPDATA%\lanmixer`, `~/Library/Application Support/lanmixer`, `$XDG_CONFIG_HOME/lanmixer`). State is not config, so the default is the per-user state directory of each OS: `%LOCALAPPDATA%\lanmixer`, `~/Library/Application Support/lanmixer`, `$XDG_STATE_HOME/lanmixer` (else `~/.local/state/lanmixer`). File name fixed: `burst-memory.toml`. A new key `server.state_dir` (`"default"`, `"none"` or a directory) follows the `"default"`/`"auto"` keyword convention of §3.3; `"none"` gives the v0.2.0 behaviour and tests a private directory.

D2. `"default"` is resolved only on the CLI path, and the runtime takes the file path as an explicit input. `Server::start(&Config)` persists only for an explicit directory. Reason: the integration tests build `Config` values and start many servers in one process; resolving the default inside the runtime would make them read and write the user's real state file.

D3. Format: TOML through the `toml` crate and serde with `deny_unknown_fields`, `version = 1`, `[[entry]]` with `name` and `burst_ns`. No new dependency (the `lanmixer` crate has `toml`, not `serde_json`), same parser and rejection style as the config, readable by hand. Entries are in recency order so replacement behaves the same after a restart.

D4. Untrusted input (PLAN §6 item 15). Regular-file check before opening; read capped at 16 KiB + 1 through `Read::take` (the limit is on bytes read, not metadata); any defect (I/O error, UTF-8, TOML, unknown key, version, > 64 entries, a name failing the client-name rule, duplicate name, value > 50 ms) rejects the whole file: values are rejected, never clamped (§3.2), no partial load. A rejected or oversized file gives one warning and an empty table; it is never a startup error and is replaced by the next save. No unwrap/expect on the path; a deterministic mutation test (>= 10 000 inputs) checks it does not panic. Names in the file are only compared as strings, as before; no path is built from one.

D5. Writes: control thread only, in the 1 Hz summary and at the end of the stop sequence; when the encoding changed, at most once per 10 s; temp file in the same directory then rename; no fsync (advisory data; a torn file is caught by D4; no disk flush on the control thread). A kill loses at most 10 s of updates. A failed save warns once and is retried; never fatal. RT threads are untouched.

D6. Permissions: Unix 0600 file and 0700 for directories the code creates; Windows relies on the per-user ACL of `%LOCALAPPDATA%` (no ACL code, no `unsafe`). Two servers sharing a directory: last writer wins, documented, no locking.

D7. Trust statement: the file adds no new power to a LAN peer (it still changes only table entries: at most 64 names of <= 32 characters, values <= 50 ms); a local user who can write the file can do at most what such a peer can. SPEC §1.3 and §5.6.5 are updated to say so.

D8. SPEC edits are limited to §1.3, §2, §3.1, §3.3, §3.4, §5.6.5 and the burst-memory row of Appendix B.1. PR #102 (fc1f21) edits other B.1 rows, so a textual conflict in B.1 is possible only if it also touches that row.

D9. Hardware: none needed. The last acceptance item is an agent-run smoke on machine A with the WAV backend and a mock client; it creates `%LOCALAPPDATA%\lanmixer\burst-memory.toml` in the user's profile (deleted afterwards if it did not exist before).

D10. Tag `model:opus` kept: the work is well specified but touches untrusted-input parsing and the control thread's stop sequence.

## [opus-worker] 2026-12-07 00:33 UTC · handoff
Acceptance 24 smoke on machine A (agent-run, no audio hardware), 2026-12-07 00:29 UTC, binary target\debug\lanmixer.exe of b305fc2 copied into the smoke directory.

Orchestrator change applied: the human's real profile was not touched. `server.state_dir` was left at its default, but the server process alone ran with `LOCALAPPDATA` set to a fresh directory `<scratchpad>\smoke-9c2f1b\localappdata`, so the CLI's default resolution (`%LOCALAPPDATA%\lanmixer\burst-memory.toml`) was exercised there. The real `%LOCALAPPDATA%\lanmixer` (C:\Users\Steven\AppData\Local\lanmixer) did not exist before the smoke and does not exist after it.

Configs (in the smoke directory):
* server.toml: role server, bind_ip 127.0.0.1, control_port 56211, audio_port 56210, mdns_enabled false, dscp_ef false, output_backend "wav", [server.wav] path = '<smoke>\out.wav'; no state_dir key.
* client.toml: role client, server_addr 127.0.0.1:56211, dscp_ef false, name "smoke-9c2f1b", capture_mode "mock".

Commands (PowerShell):
```
$env:LOCALAPPDATA = "$S\localappdata"     # this shell only, for the server
Start-Process "$S\lanmixer.exe" -ArgumentList '--config',"$S\server.toml" -RedirectStandardError "$S\server1.log" ...
Remove-Item Env:LOCALAPPDATA
Start-Process "$S\lanmixer.exe" -ArgumentList '--config',"$S\client.toml" -RedirectStandardError "$S\client.log" ...
# 20 s later (> 15 s):
Get-Content "$S\localappdata\lanmixer\burst-memory.toml"
Stop-Process -Id <server 1> -Force        # killed, no clean stop
$env:LOCALAPPDATA = "$S\localappdata"
Start-Process "$S\lanmixer.exe" -ArgumentList '--config',"$S\server.toml" -RedirectStandardError "$S\server2.log" ...
# then server 2 and the client were killed
```

Server 1 log:
```
2026-12-07T00:29:25.379807Z  INFO lanmixer::server::burst_state: no burst memory state file; starting empty path=C:\Users\Steven\AppData\Local\Temp\claude\9101e44ae487e235\59252222-3920-4241-ab8c-01b44b5ad8f5\scratchpad\smoke-9c2f1b\localappdata\lanmixer\burst-memory.toml
2026-12-07T00:29:25.380850Z  INFO lanmixer::server::runtime: server listening control=127.0.0.1:56211 audio=127.0.0.1:56210 fs_out=48000 net_priority=ok dscp_ef=off
2026-12-07T00:29:26.861948Z  INFO lanmixer::server::session: session admitted conn=0 client_id=0 generation=1 client=smoke-9c2f1b
2026-12-07T00:29:27.385482Z  INFO lanmixer::telemetry: ... clients=1 | client=0 gen=1 slot=active state=streaming ... burst_ms=10.41 ...
```

The file at 00:29:52 (26 s after the server started), and again just after the kill at 00:29:58:
```
version = 1

[[entry]]
name = "smoke-9c2f1b"
burst_ns = 11457900
```
(At 00:29:52 it held burst_ns = 11306200; a later 10 s save wrote 11457900.)

Server 2 log (after the kill, same environment):
```
2026-12-07T00:29:58.333343Z  INFO lanmixer::server::burst_state: burst memory loaded path=C:\Users\Steven\AppData\Local\Temp\claude\9101e44ae487e235\59252222-3920-4241-ab8c-01b44b5ad8f5\scratchpad\smoke-9c2f1b\localappdata\lanmixer\burst-memory.toml entries=1
2026-12-07T00:29:58.335534Z  INFO lanmixer::server::runtime: server listening control=127.0.0.1:56211 audio=127.0.0.1:56210 fs_out=48000 net_priority=ok dscp_ef=off
2026-12-07T00:29:58.732479Z  INFO lanmixer::server::session: session admitted conn=0 client_id=0 generation=1 client=smoke-9c2f1b
2026-12-07T00:29:59.338610Z  INFO lanmixer::telemetry: ... state=streaming fill_ms=27.36 target_ms=27.44 ... burst_ms=11.46 ...
```
The reconnected client's first reading shows burst_ms 11.46, the restored seed.

## [opus-worker] 2026-12-07 00:33 UTC · handoff
Handoff (Opus worker). Branch feature/9c2f1b/burst-state-file; origin/dev (a7b1abe, PR #100) merged in cleanly. PR #102 had not merged at hand-off, so the B.1 conflict it may cause has not come up yet.

Files changed:
* `crates/lanmixer/src/config.rs`: `server.state_dir` (`StateDir::{Default, None, Path}`, 1-1024 chars, default `"default"`), `STATE_FILE_NAME`, `StateDir::explicit_file`, `LookupEnv.localappdata` / `.xdg_state_home`, pure `default_state_dir(&LookupEnv)`. `execute` passes `env` to `run_cli`.
* `crates/lanmixer/src/server/burst_memory.rs`: pure `encode_state` / `decode_state` (serde with `deny_unknown_fields`, `toml::to_string`, whole-file rejection, `is_valid_client_name` from lanmixer-protocol reused, recency order kept).
* `crates/lanmixer/src/server/burst_state.rs` (new): `load` (regular-file check before and after open, `Read::take(16 KiB + 1)`, typed `LoadOutcome::{Disabled, Missing, Loaded(n), Ignored(reason)}`), `save` (tmp + rename, no fsync, `DirBuilder` 0700 and file 0600 on Unix), pure `SaveSchedule` (time injected), `Saver` (warns once while failing).
* `server/runtime.rs`: load in `bind_impl` before the control thread starts. New `Server::bind_with_state_file`. `bind` / `bind_with_stop` / `start` use only an explicit directory (rustdoc says so). `ServerHandle::burst_load()`. `run_cli(config, env, err)` resolves `"default"` and warns once if it cannot.
* `server/runtime/control.rs`: `Saver` owned by `Control`, called at the end of `summary` and at the end of `stop_sequence` (after `shutdown()` and the release wait). The tick does no file I/O.
* `server/session.rs`: `SessionManager::with_burst_memory`. Module docs updated.
* SPEC §1.3, §2 (tree), §3.1 ("State directory"), §3.3 row, §3.4 example (and `config/server.example.toml`), §5.6.5 (intro, Lifetime, new State file bullet, Real-time rules, Trust), and the Appendix B.1 burst-memory row only.
* Tests: `tests/server_runtime.rs`, `tests/config_cli.rs`, `tests/skeleton.rs`, `tests/render_host.rs`, `session_tests.rs`, and the runtime.rs unit test.

Tests added (acceptance numbers):
* 1-4: `state_round_trips_and_keeps_recency_order`, `state_decode_rejects_the_whole_file` (20 cases), `state_decode_never_panics_on_mutated_input` (10 000 mutations with a fixed seed: 1027 decoded, 8973 rejected, all invariants held), `a_full_table_fits_the_size_limit` (4684 bytes <= 16384).
* 5-11: in `burst_state.rs`. Item 11 is left unticked: it is `#[cfg(unix)]` and runs only on the ubuntu CI job, so it was not run on A.
* 12-13: `state_dir_key`, `default_state_dir_per_os`.
* 15: `a_loaded_burst_memory_seeds_admission` (a new `harness_loaded` helper).
* 16-18: `burst_memory_survives_a_server_restart` (server 1 raised held-c to 38.0 ms; file `held-c = 38000000`; server 2 Loaded(1), first Streaming 38.0 ms; other-d 2.79 ms), `a_corrupt_state_file_is_ignored_and_replaced` (garbage case and 1 MiB valid-TOML case, each Ignored; held-a first reading 2.8-2.9 ms against a listed 50 ms; the file decodes after shutdown), `no_state_file_without_an_explicit_state_dir`. Every in-process test config is `StateDir::None` or a temp directory. The existing burst test was refactored into the helpers `raise_burst`, `first_reading` and `others_are_not_seeded`, with the same assertions.
* 19: `shutdown_is_bounded_and_finalizes_the_wav_when_no_wake_arrives` now has a state directory. The restart and corrupt-file tests stop through `stop()` (1 s bound) with a directory configured.

Incident, fixed in b305fc2: my first full `cargo test --workspace` run wrote the real `%LOCALAPPDATA%\lanmixer\burst-memory.toml` (client "smoke", 58 bytes, created 2026-12-06 19:24:05 local). It came from the binary test `skeleton.rs binaries_reach_a_streaming_summary`, whose server config left `state_dir` at `"default"` on the CLI path; `config_cli.rs server_runs_until_ctrl_c` would also have read that directory. The directory did not exist before that run (its creation time is the file's), so I deleted it. The fix: the config_cli tests now run the binary with every per-user directory moved under the test directory (`LOCALAPPDATA`, `XDG_STATE_HOME`, `HOME`, `USERPROFILE`, `APPDATA`, `XDG_CONFIG_HOME`). `server_runs_until_ctrl_c` asserts that the CLI's default state file resolves there, which also tests the CLI resolution end to end. The skeleton server config sets `state_dir = "none"` and its spawn also redirects `LOCALAPPDATA` and `XDG_STATE_HOME`. After the fix, a full workspace run leaves the real directory absent.

Results on A (Windows): `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps` and `cargo test --workspace` all pass after the merge of origin/dev (41 test binaries, all ok: lanmixer lib 158 passed / 1 ignored, server_runtime 18, config_cli 18, skeleton 5 + 3 ignored); the real %LOCALAPPDATA%\lanmixer is still absent after that run. CI (item 23, Windows and Ubuntu) has not run yet: the orchestrator pushes.

Item 20 (grep): the state file is read only in `burst_state::load` (called from `bind_impl` before the control thread spawns) and written only through `Saver::tick` (`Control::summary` and `Control::stop_sequence`). `runtime/net.rs` and `render_host.rs` are unchanged.

Item 21: no `unwrap`/`expect`/panicking index in the non-test parts of `burst_state.rs` and `burst_memory.rs`. The path is `<state_dir>/burst-memory.toml`, a constant name.

Item 24: see the smoke note. Run with `LOCALAPPDATA` redirected for the server process only, per the orchestrator's change. The real `%LOCALAPPDATA%\lanmixer` was absent before and after the smoke.

Choices the reviewer may question:
* The rate limit counts from the last save attempt (success or failure). The first change after startup is saved at the next summary.
* After an ignored file, a server whose table stays empty does not overwrite the bad file. It is replaced at the first save of a non-empty table (R4: nothing is created for an empty table).
* `burst_ns` and `version` are read as `i64` and range-checked, so `-1` and `50_000_001` are value errors, and `1.5` and `"1"` are type errors.

Unticked: item 11 (Unix-only test, written but not run on A; check the ubuntu CI job) and item 23 (CI on Windows and Ubuntu, after the push). Everything else is ticked.

## [fable] 2026-12-07 00:41 UTC · decision
Gate 2 (fresh Fable, PR #103 head 38b4117, 2026-12-07): APPROVE, no blocking findings. CI green on all jobs; the ubuntu job ran `the_state_file_is_0600_and_a_created_directory_0700` (items 11 and 23 ticked by the orchestrator on that evidence). Checked: regular-file check before and after open, size cap on bytes read (`take(MAX+1)`), whole-file rejection with no unwrap/expect/indexing, no path built from a client name, toml 1.2.3 returns a recursion-limit error on 16 KiB of nesting (probed separately), rename over an existing target works on Windows, load only before the control thread and saves only in `summary`/`stop_sequence`, net and render threads untouched, no test resolves `"default"` against the real environment (all test configs are `none` or temp; CLI spawns redirect every per-user variable), SPEC hunks only in the listed sections. Non-blocking findings filed as a triage story: tmp-file symlink followed on open/chmod (security hardening), FIFO check-to-open race on Unix, shutdown depending on the filesystem, raw parser text in the warning, no deep-nesting test, skeleton spawn not redirecting HOME/USERPROFILE, and the "replaced by the next save" wording. Claim commit efc59f0 lacks a parsed `Skald-Story` trailer (orchestrator template, fixed from 630c8fc on).
