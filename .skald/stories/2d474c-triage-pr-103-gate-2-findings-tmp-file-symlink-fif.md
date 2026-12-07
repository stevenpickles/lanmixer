---
title: "Triage: PR #103 Gate 2 findings (tmp-file symlink, FIFO race, shutdown on slow disk, warning text)"
status: "ready"
rank: 580
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1", "security", "triage"]
blocked_by: []
created_at: "2026-12-07T00:41:36Z"
updated_at: "2026-12-07T00:41:36Z"
---
## Requirements

Non-blocking findings from the PR #103 (9c2f1b, burst-memory state file) Gate 2, 2026-12-07. Item 1 is security hardening (PLAN §6 item 15).
1. `crates/lanmixer/src/server/burst_state.rs` `open_tmp` (about 161-181): `burst-memory.toml.tmp` is opened with create+truncate, which follows a symlink, and on Unix the 0600 `set_permissions` then chmods the link target. Someone who can write the state directory could make the server truncate, overwrite and chmod any file the server user owns. Fix: remove any existing tmp file, then open with `create_new(true)` (O_EXCL; works on Windows), and set the mode on the opened handle. Add a Unix test with a symlink at the tmp path (target untouched, save fails or replaces only the link).
2. `burst_state.rs` about 83-100: if the path becomes a FIFO between `metadata()` and `File::open`, the open blocks forever on Unix. Open with `O_NONBLOCK` on Unix (then clear it or read with the existing cap), or record it in SPEC as accepted.
3. Shutdown save runs on the control thread, which `join_workers` joins without a limit (`runtime/control.rs` about 262, `runtime.rs` about 1015). A hung filesystem makes shutdown unbounded and stalls the 1 Hz tick. At least state in SPEC §5.6.5 that `state_dir` should be on a local disk; bounding the join is optional.
4. The `Ignored` warning carries the toml error's Display (`burst_memory.rs` about 107), which quotes the untrusted source line (up to 16 KiB, control characters). Truncate to about 200 characters and escape with `{:?}`.
5. Add a deep-nesting case (`x = ` followed by 8000 `[`) to `state_decode_rejects_the_whole_file`, so the toml recursion limit is pinned by a test.
6. `crates/lanmixer/tests/skeleton.rs` about 1222-1225: the `Children` spawn redirects only `LOCALAPPDATA` and `XDG_STATE_HOME`; also redirect `HOME` and `USERPROFILE`, as `config_cli.rs` does.
7. SPEC §5.6.5 Load: "is replaced by the next save" does not hold when the path is a directory (the rename fails and warns once) or while the table stays empty; reword.

## Acceptance

- [ ] Tmp file opened with `create_new` after removing any old one; a Unix test with a symlink at the tmp path leaves the link target unchanged (content and mode).
- [ ] FIFO race handled (non-blocking open on Unix with a test, or an accepted-risk sentence in SPEC §5.6.5).
- [ ] SPEC §5.6.5 says `state_dir` should be on a local disk (shutdown waits for the final save).
- [ ] Ignored-file warning reason is at most about 200 characters and escaped; unit test with a long, control-character line.
- [ ] Deep-nesting rejection test passes.
- [ ] Skeleton spawn redirects `HOME` and `USERPROFILE`.
- [ ] SPEC §5.6.5 Load wording corrected.
- [ ] fmt, clippy -D warnings, `cargo test --workspace` pass; CI green on Windows and Ubuntu.
