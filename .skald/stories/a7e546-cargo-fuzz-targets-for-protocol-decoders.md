---
title: "cargo-fuzz targets for protocol decoders"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["3c3e92", "8edbf8"]
assignee: "sonnet-fuzz"
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-01T17:34:48Z"
---
## Requirements

Fuzz targets for UDP header decode and control-frame decoder; seed inputs committed under fuzz/seeds/ (fuzz/corpus/ is gitignored).

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] `fuzz/` is a standalone cargo-fuzz crate with its own empty `[workspace]` table (as `spikes/s1-wasapi-probe` does) and a committed `fuzz/Cargo.lock`; root `Cargo.toml`, `Cargo.lock` and `deny.toml` unchanged
- [ ] Root `cargo build`/`clippy`/`test --workspace --locked` and `cargo deny check` still pass
- [ ] Three targets build on Linux nightly: `udp_decode`, `control_frames`, `control_payload`
- [ ] Seeds committed under `fuzz/seeds/<target>/`; `.gitattributes` gains `/fuzz/seeds/** binary`
- [ ] A stable-toolchain test in `crates/lanmixer-protocol/tests/` regenerates the seeds from `encode`/`encode_frame` and asserts the committed files match and decode
- [ ] Each target runs 600 s with no crash; handoff carries the final libFuzzer summary lines per target plus the nightly date and cargo-fuzz version
- [ ] CONTRIBUTING gains a "Fuzzing" section with the Docker commands
- [ ] `.github/workflows/fuzz.yml` smoke job exists and is not part of `ci-ok`

## Gate 1 decisions (Fable)

1. Dependencies: only `libfuzzer-sys` and `lanmixer-protocol` (path). No `arbitrary`; targets take `&[u8]`.
2. `udp_decode`: `decode` must not panic; on Ok assert payload length = `frame_count × channels × 4` and `datagram_len()` = input length. Assert re-encode byte equality only if `decode` validates every fixed byte (check first).
3. `control_frames`: fuzz input chooses chunk boundaries. Oracle: chunked feeding gives the same messages or error as a one-shot feed; after an error `is_poisoned()` holds and the next call returns `Poisoned`.
4. `control_payload`: `decode_payload` must not panic; on Ok, `encode_payload` then decode gives an equal message. If encode legitimately rejects, document it and relax.
5. Seeds: one valid file per message type and per packet shape (mono, stereo, each flag, maximum size) plus a few rejects. Regenerate through an env var in the sync test. No generator bin in `fuzz/` (cargo-fuzz would list it as a target).
6. Run in Docker, `rustlang/rust:nightly`, repo mounted, `CARGO_TARGET_DIR` inside the container: `cargo fuzz run <t> fuzz/corpus/<t> fuzz/seeds/<t> -- -max_total_time=600` (corpus dir first; libFuzzer writes new inputs into the first dir). Do not attempt Windows MSVC.
7. CI: add a separate `fuzz.yml` (do not edit `ci.yml`): ubuntu only, path-filtered to `crates/lanmixer-protocol/**` and `fuzz/**`, pinned dated nightly, 60 s per target, actions pinned by SHA (resolve with `gh api`), `permissions: contents: read`, a timeout.
8. deny/licence: verify `libfuzzer-sys`'s licence (likely includes NCSA, not in the allow list). Do not extend `cargo deny` to `fuzz/` and do not add NCSA; state in CONTRIBUTING that `fuzz/` is unshipped tooling outside the deny scope.

## Out of scope

- Fixing decoder bugs the fuzzer finds beyond a trivial fix (file a story with the artifact); ingest/DSP fuzzing; coverage reports; nightly long runs; changes to `ci.yml` or `ci-ok`.

## [fable] 2026-12-01 17:34 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance and decisions in body.
