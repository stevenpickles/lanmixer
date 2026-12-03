---
title: "End-to-end drift test over real UDP (opposing client drift)"
status: "ready"
rank: 680
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["fcf759"]
created_at: "2026-12-03T03:03:36Z"
updated_at: "2026-12-03T03:03:37Z"
---
## Requirements

From an external review of the 0.1.0 feature set, fact-checked by Fable (2026-12-02): clock drift between clients is tested only in simulation (`clock_sim`, the pipeline sim). Every real-UDP test runs at 0 ppm (`crates/lanmixer/tests/skeleton.rs`). The mock source already has `client.mock.drift_ppm` (±1000, SPEC §3.6; `config.rs:306`, wired at `client/mod.rs:412`).

Human decision (AskUserQuestion, 2026-12-02): add an end-to-end drift test to 0.1.0.

Scope:
1. A skeleton-style test over localhost UDP with two clients at opposing drift (for example +100 and -100 ppm), release mode, in the CI `skeleton` job. It reuses the existing gate (settle rule, clean pairs) and checks lock, pitch, level, THD+N and zero underruns/rebuffers in the window, as `two_clients_mix_to_the_wav` does. The expected tone frequencies shift by the drift; derive them from it.
2. Cosmetic: the `server_addr = "auto"` runtime error (`client/mod.rs:154-157`) says "until M5"; use the public roadmap wording (1.0).

Gate 1 sets the exact limits and the CI time budget (the skeleton step's 10-minute limit must still hold).

## Acceptance

- [ ] To be set at Gate 1
