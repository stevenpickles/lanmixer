# lanmixer — Project Plan

Status: **v1, approved** (Skald story `d10f08`; decisions in §8).
The preliminary technical spec lives in story `d10f08`; it becomes
`docs/SPEC.md` (with the amendments in §6) as the first M0 story.

This plan runs lanmixer as an open-source project on GitHub
(`stevenpickles/lanmixer`, public), with work tracked in Skald and carried
out by AI agents under human supervision. It was refined by an adversarial
Fable review; that review's findings are folded in below.

---

## 1. Repository & Branching Model

| Branch | Purpose | Merges in from | Protected |
| :--- | :--- | :--- | :--- |
| `main` | Released code only. Every first-parent merge on `main` is a tagged release `vX.Y.Z`. | `release/vX.Y.Z` | yes |
| `dev` | Integration branch; GitHub default branch. Always green in CI. | `feature/*`, `fix/*`, `chore/*` | yes |
| `feature/<story-id>/<slug>` | One Skald story per branch (e.g. `feature/a3f2c1/udp-packet-codec`). | — | no |
| `chore/skald-<topic>` | Backlog grooming: new stories, splits, re-prioritization. | — | no |
| `release/vX.Y.Z` | Version bump, `skald release`, changelog. | `dev` | no |

* **Merge commits only** (no squash, no rebase-merge). Squash loses
  per-commit `Skald-Story:` trailers; rebase rewrites SHAs cited in notes
  and checked by `skald audit`.
* Story file changes ride in the same commit as the code they describe,
  with a `Skald-Story: <id>` trailer (see `.skald/AGENTS.md`).
* After a release merges to `main`, `main` is merged back into `dev`.
* Branch protection: required status checks (CI). The orchestrator merges to
  `dev`; only the human merges to `main`. Do **not**
  require approving reviews: agent reviews post from the owner's account and
  cannot approve.

## 2. Work Tracking (Skald)

* Skald (`.skald/`) is the single source of truth. GitHub Issues are for
  external reports; triaged issues become Skald stories citing the issue URL.
* Facets:
  * `epic:` — `m0-project`, `spikes`, `m1-foundation`, `m2-windows`,
    `m3-linux`, `m4-macos`, `m5-ui`, `post-1.0`.
  * `release:` — M0 + spikes S1 and S4 + M1 → `0.1.0` (tag only, no binaries),
    M2 → `0.2.0` and `0.2.1`, M3 + spike S3 → `0.3.0`, M4 + spike S2 → `0.4.0`,
    M5 → `1.0.0`.
    `0.2.0` is the first part of M2 (human decision 2026-12-04, story
    `9e27ae`): WASAPI playback on A and loopback capture on C, checked by
    the human hearing C through A's DAC. `0.2.1` completes M2 and its
    SPEC §7 exit gates (invalidation recovery, `--list-devices`, format
    changes, latency tool, network hardening, 1 h soak).
  * `model:opus` / `model:sonnet` / `model:fable` / `owner:human` — who
    picks it up (`skald next --tag model:opus`).
  * `hw:win-a`, `hw:win-c`, `hw:linux-d`, `hw:mac-b` — needs a run on that
    physical machine.
  * `lane:workspace` — serializes stories that touch root `Cargo.toml` /
    `Cargo.lock`.
* Every story has `## Acceptance` as a checklist; workers tick items only
  after verifying them.
* M2–M5 stories are intentionally coarse. Each must be split and pass
  Gate 1 at claim time, before a worker is spawned.

## 3. Agent Roles & Review Gates

| Role | Model | Responsibility |
| :--- | :--- | :--- |
| Orchestrator | Opus (main session) | Claims stories, spawns workers, opens PRs, runs gates, keeps Skald consistent. |
| Worker (hard) | **Opus** | `unsafe` FFI (WASAPI/COM, CoreAudio/ObjC, PipeWire), DSP/clock math, ingest, concurrency, runtime orchestration, trait design. |
| Worker (well-specified) | **Sonnet** | Codecs with a fixed spec, config/CLI, CI, docs, packaging, test utilities, HTTP API plumbing. |
| Reviewer | **Fable** | Gate 1 (feature review before kickoff), Gate 2 (every merge to `dev`), Gate 3 (`release/*` → `main`). |
| Human | Steven | Answers Skald questions, runs `hw:*` verification, merges `release/*` → `main`. |

### Gate 1 — Feature review before kickoff
All stories were moved to Ready by the human's decision (§8 Q3), so Gate 1
runs at **claim time**, before a worker is spawned. A Fable agent reviews the
story's requirements and acceptance criteria against `SPEC.md` and the §5
rubric. Coarse M2–M5 stories are split first. Required changes go into the
story body, and the verdict is a `--kind decision` note authored `fable`.
These story edits are committed on the feature branch. Problems the
reviewer cannot resolve become `--kind question` notes for the human, and
the story waits.

### Gate 2 — Adversarial review of every merge to `dev`
1. Worker finishes on `feature/<id>/<slug>`, moves the story to Review.
2. Orchestrator opens the PR. CI must be green (bootstrap exception: PRs
   merged before the CI story `01a000` lands have no CI to run).
3. A **fresh** Fable context reviews the diff, the story, and the CI results.
   It is not given the worker's handoff claims. Findings are *blocking* or
   *non-blocking*.
4. Blocking findings are fixed on the same branch and reviewed again by a new
   Fable context. After **two** failed fix rounds, the orchestrator raises a
   `--kind question` for the human.
5. Non-blocking findings go into **one** triage story per PR.
6. The review summary is posted as a PR comment and a Skald note.
7. `hw:*` FFI stories also need a **pre-merge hardware smoke run**. The human
   runs the CI artifact (`lanmixer selftest` once it exists) on the named
   machine. The output is pasted as a Skald note using the template in
   `docs/hw-report-template.md`.
8. After a clean review and green CI, the orchestrator moves the story to
   Done as the last commit on the branch (a story-file-only commit; any other
   change after review needs re-review) and merges the PR into `dev` with a
   merge commit (§8 Q2).

### Gate 3 — `release/*` → `main`
Fable reviews the whole `main...release/vX.Y.Z` diff. It checks
cross-story interactions, RT-safety across module boundaries, the full
`unsafe` audit, changelog accuracy, and that `skald release --dry-run` is
clean. Milestone exit gates (SPEC §7) are judged here, including the
milestone soak reports.

### Worker protocol
1. The orchestrator claims the story (`skald claim <id> --as <worker>`). It
   creates `feature/<id>/<slug>` from `dev` and spawns the worker in an
   isolated git worktree, passing the `skald resume <id>` output.
2. The worker implements and runs `cargo fmt --check`,
   `cargo clippy --workspace --all-targets -- -D warnings` and
   `cargo test --workspace`. It ticks acceptance items, writes a handoff note
   and moves the story to Review. It files discovered work as new stories
   and does not expand scope.
3. The orchestrator pushes, opens the PR and runs Gate 2.

## 4. Quality Bar & Tooling

* Rust stable, edition 2024. MSRV is pinned in `rust-toolchain.toml` and
  `workspace.package.rust-version`.
* CI runs on `windows-latest` and `ubuntu-latest` for every PR.
  `macos-latest` (arm64) runs nightly and on demand (`macos-nightly.yml`)
  until M4; it returns to the PR checks before story `7fcbfa`.
  Each runner does `fmt --check`, `clippy -D warnings`, `test`,
  `doc -D warnings` and `cargo-deny` (licenses + advisories). The Linux
  runner installs `libpipewire-0.3-dev` and clang (bindgen).
* `[workspace.dependencies]` and `[workspace.lints]` live at the root. Crate
  and module stubs are created up front, so later stories rarely touch root
  manifests.
* `unsafe_code = "forbid"` in `lanmixer-protocol` and `lanmixer-dsp`. In FFI
  crates: `unsafe_op_in_unsafe_fn`, `clippy::undocumented_unsafe_blocks`,
  and a panic in any OS callback must abort (`catch_unwind` → abort, and
  `panic = "abort"` in release).
* `clippy::unwrap_used` is on in protocol and binary crates (tests exempt).
* **RT-safety is tested.** DSP, ingest and mixer process paths run under a
  no-alloc test harness. The harness only catches allocation, so review
  still covers locks and syscalls.
* Signal-quality claims are measured with shared FFT and THD+N test
  utilities, not eyeballed.

## 5. Adversarial Review Rubric

SPEC §8 verbatim, plus:
* Acceptance criteria are verified by tests or recorded hardware runs, not
  just claimed.
* No scope creep. Discovered work is filed as stories.
* Changes to public APIs or traits are justified and reflected in
  `SPEC.md`.
* Commit hygiene: `Skald-Story` trailers, and the story file is updated in
  the same commit.

## 6. Spec Amendments (to fold into SPEC.md v1)

Items marked **[D]** were human decisions; all were approved (§8). The rest are corrections.

1. **[D] Latency goal.** Shared-mode WASAPI is common, and many USB DAC
   drivers report a 10 ms minimum engine period. With 10 ms bursts in and
   10 ms pulls out, sub-10 ms end-to-end is not achievable. Approved: the
   headline becomes "lanmixer adds ≤ N ms over local playback", with N set
   by spike S1. The per-client buffer target becomes adaptive:
   `max(configured, observed_burst + render_period + 2 ms)`. That works out
   to roughly 22 ms at 10/10 ms periods and roughly 8 ms at 128-frame
   periods. The `6.0` default is removed.
2. **"Bit-perfect"** becomes *lossless uncompressed transport*. Bits are
   exact on the wire only; ASRC, gain and the limiter run afterwards.
3. **Clock recovery must be timestamp-based.** A fill-level EMA beats
   against block I/O (480-frame loopback, 1024-frame PipeWire quantum) and
   makes the PI loop warble. The fix is a DLL on each side (packet arrival
   and render callback against cumulative frames) that computes fill at a
   common instant, including the ASRC fractional phase. Trim clamps at
   ±500 ppm in tracking and ±2000 ppm during acquisition, with a slew limit.
   The sign convention is fill above target ⇒ consume faster.
4. **[D] Header gets a media timeline.** Replace per-packet `sample_rate`
   (it is already in the control plane) with `frame_index: u32`
   (wrapping). Use one `reserved` byte for `stream_epoch: u8` to resolve
   the race between TCP `FormatUpdate` and UDP. High rates split evenly
   (192 kHz: 2 × 96 frames).
5. **[D] Drop the silence gate and SILENCE heartbeats in v1.** 48 kHz stereo
   f32 is about 3 Mbit/s, which is trivial on 10 GbE, while gating unlocks
   the clock loop. The WASAPI silence stall is solved only by a silent
   `IAudioClient3` render keepalive on client C. That also shrinks the
   loopback period. Never add a timer-clocked fallback.
6. **[D] Resampler.** Mandate polyphase windowed-sinc, Kaiser window, about
   64 taps, with cutoff scaled when downsampling. Remove the Catmull-Rom
   option: its HF droop varies with fractional phase, and it has no
   anti-aliasing. Whether to use `rubato` or a custom implementation is
   decided in spike S4.
7. **Stream ingest is its own component.** It handles seq and `frame_index`
   tracking, exact-length gap fill, dropping late or duplicate packets
   (an SPSC ring cannot reorder), reset and re-prime. PLC fades run in the
   consumer at a low watermark. A data-plane stall fades at 50 ms and frees
   the slot at 3 s.
8. **Slot lifecycle.** Pre-allocate `max_clients` slots at the maximum
   rate × channels. Connect, disconnect, reset and format change move
   through a generation-counter state machine, with no allocation or locks
   on the render thread.
9. **Numerics.** Sanitize at ingest on the network thread, before the ASRC
   history. Map NaN/Inf to 0 and clamp finite values to ±4.0. Set FTZ/DAZ
   on DSP threads.
10. **Limiter.** Sample-peak, stereo-linked, zero lookahead, instant attack,
    about 100 ms release, then a final hard clamp at the ceiling. Not
    "true-peak".
11. **RT rule wording.** "No allocation, no locks, no unbounded blocking" on
    audio threads. WASAPI event loops do make bounded waits. CoreAudio and
    PipeWire callbacks only push into an SPSC ring, and a separate sender
    thread does `sendto`. The network receive thread is in the latency path
    and gets elevated priority.
12. **Windows output** renders in the device mix format, which may have
    more than 2 channels or be `WAVEFORMATEXTENSIBLE`. Clients handle
    default-device and format changes by sending `FormatUpdate`. DSCP is
    best effort; Windows may ignore `IP_TOS` without a QoS policy, and the
    docs say so.
13. **PipeWire** requests `node.latency` of about 128/rate; a hardware-less
    sink is timer-clocked at the 1024 quantum by default. Releases link
    libpipewire dynamically.
14. **macOS Process Tap** needs `NSAudioCaptureUsageDescription`, provided
    by an embedded `__info_plist` or a `.app` bundle, and at least ad-hoc
    signing. TCC denial produces silent zeros, so this must be detected.
    It may break "single binary" on macOS; spike S2 decides.
15. **Security / threat model.** The trusted LAN is stated explicitly.
    `session_id` is random; `client_id` is bounds-checked; UDP source IP
    must match the control peer. Control frames are capped at 4 KiB, with
    read timeouts and a cap on connections before hello. The M5 HTTP API
    checks Host and Origin and accepts only JSON (CSRF and DNS rebinding).
    PSK/HMAC is post-1.0.
16. **Workspace.** Root `tests/` does not work with a virtual manifest.
    Integration tests live in `crates/lanmixer/tests/`. The SPEC §7 M1
    item 5 simulations live in `crates/lanmixer-dsp/tests/`.
17. **[D] FTZ/DAZ is the first `unsafe` in a shipping crate.**
    `lanmixer_audio::denormals` sets MXCSR FTZ/DAZ (x86-64) or FPCR.FZ (aarch64) with `asm!` at the
    top of every render callback and leaves them set on that thread. Rust
    assumes the default floating-point environment, so this is a
    deliberate deviation (UB by Rust's rules). Accepted by the project
    owner on 2026-12-01 (story 5380bb) as standard real-time audio
    practice and as SPEC §5.2 requires. The practical exposure is that
    compile-time folding of subnormals may differ from runtime results.
    It is no longer the only `unsafe`: the WASAPI/COM FFI of the Windows
    backends (`win_common`, `win_playback`, story 9e27ae; `win_capture`,
    story 534d97) is the second
    group, also in `lanmixer-audio`, every block with a `// SAFETY:`
    comment.

### Numeric thresholds (for SPEC §5/§7)
* **ASRC quality.** For a 997 Hz tone at −1 dBFS, THD+N must be ≤ −100 dB
  (20 Hz–20 kHz) for both 48k+100ppm→48k and 44.1k→48k. A 19 kHz tone must
  reach ≤ −90 dB. Passband ripple ≤ 0.1 dB to 20 kHz. For 96k→48k, aliases
  must be ≤ −90 dB.
* **Clock loop dynamics.** About 1 Hz bandwidth during acquisition and
  0.05–0.1 Hz while tracking, with ζ ≈ 0.7–1.0. It must lock within 10 s;
  after lock, trim must be within ±5 ppm of the true drift and slew must
  stay ≤ 10 ppm/s.
* **Buffer fill.** After lock, the filtered fill stays within ±0.5 ms of
  target. Raw fill never drops below 1 block or reaches capacity. There are
  zero underruns or overruns after a 10 s warm-up.
* **Loss recovery.** Output stays finite with |out| ≤ ceiling. Concealment
  edges are no steeper than a 2 ms ramp of the signal peak. Fill returns to
  within ±0.5 ms inside 5 s without the trim hitting the clamp.
* **Test durations.** CI simulates 60 s per scenario, except the
  pause/resume run (at least 120 s, SPEC TH-16). A nightly or
  `#[ignore]` run simulates 1 h. On hardware, the M2 soak is 1 h and the M4
  soak is 4 h.

## 7. Work Breakdown

The full backlog is in Skald (`skald ls --all`, `skald epics`). Summary:

* **M0 — project** (`epic:m0-project`): SPEC.md v1, repo hygiene,
  workspace skeleton, CI, branch protection (human), release workflow.
* **Spikes** (`epic:spikes`). S1 and S4 reported in M0 (they finished before
  the M1 DSP stories passed Gate 1). S3 reports in M3 (0.3.0) and S2 in M4
  (0.4.0), each before the capture stories of its milestone pass Gate 1.
  * S1 WASAPI probe: engine periods, loopback chunk sizes with and without
    the keepalive, effect of volume, callback jitter.
  * S2 macOS Process Tap feasibility: CLI vs bundle, TCC under launchd.
  * S3 PipeWire quantum probe.
  * S4 clock-recovery and ASRC design note with simulation: `rubato` vs
    custom, DLL parameters.
* **M1 — foundation** (`epic:m1-foundation`):
  * Test infrastructure: analysis utilities, no-alloc harness, fuzz
    targets.
  * Protocol: packet codec + packetizer, control framing, config + CLI.
  * Audio: traits + block-I/O mock.
  * DSP: ring + channel strip, windowed-sinc resampler, DLL/PI clock
    recovery, stream ingest + PLC, bus + limiter, slot lifecycle.
  * Integration tests, telemetry counters, and a **walking skeleton**: mock
    client → localhost UDP → server → WAV sink, on Windows and Linux in the
    PR checks and on macOS in the nightly workflow.
* **M2 — Windows**: WASAPI playback, invalidation recovery, loopback +
  keepalive, `--list-devices`. Also the server control sessions, UDP
  demux, render integration, the client runtime, FormatUpdate handling, a
  latency measurement tool, and a 1 h C→A soak (human).
* **M3 — Linux**: PipeWire sink capture, multi-client mismatched-rate
  validation (human).
* **M4 — macOS**: Process Tap capture, signing/notarization, service
  templates, 4 h four-machine soak (human).
* **M5 — UI**: mDNS discovery, HTTP/WS API, tray UI, final review (Fable).
* **Post-1.0**: PSK/HMAC authentication.

## 8. Decisions (recorded on story `d10f08`)

1. License: **MIT**.
2. The orchestrator **may merge PRs into `dev`** after a clean Gate 2 and
   green CI, and may move stories to Done itself. `release/*` → `main`
   still needs the human's merge.
3. All backlog stories move to **Ready** now. Gate 1 runs at claim time.
4. All [D] amendments in §6 are **approved**: latency headline, header
   `frame_index`/`stream_epoch`, no silence gate, windowed-sinc only.
