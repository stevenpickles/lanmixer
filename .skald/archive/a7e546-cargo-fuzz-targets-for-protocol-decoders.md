---
title: "cargo-fuzz targets for protocol decoders"
status: "done"
rank: 120
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["3c3e92", "8edbf8"]
assignee: "sonnet-fuzz"
released: "0.1.0"
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Fuzz targets for UDP header decode and control-frame decoder; seed inputs committed under fuzz/seeds/ (fuzz/corpus/ is gitignored).

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [x] `fuzz/` is a standalone cargo-fuzz crate with its own empty `[workspace]` table (as `spikes/s1-wasapi-probe` does) and a committed `fuzz/Cargo.lock`; root `Cargo.toml`, `Cargo.lock` and `deny.toml` unchanged
- [x] Root `cargo build`/`clippy`/`test --workspace --locked` and `cargo deny check` still pass
- [x] Three targets build on Linux nightly: `udp_decode`, `control_frames`, `control_payload`
- [x] Seeds committed under `fuzz/seeds/<target>/`; `.gitattributes` gains `/fuzz/seeds/** binary`
- [x] A stable-toolchain test in `crates/lanmixer-protocol/tests/` regenerates the seeds from `encode`/`encode_frame` and asserts the committed files match and decode
- [x] Each target runs 600 s with no crash; handoff carries the final libFuzzer summary lines per target plus the nightly date and cargo-fuzz version
- [x] CONTRIBUTING gains a "Fuzzing" section with the Docker commands
- [x] `.github/workflows/fuzz.yml` smoke job exists and is not part of `ci-ok`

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

## [sonnet-fuzz] 2026-12-01 17:56 UTC · handoff
Built fuzz/ (standalone crate, own [workspace] and fuzz/Cargo.lock; deps: libfuzzer-sys 0.4 + path lanmixer-protocol), 3 targets, 37 seeds under fuzz/seeds/<target>/, seed sync test crates/lanmixer-protocol/tests/fuzz_seeds.rs (regen with LANMIXER_REGEN_FUZZ_SEEDS=1), CONTRIBUTING "Fuzzing" section, .github/workflows/fuzz.yml (separate, ubuntu, path-filtered, 60 s per target, nightly-2026-11-30, cargo-fuzz 0.13.2, SHA-pinned actions verified via gh api, not in ci-ok). Root Cargo.toml, Cargo.lock, deny.toml unchanged. Draft PR #34.

Fuzz environment: Docker rustlang/rust:nightly, rustc 1.102.0-nightly (75a3786af 2026-11-30), cargo-fuzz 0.13.2, CARGO_TARGET_DIR=/tmp/target in container, RUSTUP_TOOLCHAIN=nightly (needed because the repo rust-toolchain.toml pins stable). 600 s per target, no crash, no artifacts. Final libFuzzer summary lines:
- udp_decode:      #106725766 DONE cov: 132 ft: 255 corp: 28/5346b lim: 4096 exec/s: 177580 rss: 539Mb  | Done 106725766 runs in 601 second(s)
- control_frames:  #8123183 DONE cov: 1757 ft: 3945 corp: 1218/159Kb lim: 4096 exec/s: 13516 rss: 438Mb | Done 8123183 runs in 601 second(s)
- control_payload: #5387344 DONE cov: 2123 ft: 6583 corp: 2114/411Kb lim: 4096 exec/s: 8949 rss: 494Mb | Done 5387344 runs in 602 second(s)
(The 600 s runs used the seeds as first generated; a later commit changed only the f32 sample bytes of the udp_decode seeds, see below. Targets themselves unchanged. The 60 s CI smoke runs on the final seeds passed.)

Oracles: udp_decode decode never panics, payload len = frames*channels*4, datagram_len = input len, and re-encode byte equality (checked: decode validates every fixed byte: magic, version, reserved flag bits, sample format, reserved byte). control_frames: chunking from input bytes (byte 0 low nibble = number of size bytes, sizes 1+b%64 cyclic, 0 = one shot) must equal one-shot messages and error; after error is_poisoned and next call returns Poisoned; is_mid_frame agrees. control_payload: decode then encode_payload then decode equal; only legitimate encode rejection is UnsendableReason for a goodbye with reason Unknown (documented in the target), any other encode error panics.

Licence finding: libfuzzer-sys 0.4.13 is "(MIT OR Apache-2.0) AND NCSA"; NCSA is not in deny.toml allow list. Not added; deny not extended to fuzz/ (cargo-deny only sees the root workspace); CONTRIBUTING states fuzz/ is unshipped tooling outside deny scope. Transitive arbitrary 1.5.0 comes with libfuzzer-sys (MIT OR Apache-2.0).

Notes: libFuzzer requires the corpus dir to exist, so the documented commands mkdir -p it first. cargo deny is not installed on this Windows machine; the CI deny job passed. Local root checks (fmt, clippy -D warnings, test, doc -D warnings, all --locked) passed. CI on PR #34: ubuntu, windows, deny and all three fuzz smoke jobs pass; macOS was still pending at handoff. First CI run failed on ubuntu because the udp seeds used sin() (libm-dependent bytes); fixed by using exact f32 values.

## [fable] 2026-12-01 18:27 UTC · decision
Gate 2 (Fable): no code findings blocking; B1 was only 'merge dev and get ci-ok green' (macOS runner cancelled; branch 4 merges behind). Orchestrator merged origin/dev; reviewer had verified the merge passes tests and 60 s fuzz runs. Oracles verified strong; isolation, pins, seeds correct. Nits filed as 6d6e8b.
