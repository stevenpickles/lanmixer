---
title: "Walking skeleton over localhost"
status: "ready"
rank: 260
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["2bacdb", "891428", "8edbf8", "a34ce8", "c2fa21", "f504a9"]
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-01T21:44:21Z"
---
## Requirements

Real server and client runtimes with mock audio: mock client → TCP handshake → UDP on
localhost → server ingest/mixer → WAV file sink. Runs in CI on all three OSes.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] `lanmixer --config` runs server and client roles with mock backends
- [ ] CI test streams 10 s over localhost and verifies WAV output THD+N and zero underruns after warm-up
- [ ] Client reconnects after server restart
- [ ] Passes on Windows, macOS and Linux runners
