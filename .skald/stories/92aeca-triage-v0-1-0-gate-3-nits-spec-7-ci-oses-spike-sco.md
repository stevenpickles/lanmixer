---
title: "Triage: v0.1.0 Gate 3 nits (SPEC §7 CI OSes, spike scope wording, forbid unsafe, tag-run reruns)"
status: "done"
rank: 440
tags: ["epic:m0-project", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-04T15:14:05Z"
updated_at: "2026-12-12T22:01:14Z"
---
## Requirements

Non-blocking items from the Gate 3 review of v0.1.0 (PR #85), re-checked at Gate 1 on 2026-12-12 against `dev` 8277d17. All four still apply. Part of the batch PR on `feature/triage-m0/project-nits`.

1. **CI OS wording.** macOS is nightly-only until M4 and is not a milestone gate before then (PLAN §4, lines 123-125; human decision 2026-12-02 on b1a48d). Three places still say "all three CI OSes":
   * `docs/SPEC.md:4374-4376` (§7 intro): each milestone compiles cleanly and passes on the PR-check OSes, Windows and Linux; macOS is built and tested by the nightly workflow and becomes a gate again at M4 (PLAN §4).
   * `docs/SPEC.md:522-523` (§3.6): the walking skeleton and integration tests run on Windows and Linux in the PR checks and on macOS in the nightly workflow.
   * `docs/PLAN.md:286-287` (§7, M1 walking skeleton): the same wording as §3.6.
2. **Spike scope.** S1 and S4 reported in M0. S2 moved to 0.4.0 and S3 to 0.3.0 (human decision 2026-12-01, notes on e33efc and 0c461d).
   * `docs/SPEC.md:4383-4384` (§7 M0): S1 and S4 reported in M0 and updated this document; S3 reports in M3 (0.3.0) and S2 in M4 (0.4.0), each before the capture stories of its milestone pass Gate 1; their Appendix B items (OI-8, OI-7) stay `TBD` until then. Do not change Appendix B.
   * `docs/PLAN.md:271-272` (§7 Spikes): replace "These run during M0 and must finish before M1 DSP stories pass Gate 1" with the same facts (S1 and S4 did; S2 and S3 are deferred to M4 and M3).
   * `docs/PLAN.md:42` (§2 `release:` facet): "M0 + spikes + M1 → `0.1.0`" becomes "M0 + spikes S1 and S4 + M1 → `0.1.0`", and the line says S3 goes with `0.3.0` and S2 with `0.4.0`.
3. **`#![forbid(unsafe_code)]` in the `lanmixer` crate.** The open question in the original item is settled: the WASAPI backends live in `lanmixer-audio` (SPEC §2, lines 273-280), and `crates/lanmixer` has no `unsafe` (grep at Gate 1: one doc-comment mention in `server/render_host.rs:35`).
   * Add `#![forbid(unsafe_code)]` to `crates/lanmixer/src/lib.rs` and `crates/lanmixer/src/main.rs`, above `#![warn(clippy::unwrap_used)]`.
   * `docs/SPEC.md:280`: "`lanmixer-dsp` and `lanmixer-protocol` stay `forbid(unsafe_code)`" also names `lanmixer`. If the §2 tree has a comment on the `lanmixer` crate line, add `unsafe_code = "forbid"` there as on the other two.
   * If it does not compile on any OS (for example a dependency's macro that expands to `unsafe` in this crate), do not add an `allow`: revert this item, and say in the handoff what failed.
4. **Release re-run note.** Done in 46a8ca (same CONTRIBUTING paragraph). Tick here once 46a8ca's text is in the PR.

Not actionable (recorded only): archived stories 29e9b7, 30bf95 and 995537 have unticked acceptance boxes, closed by their decision notes; the 0.1.0 CHANGELOG is published and stays as it is.

## Acceptance

- [x] `grep -n "all three CI OSes" docs/SPEC.md docs/PLAN.md` prints nothing; the three places say Windows and Linux in the PR checks, macOS nightly until M4
- [x] SPEC §7 M0, PLAN §7 Spikes and PLAN §2 say S1 and S4 were done in M0 / 0.1.0, S3 goes with 0.3.0 and S2 with 0.4.0; Appendix B is unchanged
- [x] `crates/lanmixer/src/lib.rs` and `src/main.rs` carry `#![forbid(unsafe_code)]`, and SPEC §2 lists `lanmixer` with the crates that forbid `unsafe`; or the item is reverted with the compile error in the handoff
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` pass on A
- [x] Item 4: the 46a8ca text is in the same PR
- [x] `ci-ok` green on the PR (this is the Linux compile check for item 3)

## [fable] 2026-12-12 21:29 UTC · decision
Gate 1 (Fable, 2026-12-12, dev 8277d17): PASS, stays on 0.2.1. SPEC/PLAN wording plus two attribute lines.

- Item 1: still wrong in three places, not one (SPEC §7 intro, SPEC §3.6, PLAN §7). The new wording makes Windows and Linux the milestone gate and macOS nightly-only until M4. That is the recorded practice, not a new rule: bde7e5 took macOS off the PR checks, and the human decided on 2026-12-02 (b1a48d) not to block releases on the red nightly before M4; v0.1.0 and v0.2.0 shipped that way.
- Item 2: still applies in SPEC §7 M0, PLAN §7 and PLAN §2. Appendix B already shows OI-7 and OI-8 as TBD, so it is left alone.
- Item 3: the precondition ("decide where the WASAPI backend lives first") is met; it lives in `lanmixer-audio`, and `crates/lanmixer` has no `unsafe`. The attribute goes on both crate roots (lib and bin). It has no runtime effect and is checked by the compiler, so it is safe for 0.2.1. A branch in flight that adds `unsafe` to this crate would fail CI at merge, which is the point. Integration tests are separate crates and are not covered.
- Item 4: written in 46a8ca to avoid two stories editing one paragraph.
- macOS cannot be compile-checked in the PR for item 3; the crate has no macOS-only code, and the nightly would show it.

## [sonnet-worker] 2026-12-12 21:39 UTC · handoff
Changed docs/SPEC.md (7 intro, 3.6, M0 spikes, 2 tree comment and unsafe sentence), docs/PLAN.md (2 release facet, 4/7 M1 skeleton, 7 Spikes), crates/lanmixer/src/lib.rs and main.rs (#![forbid(unsafe_code)]). forbid compiled fine on Windows (no revert); Linux/macOS compile is left to ci-ok. Appendix B untouched. grep 'all three CI OSes' empty. fmt, clippy -D warnings, cargo test --workspace --locked (940 passed, 0 failed), doc -D warnings all green. Unticked: ci-ok on PR.

## [orchestrator] 2026-12-12 22:00 UTC · review
Gate 2 (Fable, PR #162): APPROVE. The dispatched runs (human-approved): macOS nightly 49030718154 has the jobs `macos-nightly (check)` and `macos-nightly (skeleton)` (the run is red, b1a48d); release dry run 49030720832 has `notices` green, including "Normalize line endings" and "Check notices". The dry run is red only through `ci / deny` on the yanked serde 1.0.229 (not this PR; a separate 0.2.1 story). `ci-ok` and Fuzz are green on the PR.
