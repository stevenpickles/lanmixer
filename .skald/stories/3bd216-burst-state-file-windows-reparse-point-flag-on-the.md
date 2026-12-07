---
title: "Burst state file: Windows reparse-point flag on the tmp open; keep short toml diagnostics"
status: "ready"
rank: 610
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1", "security", "triage"]
blocked_by: []
created_at: "2026-12-07T01:29:22Z"
updated_at: "2026-12-07T01:29:22Z"
---
## Requirements

From the PR #107 (2d474c, state-file hardening) Gate 2, 2026-12-07:
1. Windows: `open_tmp` in `crates/lanmixer/src/server/burst_state.rs` uses `create_new`. Without `FILE_FLAG_OPEN_REPARSE_POINT`, `CreateFileW` probably reparses a dangling *file* symlink planted at the tmp name between `remove_file` and the open, creates the link's target and writes the state text there; the rename then moves the link over the state file. Impact is low: it needs the symlink privilege or Developer Mode, a microsecond window, and only creates a new file. Fix: under `cfg(windows)`, add `std::os::windows::fs::OpenOptionsExt::custom_flags(0x0020_0000)` (`FILE_FLAG_OPEN_REPARSE_POINT`) to the tmp open (no `unsafe`, no new crate). Correct the comment at about lines 44-46 and SPEC §5.6.5 Save to match what is verified.
2. `crates/lanmixer/src/server/burst_memory.rs` about 217-218: the 48-character `excerpt` cut is applied to the whole toml message, so short diagnostics such as "unknown field `foo`, expected `version` or `entry`" lose their tail. Cut only the quoted file text, or raise the message limit to about 120 characters, keeping the "no 100-character run of source text" property and the 200-byte cap.

## Acceptance

- [ ] Windows tmp open uses `FILE_FLAG_OPEN_REPARSE_POINT`; a Windows test plants a dangling file symlink at the tmp name and shows the save does not create the target. The test skips with a message when symlink creation is denied (no privilege); run it once on a machine or CI runner where it is allowed, or record that it was skipped.
- [ ] The `burst_state.rs` comment and SPEC §5.6.5 Save state the Windows behaviour accurately.
- [ ] A short unknown-field diagnostic keeps its "expected ..." tail; `the_ignored_reason_is_bounded_and_escaped` still passes.
- [ ] fmt, clippy -D warnings, `cargo test --workspace` pass; CI green on Windows and Ubuntu.
