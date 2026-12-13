---
title: "Triage: PR #72 Gate 2 nits (session cap test, invariants, SPEC session wording)"
status: "done"
rank: 530
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-02T13:17:52Z"
updated_at: "2026-12-13T00:12:01Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #72 (0547d7 (Server control session manager (sans-I/O))), Fable, as re-checked at Gate 1 on 2026-12-12 against dev 09f5733. Item numbers are the original ones. Tests only; no behaviour change.

Closed or moved:

* Items 3, 4, 5 went to fcf759 and items 6 to 9 to 839bba (human decision of 2026-12-02, below).
* Item 10 (park a reconnect whose old connection already closed) changes admission behaviour and SPEC §4.A.5: moved to 75cf56, backlog, not on 0.2.1.

To do (`crates/lanmixer/src/server/session_tests.rs`):

1. **Parked connections do not count toward the AwaitHello cap.** New test `parked_admissions_do_not_count_toward_the_await_hello_cap`: `harness(2)` with `h.render.set_device_open(true)` (no valve) and no ack; a session for `hello(1, "a")`; a second connection sends `hello(1, "a")` and is `ConnPhase::Parked`; then four `accept` calls all return `Some`, `awaiting_hello() == 4`, a fifth `accept` returns `None`, and the parked connection is still Parked. Virtual time is not advanced. Mutant: `SessionManager::awaiting_hello` also counts `Phase::Parked(_)`.
2. **Leak and bound invariants in `arbitrary_byte_streams_never_panic_and_keep_invariants`**, checked after every step beside the existing ones:
   * the number of slots whose status is `SlotState::Active` equals the number of connections with `session(c).is_some()`;
   * the number of connections with `phase(c) == Some(ConnPhase::Parked)` is at most `max_clients`;
   * `connection_count() <= MAX_AWAIT_HELLO + 2 * max_clients`.
   The generator must still reach the states that matter: add to the closing coverage assertions that some step saw a parked connection. Mutants: (a) in the hello's same-UUID step, do not remove a superseded **parked** holder from `conns` (keep the removal of a live session); (b) in `on_closed`, drop the connection without releasing its slot. Each must fail one of the three new assertions (say which). If the present generator never parks a connection or never supersedes a parked one, extend it with a directed step (a repeat of an earlier hello on a new connection) and keep the existing coverage assertions (`welcomes`, `pongs`, the eight goodbye reasons) true.
   If an invariant fails on the unmodified code, stop: that is a defect to report in the handoff and file as its own story, not a reason to weaken the invariant.

Mutant protocol (every item that names a mutant): apply the mutant as a temporary edit, run the named test, copy the failing assertion message into the handoff note, revert, and confirm `git diff` shows no trace of it. A mutant that the test does not fail is a finding: strengthen the test, do not drop the item.

This story is one of eight in one PR (branch `feature/triage-f1/foundation-nits-1`); the workspace checks are run once on the PR head and ticked here on that evidence.

## Acceptance

- [x] Item 1: `parked_admissions_do_not_count_toward_the_await_hello_cap` passes and fails with its mutant (message in the handoff)
- [x] Item 2: the three invariants hold in all 150 cases of the property test, the coverage assertion for a parked connection holds, mutant (b) fails a new invariant, and mutant (a) fails the directed step's supersede assertion (`phase(first) == None`, `phase(second) == Some(Parked)`, and `supersedes > 0` in the closing coverage assertions); messages in the handoff
- [x] `git diff dev -- crates/lanmixer/src/server/session.rs` is empty (tests only)
- [x] On the PR head: `cargo fmt --all --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings`; `cargo test --workspace --locked` (debug) and `cargo test --workspace --locked --release`; `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Items 3, 4, 5 moved to fcf759 and 6-9 to 839bba; the rest (1, 2, 10) moves to 0.2.0.

## [fable] 2026-12-12 23:17 UTC · decision
Gate 1 (Fable, 2026-12-12, batch triage-f1, checked against dev 09f5733): APPROVE with the rewritten Requirements. Items 1 and 2 stay on 0.2.1 (tests only, `session_tests.rs`). Size: small, about 40 lines.

1. Item 1 valid: `accept` refuses on `awaiting_hello() >= MAX_AWAIT_HELLO`, and no test has a parked connection beside four in AwaitHello. A new named test with its mutant.
2. Item 2 valid: the property test checks session to slot, not slot to session, and no connection bound. Three invariants, two mutants, and a rule for the case that an invariant fails on the unmodified code (report, do not weaken).
3. Item 10 off the release: it changes who gets `server_full` and SPEC §4.A.5; filed as 75cf56 (backlog, model:opus, no release tag) with its open points. The cost of leaving it: a client whose old connection closed first, on a full server, is refused once and returns after its reconnect backoff.
4. Items 3 to 9 were moved on 2026-12-02 (fcf759, 839bba); not re-checked here.

## [sonnet-worker] 2026-12-12 23:35 UTC · handoff
Files: crates/lanmixer/src/server/session_tests.rs only (git diff dev -- session.rs is empty).
Added: test parked_admissions_do_not_count_toward_the_await_hello_cap. In arbitrary_byte_streams_never_panic_and_keep_invariants: per step, (1) Active slots == connections with a session, (2) Parked connections <= max_clients, (3) connection_count <= MAX_AWAIT_HELLO + 2 * max_clients, plus a coverage assertion that some step saw a parked connection. The new checks sit right after the step's action, before the frame and closed checks. The generator never superseded a parked connection, so a directed step was added (arm 11, 1 in 8): a live session's hello repeated on two new connections (first parks, second supersedes the parked one); the existing coverage assertions (welcomes > 100, pongs > 100, 8 goodbye reasons) still hold; I did not lower any. All three invariants hold in all 150 cases on unmodified code.
Mutants (each reverted; session.rs diff empty):
- awaiting_hello also counts Parked: the new test fails at "assertion failed: h.mgr.accept(Ipv4Addr::LOCALHOST).is_some()" (the 4th accept is refused).
- (b) on_closed drops the connection without releasing its slot: fails the new invariant 1: "assertion left == right failed: Active slots against live sessions  left: 1 right: 0".
- (a) superseded parked holder not removed from conns (live removal kept; the holder is removed, ended, then re-inserted): the property test fails, but on a PRE-EXISTING assertion, not a new one: "assertion left == right failed  left: Some(Parked) right: None" (a connection the test saw closed still has a phase). With that old assertion disabled, the old "frame after Close" fires first instead. The new three bounds do not see (a): at the step where it happens the leaked parked connection is one more, not more than max_clients or the connection total, and later steps are never reached because the old checks stop the test. A variant that also skips the goodbye (a silent leak) is not caught by anything either, but I did not file it: with one parked holder per UUID the leaked connection is replaced at the next hello, so the bounds are not exceeded in any generated case. Acceptance item 2 is left UNTICKED for this reason (a is killed, but not by a new assertion as the story requires).
Unmet: acceptance item 2 as worded (mutant a); the workspace checks are ticked on the PR head.

## [sonnet-worker] 2026-12-13 00:02 UTC · handoff
Gate 2 fix (PR #168). The directed step in arbitrary_byte_streams_never_panic_and_keep_invariants now keeps the two connections its accepts return; when both were accepted it asserts phase(first) == None and phase(second) == Some(ConnPhase::Parked), counts the supersedes, and the closing coverage assertions require supersedes > 0.
Natural mutant (a) (`if !live { continue; }` before `self.conns.remove(&old)` in the same-UUID step): the property test now fails at the first supersede: "assertion left == right failed: superseded parked connection  left: Some(Parked)  right: None" (session_tests.rs directed step). Reverted; session.rs diff empty. Unmodified code: server::session tests 44 passed. This replaces the earlier statement that (a) was not killed by a new assertion; acceptance item 2 is ticked.

## [orchestrator] 2026-12-13 00:11 UTC · review
Gate 2 (Fable, PR #168): round 1 CHANGES REQUIRED (4fa500: the natural parked-supersede mutant survived the property test), fixed in fb93ab3 (supersede assertion and count; 6 supersedes on the fixed seed); round 2 APPROVE. CI green on fb93ab3, all 10 checks.
