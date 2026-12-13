# Contributing to lanmixer

Thank you for your interest. lanmixer is pre-alpha and licensed under the
MIT license; by contributing you agree that your contributions are
licensed under the same terms (see [LICENSE](LICENSE)). Please read the
[Code of Conduct](CODE_OF_CONDUCT.md) first.

Project process is described in full in [docs/PLAN.md](docs/PLAN.md). This
file summarizes what contributors need.

## Reporting issues

Use the GitHub issue templates for bugs and feature requests. Report
security problems privately as described in [SECURITY.md](SECURITY.md).
External contributors do not need to use Skald: maintainers triage issues
into Skald stories that cite the issue URL.

## Branching

* `dev` is the integration branch and the default branch. **Pull requests
  target `dev`.**
* `main` holds released code only; only release branches merge into it.
* Work happens on `feature/<story-id>/<slug>`, `fix/*` or `chore/*`
  branches.
* **Merge commits only.** No squash and no rebase-merge, so that
  per-commit `Skald-Story:` trailers and cited SHAs stay intact.

## Skald workflow

The backlog is tracked with Skald; stories live in `.skald/stories/`.
Maintainers and agents:

1. Read [.skald/AGENTS.md](.skald/AGENTS.md).
2. Claim a story, work it on its own branch, tick its acceptance items
   only after verifying them, and move it to review with a handoff note.
3. Put story file changes in the same commit as the code they describe,
   and add the trailer: `git commit -m "..." --trailer "Skald-Story: <id>"`.

## Review gates

* **Gate 1:** feature review before work starts, at claim time.
* **Gate 2:** adversarial review of every merge into `dev`.
* **Gate 3:** review of the whole `release/*` to `main` diff.

Details are in [docs/PLAN.md](docs/PLAN.md) section 3. Stories that need a
physical machine (`hw:*` tags) also need a hardware report; use
[docs/hw-report-template.md](docs/hw-report-template.md).

## Real-time rules

On audio threads: no allocation, no locks, no unbounded blocking. WASAPI
event loops do make bounded waits. CoreAudio and PipeWire callbacks only
push into an SPSC ring, and a separate sender thread does `sendto`. The
network receive thread is in the latency path and gets elevated
priority. See [docs/PLAN.md](docs/PLAN.md) section 6, item 11.

Tests for DSP, ingest, mixer and codec hot paths must wrap the per-block
call in `lanmixer_testkit::no_alloc::assert_no_alloc(|| ...)`, with
`lanmixer-testkit` as a dev-dependency. It panics if the current thread
allocates, reallocates or deallocates inside the closure; return values
out of the closure so their drop happens outside it. `count_allocs`
returns the counts instead. Limits: counting is per thread (threads
spawned inside are not covered), `println!` and panic formatting
allocate, and locks and syscalls are not detected, so review still
checks them. Binaries linking the testkit cannot define their own global
allocator.

Every `unsafe` block needs a `// SAFETY:` comment explaining why it is
sound.

## Signal analysis

Quality claims (THD+N, level, alias products) are measured with
`lanmixer_testkit::analysis`, never with ad-hoc FFT code. Method: `f64`
radix-2 FFT, 7-term Blackman-Harris window, fundamental taken as the peak
bin near the nominal frequency, a notch of +/-12 bins around it, and
THD+N = power in 20 Hz-20 kHz outside the notch divided by power inside it.
Use a record of at least N = 2^16 samples (a power of two; shorter records
raise the floor and widen the bins). Levels are dBFS with a full-scale
sine at 0 dB; `tone_level_db` sums the window main lobe, so it is accurate
to far better than 0.01 dB wherever the tone falls between bins.

Blind zone: the notch hides everything within 12 bins (12 * fs / N Hz,
8.8 Hz at fs 48 kHz and N = 2^16) of the fundamental, and the window main
lobe is +/-7 bins wide, so a product closer than 19 bins to f0 is counted
as signal and reads optimistic; `max_spur_db` cannot see it either. Rule:
choose N so that expected products sit at least 19 bins from f0. A 48 kHz
+100 ppm to 48 kHz resampler makes images at f0 +/- k * 4.8 Hz, which needs
N >= 2^18; use 2^20. (A linear resampler's 997 Hz reads 12 dB too good at
2^16.) The self-tests pin this: a +5 Hz, -40 dBc spur measures -40 dB at
2^20 and is hidden (about -133 dB) at 2^16. The measurement functions
panic below N = 2^16, on a non-finite or non-positive fs, and on a band that
is swapped, empty or above Nyquist. Band edges are inclusive and DC is
excluded; a component exactly at a band edge reads about 3.6 dB low.
An exactly all-zero record, a non-finite (NaN or infinite) sample, or a
band left empty by the notch or exclusions panics. So does any measurement
whose power underflows (zero on a non-zero record, or subnormal) or
overflows, or whose result is not finite: the functions never return -inf.
Tiny but normal signals do not panic (a 1e-30-amplitude record reads about
-600 dB from `band_power_db`), so a caller asserting an absolute threshold
must also assert `tone_level_db` of the fundamental. Underflow and overflow
are unreachable from f32-derived data. If f0 is within 19 bins of
DC, DC leakage lands in the notch and reads optimistic: remove DC before
measuring low-frequency tones.
`tone_level_db` needs tones at least 11 bins apart and at least 8 bins from
DC and Nyquist; `band_power_db` halves DC and Nyquist bin power.
`max_spur_db` returns absolute dBFS, so TH-4 callers subtract the tone
level.

Noise floors: an `f64` 997 Hz sine at -1 dBFS measures about -165 dB. The
same sine rounded to `f32` measures about -153 dB (f32 input noise floor),
so f32 storage alone is far below the -100 dB TH thresholds; anything
worse than that comes from the processing under test.

The analysis helpers allocate. Never call them inside `assert_no_alloc`;
capture the output first, then analyse it after the closure returns.

## Local checks

Run these before opening a PR; they mirror CI exactly:

```
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
cargo deny check
```

On Windows PowerShell, set the doc flag with
`$env:RUSTDOCFLAGS = "-D warnings"` first. The toolchain version comes from
`rust-toolchain.toml`. On Linux, building needs `libpipewire-0.3-dev` and
`clang`.

## CI checks

Workflow `.github/workflows/ci.yml` (name `CI`) runs on pull requests and
pushes to `dev` and `main`:

* `check`: on `windows-latest` and `ubuntu-latest`, runs
  `cargo fmt --check`, clippy, tests and `cargo doc` with warnings denied.
* `clock-sim`: on `windows-latest` and `ubuntu-latest`, the full
  closed-loop clock simulation in release (`cargo test --release --locked
  -p lanmixer-dsp --test clock_sim -- --ignored --nocapture`; story
  aa635f). `cargo test` in `check` runs its small default subset.
* `skeleton`: on `windows-latest` and `ubuntu-latest`, the end-to-end tests
  (real server and clients on localhost, mock captures, WAV sink) in release,
  in three steps of at most 12 minutes each: every test except the drift
  and render-stall tests (`cargo test --release --locked -p lanmixer --test
  skeleton -- --include-ignored --test-threads=1 --nocapture --skip
  two_clients_track_opposing_drift --skip
  two_clients_recover_after_a_render_stall --skip
  two_clients_retry_after_a_render_stall`; story 9e8f77), then the drift
  test, two clients at +100 and -100 ppm (`cargo test --release --locked -p
  lanmixer --test skeleton -- --ignored --exact
  two_clients_track_opposing_drift --test-threads=1 --nocapture`; story
  9d54f9), then the two render-stall tests (`--ignored --exact
  two_clients_recover_after_a_render_stall
  two_clients_retry_after_a_render_stall`; the step fails unless both ran
  and passed). In the recover test one 2 s stall of the WAV driver must not
  cost the gate: the stalled attempt opens it within 60 s of the stall
  (story a00397). In the retry test the first attempt is stalled every 10 s
  on purpose and must be retried (story 8e80f2): one `RETRY` line is
  expected there. A second `RETRY` line in the retry test means that a host
  stall cost its unstalled attempt, which then gets one more unstalled
  attempt (story ad72f1); a miss of that third attempt fails. An attempt
  whose setpoint ramp can no longer end before the gate deadline ends as a
  miss at once (a `gate: slot N target ... the attempt ends as a miss`
  line), except the retry test's stalled attempt, which always runs on to
  its last stall, and except within 5 s after the end of an injected stall,
  while the WAV driver may still be blocked; each miss records how often
  each gate reason broke a run of clean pairs and each target change. Run
  them on an otherwise idle machine. A `RETRY` line or a `skeleton retry` warning outside the
  retry test means that a host stall cost the first attempt of a
  two-client test; it names the stall (the 2 ms monitor, or the WAV driver
  thread's sleep or file write) and when it happened. The tone test's retry
  in `server_runtime` shows as a `RETRY` line and a `server_runtime retry`
  warning. The recover test
  retries only on the 2 ms monitor, since its injected stall fills the
  driver record. In `server_runtime`, an `OVERRUN inject_1500` line is
  expected in every run (the test stalls the WAV driver on purpose); an
  `OVERRUN tone` or `OVERRUN tone_retry` line means that a host stall
  overran the slot ring and cost an attempt of the tone test (story
  afbe54). Each tone attempt (`tone`, `tone_retry`, `inject_300`,
  `inject_1500`) prints a `STALLS` line: the monitor's overshoots, the
  sender's pauses, the WAV driver's worst wake and write, the stall events,
  gaps and breaks, then the longest gap, where it starts after the first loud
  window and the gap limit, the range of `target_ms` and the largest
  `burst_ms` over the attempt's telemetry, and the final `underrun`,
  `rebuffers` and `restarts` (which include the underrun at the tone's end).
  For a gap it then gives the render samples that bracket it on the telemetry
  clock: the last at least the mapping error before the gap and the first at
  least that after it (`none` if there is none), each with its time from the
  gap's start or end, its stream state, `target_ms`, `burst_ms`, `fill_ms`,
  `delta_ppm`, `setpoint_ms` and the three counters. A sample marked `after the tone` is the one read after
  the tone ended: its state and fill are those of the ended stream and its
  counters include the tone's end. The whole-log target range is not the
  target the stream primed to at the gap; the after-sample's `fill_ms` bounds
  that, and the counter change shows which path the gap took. The gap's time
  comes from the WAV: window i is the driver's block i, mapped back from the
  last block's start in the sink's stop record. The printed mapping error (the
  driver's worst wake plus its longest callback and write, plus one 10 ms
  level window) approximately bounds it: several overrunning blocks in a row,
  or the driver's unrecorded lock wait, can exceed it (story 5286d5). The line
  ends with the gap's kind, named from the counter changes across the bracket
  (from 0 without a sample before it), and the `n`, `T` and `U` the limit used
  (story 7fd335): `restart (n)` when `restarts + rebuffers` rose by `n`,
  `chain` when only `underrun` rose, by 2 or more, `single` when it rose by 1,
  `uncounted` when nothing changed and `unknown` without a sample after the
  gap. The gap limit is the cause (50 ms, or the worst monitor overshoot or
  sender pause if longer) plus 30 ms; for a restart kind it is the cause plus
  `(n − 1)·50 ms + n·(P + U + T + P + 2·W)` instead, with `P = W = 10 ms` and
  `T` and `U` the larger `target_ms` and `burst_ms` of the two samples: a
  restart in Streaming (the buffered audio plays to the `Reset`, then the
  stream primes) and a re-buffer from Concealing each prime to the applied
  target. Telemetry is 1 Hz, so a restart anywhere in the bracket is
  credited to the gap. A drained stream that stalls on 50 ms of debt and
  primes again counts only `underrun`, so it shows as `single` or `chain`
  with `n = 0` and keeps the 30 ms (see d89766). A chain or a single
  underrun keeps the 30 ms. Before the first lock, a hold that underruns and
  raises the target now ends in a counted re-buffer (the server's pre-lock
  refill, story dcf2fb), so a sender that a host under all-core load starves
  into 17 ms bursts gives `restart (n)` with the priming term instead of the
  chain that failed 2 of 200 loaded runs in be2d1b's batch; a single 90 ms
  gap at the tone's start is story d89766.
  Measured in a71b96's batch (300 loaded runs on A): 50 attempts with a
  counted re-buffer under a sender pause or monitor overshoot of 10 ms or more
  had a `restart (n)` gap within its limit. Chains remain: 3 of the 300 runs
  had one with no starved sender. Runs 2 (110 ms against 80 ms) and 124 (216
  gaps, passed under a `restart (1)` limit) followed a fill-bound re-prime on
  a wrong fill reading (story 10ae96, SPEC §5.6.3 Limits (2); not reproduced
  in `clock_sim`, origin open); run 21 (90 ms against 80 ms, no re-buffer) was
  before the first lock (story 21ec31). The two
  device-loss tests of `server_runtime` each build one `REOPEN` line (story
  3148b6): the time to Streaming again (session test) or to the reopen, then,
  from the `report_device_lost()` call, the first read of the closed device,
  the lost WAV sink's stop record (as the `SHUTDOWN RECORD` line prints it)
  with its request time on the server's clock and when it was seen, the reopen
  with the service passes then and its time after the end of the stop (request
  plus steps), the mean host tick while the device was away (that time over
  the service passes; `none` without both or with no pass), the poller's
  worst gap between reads (how late its times can be), and, in the session
  test (story 123304): the tone sender's pauses from the request to the end
  and the 2 ms monitor's overshoots over the same window (the monitor starts
  just before the request), each as the count of 10 ms or more, the count of
  20 ms or more and the worst. The sender's record is windowed (from the
  request), so its worst is the worst listed pause, or `worst under 10ms`
  with none; the monitor's record is taken whole, so its worst is exact and
  always a number. Then each telemetry sample with the slot's render state and,
  from its render part, `fill_ms`, `target_ms`, `burst_ms`, the trim
  (`delta_ppm`), `underrun`, `rebuffers` and `restarts` (`none` where
  absent). The session test counts a sample as produced after the reopen
  when its `at_ns` is after the reopen watch's stamp: `monotonic_ns()` at the
  poller's first read of the reopen, late by at most its worst gap.
  It is in the message of every limit of the two tests, and is written
  uncaptured when the time is 4/5 of its limit or more (4 s of 5 s, 2 s of 2.5
  s), with a `::warning title=reopen slow::` line under GitHub Actions, and in
  every run with `LANMIXER_TEST_SHUTDOWN_RECORDS` set, the switch that also
  prints a `SHUTDOWN RECORD` line for every shutdown. The manual
  `manual_device_loss_with_a_bursty_sender` (`#[ignore]`, run alone on an idle
  host) runs the session test's sequence with three sender holds (none, 15 ms
  every 17 ms, 40 ms every 100 ms), five times each, and prints each `REOPEN`
  line and a `BURSTY` table.
* `deny`: `cargo deny check` against `deny.toml` (ubuntu only). A yanked
  crate is a warning on a pull request into `dev` and on a push to `dev`
  (`yanked = "warn"` in `deny.toml`), so a crate yanked upstream does not turn
  every open PR red. It is an error (`-D yanked`) on a pull request into
  `main`, a push to `main`, and every run called from `release.yml` (a tag
  push or a dry run). Vulnerability advisories are an error everywhere.
* `ci-ok`: succeeds only if `check`, `clock-sim`, `pipeline-sim`, `skeleton`
  and `deny` all succeeded.
  **`ci-ok` is the single required check** for merging.

`ci.yml` also has a `workflow_call` trigger so `release.yml` can run the same
jobs on a tagged commit (`ci / check (...)` and so on in that run). Job names
and `ci-ok` are unchanged on pull requests and pushes.

macOS is not part of the PR checks for now: GitHub's macOS runner queue added
15 to 45 minutes and manual reruns to merges. Little macOS-specific code
exists yet: the empty `macos_capture` stub module
(`crates/lanmixer-audio/src/macos_capture.rs`, one doc line) and the aarch64
path of `denormals` (`crates/lanmixer-audio/src/denormals.rs`), which only
this workflow compiles and tests. Instead,
`.github/workflows/macos-nightly.yml` (name `macOS nightly`; jobs
`macos-nightly (check)` and `macos-nightly (skeleton)`) runs the same fmt,
clippy, test, doc and `skeleton` steps on `macos-latest` nightly and on demand
(`workflow_dispatch`); it is not part of `ci-ok`. The steps of its two jobs
mirror the jobs of the same id in `ci.yml`; change both files together.

A PR that touches `cfg(target_os = "macos")` or `cfg(target_arch =
"aarch64")` code dispatches the workflow on its branch, `gh workflow run
"macOS nightly" --ref <branch>`, and cites the run in the PR. Before the M4
epic starts, check that the latest nightly on `dev` is green (`gh run list
--workflow "macOS nightly" --branch dev --limit 1`); story b1a48d (macOS
nightly red: no-alloc failure in render_host tests) tracks the current red
nightly.

`macos-latest` becomes a required PR check again (in `ci.yml` and `ci-ok`)
when the M4 epic (macOS backend, stories 7fcbfa and af9a82) starts.

Typical run time with a warm `Swatinem/rust-cache` (PR #18, run 46694102020,
2026-12-01): `check` took about 36 s on macos-latest, 52 s on windows-latest
and 60 s on ubuntu-latest; `deny` about 33 s. Time spent waiting for a runner
is not included: the macOS runner has queued for over 15 minutes before. A
cold cache (first run for a new `Cargo.lock`) takes longer.

## Fuzzing

`fuzz/` is a standalone cargo-fuzz crate (own `[workspace]` and
`Cargo.lock`, not a member of the root workspace) with three targets:
`udp_decode` (`packet::decode` plus re-encode equality), `control_frames`
(`FrameDecoder` gives the same result under any chunking, and poisons after
an error) and `control_payload` (`decode_payload` then `encode_payload` round
trip). Seeds live in `fuzz/seeds/<target>/`; `fuzz/corpus/` and
`fuzz/artifacts/` are gitignored.

Fuzzing needs a Linux nightly toolchain; do not try it with MSVC on Windows.
Run it in Docker, with the target directory inside the container. The image
is pinned by digest for reproducibility, but its default nightly is not the
one CI uses: `nightly-2026-11-30` (`FUZZ_NIGHTLY` in
`.github/workflows/fuzz.yml`) is installed explicitly and selected through
`RUSTUP_TOOLCHAIN`, and cargo-fuzz is `0.13.2` as in CI. Bump the toolchain
and cargo-fuzz versions here and in the workflow together.
`rust-toolchain.toml` pins stable, which is why `RUSTUP_TOOLCHAIN` is needed.

```
docker run -d --name lanmixer-fuzz -v "$PWD:/work" -w /work \
  -e CARGO_TARGET_DIR=/tmp/target -e RUSTUP_TOOLCHAIN=nightly-2026-11-30 \
  rustlang/rust:nightly@sha256:270d50d82026a9c5254059823901e47b9afb9b96898c646718b103a69079da97 \
  sleep infinity
docker exec lanmixer-fuzz rustup toolchain install nightly-2026-11-30 --profile minimal
docker exec lanmixer-fuzz cargo install cargo-fuzz --locked --version 0.13.2
git rev-parse HEAD
docker exec lanmixer-fuzz rustc -V
docker exec lanmixer-fuzz sh -c 'mkdir -p fuzz/corpus/udp_decode && cargo fuzz run udp_decode fuzz/corpus/udp_decode fuzz/seeds/udp_decode -- -max_total_time=600'
docker rm -f lanmixer-fuzz
```

Run `git rev-parse HEAD` on the host: git inside the container can refuse the
bind-mounted `/work` as unsafe. Keep these two lines (the commit and the
compiler) with the log when a fuzz run is cited as evidence.

On Windows, run these from PowerShell (use `${PWD}` for `$PWD`, and a
backtick instead of the trailing `\` to continue lines), or from Git Bash with
`MSYS_NO_PATHCONV=1` set so it does not rewrite `/work` and `/tmp/target`
into Windows paths. Git Bash also needs the mount source as a Windows path
when the repository is under a temp or symlinked directory (`$(pwd -W)`).

Pass the corpus directory first (libFuzzer writes new inputs into the first
directory, and it must exist) and the committed seeds second. Substitute
`control_frames` or `control_payload` for the target. A crash is saved under
`fuzz/artifacts/<target>/`; reproduce it with
`cargo fuzz run <target> <artifact>`.

Seeds are generated from the codec, not hand-made. After a codec change,
regenerate them with
`LANMIXER_REGEN_FUZZ_SEEDS=1 cargo test -p lanmixer-protocol --test fuzz_seeds`;
with the variable unset (only the exact value `1` regenerates) the same test
fails if a committed seed is stale.

`.github/workflows/fuzz.yml` runs each target for 60 s, on a pinned dated
nightly, on pull requests into `dev` and `main` and on pushes to `dev`, when
`crates/lanmixer-protocol/**`, `fuzz/**` or `.github/workflows/fuzz.yml`
changes.
It also runs `cargo fmt --check` and `cargo clippy` for `fuzz/`. It is
advisory and not part of `ci-ok`.

`libfuzzer-sys` is licensed `(MIT OR Apache-2.0) AND NCSA`. NCSA is not in the
`deny.toml` allow list and is not added: `fuzz/` is unshipped tooling, outside
the `cargo deny` scope (cargo-deny only sees the root workspace).

## Release process

Releases are cut by `.github/workflows/release.yml` (name `Release`) when the
human pushes a tag `vX.Y.Z`. The workflow never creates or moves tags and
uses no secrets other than `GITHUB_TOKEN`.

1. Cut `release/vX.Y.Z` from `dev`.
2. Bump the crate versions to `X.Y.Z` (the `lanmixer` package version must
   equal the tag) and commit the updated `Cargo.lock` with the bump.
   Run `cargo deny check -D yanked` on the release branch before the release
   PR, and fix a yanked crate there with `cargo update -p <crate>`: the
   release PR and the tag run fail on a yanked crate.
3. Run `skald release X.Y.Z`. It writes the `## X.Y.Z` section of
   `CHANGELOG.md`, which becomes the GitHub Release body.
4. Open a PR from `release/vX.Y.Z` to `main` (Gate 3, PLAN.md section 3);
   Fable reviews it.
5. **Only the human merges it** (merge commit).
6. The human pushes an annotated tag on the merge commit:
   `git tag -a vX.Y.Z -m vX.Y.Z <merge-commit> && git push origin vX.Y.Z`.
7. Merge `main` back into `dev` through a PR (`dev` is protected: PR
   required, merge commits only, strict `ci-ok`; no direct push). Cut
   `chore/merge-back-vX.Y.Z` from `dev`, merge `main` into it, then open a
   PR from that branch to `dev`. Do not open a PR from `main` to `dev`
   directly: with strict `ci-ok` it only merges if `dev` has not moved, and
   "Update branch" would merge `dev` into protected `main`. Do this before
   the next release is cut.

Do not pre-create a draft release for the tag; the workflow deletes any draft
release for the tag before it creates its own.

What the workflow does on a tag push: `plan` rejects anything but a strict
`vMAJOR.MINOR.PATCH` tag, requires the tagged commit to be on the first-parent
history of `origin/main`, the `lanmixer` package version to equal the tag, and
a non-empty `## X.Y.Z` section in `CHANGELOG.md`. Then the full `ci.yml` job
set runs on the tagged commit. For `v0.1.*` the release is notes only. From
`v0.2.0` a Windows build (`cargo build --release --locked`) produces
`lanmixer-vX.Y.Z-x86_64-pc-windows-msvc.zip` (exe, LICENSE, README,
THIRD-PARTY-NOTICES.txt) and `SHA256SUMS`; the release is created as a draft,
the assets are uploaded, then it is published. The exe is not code-signed.
From `v0.2.1` the zip and `SHA256SUMS` carry a GitHub build-provenance
attestation, made and verified by the `attest` job before `release` can run
(`v0.2.0` has none).

The notices file is made on every run by the `notices` job, which `build`
needs; it is never committed. The job installs `cargo-about` with
`cargo install --locked cargo-about --version =0.9.3 --features cli` (the
`cli` feature is what builds the binary; the repository's pinned toolchain
builds it), then runs `cargo about generate`
with `about.toml` and the plain-text template `about.hbs` over the locked
dependency graph of the `lanmixer` package for `x86_64-pc-windows-msvc`. It
fails the run if a licence is missing or not accepted, or if a crate from
`cargo tree -p lanmixer -e normal` is not listed, and `build` refuses to
package without the file, so a failure stops the release before anything is
created. To raise the tool version, change `=0.9.3` in `release.yml`, run the
generation locally and check the output. `accepted` in `about.toml` and
`allow` in `deny.toml` are the same list and change together. The `windows*`
crates need `clarify` entries in `about.toml` (their licence file is not found
automatically); when their version is raised, generation fails if the file
changed, and the checksum there is updated. To generate the
file locally, install the tool as above and run `cargo about generate
--locked --fail -m crates/lanmixer/Cargo.toml -c about.toml -o
THIRD-PARTY-NOTICES.txt about.hbs` from the repository root (the workflow
then normalizes the file to LF line endings and fails if a CR byte is left;
some upstream licence texts are CRLF).

Before the PR from `release/vX.Y.Z` to `main` is merged, dry-run the workflow
on that branch (never publishes):

```sh
gh workflow run release.yml --ref <branch> -f version=X.Y.Z
```

`plan`, `ci`, `notices` and `build` run; `attest` and `release` are skipped,
so a dry run creates no public attestation. The `attest` job is first proved by
the real release run, whose in-workflow verify step stops the release before
the draft is created if it fails. The
repository-state checks (main ancestry, Cargo version, CHANGELOG section) only
warn, because the ref is not a release commit. The run uploads the `notices`
artifact (`THIRD-PARTY-NOTICES.txt`) and the `dist` artifact (the zip and
`SHA256SUMS`); the zip must contain exactly the four files, including
`THIRD-PARTY-NOTICES.txt`.

Verify a download (PowerShell), with the zip and `SHA256SUMS` in one folder:

```powershell
$want = (Select-String -Path SHA256SUMS -Pattern 'windows-msvc.zip').Line.Split(' ')[0]
$got = (Get-FileHash lanmixer-vX.Y.Z-x86_64-pc-windows-msvc.zip -Algorithm SHA256).Hash.ToLower()
$want -eq $got
```

or `sha256sum -c SHA256SUMS` on Linux or Git Bash.

To check where a download came from, use the GitHub CLI (needs network
access):

```sh
gh attestation verify lanmixer-vX.Y.Z-x86_64-pc-windows-msvc.zip --repo stevenpickles/lanmixer --signer-workflow stevenpickles/lanmixer/.github/workflows/release.yml --source-ref refs/tags/vX.Y.Z
```

This proves the file was built by this repository's release workflow from
that tag. It works for releases from `v0.2.1`; `v0.2.0` has no attestation.

### Recovering from a failed release

The release job creates a draft, uploads assets, then publishes. If a run
fails part-way, a draft release may be left behind; nothing is public.

- Fix the cause, then re-run the failed `Release` run.
  - "Re-run failed jobs" (`gh run rerun <run-id> --failed`) keeps the jobs
    that passed and uses their workflow artifacts: `release-notes` (every
    release) and, from `v0.2.0`, `notices` and `dist`. Each is kept 7 days
    (`retention-days: 7` in `release.yml`).
  - After 7 days, or whenever an artifact is gone, use "Re-run all jobs"
    (`gh run rerun <run-id>`): `plan`, `ci`, `notices` and `build` run again
    and make the artifacts again. It does not need the old artifacts.
  - If a flaky CI job failed the tag run, "Re-run failed jobs" is the fix.
    Nothing is published before the `release` job, so there is never a
    reason to touch the tag for this.
  - Only if the run can no longer be re-run at all (GitHub allows re-runs
    for 30 days after the first attempt): the human deletes the tag on the
    remote and pushes it again on the same commit
    (`git push origin :refs/tags/vX.Y.Z`, then `git push origin vX.Y.Z`),
    which starts a new run. This is not "moving" the tag: it points at the
    same commit.
  - Before creating the release the job deletes a leftover draft for the
    tag (never the tag itself) and carries on.
- If a published release for the tag already exists, the job fails on
  purpose. Delete or edit that release by hand if it is wrong.
- If the job fails with "The tag moved; not releasing.", the tag now points
  at a different commit than the one the run was triggered for.
- If the job fails with "Tag vX.Y.Z does not resolve to a commit.", the tag
  was re-created pointing at something that is not a commit (a tree or
  blob, or a tag of a tag). This is not a moved tag.
  For both: do not move tags to force it through. Delete the bad tag and
  push a new one (a new patch version if the old one was ever public),
  after fixing what changed it.
- A re-run that rebuilds makes a new zip with a new digest and a new
  attestation. Dry runs make no attestation. An earlier build of
  the same tag that was never published (for example before a re-run) also
  passes: it is a genuine build of that tag whose file was simply not
  released.
- The tag is never deleted by the workflow. Removing a tag is a manual,
  deliberate step.
