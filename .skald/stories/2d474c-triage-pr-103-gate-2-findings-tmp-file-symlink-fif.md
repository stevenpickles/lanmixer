---
title: "Triage: PR #103 Gate 2 findings (tmp-file symlink, FIFO race, shutdown on slow disk, warning text)"
status: "review"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1", "security", "triage"]
blocked_by: []
assignee: "claude"
created_at: "2026-12-07T00:41:36Z"
updated_at: "2026-12-07T01:18:19Z"
---
## Requirements

Non-blocking findings from the PR #103 (9c2f1b, burst-memory state file) Gate 2, 2026-12-07, tightened at Gate 1 (Fable, 2026-12-06; decisions in the note). Items 1, 2 and 4 are security hardening (PLAN §6 item 15): the state directory may be writable by someone other than the server user (a configured `server.state_dir`; the default is per-user). Line numbers are those of `dev` at d390e75.

All code is in `crates/lanmixer/src/server/` unless a path is given. Update the module docs of `burst_state.rs` with every change.

1. **Temporary file: never follow a link** (`burst_state.rs` `open_tmp`, 160-181, called from `save`, 128-144). Today both variants open `burst-memory.toml.tmp` with create + truncate, which follows a symlink (and writes through a hard link); on Unix `set_permissions` (line 170) then chmods the link's target. Change:
   * `save` first removes the temporary path with `std::fs::remove_file` (`NotFound` is not an error; any other removal error is not returned either: the open below reports the state).
   * `open_tmp` opens with `write(true).create_new(true)` on every OS (Unix: `O_CREAT|O_EXCL`, plus `.mode(0o600)`; Windows: `CREATE_NEW`). Remove the `create(true).truncate(true)` and the Unix `set_permissions` call (a new file gets its mode from the open).
   * If the path still exists at the open (a directory, a Windows junction or directory link that `remove_file` cannot delete, a read-only file on Windows, or a link put back between the removal and the open), the save fails with `AlreadyExists` through the existing path: one warning when saving starts to fail, a retry every 10 s, never fatal. Do not remove directories and do not retry in a loop.
   * `rename(tmp, path)` stays: it replaces a link at the final path itself and never writes through it.
   * Windows: `remove_file` deletes a file symlink itself (not its target), and `CREATE_NEW` fails on any existing name, including a reparse point, so no target is opened. No Windows-only code is needed; say this in the module docs.
2. **Load: never block on a FIFO** (`read_state`, 81-119). Decision: fix it. If the path becomes a FIFO between `metadata()` (83) and `File::open` (91), the open blocks forever and the server never starts. On Unix open the file with `OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK)`; the check on the opened handle (96-100) then rejects a FIFO, socket or device as "not a regular file". `O_NONBLOCK` has no effect on a regular file, so the read is unchanged. Put the open and the handle check in one private function (for example `open_regular(path) -> Result<File, String>`), so the test can call it on a FIFO without the `metadata()` pre-check. A missing file must still give `LoadOutcome::Missing`. Symlinks at the state file path stay allowed on load (a user may link the file).
   * `libc` becomes a direct dependency: `libc = "0.2"` in `[workspace.dependencies]` and `[target.'cfg(unix)'.dependencies] libc = { workspace = true }` in `crates/lanmixer/Cargo.toml`. It is already in `Cargo.lock` (0.2.191), so `cargo deny check` sees no new crate. Only the constant is used: no `unsafe`.
   * Windows: nothing changes. A FIFO cannot exist in a directory there; a link to a pipe or device is not checked beyond the regular-file test. Record this in SPEC as accepted.
3. **Shutdown save on a hung file system: document, do not bound.** Decision: no code change. The saves run on the control thread (`runtime/control.rs` 224-239 and 262), which `Server::join_workers` joins without a limit (`runtime.rs` 1014-1018) before the device is stopped. State the consequence in SPEC (below).
4. **Ignored-file warning: no source text, bounded, escaped.** The reason of `LoadOutcome::Ignored` is logged (`burst_state.rs` 73-75) and today carries the `toml` error's `Display` (`burst_memory.rs` `decode_state`, about 197: `format!("invalid state file: {e}")`), which quotes the source line (up to 16 KiB, any characters). Change:
   * `decode_state` uses `e.message()` (`toml::de::Error::message`), which has no source excerpt.
   * In `burst_state.rs`, every `Ignored` reason goes through one function (in the `ignored` closure of `read_state`): escape with `str::escape_default` (so the result is printable ASCII), then cut to at most `BURST_STATE_REASON_MAX` = 200 bytes in total, the last three being `...` when it was cut. `LoadOutcome::Ignored` holds the result; the log line keeps `reason = %reason`.
5. **Deep nesting test.** In `burst_memory.rs` `state_decode_rejects_the_whole_file` (379) add the cases `"version = 1\nx = "` followed by 8000 `[`, and `"version = 1\n"` followed by a dotted key of 4000 `a.` segments and `a = 1`. Both must return `Err` without a stack overflow (the `toml` 1.2 parser's recursion limit; the `unbounded` feature must stay off).
6. **Skeleton spawn environment** (`crates/lanmixer/tests/skeleton.rs` `Children::spawn`, 1399-1407): also set `HOME` and `USERPROFILE` to a directory under `dir` (as `tests/config_cli.rs` 29-33 does), so the macOS default (`~/Library/Application Support`) and the Linux fallback (`~/.local/state`) cannot reach the real home.
7. **SPEC** (`docs/SPEC.md`):
   * §5.6.5 "State file", *Load* (2833-2844): replace "is left in place and is replaced by the next save" with wording that holds: the ignored file is left in place; the next successful save replaces it; a save happens only once the table is not empty, and it fails (with the save warning) while the path is not replaceable, for example a directory. Add: on Unix the file is opened without blocking, so a FIFO or device at the path is ignored as not a regular file; the Windows note of item 2. Add: the warning's reason is at most 200 characters, escaped to printable ASCII, and does not include the file's source line.
   * §5.6.5 *Save* (2845-2858): the temporary file is removed and then created exclusively (`create_new`), so a symbolic or hard link at that name is never written through or chmod-ed; if the name cannot be created the save fails as any other.
   * §5.6.5 (new bullet after the "killed without a clean stop" one) and §3.1 "State directory" (344-356, one sentence pointing to it): `state_dir` should be on a local disk. Saves run on the control thread and the stop waits for the last one without a limit; on a file system that hangs, a save stalls the control thread (no control traffic, so connected clients time out), and the stop, the device stop and the WAV finalize wait behind it. Accepted.
   * §9 (3810): add `libc` (Unix only, the `O_NONBLOCK` constant).

## Acceptance

- [x] `open_tmp` uses `create_new(true)` on every OS and `save` removes the temporary file first; no `truncate(true)` and no `set_permissions` remain in `burst_state.rs` (`grep -n "truncate(true)\|set_permissions" crates/lanmixer/src/server/burst_state.rs` prints nothing outside tests).
- [ ] Unix test `save_never_writes_through_a_link_at_the_tmp_path` (`#[cfg(unix)]`, in `burst_state.rs`): with a symlink at the tmp path to a 0644 file holding known bytes, `save` succeeds, the target's bytes and mode are unchanged, the state file is a regular 0600 file with the new text, and no tmp name is left; the same with a hard link to that file; with a dangling symlink the link's target is not created.
- [x] Test `open_tmp_is_exclusive` (all OSes): `open_tmp` on an existing regular file returns `ErrorKind::AlreadyExists` and leaves its bytes; on Unix also on a symlink (target unchanged). Test `a_leftover_tmp_file_is_replaced` (all OSes): a stale tmp file with other content does not stop `save`, and the state file holds only the new text.
- [x] Test `a_directory_at_the_tmp_path_fails_the_save_without_harm` (all OSes): `save` returns `Err`, the directory and a file inside it are untouched, and `Saver::tick` reports the failure without a panic.
- [ ] Unix test `load_does_not_block_on_a_fifo` (`#[cfg(unix)]`): a FIFO made with the `mkfifo` command at the state path; the function that opens and checks the file (called directly, without the `metadata()` pre-check) and `load` both return "not a regular file" within 5 s (run on a helper thread with `recv_timeout`), with no writer on the FIFO.
- [x] Test `the_ignored_reason_is_bounded_and_escaped` (`burst_state.rs`): for (a) a 9000-character unknown key, (b) a quoted key holding `\u001b[31m` and a newline escape, (c) an 8000-character garbage line with control characters, `load` gives `Ignored(r)` with `r.len() <= 200`, every byte of `r` in `0x20..=0x7e`, and `r` without a run of 100 characters of the source line.
- [x] `state_decode_rejects_the_whole_file` has the two deep-nesting cases (8000 `[`, 4000 dotted segments) and passes.
- [x] `Children::spawn` in `tests/skeleton.rs` sets `HOME` and `USERPROFILE` under the test directory.
- [x] SPEC §5.6.5 Load and Save, the local-disk bullet, §3.1 and §9 are updated as in requirement 7; `burst_state.rs` module docs match.
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `cargo deny check` pass on A (Windows); CI is green on Windows and Ubuntu, and the Ubuntu `check` log shows the three `cfg(unix)` tests above ran and passed.

## [fable] 2026-12-07 01:04 UTC · decision
Gate 1 (Fable): PASS, no split. Requirements and acceptance rewritten against dev at d390e75; model:opus kept (security-sensitive file handling). All work runs on A and CI; nothing needs C or a human.

Decisions:
D1. Item 1 (tmp file): remove, then `create_new` on every OS; drop the Unix `set_permissions` (a new file takes its mode from the open). A name that cannot be removed (directory, Windows junction, read-only file) or that reappears makes the save fail with `AlreadyExists` through the existing warn-once path; no directory removal and no retry loop. Hard links are covered by the same change. Windows needs no extra code: `remove_file` deletes a file symlink itself and `CREATE_NEW` fails on any existing name, reparse points included; a Windows symlink test is not required (creating one needs a privilege the CI user may lack).
D2. Item 2 (FIFO race): fix, not accept. `O_NONBLOCK` on the Unix open is one flag, the existing handle check then rejects the FIFO, and a server that never starts is worse than the cost. `libc` becomes a direct Unix-only dependency for the constant (already in Cargo.lock, no `unsafe`). Symlinks at the state file stay allowed on load. Windows: no FIFO in a directory; a link to a pipe or device is not checked beyond the regular-file test, recorded in SPEC as accepted.
D3. Item 3 (shutdown on a hung disk): document only. Bounding the control join would fix half of it (the 1 Hz save would still stall the control thread while running), would leave a thread behind that owns the session manager while the device stops, and has no test without an injection hook. The complete fix is a writer thread, which is not worth it for an advisory file; SPEC §5.6.5 and §3.1 say `state_dir` should be on a local disk and name the consequence (control stalls, clients time out, the stop and the WAV finalize wait).
D4. Item 4 (warning text): use `toml::de::Error::message()` so the source line is not quoted at all, and bound and escape every `Ignored` reason in one place (`escape_default`, 200 bytes). The story's line reference (`burst_memory.rs` about 107) was stale; the format call is in `decode_state` (about 197), the log line in `burst_state.rs` 73-75.
D5. Item 5: also pin the dotted-key recursion limit (toml 1.2.3 guards both, `de/parser/mod.rs` and `key.rs`).
D6. Corrected references: skeleton spawn is at `tests/skeleton.rs` 1399-1407; SPEC Load 2833-2844, Save 2845-2858.

## [opus-worker] 2026-12-07 01:17 UTC · decision
Item 4, beyond the letter of requirement 4: `toml::de::Error::message()` drops the source excerpt, but serde's own messages still quote file text (`unknown field `<key>``, and our own `name {:?}` errors quote the name). With a 9000-character unknown key the 200-byte reason would still hold about 165 characters of the key, which fails acceptance 6 ("no run of 100 characters of the source line"). So `decode_state` cuts every quoted piece of file text (the toml message and the entry name) to 48 characters plus `...` (private `excerpt`, `STATE_ERROR_EXCERPT_CHARS`). SPEC §5.6.5 Load says so. The 200-byte escape-and-cut in `burst_state.rs` is unchanged from the spec.

## [opus-worker] 2026-12-07 01:17 UTC · handoff
Handoff (opus-worker). All 10 requirements done; acceptance 1-9 ticked, 10's Windows half done. The CI half (Ubuntu shows the three cfg(unix) tests ran and passed) is left for the orchestrator.

Files changed:
* `crates/lanmixer/src/server/burst_state.rs`: `save` removes the tmp name (result ignored), then `open_tmp` creates it with `write + create_new` (Unix `.mode(0o600)`); no `truncate(true)` and no `set_permissions` outside tests. New `open_regular` (Unix `O_NONBLOCK`, then the handle's regular-file check), used by `read_state` after the `metadata()` pre-check (Missing unchanged). New `BURST_STATE_REASON_MAX = 200` and `bounded_reason` (`escape_default`, cut to 200 bytes with `...`), applied in the `ignored` closure. Module docs rewritten for all of it, including the Windows notes and the local-disk advice.
* `crates/lanmixer/src/server/burst_memory.rs`: `decode_state` uses `e.message()`, and every quoted piece of file text (toml message, entry name) goes through `excerpt` (48 chars + `...`); see the decision note: without that, serde's "unknown field `<key>`" would fail acceptance 6. Two deep-nesting cases added to `state_decode_rejects_the_whole_file`.
* `crates/lanmixer/tests/skeleton.rs` `Children::spawn`: `HOME` and `USERPROFILE` set to `<dir>/home`.
* `Cargo.toml` (`libc = "0.2"` in workspace deps), `crates/lanmixer/Cargo.toml` (`[target.'cfg(unix)'.dependencies] libc`), `Cargo.lock` (one line: libc in lanmixer's dependency list, still 0.2.191).
* `docs/SPEC.md`: §3.1 one sentence; §5.6.5 Load (O_NONBLOCK, Windows accepted note, symlink followed, reason bound/escape/excerpt, ignored-file wording), Save (remove + create_new, rename never writes through), new local-disk bullet; §9 libc.

Tests added (burst_state.rs): `save_never_writes_through_a_link_at_the_tmp_path` (unix), `open_tmp_is_exclusive`, `a_leftover_tmp_file_is_replaced`, `a_directory_at_the_tmp_path_fails_the_save_without_harm`, `load_does_not_block_on_a_fifo` (unix, `mkfifo`, 5 s `recv_timeout`), `the_ignored_reason_is_bounded_and_escaped`.

Results on A (Windows): `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean; `cargo test --workspace` all green (lanmixer lib 174 passed, 1 ignored; the 20 burst_* tests pass; no failures in any binary); `cargo doc --workspace --no-deps` with `-D warnings` clean; `cargo deny check`: advisories, bans, licenses, sources ok. `%LOCALAPPDATA%\lanmixer` absent before and after the run.

Not verified here: the Linux target is not installed on A (`rustup target list --installed` shows only the Windows targets), so the `cfg(unix)` code was not compiled locally; the first Ubuntu CI run is its first compile. I reviewed it by hand (imports used, `custom_flags(libc::O_NONBLOCK)` takes c_int, `mode(0o600)` on OpenOptionsExt).

## [opus-worker] 2026-12-07 01:18 UTC
Acceptance 2 and 5 left unticked: the tests are written, but they are cfg(unix) and have not run (no Linux target on A). Tick them with 10 once the Ubuntu CI log shows them passing.
