---
title: "Triage: PR #171 Gate 2 nits (wake log no-alloc test, writer error, docs)"
status: "backlog"
rank: 550
tags: ["epic:m1-foundation", "model:sonnet", "triage"]
blocked_by: []
created_at: "2026-12-13T03:49:49Z"
updated_at: "2026-12-13T03:49:49Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #171 (c59652, the WASAPI render wake log).

1. `crates/lanmixer-audio/src/wasapi_core.rs`, `wake_trace_wake_path_does_not_allocate`: the comment says "including one into a full ring", but the ring holds 4, there are 4 wakes and the test asserts `dropped == 0`. Use a smaller ring so one wake drops, and assert the drop count, so the drop branch runs under `assert_no_alloc`.
2. A writer I/O error (for example a full disk) ends the writer thread silently; `stop()` discards `w.finish()`'s result, and no `# dropped` line can be written. Surface it: one `warn` at stop or reopen naming the path and the error.
3. `crates/lanmixer/src/server/runtime.rs`, `wake_log_setting` rustdoc points to module docs "Output device"; the section is "Wake log".
4. `docs/SPEC.md` §6.1: the Realtek bullet says "default = minimum = maximum" but only default = minimum = 480 was recorded; cite the maximum or drop it. Say the header's device name is written with Rust debug quoting (quotes and backslashes escaped). Add "one server per file": two servers given the same `LANMIXER_WAKE_LOG` truncate and append to one file.

## Acceptance

- [ ] The no-alloc test drops at least one record and asserts the count
- [ ] A writer error produces one `warn` with the path; a test covers it with a writer that fails
- [ ] The rustdoc and SPEC §6.1 fixes are in
- [ ] fmt, clippy -D warnings, test, doc -D warnings pass; CI green
