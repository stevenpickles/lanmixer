---
title: "Triage: PR #99 Gate 2 nits (Windows DSCP wording, session-start log, priority report timeout in SPEC)"
status: "done"
rank: 460
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-06T21:41:00Z"
updated_at: "2026-12-12T23:11:15Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #99 (1655a2, 2026-12-06), re-checked at Gate 1 on 2026-12-12 against `dev` 644bb14. One worker does this in one PR with 54134f, e28dc3, a567ca and 9b69fc (branch `feature/triage-m2/windows-nits`). Original items 3 and 6 moved to 20083f (off 0.2.1); item 4 is closed (see the Gate 1 note).

What remains:

1. **Windows DSCP wording (original item 1).** The 1655a2 S3 capture on A showed `0xB8` on loopback with no QoS policy, so "Windows sends the packets unmarked" is not known to be true. Until 3ad29e measures a real wire, every place says "may":
   * `README.md:71-75`: replace "it only has an effect when a Policy-based QoS policy matches `lanmixer.exe` (...); without one, Windows sends the packets unmarked and lanmixer works the same" with: on Windows the mark may be dropped unless a Policy-based QoS policy matches `lanmixer.exe` (Group Policy, or `New-NetQosPolicy` in an elevated PowerShell); lanmixer works the same either way.
   * `docs/SPEC.md:1104-1106` (§4.D): "**Windows ignores `IP_TOS` without a QoS policy**" becomes "**Windows may ignore `IP_TOS` without a QoS policy**", followed by one sentence: on A's loopback the packets carried `0xB8` with no policy (story `1655a2`, S3); a real wire is not measured yet (story `3ad29e`).
   * The config comment `# best effort; Windows needs a QoS policy` becomes `# best effort; Windows may need a QoS policy` in `docs/SPEC.md:469` and `config/server.example.toml:8` (keep the two identical; `config_examples.rs` compares them if it does today).
   * The same claim in `docs/PLAN.md:214`, `crates/lanmixer/src/dscp.rs:15` and `:134`, and `crates/lanmixer/tests/skeleton.rs:107`: reword to "may".
   * 3ad29e's expectation of `0x00` was corrected at this Gate 1 (its item 2); nothing to do there.
2. **`session ended` without `session started` (original item 2).** `crates/lanmixer/src/client/session.rs`: `attempt` counts `stats.sessions` at the welcome (line 318) and always logs `session ended` after `run_session` (line 339), but `run_session` logs `session started` (line 668) only after `open_udp` (line 633) and the first `Stream::step` (line 656) succeeded. If either fails, the log has `session ended` with no `session started`.
   * `run_session` tells its caller whether it logged `session started` (for example a `&mut bool` set right after that `info!`).
   * When it did not, the summary line's message is `session ended before start` (same level, same fields); otherwise it stays `session ended`.
   * `ClientStats::sessions` is unchanged: its doc says "`server_welcome`s received" (`client/mod.rs:119-120`), and a welcome was received. Add to that doc: "also when the session then fails before `session started`".
   * Update the module doc of `session.rs` (step 3, lines 14-22) with the rule.
3. **A priority report that times out (original item 5).** If the network thread does not report within `PRIORITY_REPORT_WAIT`, the `server listening` line says `net_priority=failed` (plus the warn "the network thread did not report its priority; continuing") while `RuntimeStats::net_priority` stays `None` (`server/runtime.rs:1098-1111`). The client is the same: `sender_priority=failed` on `session started` while `ClientStats::sender_priority` holds 0 / `None` (`client/session.rs:594-609`, `:663-666`). Say so in SPEC §4.D (the `net_priority=` sentence, about line 1121) and §6.5 (the `sender_priority=` sentence, about line 4353): `failed` also stands for a thread that did not report in time, which the statistics keep as "no outcome". No code change.

No hardware. No change to a real-time thread.

## Acceptance

- [x] `grep -rn "sends the packets unmarked\|Windows ignores \`IP_TOS\`\|Windows needs a QoS policy\|has no effect without a QoS policy\|ignores it on the wire without" README.md docs config crates` prints nothing; SPEC §4.D cites `1655a2` S3 and `3ad29e`; `docs/SPEC.md` and `config/server.example.toml` carry the same `dscp_ef` comment
- [x] `session.rs`: `session ended before start` is logged, in place of `session ended`, exactly when `run_session` returned without logging `session started` (the `open_udp` failure and a failed first `step`); checked by reading at Gate 2 (no test: the client has no log capture, and neither failure can be forced after a successful connect without a new seam, which this nit does not justify)
- [x] `binaries_reach_a_streaming_summary` (`crates/lanmixer/tests/skeleton.rs`), in its `cfg(unix)` part after the client's exit: the client log has exactly one line with `session started`, exactly one with `session ended`, and none with `session ended before start`
- [x] SPEC §4.D and §6.5 each say that `failed` on the line also covers a report that timed out, kept as no outcome in the statistics
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo doc --workspace --no-deps --locked`, `cargo test --workspace --locked`; `ci-ok` green on the PR

## [fable] 2026-12-12 22:37 UTC · decision
Gate 1 (Fable, 2026-12-12, dev 644bb14): PASS, stays on 0.2.1, model:sonnet. Wording in README, SPEC, PLAN and comments, one log message in a control thread, two SPEC sentences. No hardware, no real-time thread.

- Item 1 current (README.md:71-75, SPEC.md:1104-1106 and :469, config/server.example.toml:8, PLAN.md:214, dscp.rs:15 and :134, skeleton.rs:107 all state the unmarked case as fact). Kept. I corrected 3ad29e's item 2 here (expectation "unknown; 0xB8 seen on A's loopback" in place of `0x00`), so the worker does not touch it.
- Item 2 current (session.rs:318, :339, :633, :656, :668). Kept, narrowed: `stats.sessions` counts welcomes by its doc and stays; only the unpaired log line is fixed, with the message `session ended before start`. No automated test of the failing path: forcing `open_udp` or the first `step` to fail after a successful connect needs a seam, which is more than the nit is worth. The normal pair is pinned in the binary test on unix (Windows children are killed, so they print no `session ended`).
- Item 3 (hardware guard test) moved to 20083f, off 0.2.1: it needs a hardware-only test that reads thread priorities through a new Windows API path.
- Item 4 closed, nothing to do: 1655a2 is done and its tests are stronger than its acceptance text (they run on every OS); a done story's history is not rewritten.
- Item 5 current (runtime.rs:1098-1111, session.rs:663-666). Kept as two SPEC sentences.
- Item 6 (flood on a 32-CPU host) moved to 20083f, off 0.2.1: a load test of real-time threads on A. The limit itself is recorded there and here: S4 of 1655a2 shows no starvation on 32 CPUs and says nothing about a 2 to 4 core server.

Size: small (about 1 hour).

## [sonnet-worker] 2026-12-12 22:59 UTC · handoff
Handoff (sonnet-worker), branch feature/triage-m2/windows-nits, commit 715654a.
Files: README.md, docs/SPEC.md (§4.D, §6.5, §469 comment), docs/PLAN.md, config/server.example.toml, crates/lanmixer/src/dscp.rs, client/mod.rs (doc), client/session.rs (`started` flag; `session ended before start`; module doc), tests/skeleton.rs.
Tests: `binaries_reach_a_streaming_summary` pins one `session started`, one `session ended`, no `before start` (cfg(unix) only, NOT run here: Windows children are killed). The acceptance grep prints nothing. No test for the failing path, as the story says.
Results: fmt, clippy -D warnings, doc -D warnings, `cargo test --workspace --locked` green on Windows (A).
Unmet: nothing. The unix pin is unrun here; CI Linux runs it.

## [orchestrator] 2026-12-12 23:10 UTC · review
Gate 2 (Fable, PR #166): APPROVE, no blocking findings; mutants re-checked (set_elevate removed; reopen window count forced off); Linux CI ran the unix-only binary pins. CI green on 4c3a4a5. Non-blocking findings filed as fabce7 (release:0.2.1, mainly the reopen-log cap wording: windows start at a logged line, so up to 8 lines can come in a row across a boundary).
