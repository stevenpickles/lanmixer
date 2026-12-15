# Clock recovery and ASRC: design note (spike S4)

> **Superseded in part.** `docs/SPEC.md` (folded by Skald story `e103f6`)
> and the binding corrections recorded on `e103f6` supersede §8.6, §8.7,
> §8.9 and §8.10 of this note. Implement against SPEC.md, not §8.

Skald story `f5826f`. This note decides the values that SPEC.md marks
`TBD (spike S4)`: OI-4 (DLLs), OI-5 (PI loop) and OI-6 (ASRC), plus the
look-ahead `H` that §5.5.1 needs. It is backed by a simulation in
`spikes/s4-clock-asrc/`. SPEC.md is **not** edited here. The last section,
"Proposed SPEC changes", gives replacement text for a later fold story.

All numbers below come from the committed tables in
`spikes/s4-clock-asrc/results/` (`asrc.md`, `clock.md`, one CSV per table).
The commands in §1 regenerate them from fixed seeds.

**Revision 2** answers Gate 2 round 1 (CHANGES REQUIRED). The ASRC and
the analyzer were accepted and are unchanged, apart from the TH-4 20–24 kHz
column, checked indexing and a throughput benchmark. The clock-recovery
part is reworked:

* **B1.** The round-1 "information limit" was the Gaussian least-squares
  bound. The simulated jitter is one-sided, and a min-delay estimator beats
  that bound. This revision adds a min-delay prefilter to both DLLs. It
  separates ramp lag from jitter noise, replaces the 3 s blend with a direct
  switch at lock, adds ramp rows and the deployed C336/B336 configuration to
  the jitter grid, and reports the acquisition wobble.
* **B2.** The round-1 "effective target" is withdrawn. `target_ms` itself
  gets hysteresis (§4.8): a fast rise, a bounded-time fall, and headroom
  scaled to the observed jitter. TH-10 and TH-15 are measured against
  `target_ms`. Burst-size step scenarios are added.

## 0. Summary

**Decisions**

* **ASRC: custom polyphase windowed-sinc, not rubato.** N = 64 taps per
  phase, L = 256 phases with linear interpolation between them, Kaiser
  window. β and the cutoff follow from a stopband rule (§3.2). Look-ahead
  `H = ceil(N · max(1, fs_in/fs_out) / 2)`, which is 32 input frames for
  fs_in ≤ fs_out. rubato cannot expose φ (decisive under Gate 1 decision 5),
  has no Kaiser window, and fails TH-3 at 64 taps.
* **DLLs** (both sides, per-unit-time 2nd order, f3dB 0.05 Hz, ζ 0.7):
  * least-squares start-up gains, which end by themselves at about
    4/K1 = 18.6 s;
  * a 0.5 ms burst merge on the arrival side;
  * a **min-delay prefilter**: in each window of min(16 bursts, 0.1 s), only
    the earliest point updates the DLL;
  * a shift (not a re-seed) after a timeline reset.
* **PI.** Acquisition: f3dB 1.0 Hz, ζ 0.8. Tracking: designed at 0.065 Hz,
  ζ 1.2, with a 1 s error low-pass; measured, 0.085 Hz and an equivalent
  ζ of 0.91. Clamps 2000 / 500 ppm, slew 20000 / 8 ppm/s.
* **Lock.** At least 0.5 s in acquisition, |e| ≤ 0.01 ms (0.5 s average),
  and DLL rate standard error ≤ 2.5 ppm, all held for 0.5 s. At lock, the
  trim switches straight to the DLL rate ratio, with no blend.
* **`target_ms`** (proposed §5.6.4): the §5.6.4 requirement plus a headroom
  of max(1 ms, 1.5 × jitter excess). It rises at once and falls after
  20 s below twice the headroom. Any change after lock re-acquires, and a
  rise over 2 ms re-buffers.
* **Jitter budget** (§4.7): arrival ≤ 0.6 ms p99 (from S1's 115–125 µs rms
  wake residual on A; the arrival path through C is still unmeasured, story
  `9ccfe2`), and render timestamps ≤ 0.1 ms p99 (the device clock
  position). 1.0 ms p99 arrival is the conservative case.

**Threshold results**

All matrix figures are over 96 scenarios of 60 s with render jitter
0.1 ms p99.

| ID | At budget (arrival 0.6 ms p99) | Conservative (arrival 1.0 ms p99) | Notes |
| :--- | :--- | :--- | :--- |
| TH-1 | **pass**, −118.9 dB worst (fixed ratio, N = 2^20) | same | |
| TH-1, loop-driven | **pass** with a ±2 Hz notch (−116.1 dB worst at 997 Hz). Close-in level (0.55–2 Hz): −87.8 dBc | | With the ±12-bin notch: −87.8 dB, which is **fail** as written (§6.8) |
| TH-2 | **pass**, −106.2 dB (fixed). Loop-driven with ±2 Hz notch: −93.0 dB | | Loop-driven close-in at 19 kHz: −62.0 dBc |
| TH-3 | **pass**, 0.0003 dB | | |
| TH-4 | **pass in band** (−139.9 dB). 20–24 kHz: −18.2 dB | | **fail** as literally worded. N = 80 meets that wording (−110.6 dB) |
| TH-5 | **pass**: acq 1.03 Hz / ζ 0.79; trk 0.085 Hz / ζ 0.91 | | |
| TH-6 | **96/96**, worst 9.9 s, median 5.7 s | 91/96, worst 11.7 s | first draft: 32/96 at 1.0 ms |
| TH-7, constant drift | **80/80**, worst 4.8 ppm (thin margin) | 76/80, worst 7.4 ppm | |
| TH-7, 1 ppm/s ramp | 11/16; worst 7.0 ppm peak, 3.1 rms | worst 9.5 / 3.3 | bound a·T_h/2 = 9.3 ppm (§4.5) |
| TH-8, 9, 11, 12 | 96/96 | 96/96 | |
| TH-10 (against `target_ms`) | **96/96**, worst 0.055 ms | 96/96, 0.060 ms | `target_ms` is the proposed hysteresis target |
| TH-15 | **pass**: 0.02 s, no clamp | | 200 ms dropout, measured against `target_ms` |
| Deployed C336/B336 | **all pass** (6 drifts, including the ramp) | all pass | §6.4 |

**Costs and open points**
* Latency: the hysteresis headroom keeps the fill up to 3.9 ms (budget) or
  5.0 ms (conservative) above the as-written §5.6.4 requirement.
* Acquisition trim wobble: rms |δ − d| before lock has a median of 483 ppm
  and a worst case of 1279 ppm. The worst scenario sits at the clamp for
  26 % of its acquisition blocks (§6.3). That is up to ±3.5 cents of pitch
  movement for the first ≈ 6 s of a stream.

## 0.1 Proposed threshold changes (detail in §8.10)

| ID | Proposal | One-line justification |
| :--- | :--- | :--- |
| TH-1 | Add: loop-driven THD+N at N = 2^20 with a ±2 Hz notch ≤ −100 dB, and close-in level (0.55–2 Hz) ≤ −80 dBc at 997 Hz | The ±0.55 Hz notch counts loop wow (−87.8 dBc). ±2 Hz still sees the 4.8 Hz ASRC products |
| TH-2 | Add the loop-driven run with a ±2 Hz notch ≤ −90 dB. Close-in ≤ −54 dBc at 19 kHz | FM sidebands scale with f0: 20·log10(19000/997) = 25.6 dB above the 997 Hz limit; measured −62.0 dBc |
| TH-4 | Measure aliases landing in 20 Hz–20 kHz (≤ −90 dB) and report the 20–24 kHz level | 64 taps cannot meet the literal wording. Option: N = 80 when downsampling |
| TH-6 | 10 s at the stated jitter budget (arrival ≤ 0.6 ms p99, render ≤ 0.1 ms p99). Degraded bound: 20 s up to 3 ms p99 | 96/96 at budget. Every jitter-grid row ≤ 3 ms locks within 18.5 s |
| TH-7 | ±5 ppm for constant drift at the budget jitter. For drift ramps ≤ 1 ppm/s: ±10 ppm | 80/80 constant at budget. Ramp lag is bounded by a·T_h/2 = 9.3 ppm |
| TH-10, TH-15 | Unchanged wording; `target_ms` redefined in §5.6.4 (hysteresis) | 96/96 at 0.055 ms worst; TH-15 0.02 s |
## 1. Reproduction

```sh
cd spikes/s4-clock-asrc
cargo run --release -- all        # about 50 s; rewrites results/*.md and results/*.csv
git diff --exit-code results/     # the committed tables are reproduced exactly
cargo fmt --check
cargo clippy --release --all-targets -- -D warnings

# One scenario, printing metrics (arguments: fs_in C B drift_ppm ramp_ppm_s
# arrival_p99_ms render_p99_ms [dropout_ms at t = 30 s]); S4_TRACE=1 prints
# a 0.5 s trace of trim, fill and target; S4_STEP=<frames> steps the
# capture block at t = 30 s (90 s run).
cargo run --release -- one 48000 480 480 100 0 0.6 0.1
cargo run --release -- one 48000 480 480 100 0 0.6 0.1 200

# One-line matrix summary (S4_JA / S4_JR set the jitter; S4_DUMP=1 lists rows).
cargo run --release -- msum

# ASRC throughput (wall clock, machine-dependent, not in results/).
cargo run --release -- bench

# Licence check (cargo-deny is not installed on the Windows host; Linux container).
# cargo-deny 0.22 has no --config option. Run from the crate directory, it walks
# up and uses the repository root deny.toml (its output cites /w/deny.toml).
docker run --rm -v "<repo>:/src:ro" rust:1.100 bash -c \
  'cp -r /src /w && cd /w/spikes/s4-clock-asrc && cargo install cargo-deny --locked \
   && cargo deny -L info check licenses'
# -> "licenses ok: 0 errors, 4 warnings" (the warnings are root allowances not used here)
```

* The crate is standalone. It has its own `[workspace]` table and its own
  `Cargo.lock`, and it is not part of the root workspace, CI or
  `cargo test --workspace` (Gate 1 decisions 1 and 7). Dependencies are
  pinned exactly: `rubato =5.1.0`, `realfft =3.5.1`, and
  `audioadapter-buffers =5.2.0` (rubato 5 takes its buffers through these
  adapters). The PRNG is a 40-line xoshiro256** in `src/rng.rs`.
* Runtime: about 50 s for the whole set (release, Windows, x86-64), well
  inside the 5 minute budget. One 96-scenario matrix takes under 1 s; the
  2^20-point THD+N runs and the eight matrix runs of the ablation take most
  of the time.
* Reproducibility: two runs on Windows produce byte-identical tables. A
  Linux run (`rust:1.100` container) matches every table except two rubato
  `len=256` THD+N cells, which differ by 0.1 dB. rubato picks its SIMD
  kernel at run time. Every custom-ASRC and clock-simulation number is
  identical across the two platforms.
* Exploration overrides (all `S4_*`, see `default_cfg` in
  `src/clock_exp.rs`): DLL bandwidth, least-squares cap, min-delay windows,
  lock parameters, blend, target policy and headroom, and `S4_OUT` (output
  directory). The committed
  tables are produced with all of them unset. `cargo run --release -- locked`
  prints only the loop-driven TH-1 table.
* Seeds: each scenario's PRNG is seeded from a base seed XOR an FNV-1a hash
  of its name, so results do not depend on run order.

## 2. Measurement method

### 2.1 Analyzer (Gate 1 decision 4)

`src/analyzer.rs`: f64 real FFT (realfft) and a periodic 7-term
Blackman-Harris window. The measured highest sidelobe is −180.2 dB, against
a requirement of ≤ −120 dB. THD+N notches the fundamental at ±12 bins
around the peak and integrates the remaining power over 20 Hz–20 kHz.
Powers are summed per bin. By Parseval, a tone and noise both scale with
Σw², so the ratio needs no window correction. Invalid inputs (an empty or
inverted band, a band above Nyquist, f0 outside 20 Hz–20 kHz) panic rather
than return −∞ dB, which would pass a `<=` check silently. Band powers sum
whole bands, never a partial lobe.

Self-test (`results/asrc.md`, first table):

| Signal | Measured | Requirement |
| :--- | :--- | :--- |
| f64 sine, 997 Hz, −1 dBFS, N = 2^20 | −166.1 dB | ≤ −130 dB |
| same, rounded to f32 | −153.5 dB | (f32 floor) |
| sine + 2nd harmonic at −100 / −120 dB | −100.00 / −120.00 dB | within 0.1 dB |
| sine + spur at f0 + 5 Hz, −40 dBc, N = 2^20 | −40.00 dB | within 0.1 dB |
| same at N = 2^16 | −133.2 dB (missed) | blind-zone demonstration |

### 2.2 FFT length and the blind zone

The notch removes ±12 bins, which is ±12·fs/N Hz. In addition, a spur
within the BH7 main lobe (±7 bins) of the notch edge is partly removed with
it. So a product closer to f0 than about (12 + 7)·fs/N is not counted.

| N | Bin at 48 kHz | Notch | Blind zone (notch + main lobe) |
| :--- | :--- | :--- | :--- |
| 2^16 | 0.73 Hz | ±8.8 Hz | ±13.9 Hz |
| 2^18 | 0.18 Hz | ±2.2 Hz | ±3.5 Hz |
| 2^20 | 0.046 Hz | ±0.55 Hz | ±0.87 Hz |

A 48 kHz + 100 ppm → 48 kHz ASRC cycles its fractional phase at
100 ppm × 48 kHz = 4.8 Hz. Its products sit at f0 ± k·4.8 Hz, so at
N = 2^16 the k = 1 pair falls inside the notch and is counted as signal.
**Every THD+N number in this note uses N = 2^20**, where 4.8 Hz is 105
bins from f0. The tables state N. For 44.1 kHz → 48 kHz the phase pattern
repeats at 300 Hz (147/160), far from f0, so N does not matter there. The
same N is used anyway. The only short window is in the ρ-step test, and
that test uses a sine-fit residual, not THD+N (§3.6).

## 3. ASRC

### 3.1 Structure (`src/asrc.rs`)

The playhead is `P = R + φ`. `R` is an absolute input frame index (i64) and
`φ ∈ [0, 1)` is f64. Each output frame advances P by ρ, computed as
`P0 + ρ·k` within a block, so no rounding accumulates. An output frame at P
reads input frames `floor(P) − (H − 1) … floor(P) + H` and sums them against
kernel taps h((j − P)·s). Here s = min(1, fs_out/fs_in). For s = 1 the
kernel is stored as L + 1 rows of N taps (row q is phase q/L). The two rows
around φ·L are blended linearly into one coefficient vector, then one
stereo dot product follows (f32, four partial sums). For s < 1 the kernel
is stretched by 1/s, which scales the cutoff by fs_out/fs_in (SPEC §5.7).
It then spans `2·ceil(N/(2s))` input taps, read from a flat table with
per-tap linear interpolation. Everything is allocated in `new`, and
`process` does not allocate (§3.7). The API: `input_needed(out, ρ)`,
`process(ρ, input, output)`, `playhead() -> (R, φ)`, `lookahead() -> H`,
and `reset(φ)`.

### 3.2 Filter design

The prototype is `h(t) = 2fc·sinc(2fc·t)·w(t)` over |t| < N/2 reference
samples, with a Kaiser window `w(t) = I0(β√(1 − (2t/N)²)) / I0(β)`. The
reference rate is fs_ref = min(fs_in, fs_out). The mean DC gain over phases
is normalised to 1.

Kaiser's design formulas (Kaiser 1974; Oppenheim and Schafer §7.6), with
Δf = (f_stop − f_pass)/fs_ref:

```text
A    = 8 + 14.36 · N · Δf           achievable stopband attenuation, dB
β    = 0.1102 · (A − 8.7)           (A > 50 dB)
fc   = (f_pass + f_stop) / 2
```

* **f_pass = 20 kHz** (TH-3).
* **f_stop = fs_ref − 20 kHz** (the "in-band rule"). Any input component
  that would image or alias into 0–20 kHz at the output is in the
  stopband. Components that fold into 20–24 kHz are not attenuated fully;
  they are inaudible and outside every TH band.
* If A > 140 dB, A is capped at 140 dB, which the f32 data path cannot use
  anyway, and the transition band is narrowed. f_pass stays at 20 kHz.

Resulting designs (`results/asrc.md`, design table):

| Conversion | s | f_stop | fc | A (dB) | β | Taps per output | H (frames) | H (ms) |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| 48k → 48k | 1 | 26 894 | 23 447 | 140.0 | 14.469 | 64 | 32 | 0.667 |
| 44.1k → 48k | 1 | 24 100 | 22 050 | 93.4 | 9.339 | 64 | 32 | 0.726 |
| 48k → 44.1k | 0.919 | 24 100 | 22 050 | 93.4 | 9.339 | 70 | 35 | 0.729 |
| 96k → 48k | 0.5 | 26 894 | 23 447 | 140.0 | 14.469 | 128 | 64 | 0.667 |
| 192k → 48k | 0.25 | 26 894 | 23 447 | 140.0 | 14.469 | 256 | 128 | 0.667 |
| 48k → 96k | 1 | 26 894 | 23 447 | 140.0 | 14.469 | 64 | 32 | 0.667 |

The transition band is therefore 20 kHz → 24.1 kHz when fs_ref = 44.1 kHz
and 20 kHz → 26.9 kHz when fs_ref = 48 kHz.

### 3.3 Phases (L) and interpolation error

Linear interpolation between tabulated phases is equivalent to sampling the
continuous kernel at 1/L and reconstructing it with a triangle kernel. The
images of the kernel at multiples of L are attenuated by sinc²: an input
component at ν cycles per sample leaves residual images at about
`(ν/L)²` relative level. For 19 kHz at 44.1 kHz (ν = 0.43), L = 256 gives
2.8·10⁻⁶ (−111 dB), and the measurement is −106.2 dB. For 997 Hz the term is
below −150 dB. L = 128 gives −94 dB at 19 kHz, too close to TH-2's −90 dB,
and L = 512 gives −118 dB for twice the table. **L = 256** is chosen: the
table is (L + 1)·N·4 B = 64 KiB and shared read-only by every slot of the
same conversion.

The sweep (`results/asrc.md`, last table) confirms both choices. N = 48 fails
TH-1 at 44.1k (−93.3 dB: the 44.1k stopband is then only A = 68 dB).
N = 64 passes with 18.9 dB of margin, and N = 80 adds about 17 dB more for
0.17 ms extra delay.

### 3.4 Results at a fixed ratio (TH-1, TH-2, TH-3)

| Resampler | Conversion | 997 Hz | 19 kHz | Ripple (dB) | Gain at 20 kHz |
| :--- | :--- | :--- | :--- | :--- | :--- |
| custom N=64 L=256 | 48k+100 ppm → 48k | −141.5 | −112.0 | 0.0001 | −0.0001 |
| custom N=64 L=256 | 44.1k → 48k | −118.9 | −106.2 | 0.0003 | −0.0002 |
| custom N=64 L=256 | 96k → 48k | | | 0.0000 | −0.0000 |
| rubato len=64 os=256 BH² cubic | 48k+100 ppm → 48k | −139.7 | −133.7 | **14.92** | −14.92 |
| rubato len=64 | 44.1k → 48k | −140.0 | −117.4 | **44.75** | −44.75 |
| rubato len=128 | 44.1k → 48k | −139.1 | −135.7 | **10.31** | −10.31 |
| rubato len=256 os=128 | 44.1k → 48k | −136.2 | −136.3 | 0.0017 | −0.0017 |

THD+N is in dB with N = 2^20. Ripple is the max − min gain over 1/3-octave
tones from 20 Hz to 20 kHz, measured with a least-squares sine fit.
TH-1 ≤ −100 dB, TH-2 ≤ −90 dB, TH-3 ≤ 0.1 dB.

rubato's cubic interpolation between 256 oversampled points gives better
THD+N at 19 kHz than the custom ASRC's linear interpolation between 256
phases. But rubato's automatic cutoff for a short sinc rolls the top
octave off steeply, so it fails TH-3 unless `sinc_len` is 256. That costs a
129-frame look-ahead (2.7–2.9 ms) against 32 frames (0.67 ms).

### 3.5 TH-4 (96 kHz → 48 kHz)

| Resampler | Worst in band (20 Hz–20 kHz) | Worst anywhere 0–24 kHz |
| :--- | :--- | :--- |
| custom N=64 (in-band rule) | **−139.9 dB** | −18.2 dB (24.5 kHz tone → 23.5 kHz; all of it in 20–24 kHz) |
| custom N=64, f_stop = fs_out/2 | −95.4 dB | −86.6 dB |
| custom N=80, f_stop = fs_out/2 | −111.6 dB | **−110.6 dB** |
| rubato len=64 / 128 / 256 | −107.4 / −138.5 / −135.7 dB | −43.6 / −49.6 / −64.3 dB |

Levels are dB relative to the −1 dBFS input tone, for tones at 24.5, 25, 26,
28, 30, 34, 40 and 47 kHz.

The results table also reports the 20–24 kHz band separately: for the
in-band design every alias above −90 dB lies there (worst −18.2 dB, from a
24.5 kHz tone), and nothing reaches 0–20 kHz above −139.9 dB.

TH-4 says "alias products of input tones above 24 kHz ≤ −90 dB". Read
literally, a 24.5 kHz tone must not appear at 23.5 kHz above −90 dB. With
f_pass = 20 kHz that needs a 4 kHz transition at fs_ref = 48 kHz. Kaiser
then gives A = 8 + 14.36·N·(4/48), which is 84.6 dB at N = 64 and 103.7 dB at
N = 80. So the literal reading **cannot be met at 64 taps without moving
the passband edge below 20 kHz**. TH-1 and TH-2 measure 20 Hz–20 kHz, and
products in 20–24 kHz are inaudible, so this note proposes reading TH-4 in
band and reporting the 20–24 kHz level (§8.10). The option of meeting the
literal wording instead is N = 80 with f_stop = fs_out/2 for conversions
where fs_in > fs_out: +0.17 ms of look-ahead and 25 % more MACs, only for
downsampling streams. With
fs_out = 44.1 kHz the literal reading is out of reach at any practical
length: the transition would be 2.05 kHz.

### 3.6 Ratio-step click test

997 Hz at −1 dBFS, 48k+100 ppm → 48k, block 480. ρ steps by +500, +2000 or
−2000 ppm at a block boundary. Two checks:

* **Residual against the ideal output** (custom only, because it needs φ):
  `y_k − A·sin(2π f P_k)`, with P_k the exact playhead. The worst value is
  −129.4 dBFS within ±2048 frames of the step, against −130.9 dBFS away
  from it.
* **Piecewise sine-fit residual** (both resamplers): fit a sine at the
  pre-step frequency over 2048 frames before the step, and at the
  post-step frequency over 2048 frames after it. Custom: −131.0 dBFS with
  and without a step. rubato: −128.9 to −129.6 dBFS, against −129.6 dBFS
  without.

Neither resampler clicks. (A short-window THD+N was tried first and dropped:
a 2 Hz frequency step inside one window spreads energy past any notch, and
it read −58 dB for both resamplers, which is not a click.)

### 3.7 Allocation, delay and φ

* **Allocations** inside the per-block call, under a counting global
  allocator, over 1000 blocks with ρ changed every block: **0** for the
  custom ASRC and for all three rubato configurations, in all three
  conversions. rubato is called through `process_into_buffer` with
  pre-built adapters and `indexing = None`.
* **Look-ahead H**, measured by phase-fitting a 50 Hz tone and comparing
  the supplied input with the input position each output frame represents.
  Custom: 32.0–33.0 frames at 48k and 44.1k (H = 32 plus the playhead's own
  frame) and 65 at 96k (H = 64). rubato: 33 / 65 / 129 frames for
  `sinc_len` 64 / 128 / 256. Its `output_delay()` is a truncated integer.
* **φ:** the custom ASRC returns `(R, φ)` exactly. rubato keeps its
  fractional position in a private `last_index` and exposes no accessor.
  φ could only be reconstructed by replicating its internal f64 ratio-ramp
  arithmetic, which is version-dependent.

### 3.8 Decision: custom

Gate 1 decision 5's criteria:

| Criterion | rubato 5.1.0 | Custom |
| :--- | :--- | :--- |
| Per-block ratio update without clicks | yes | yes |
| Fixed output block | yes (`FixedAsync::Output`) | yes |
| Zero allocation | yes (measured) | yes (measured) |
| Observable φ | **no** | yes |
| Observable delay | integer `output_delay()` | exact H and φ |

Further SPEC conflicts: §5.7 mandates a Kaiser window, and rubato offers
Blackman, Blackman-Harris and Hann (plus their squares). It fails TH-3 at
64 and 128 taps. And it buffers input in its own chunks, so the ring read
index and the ASRC playhead would drift apart by an amount only rubato
knows. **The custom resampler is chosen.** `src/asrc.rs` is written to be
lifted by story `0b18ec`: f32 I/O, f64 phase and ratio, φ exposed, no
allocation in `process`.

### 3.9 Notes for the port (story `0b18ec`)

* **Indexing:** the hot loops use checked slices (`get`, `checked_sub`) and
  return `AsrcError::Capacity` instead of panicking (§5.1). The rebase
  `copy_within` is the only remaining range operation; its bounds follow
  from `kb <= floor(pos) <= fill`.
* **Input copy:** `process` copies the block's input frames into the
  ASRC's own history buffer (`kb + ka + ceil(rho_max·B) + 4` frames) and
  rebases it with `copy_within` each block. In production the slot ring
  could be read in place instead, but the ring's wrap-around makes that
  a second code path; the copy is about 2·ρB frames per block.
* **Throughput** (`cargo run --release -- bench`, this machine, ns per
  stereo output frame): polyphase path 31 ns (64 taps, 0.15 % of a core
  per 48 kHz stream); `run_flat` 533 ns at 96 → 48 kHz (128 taps) and
  1062 ns at 192 → 48 kHz (256 taps, 5.1 % of a core). rubato len 64: 65 ns,
  len 256: 92 ns. `run_flat` is about 8x slower per tap than the polyphase
  path, because every tap does an f64 position, `floor` and lerp. The port
  should step the table position by the constant `s·L` per tap (one
  `floor` per output frame), or precompute a polyphase table at the scaled
  cutoff for each downsampling ratio in use (6 input rates, so at most 4
  such tables).


## 4. Clock recovery

### 4.1 Plant

With ρ = (fs_in/fs_out)(1 + δ) and a client clock that runs at
fs_in·(1 + d) in server time, the fill F (input frames) obeys
`dF/dt = fs_in·(d − δ)`. In ms, `dF_ms/dt = 1000·(d − δ)`, so 1 ppm of trim
error moves the fill by 1 µs per second. A PI controller
`δ = Kp·e + Ki∫e dt` on e = F_ms − target_ms closes a type-2 loop:

```text
s² + 1000·Kp·s + 1000·Ki = 0   =>   ωn² = 1000·Ki,   2ζωn = 1000·Kp
Kp = 2ζωn / 1000   [per ms of error],   Ki = ωn² / 1000   [per ms·s]
```

Bandwidth means the −3 dB frequency of the closed loop
`(2ζωn s + ωn²)/(s² + 2ζωn s + ωn²)` (target → fill, equally client phase →
read position): `f3dB = κ(ζ)·fn`, `κ(ζ) = √(1 + 2ζ² + √((1 + 2ζ²)² + 1))`.

### 4.2 Timestamp DLLs (OI-4)

Each DLL tracks a line `X̂(t) = p + r·(t − t_p)` through (time, cumulative
frames) points: the arrival DLL through `(t_k, W_k)`, the render DLL
through `(t_j, Y_j)`. For a point (t, X) that reaches the loop:

```text
e  = X − (p + r·(t − t_p))
p ← p + r·(t − t_p) + k1·e,   r ← r + k2·e,   t_p ← t
steady state:   k1 = min(K1·Δt, 1), k2 = K2·Δt,   K1 = 2ζω, K2 = ω²
start-up (n = point count, T̄ = mean spacing):
                k1 = 2(2n − 1)/(n(n + 1)),  k2 = 6/(n(n + 1)·T̄)    while above K1·Δt
```

f3dB = 0.05 Hz and ζ = 0.7, so K1 = 0.2147 s⁻¹ and K2 = 0.02351 s⁻². The
least-squares (growing-memory) start-up removes the initial condition
exactly. It hands over by itself when 4/n falls below K1·Δt, that is at an
age of about T_h = 4/K1 = 2/(ζω) = 18.6 s, whatever the point rate.

Points pass two stages before the loop:

1. **Burst merge** (arrival only): measurements less than 0.5 ms apart form
   one burst, and only its last point (the write index after the burst) is
   used. That is the assumption §5.6.4's floor relies on. One burst point
   is emitted when the next burst starts.
   *Later change (story `efd07a`, 2026-12-15):* because the DLL follows
   the write index after the earliest bursts, the DLL fill is the fill
   just after an on-time burst. A late burst drains the ring by one period
   plus its lateness against that line, and lateness adds up over
   consecutive long intervals, so the floor's `observed_burst_ms` now
   counts the carried lateness as well as the interval (SPEC §5.6.4).
2. **Min-delay prefilter** (both DLLs): burst points are grouped into
   windows of min(16 mean burst periods, 0.1 s). Of each window only the
   point with the largest `X − r·t` reaches the loop: the earliest arrival
   relative to the current rate, or the earliest render wake. The window
   length follows the burst rate. It is 16 ms for 1 ms bursts, so the C48
   lock does not slow down, and a fixed 0.1 s window for 10–21 ms bursts.

Rate and standard error: each DLL reports r and
`σ_r = σ_e·√(12/(n·T²)) / r`, with σ_e the RMS prediction error of the
points that reach the loop. `d̂ = (r_W/fs_in)/(r_Y/fs_out) − 1` estimates
the drift, and `√(σ_r,W² + σ_r,Y²)` is its standard error. With min-delay
points this σ is a calibrated lock statistic, not a strict standard error:
the residuals of minima are not Gaussian. The 2.5 ppm threshold was chosen
on the matrix (§6.2), not from theory.

Timeline resets: a loss that starts a new timeline with a known frame-index
jump fd shifts the arrival DLL (p ← p − fd, and the pending points too), so
rate, age and gains survive. A new session, epoch or format re-initialises
the DLL.

### 4.3 Why min-delay, and when it applies

The round-1 note derived σ_r = σ_t·√(12·T_b)/T^1.5 and called it a limit.
That is the bound for an estimator that averages timestamps with Gaussian
(or any symmetric) noise. The jitter in the model is a one-sided
exponential delay, and for one-sided noise the minimum of k samples
converges much faster: the k-sample minimum of an exponential has mean
and standard deviation σ_t/k, not σ_t/√k. With 10 ms bursts a 0.1 s window
holds 10 points, so each point that reaches the loop has about 1/10 of the
delay spread, at 1/10 of the point rate. That is about √10 ≈ 3× less rate
error for the same averaging time. The ablation (§6.2) measures the gain:
without the prefilter, TH-6 drops from 96/96 to 90/96 at 0.6 ms and from
91/96 to 51/96 at 1.0 ms.

**It relies on the delay being one-sided above a stable floor.** On a LAN
the arrival delay is the sum of the capture-callback latency, the sender
wake, switch and NIC queuing, and the receive-thread wake. Each is ≥ 0 over
a fixed minimum, and none can make a datagram early. Render wakes behave the
same way: a wake can be late, never early. The estimator follows the floor,
so it fails gracefully in two cases:

* If the floor itself moves (a persistent queue, a different scheduling
  regime), the DLL sees a phase step. It follows it within its 0.05 Hz
  bandwidth, like a burst-size change.
* If delays are in fact symmetric, the minimum gives no gain over the mean,
  but no rate bias either (a constant offset is absorbed into the fill).

A sender timestamp per datagram would let the server separate the capture
clock from network delay directly. The v1 header (§4.B.1) has no such field.
Adding one is a protocol change, and it is not proposed; the receive-side
min-delay filter gets most of the benefit without it.

### 4.4 Fill at a common instant

At render wake t_j, before the block is processed:

```text
fill(t_j) = Ŵ(t_j) − ( R + φ + ρ·(Ŷ(t_j) − Y_j) )        [input frames]
```

ρ is the previous block's ratio. Render-wake jitter cancels to first order,
because Ŷ projects the playhead to the same instant at which Ŵ is
evaluated.

### 4.5 Ramp lag, separated from jitter

The round-1 ramp errors (all 16 ramp rows failed, peaks up to 19.3 ppm, and
8.1 ppm even at 0.01 ms jitter) were tracking lag, not noise. A
least-squares fit over a growing window of age T estimates the slope at the
window's middle, so under a constant acceleration a (1 ppm/s) its rate lags
by about a·T/2. The round-1 0.02 Hz DLL stayed on growing-memory gains for
4/K1 ≈ 46 s, so the lag grew to tens of ppm before it handed over.

The ramp table (`results/clock.md`, "Ramp lag against jitter noise") runs
C 480 / B 480 with −30 ppm + 1 ppm/s against a constant +100 ppm, at 0.01,
0.6 and 1.0 ms:

| Configuration | Ramp peak / rms, 0.01 ms | Ramp, 0.6 ms | Constant, 0.6 ms |
| :--- | :--- | :--- | :--- |
| first draft (0.02 Hz, blend) | 8.1 / 5.5 ppm | 11.3 / 8.2 | 4.3 / 2.3 |
| proposed with 0.02 Hz DLLs (LS phase ≈ 46 s) | 7.2 / 5.3 | 6.4 / 5.3 | 3.7 / 0.9 |
| **proposed (0.05 Hz, LS ends at ≈ 18.6 s)** | **3.8 / 2.2** | 6.4 / 2.5 | 3.7 / 1.0 |
| proposed, LS capped at 10 s | 4.7 / 2.3 | 6.4 / 2.6 | 3.7 / 1.1 |
| proposed, LS capped at 5 s | 5.0 / 2.4 | 9.3 / 2.9 | 9.8 / 2.9 |

At 0.01 ms jitter the rms ramp error halves when T_h drops from 46 s to
18.6 s. Capping the least-squares phase earlier does not help: the
hand-over transient and the extra noise cost more than the shorter lag. So
the **bound is a·T_h/2 = a/(ζω) = 9.3 ppm for a 1 ppm/s ramp**. The matrix
worst is 7.0 ppm at budget jitter and 9.5 ppm at 1.0 ms. After the
hand-over, a type-2 DLL followed by a type-2 PI tracks a constant
acceleration with zero rate error (constant phase lag a/ω², 2 frames), and
the error decays to 0 by about 35 s (trace in
`cargo run --release -- one 48000 480 480 -30 1 0.01 0.01` with
`S4_TRACE=1`). A 1 ppm/s ramp is an extreme thermal transient. Real
crystals drift at about 0.01–0.1 ppm/s, where the bound is 0.1–1 ppm.

### 4.6 PI controller and lock (OI-5)

| Item | Acquisition | Tracking |
| :--- | :--- | :--- |
| Design f3dB / ζ | 1.0 Hz / 0.8 | 0.065 Hz / 1.2 |
| Kp | 4603 ppm per ms | 349.0 ppm per ms |
| Ki | 8277 ppm per ms·s | 21.15 ppm per ms·s |
| Error low-pass | none | first order, τ = 1 s (starts from 0 at lock) |
| Measured f3dB / equivalent ζ | 1.028 Hz / 0.794 | 0.0847 Hz / 0.910 |
| Clamp / slew | ±2000 ppm / 20 000 ppm/s | ±500 ppm / 8 ppm/s |

* **Lock criterion:** ≥ 0.5 s in acquisition; |e| averaged over 0.5 s
  ≤ 0.01 ms; combined DLL rate s.e. ≤ 2.5 ppm; all held for 0.5 s. Any
  change of `target_ms` during acquisition restarts the hold.
* **Lock switch (replaces the round-1 3 s blend):** at lock, δ := I := d̂
  (clamped to ±500 ppm), the tracking gains, clamp and slew apply at once,
  and the error low-pass restarts from 0.
  * The jump in δ is a ratio step at a block boundary, which the ASRC
    passes without a click (§3.6).
  * TH-8's slew window starts with the next block.
  * **Why not a blend:** acquisition trim noise is several hundred ppm
    (§6.3), and every blend variant tried carried it into tracking. With
    round 1's bumpless term, which adds Σ(Kp_old − Kp_new)·e to the
    integrator, a 1 s blend ended up to 285 ppm off d. Without the term,
    1–3 s blends still ended 29–62 ppm off.
  * The ablation: a 3 s blend costs 21 points of TH-6 at budget jitter
    (75/96 against 96/96) for no TH-7 gain.
* **Design overhead in lock time:** 0.5 s minimum + 0.5 s hold, against
  4.5 s in round 1. The rest is DLL convergence to σ ≤ 2.5 ppm. Median lock
  is 5.7 s at budget and 6.5 s at 1.0 ms (round 1: 12.6 s).
* **Anti-windup** as SPEC: no integration while δ is at the clamp or the
  slew limit.
* **Priming exit** discards the excess over target (the loop starts at
  e ≈ 0). A re-prime within a locked session resumes in tracking with the
  last locked trim.

### 4.7 Jitter budget

The jitter model is one exponential delay per capture block (arrival) and
per render wake (render). p99 = σ·ln 100 = 4.6σ.

* **Render:** S1 measured the wake-to-QPC residual on A at 115–125 µs rms.
  An exponential with σ = 0.12 ms has a p99 of 0.55 ms. Device-clock
  timestamps (`IAudioClock::GetPosition` with QPC) are far tighter. The
  budget takes **render ≤ 0.1 ms p99** (device position). Wake timestamps
  up to 3 ms p99 are tolerated, at some cost (§6.6).
* **Arrival:** this path (capture callback on C, sender wake, network,
  receive wake on A) is still unmeasured (story `9ccfe2`). Assuming it is
  dominated by a wake residual like the one S1 measured gives **arrival
  ≤ 0.6 ms p99**. 1.0 ms p99 (σ = 0.217 ms) is therefore conservative by
  about 1.3–2× and is kept as the degraded case.

Round 1 quoted both 0.66 ms (§4.6 there) and 0.5 ms (§0 and §8.9 there)
for the TH-6 budget. Both are superseded: **the budget is arrival 0.6 ms p99
and render 0.1 ms p99**, at which the full matrix passes TH-6 (96/96).

### 4.8 `target_ms` with hysteresis (B2)

§5.6.4 sets `observed_burst_ms` as the largest inter-arrival interval in a
trailing 10 s window: an extreme-value statistic of the jitter. Its 10 s
maximum moves by 0.5–1.3 ms as samples enter and leave the window
(24.3–25.6 ms for 48k/480/480; 9.4–11.5 ms for 48k/128/128). A PI tracking
that setpoint correctly turns each step into trim: 0.79 ms × Kp 349 ppm/ms
is 276 ppm before the slew limit. As-written runs reach 68–136 ppm peak
trim error (§6.5). The round-1 fix (a slewed "effective target" inside the
PI) hid this. It also left about 11 ms of excess latency for about 90 min
after a burst-size drop, and up to 16 min to follow a rise. It is withdrawn.

Proposed definition (§5.6.4), computed on the render thread each block:

```text
required_frames = max(plan_frames, floor_frames)          (§5.6.4 as written)
period_ms       = median of the last 32 inter-burst intervals (≥ 0.5 ms)
size_change     = observed_burst_ms > 1.5·period_ms  and  > period_ms + 5 ms
excess_ms       = 0 if size_change, else max(0, observed_burst_ms − period_ms)
head_ms         = ceil4(max(1.0, 1.5 · excess_ms))        (ceil to 0.25 ms)
rise:  if required_frames > target_frames:
           target_frames = required_frames + head (head never shrinks on a rise
                           unless size_change)
fall:  if target_frames − required_frames > 2·head for 20 s continuously:
           target_frames = required_frames + head
before the first lock (acquisition): target_frames = required_frames + head,
                           with the head non-decreasing
```

* **Fast rise:** immediate. A rise of more than 2 ms **re-buffers**: the slot
  goes back to Priming, with one fade-out and a silent gap of about the
  rise, and rejoins through the aligned priming exit. Without this, a burst
  increase (480 → 1024 frames) is never absorbed under either policy.
  Concealing discards the debt at every resume, so the fill cannot grow
  faster than the trim allows (2 ms/s at 2000 ppm). Without re-buffering,
  the simulation showed 1229 underruns in the 60 s after the step. With re-buffering: 1 underrun, back in tracking
  3.5 s after the step.
* **Bounded fall:** at most 10 s (window) + 20 s (hold) after a burst
  decrease, then a re-lock. Measured: target change 30.0 s after a
  1024 → 480 step, back in tracking at 38.1 s.
* **Headroom from jitter:** the maximum of n exponential samples grows like
  σ·ln n. The excess (max − period) over 10 s is about σ·ln(1000). With
  1.5× that as headroom, a later outlier must exceed the window maximum by
  half again before it raises the target. Re-locks after lock: 0 in all
  192 matrix runs. The cost is latency: target_ms sits up to 3.9 ms
  (budget) or 5.0 ms (1.0 ms) above the as-written requirement.
* **Re-lock:** any change of target_ms after lock (rise ≤ 2 ms, or fall)
  returns the PI to acquisition, so the fill moves at up to 2 ms/s, then
  re-locks.
* TH-10 and TH-15 are now measured against this `target_ms`, with no
  separate loop target.

*Later changes (not part of this spike):* story `c11f29` made the window
600 s of active time, capped the head at 10 ms and dropped the
burst-size-change rule; story `efd07a` records each interval plus the
lateness of the write index carried into it (2 ms dead-band, 1000 ppm
leak), so consecutive long intervals raise `observed_burst_ms` by their
depth rather than by their largest member. SPEC §5.6.4 is authoritative.

### 4.9 W_low and H (§5.5.1)

Unchanged from round 1: `H = ceil(N·max(1, fs_in/fs_out)/2)` with N = 64.
W_low = 608 / 256 frames (48k, B 480 / 128), 562 / 238 (44.1k), 1216 / 512
(96k). The §5.6.4 worked examples become 1047, 1136, 432 and 480 frames
(round 1, §4.7).

## 5. Simulation model (`src/sim.rs`)

As in round 1, with these additions:

* The client can change its capture block mid-run (`capture_step`).
* The target policy is one of: as written, round-1 slewed effective target,
  or proposed hysteresis.
* Re-buffering on a target rise > 2 ms.
* Priming exit waits until both DLLs have a point.
* Acquisition metrics: rms |δ − d| and the fraction of blocks at the clamp
  before the first lock.
* After-lock metrics count only tracking blocks outside re-lock periods.
  Re-locks and re-buffers are counted separately.

Jitter is i.i.d. exponential per block, which is optimistic if real
jitter is correlated.

## 6. Results

### 6.1 TH-5

| Mode | B | Design f3dB | Discrete f3dB | Measured f3dB | Overshoot | Equivalent ζ | TH-5 |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| acquisition | 128 | 1.000 | 1.007 | 1.007 | 18.0 % | 0.799 | pass |
| acquisition | 480 | 1.000 | 1.028 | 1.028 | 18.1 % | 0.794 | pass |
| tracking | 128 | 0.065 | 0.065 | 0.0847 | 15.3 % | 0.911 | pass |
| tracking | 480 | 0.065 | 0.065 | 0.0847 | 15.3 % | 0.910 | pass |

"Measured" runs the actual `ClockLoop` code, including the tracking error
low-pass. Equivalent ζ is the ζ of a pure PI loop with the same overshoot.

### 6.2 Scenario matrix and ablation

The matrix is 96 scenarios: 48k → 48k and 44.1k → 48k; B 128 and 480;
C 48, 128, 480 and 1024; drift 0, ±100, ±300 ppm and −30 ppm + 1 ppm/s;
60 s each; render jitter 0.1 ms p99. All rows are in
`clock_matrix_06.csv` (0.6 ms arrival) and `clock_matrix.csv` (1.0 ms).

| Threshold / statistic | Proposed, 0.6 ms | Proposed, 1.0 ms | First draft, 1.0 ms |
| :--- | :--- | :--- | :--- |
| TH-6 lock ≤ 10 s | **96/96** | 91/96 | 32/96 |
| worst / median lock (s) | 9.9 / 5.7 | 11.7 / 6.5 | 18.4 / 12.6 |
| TH-7 ≤ 5 ppm | 91/96 | 83/96 | 39/96 |
| constant drift only | **80/80** (worst 4.8) | 76/80 (worst 7.4) | 39/80 (worst 12.9) |
| 1 ppm/s ramp: worst peak / rms | 7.0 / 3.1 ppm | 9.5 / 3.3 | 20.8 / 8.6 |
| TH-8, TH-9, TH-11, TH-12 | 96/96 each | 96/96 each | 96/96 each |
| TH-10, \|fill − target_ms\| ≤ 0.5 ms | 96/96 (worst 0.055 ms) | 96/96 (0.060) | n/a (draft 1 used a loop target) |
| Re-locks after lock | 0 | 0 | 0 |
| target_ms above as-written requirement, worst | 3.88 ms | 4.98 ms | 1.22 ms |

The first-draft TH-10 cell is n/a because its 96/96 was measured against
its own effective target. Against `target_ms` it failed with 1.23 ms.

The ablation is over the full matrix (`clock_ablation.csv`). Format: TH-6
pass, worst lock, TH-7 pass, worst ramp peak.

| Configuration | 0.6 ms | 1.0 ms |
| :--- | :--- | :--- |
| first draft | 48/96, 13.4 s, 52/96, 11.3 ppm | 32/96, 18.4 s, 39/96, 20.8 |
| **proposed** | **96/96, 9.9 s, 91/96, 7.0** | 91/96, 11.7 s, 83/96, 9.5 |
| no min-delay prefilter | 90/96, 11.0 s, 72/96, 9.4 | 51/96, 15.8 s, 52/96, 16.3 |
| min-delay on arrival only | 96/96, 9.9 s, 90/96, 7.0 | 91/96, 11.7 s, 82/96, 9.9 |
| least squares capped at 10 s | 96/96, 9.9 s, 84/96, 7.9 | 91/96, 11.7 s, 81/96, 9.5 |
| 3 s blend instead of switch | 75/96, 12.9 s, 89/96, 7.4 | 59/96, 14.7 s, 83/96, 7.3 |

* The min-delay prefilter accounts for most of the gain. On the render side
  it matters only when render jitter is large: with 1 ms render jitter it
  raised TH-7 for constant drift from 41/80 to 73/80 during tuning.
* The direct switch is what makes TH-6 achievable at 10 s.
* The TH-7 constant-drift margin at budget is thin (worst 4.8 ppm against 5),
  and the lock threshold of 2.5 ppm was chosen on this matrix. The jitter
  grid (§6.6) is the out-of-sample check.

### 6.3 Acquisition wobble

Before lock, the 1 Hz loop chases the early DLL estimates and the target
steps of the free (pre-lock) target. Measured over the matrix:

| | 0.6 ms | 1.0 ms |
| :--- | :--- | :--- |
| rms \|δ − d\| in acquisition, worst / median | 1279 / 483 ppm | 1391 / 791 ppm |
| acquisition blocks at the ±2000 ppm clamp, worst / median | 26 % / 1 % | 45 % / 10 % |

A trace (C 1024 / B 480, 1 ms) shows the two sources:
* In the first ≈ 1.5 s the arrival DLL has only a handful of min-delay
  points, and its rate is off by up to 435 ppm.
* At 1.4 s a free-target rise of 1.4 ms drives the loop to the clamp for
  about 0.7 s while it moves the fill.

Neither an acquisition error low-pass (τ 0.03–0.1 s) nor holding the trim
until the DLL σ < 20–200 ppm reduced it (the sweeps changed the worst case
by under 10 %). This wobble is TH-9-compliant, ends at lock (median 5.7 s),
and is discarded by the lock switch. It is still up to ±3.5 cents of pitch
movement at stream start. Reducing it means lowering the acquisition
bandwidth below "about 1 Hz" (TH-5). That is left as an open point (§7)
rather than traded against TH-5 here.

### 6.4 Deployed configuration (C336 / B336)

S1 measured 7 ms bursts (336 frames at 48 kHz) on A. 48k → 48k, C 336,
B 336, six drifts × three jitter settings (`clock_deployed.csv`):

| Arrival / render p99 | Lock range | Worst \|δ − d\| | Worst \|fill − target_ms\| | target_ms mean | Fails |
| :--- | :--- | :--- | :--- | :--- | :--- |
| 0.6 / 0.1 ms | 3.9–7.0 s | 4.7 ppm (ramp) | 0.049 ms | 19.3–20.3 ms | none |
| 0.6 / 0.6 ms | 3.8–7.8 s | 4.4 ppm (ramp) | 0.051 ms | 19.6–20.7 ms | none |
| 1.0 / 0.1 ms | 4.5–9.4 s | 4.6 ppm (ramp) | 0.050 ms | 20.9–22.4 ms | none |

The reviewer's independent run (lock 9.0 s, 3.2 ppm peak at 0.6 ms) is
consistent with these.

### 6.5 target_ms policies and burst-size steps

Same seeds, 1.0 ms arrival (`clock_target_policy.csv`):

| Case | As written: peak / rms, max \|fill − target_ms\| | Draft-1 slewed loop target | Proposed hysteresis |
| :--- | :--- | :--- | :--- |
| 48k/480/480/+100 | 68.5 / 27.5 ppm, 0.644 ms | 3.7 / 2.1, 0.644 | **1.5 / 0.7, 0.007** |
| 44.1k/1024/128/−100 | 91.4 / 35.6, 0.470 | 6.4 / 2.6, 0.393 | **4.7 / 1.8, 0.021** |
| 48k/128/128/+300 | 135.9 / 73.3, 1.370 | 2.9 / 2.1, 1.252 | **1.0 / 0.3, 0.006** |
| 48k/480/480/ramp | 78.0 / 33.9, 1.097 | 7.1 / 3.0, 0.900 | **4.9 / 2.5, 0.055** |

Burst-size steps at t = 30 s, 48k +100 ppm, B 480, 90 s runs
(`clock_burst_step.csv`):

| Step | Policy | target_ms before → after | Target change after | Back in tracking after | Underruns | Re-locks / re-buffers | Peak \|δ − d\| in tracking |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| 480 → 1024 (+11.3 ms) | as written | 24.79 → 36.35 | (continuous) | — | 1 | 0 / 1 | 126.1 ppm |
| | hysteresis | 26.83 → 36.38 | 0.04 s | 3.46 s | 1 | 1 / 1 | 9.0 ppm |
| 1024 → 480 (−11.3 ms) | as written | 36.17 → 24.92 | (continuous) | — | 0 | 0 / 0 | 392.7 ppm |
| | hysteresis | 38.46 → 27.38 | 30.0 s | 38.06 s | 0 | 1 / 0 | 13.2 ppm |
| 480 → 528 (+1 ms) | as written | 25.04 → 26.04 | (continuous) | — | 0 | 0 / 0 | 155.3 ppm |
| | hysteresis | 27.71 → 27.71 | none (inside the head) | — | 0 | 0 / 0 | 3.4 ppm |
| 528 → 480 (−1 ms) | as written | 25.94 → 25.62 | (continuous) | — | 0 | 0 / 0 | 128.1 ppm |
| | hysteresis | 28.19 → 28.19 | none (inside 2 heads) | — | 0 | 0 / 0 | 2.8 ppm |

Notes on the step table:
* The single underrun on the up-step is the first 21 ms gap after the step,
  before any estimator can know.
* Small steps stay inside the hysteresis. After the 1 ms decrease, the fill
  stays 1 ms higher than needed until a later fall.
* The 13.2 ppm peak on the down-step comes from the re-lock transient.
* The as-written policy also re-buffers on the up-step (the re-buffer rule
  applies to both).

### 6.6 Jitter sensitivity and render tolerance (OI-3)

The grid is arrival {0.1, 0.6, 1, 3} × render {0.1, 1, 3} ms p99 for four
bases: 48k C480/B480 +100 ppm, the same with a 1 ppm/s ramp, the deployed
C336/B336 +100 ppm, and 44.1k C1024/B128 −100 ppm. 48 runs, all in
`clock_jitter.csv`.

* Zero underruns everywhere.
* Worst lock: 18.5 s at 1.0 / 3.0 ms (ramp row).
* At budget (0.6 / 0.1): every base locks within 9.9 s.
  * Constant drift: all within 3.7 ppm.
  * Ramp: 6.4 ppm (fails TH-7 at 5 ppm, within the proposed 10 ppm).
* Render jitter at 1 ms costs TH-7 margin on ramps (up to 7.5 ppm).
  * Ramp rows at 3 ms render: 7.3–12.1 ppm.
  * Constant-drift rows at 3 ms render: ≤ 10.3 ppm (≤ 6.1 ppm except
    44.1k / C1024 at 3 ms arrival).
* At 3 ms arrival jitter: lock 10.3–16.1 s, constant-drift peaks
  3.6–12.0 ppm (rms ≤ 4.1), and `target_ms` about 9–10 ms above its
  budget-jitter value.

Render-timestamp tolerance (48k C480 +100 ppm, 1 ms arrival,
`clock_render_jitter.csv`):

| Render p99 | 0.03 | 0.1 | 0.3 | 1.0 | 2.0 | 3.0 | 5.0 ms |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| B 480: lock / peak | 6.2 s / 3.1 | 8.0 / 1.5 | 7.8 / 3.0 | 10.2 / 2.5 | 10.4 / 4.1 | 10.7 / 5.0 | 12.4 / 8.7 |
| B 128: lock / peak | 6.3 / 1.4 | 6.7 / 2.5 | 6.4 / 2.2 | 6.3 / 3.0 | 10.0 / 5.1 | 7.0 / 2.1 | **40.1 / 176.5, 1113 underruns** |

**OI-3: render-timestamp jitter must stay below the render period.** At
5 ms p99 with a 2.67 ms period (B 128), the late wakes exceed the period,
the render DLL loses the device timeline, and the slot fails. Up to 1 ms p99
costs little. Up to 3 ms p99 it works but adds lock time. Device-clock
positions are recommended. Wake timestamps are acceptable at S1's measured
0.12 ms rms.

### 6.7 Loss (TH-15)

200 ms and 20 ms dropouts at t = 30 s (48k C480/B480 +100 ppm, 1.0 ms
arrival), measured against `target_ms`:

| Dropout | Variant | Back within ±0.5 ms | Max \|δ\| after | Clamp |
| :--- | :--- | :--- | :--- | :--- |
| 200 ms | proposed (DLL shift, resume tracking, aligned priming) | **0.02 s** | 101.1 ppm | no |
| 200 ms | re-prime in acquisition | 0.02 s | 104.8 ppm | no |
| 200 ms | arrival DLL re-seeded instead of shifted | never | 303.2 ppm | no |
| 20 ms | all variants | 0.01 s | 103.6 ppm | no |

TH-15 passes. The round-1 "17.5 s against raw target_ms" came from target
jitter, which the hysteresis now removes.

### 6.8 TH-1 / TH-2 with ρ from the locked loop

90 s runs (C480/B480, 1.0 ms arrival). THD+N is taken at N = 2^20 over the
last 22 s, with the ρ sequence applied to the ASRC.

| Conversion | Tone | ±12-bin (±0.55 Hz) notch | ±2 Hz notch | Close-in 0.55–2 Hz |
| :--- | :--- | :--- | :--- | :--- |
| 48k+100 ppm → 48k | 997 Hz | −87.8 dB | **−118.7 dB** | −87.8 dBc |
| | 19 kHz | −62.0 dB | **−93.0 dB** | −62.0 dBc |
| 44.1k−100 ppm → 48k | 997 Hz | −92.7 dB | **−116.1 dB** | −92.7 dBc |
| | 19 kHz | −67.1 dB | **−93.6 dB** | −67.1 dBc |

* rubato reads the same as the custom ASRC with the ±12-bin notch (to
  0.1 dB), which confirms that this is loop FM, not resampler error.
  With the ±2 Hz notch the two differ by up to 3.1 dB, which is resampler
  floor.
* At 19 kHz the close-in level is 25.7 dB worse than at 997 Hz, which is the
  FM scaling 20·log10(19000/997) = 25.6 dB.
* Equivalent playhead jitter in 0.55–2 Hz at 997 Hz: 10^(−87.8/20)·√2 /
  (2π·997) ≈ 9 ns rms.
* With a ±2 Hz notch, which at N = 2^20 still counts the 4.8 Hz ASRC
  products, TH-1 has 16 dB of margin and TH-2 has 3 dB.

## 7. Open points handed on

* Story `9ccfe2` must measure the arrival-path jitter (capture on C, sender,
  network, receive wake on A). The TH-6 budget assumes ≤ 0.6 ms p99, and the
  matrix shows what 1.0 ms costs.
* Real jitter may be bursty or correlated, while the simulation draws it
  i.i.d. The M2 soak should log the DLL residuals, σ_r, re-locks and
  `target_ms` changes.
* The acquisition wobble (§6.3) reaches the clamp. Reducing it means a lower
  acquisition bandwidth or a lock-in that starts from d̂ once σ is moderate.
  That is a TH-5 trade-off for the fold story.
* The TH-7 constant-drift margin at budget is 0.2 ppm. The lock threshold
  (2.5 ppm) was tuned on this matrix.
* `run_flat` per-tap cost (§3.9) should be fixed in the port.

## 8. Proposed SPEC changes

> **Superseded in part.** `docs/SPEC.md` (folded by Skald story `e103f6`)
> and the binding corrections recorded on `e103f6` supersede §8.6, §8.7,
> §8.9 and §8.10 of this note. Implement against SPEC.md, not §8.

The fold story applies the replacement text below; the human decides each
change. Every block replaces the named section or row entirely and carries
a one-line justification. Text in [brackets] is an editorial note, not SPEC
text. Only changes the data in this note supports are listed.

### 8.1 Appendix B, OI-4

[Justification: §4.2–§4.3; ablation in §6.2.]

```text
| OI-4 | DLL bandwidths and coefficients (§5.6.2) | Decided by S4 (`f5826f`): 0.05 Hz, ζ 0.7, least-squares start-up, 0.5 ms burst merge, min-delay prefilter (min(16 bursts, 0.1 s)) on both DLLs |
```

### 8.2 Appendix B, OI-5

[Justification: §4.6 and §6.1–§6.2.]

```text
| OI-5 | PI gains, lock criterion, acquisition → tracking switch, slew-limit values (§5.6.3) | Decided by S4 (`f5826f`): acquisition 1 Hz / ζ 0.8; tracking design 0.065 Hz / ζ 1.2 with a 1 s error low-pass (measured 0.085 Hz, ζ 0.91); slew 20000 / 8 ppm/s; lock on |e| ≤ 0.01 ms and DLL rate s.e. ≤ 2.5 ppm; direct switch to the DLL rate ratio at lock |
```

### 8.3 Appendix B, OI-6

[Justification: §3.]

```text
| OI-6 | `rubato` vs custom; phases, Kaiser β, transition band, tap count, look-ahead `H` (§5.5.1, §5.7) | Decided by S4 (`f5826f`): custom; N = 64, L = 256, β and cutoff per §5.7 (β 14.47 at 48 kHz, 9.34 at 44.1 kHz), H = ceil(N·max(1, fs_in/fs_out)/2) = 32 for fs_in ≤ fs_out |
```

[Also suggested for OI-3: "S4: render-timestamp jitter must stay below the
render period; ≤ 1 ms p99 costs little; the device-clock position is
preferred."]

### 8.4 §5.5.1 Low watermark

[Justification: H from §3.1. The formula and the exemption are unchanged.]

````text
#### 5.5.1 Low watermark

```text
W_low = ceil((2 ms + T_block) × fs_in / 1000) + H
      = ceil((2·fs_out + 1000·B) × fs_in / (1000·fs_out)) + H    (integer form)
```

`T_block = B / fs_out × 1000` is the render period in ms, where `B` is the
render period in output frames. `H` is the ASRC look-ahead in input frames
(§5.7): `H = ceil(N × max(1, fs_in / fs_out) / 2)` with `N = 64`, that is
32 for every `fs_in ≤ fs_out`, 35 for 48 kHz → 44.1 kHz, 64 for
96 kHz → 48 kHz and 128 for 192 kHz → 48 kHz. Compute `W_low` with the
integer form, so that exact products do not round up by a frame. Examples:

* 48 kHz input, 10 ms render period (B = 480 at 48 kHz):
  `W_low = 576 + 32 = 608` frames.
* 48 kHz input, B = 128 at 48 kHz: `W_low = (96 + 128) + 32 = 256`.
* 44.1 kHz input, 10 ms render period: `ceil(529.2) = 530`, `+ 32 = 562`.
* 96 kHz input, B = 480 at 48 kHz: `1152 + 64 = 1216`.

At the start of each render block in Streaming, if the available frames
`W − R` are below `W_low`, the render thread starts a fade-out of `F`
frames and then enters **Concealing**.

**Exemption for a known end of timeline.** If an `EndOfStream{at}` or a
same-generation `Reset{at}` is pending and `R < at`, the frames up to
`at` are a known final segment, and the low watermark does not apply to
them. The render thread does not enter Concealing. It plays through to
`at` with the fade-out scheduled to reach 0 at `at` (§5.5.3). Where the
ASRC look-ahead window extends past `at`, it reads zeros instead of
waiting for frames.
````


### 8.5 §5.6.2 Two DLLs and fill at a common instant

[Justification: §4.2–§4.4. Without the min-delay prefilter TH-6 drops to
90/96 (0.6 ms) and 51/96 (1.0 ms). Re-seeding instead of shifting fails
TH-15.]

```text
#### 5.6.2 Two DLLs and fill at a common instant

* **DLL form** (both DLLs). A second-order DLL tracks a line
  `X̂(t) = p + r·(t − t_p)` through (time, cumulative frames) points. For a
  point `(t, X)` that reaches the loop: `e = X − X̂(t)`,
  `p ← X̂(t) + k1·e`, `r ← r + k2·e`, `t_p ← t`. Steady-state gains are per
  unit time: `k1 = min(K1·Δt, 1)`, `k2 = K2·Δt`, with `Δt` the time since the
  previous point, `K1 = 2ζω`, `K2 = ω²`, `ω = 2π·f3dB/κ(ζ)` and
  `κ(ζ) = √(1 + 2ζ² + √((1 + 2ζ²)² + 1))`. Values: **f3dB = 0.05 Hz,
  ζ = 0.7** (K1 = 0.2147 s⁻¹, K2 = 0.02351 s⁻²). All state is f64.
* **Start-up.** For the n-th point (n ≥ 2) the DLL uses the least-squares
  gains `k1 = 2(2n − 1)/(n(n + 1))`, `k2 = 6/(n(n + 1)·T̄)`, where `T̄` is the
  mean point spacing so far, while this `k1` exceeds `K1·Δt`; this ends by
  itself at an age of about `4/K1` (18.6 s). The first point seeds `p = X`
  and `r` = the nominal rate.
* **Burst merge** (arrival only). Measurements less than 0.5 ms after the
  previous one belong to the same burst; only the burst's last
  measurement (the write index after the burst) becomes a point, emitted
  when the next burst starts.
* **Min-delay prefilter** (both DLLs). Points are grouped into windows of
  `min(16 × mean point spacing, 0.1 s)`; of each window only the point with
  the largest `X − r·t` (the earliest arrival or wake relative to the
  current rate) reaches the loop. This relies on the delays being one-sided
  (they can make a point late, never early).
* **Rate and lock statistic.** Each DLL publishes `r` and
  `σ_r = σ_e·√(12/(n·T²)) / r`: `σ_e` is the RMS of `e` over the last 2 s
  (exponential average), `n` the points used and `T` the time since
  seeding. `d̂ = (r_W / fs_in) / (r_Y / fs_out) − 1` estimates the drift;
  `√(σ_r,W² + σ_r,Y²)` is the lock statistic of §5.6.3.
* **Arrival DLL** (network thread) over `(t_k, W_k)`: `t_k` is the datagram
  arrival time (monotonic clock), `W_k` the write index after the write;
  updated only when frames were written (§5.4 step 8). When an accepted
  datagram starts a new timeline and the frame-index jump `fd` from
  `next_frame` is known, the DLL is shifted by `−fd` (`p` and pending points),
  keeping rate, gains and age. A new session, epoch or format re-initialises
  it. It is published to the render thread lock-free (seqlock or triple
  buffer of atomics: `p`, `r`, `t_p`, `σ_r`).
* **Render DLL** (render thread) over `(t_j, Y_j)`: `t_j` is the
  render-block timestamp and `Y_j` the cumulative output frames; same
  parameters, no burst merge. The timestamp SHOULD be the device clock
  position (WASAPI `IAudioClock::GetPosition` with its QPC timestamp); a
  wake-up timestamp is acceptable while its jitter stays well below the
  render period (≤ 1 ms p99 recommended).
* **Fill** at the render block's instant `t = t_j`, before the block is
  processed: `fill(t) = Ŵ(t) − (R + φ + ρ·(Ŷ(t) − Y_j))`, in input frames,
  with `φ` the ASRC fractional read phase and `ρ` the previous block's ratio.
  Both DLLs are evaluated at the **same instant `t`**. Fill is converted to
  ms with `/ fs_in × 1000`.
```

### 8.6 §5.6.3 PI controller

[Justification: §4.6; the direct switch is worth 21 points of TH-6 at the
budget (§6.2); TH-5 in §6.1.]

```text
#### 5.6.3 PI controller

* **Plant and gains.** `d(fill_ms)/dt = 1000·(d − δ)` for a client clock
  drift `d`. `δ = clamp(Kp·e_f + I, −δ_max, +δ_max)`, slew-limited, with
  `I ← I + Ki·e_f·T_block`; `e = fill_ms − target_ms` (§5.6.4) and `e_f` is
  `e` through the mode's error low-pass. `Kp = 2ζω/1000` (per ms of error),
  `Ki = ω²/1000`, `ω = 2π·f3dB/κ(ζ)` (§5.6.2).

  | Mode | f3dB | ζ (design) | Kp (ppm/ms) | Ki (ppm/(ms·s)) | Error low-pass | Clamp δ_max | Slew |
  | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
  | Acquisition | 1.0 Hz | 0.8 | 4603 | 8277 | none | 2000 ppm | 20000 ppm/s |
  | Tracking | 0.065 Hz | 1.2 | 349.0 | 21.15 | first order, τ = 1.0 s | 500 ppm | 8 ppm/s |

  With the low-pass the tracking loop measures f3dB = 0.085 Hz with a 15 %
  step overshoot (that of a pure PI loop with ζ = 0.91), meeting TH-5.
* **Anti-windup:** `I` does not accumulate in a block where `δ` is at the
  clamp or at the slew limit.
* **Lock criterion** (acquisition → tracking), all held continuously for
  0.5 s: at least 0.5 s in acquisition; the error averaged over 0.5 s within
  ±0.01 ms; the DLL lock statistic (§5.6.2) ≤ 2.5 ppm. A change of
  `target_ms` restarts the hold.
* **Lock switch.** When the criterion is met: `δ = I = d̂` (§5.6.2, clamped
  to ±500 ppm), the tracking gains, clamp and slew apply at once, and the
  tracking error low-pass starts from 0. The loop is **locked** from that
  block (TH-6 to TH-10; TH-8 is measured from the next block).
* **Target changes after lock.** Any change of `target_ms` (§5.6.4) returns
  the loop to acquisition with `I` kept; it locks again by the same
  criterion.
* **Start of Streaming.** On Priming → Streaming, the render thread
  advances the read position by
  `max(0, min(fill − target_frames, (W − R) − W_low))` frames (integer part
  discarded from the ring, fraction into `φ`), so the loop starts with zero
  error. The first Streaming of a session starts in acquisition with
  `I = 0`. A re-prime within the same session resumes in tracking with
  `δ = I` = the last locked trim if the loop had locked, otherwise in
  acquisition with that seed.
* Frozen (no update) in Priming, Concealing, Stalled and Idle.
* Each block, `ρ` is computed in f64 and handed to the ASRC.
```

### 8.7 §5.6.4 Adaptive buffer target (additional; replaces the bullets after the worked examples' formula block)

[Justification: §4.8, §6.5. As written, `target_ms` steps by 0.5–1.3 ms
with 1 ms jitter and drives the trim 68–136 ppm off the drift; the
hysteresis version passes TH-7/TH-10 against `target_ms` itself, re-buffers
a burst increase in 3.5 s, falls within 30 s after a burst decrease, and
never re-locked in 192 matrix runs. Cost: up to 3.9 ms (0.6 ms jitter) or
5.0 ms (1.0 ms) above the as-written value.]

```text
`required_frames` is the `target_frames` of the formula above.
`target_frames` (and `target_ms`) used by priming and the PI follow it with
hysteresis:

* `period_ms` is the median of the last 32 inter-arrival intervals of at
  least 0.5 ms (the burst period). A burst-size change is assumed when
  `observed_burst_ms > 1.5 × period_ms` and `> period_ms + 5`.
* `head_ms = max(1.0, 1.5 × (observed_burst_ms − period_ms))`, or 1.0 during
  a burst-size change, rounded up to a multiple of 0.25 ms; `head` is in
  `fs_in` frames, rounded up.
* **Rise (immediate):** if `required_frames > target_frames`,
  `target_frames = required_frames + head`, where `head` is never smaller
  than the head of the previous rise unless a burst-size change is
  assumed. A rise of more than 2 ms re-buffers (§5.5.2).
* **Fall (bounded):** if `target_frames − required_frames > 2 × head` holds
  continuously for 20 s, `target_frames = required_frames + head`.
* Until the clock loop first locks, `target_frames = required_frames + head`
  with `head` non-decreasing.
* `target_ms = target_frames / fs_in × 1000`. The PI uses it directly.
```

### 8.8 §5.7 ASRC

[Justification: §3; unchanged from round 1 apart from the measurement
bullet's 20–24 kHz report and the port notes.]

```text
### 5.7 ASRC (amendment 6)

* **Custom polyphase windowed-sinc** (spike S4 chose it over `rubato`,
  which does not expose the fractional phase `φ` that §5.6.2 needs, has no
  Kaiser window, and at 64 taps fails TH-3). Naive sample dropping or
  duplication, and low-order polynomial interpolators, are rejected.
* **Prototype:** `h(t) = 2fc·sinc(2fc·t)·I0(β√(1 − (2t/N)²))/I0(β)` for
  `|t| < N/2` samples at `fs_ref = min(fs_in, fs_out)`, with **N = 64**.
  It is normalised to unit mean DC gain over phases.
* **Design rule:** `f_pass = 20 kHz`, `f_stop = fs_ref − 20 kHz`,
  `A = 8 + 14.36·N·(f_stop − f_pass)/fs_ref`. If `A > 140 dB`, set
  `A = 140 dB` and `f_stop = f_pass + (A − 8)·fs_ref/(14.36·N)`. Then
  `β = 0.1102·(A − 8.7)` and `fc = (f_pass + f_stop)/2`. Results: 48 kHz
  reference: A 140 dB, β 14.469, fc 23 447 Hz, transition
  20–26.9 kHz. 44.1 kHz reference: A 93.4 dB, β 9.339, fc 22 050 Hz,
  transition 20–24.1 kHz.
* **Phases:** **L = 256** tabulated phases ((L + 1) × N f32 coefficients,
  64 KiB, shared read-only per conversion). The two phases around `φ·L`
  are interpolated linearly.
* **Cutoff scaling:** when `fs_out < fs_in`, the kernel is stretched by
  `fs_in/fs_out`: tap `j` of the output at read position `P` gets
  `(fs_out/fs_in)·h((j − P)·fs_out/fs_in)`. That scales the cutoff by
  `fs_out/fs_in` and uses `2·ceil(N·fs_in/(2·fs_out))` taps.
* **Look-ahead:** an output frame at read position `P = R + φ` reads input
  frames `R − H + 1 … R + H`, with
  `H = ceil(N·max(1, fs_in/fs_out)/2)` (§5.5.1).
* **Interface and numerics:** stereo f32 frames in and out, f32
  coefficients and accumulation, f64 read position and ratio. Within a
  block, `P_k = P_0 + ρ·k`, so no rounding accumulates. `R` and `φ` are
  observable. `ρ` is constant within a block and changes only at block
  boundaries. The processing call MUST NOT allocate (all buffers are sized
  at slot allocation for the largest ratio and block), and MUST NOT index
  without checks (§5.1).
* The ASRC input is always sanitized (§5.2). Changes of `ρ` between blocks
  MUST NOT produce clicks (step test in story `0b18ec`; spike S4 measured
  no residual above the −129 dBFS floor for ±2000 ppm steps).
* **Measurement** (TH-1 to TH-4, `lanmixer-testkit::analysis`): f64 FFT
  with a 7-term Blackman-Harris window and a ±12-bin notch. **N ≥ 2^18,
  and 2^20 is recommended, for any ratio within 0.1 % of an integer ratio
  (for example 48 kHz + 100 ppm → 48 kHz).** Its products sit at
  `f0 ± k·|ρ − 1|·fs_in` (4.8 Hz for 100 ppm), and the blind zone is
  `±(12 + 7)·fs/N` (±13.9 Hz at 2^16, ±0.87 Hz at 2^20). 44.1 kHz → 48 kHz
  products are 300 Hz apart, so 2^16 is enough there. Band and notch
  arguments are validated: an empty or invalid band is an error, never
  −∞ dB. TH-4 reports the 20–24 kHz alias level next to the in-band
  figure. With `ρ` driven by the clock loop, TH-1/TH-2 use a ±2 Hz notch at
  N = 2^20 and the 0.55–2 Hz level is reported separately (§5.11).
```


### 8.9 Companion edits (outside the required list)

* **§5.5.2 (new bullet, re-buffer).** "When `target_ms` rises by more than
  2 ms (§5.6.4) in Streaming or Concealing, the render thread fades out
  over `F` frames and returns to Priming without discarding frames; the
  read position is kept. It leaves Priming as in §5.6.3 (Start of
  Streaming)." [Justification: without it, a burst increase from 480 to
  1024 frames produced 1229 underruns in 60 s under either target policy
  (§4.8). With it: 1 underrun, back in tracking after 3.5 s.]
* **§5.3.4, Priming row, Exit column:** "When available frames ≥ target
  frames (§5.6.4) and both DLLs have a point: Streaming, with a 2 ms
  fade-in, after discarding the excess above target (§5.6.3); clock loop
  as in §5.6.3." [Justification: the loop starts at e ≈ 0 (§4.6).]
* **§5.5.3, last bullet:** "On a re-prime within the same session, the
  clock loop resumes as in §5.6.3." [Justification: TH-15 (§6.7).]
* **§5.4 step 5:** shift the arrival DLL by `−fd` when a timeline starts
  with a known frame-index jump (§5.6.2). [Justification: re-seeding
  fails TH-15 (§6.7).]
* **§5.6.4 worked examples:** replace `H` with 32: 1047 (23.74 ms), 1136
  (23.67 ms), 432 (9.00 ms), and max(480, 432) = 480. These are
  `required_frames`; `target_frames` adds the head. [Justification: §4.9.]

### 8.10 Threshold revisions (§5.11)

| ID | Current | Proposed | One-line justification |
| :--- | :--- | :--- | :--- |
| TH-1 | fixed ratio only | Add: "With `ρ` driven by the locked loop, THD+N ≤ −100 dB at N = 2^20 with a ±2 Hz notch, and the level within 0.55–2 Hz of the 997 Hz tone ≤ −80 dBc" | Measured −116.1 dB and −87.8 dBc. The standard notch counts loop wow; ±2 Hz still sees the 4.8 Hz ASRC products |
| TH-2 | fixed ratio only | Add: "Loop-driven THD+N ≤ −90 dB with a ±2 Hz notch, close-in level ≤ −54 dBc at 19 kHz" | Measured −93.0 dB and −62.0 dBc. The FM scaling from 997 Hz is +25.6 dB |
| TH-4 | "alias products of input tones above 24 kHz are ≤ −90 dB" | "... alias products that land in 20 Hz–20 kHz are ≤ −90 dB; the 20–24 kHz level is reported" | 64 taps give −139.9 dB in band but −18.2 dB at 23.5 kHz. Literal compliance needs N ≈ 80 when downsampling (+0.17 ms) |
| TH-6 | lock within 10 s | "within 10 s at arrival-timestamp jitter ≤ 0.6 ms p99 and render-timestamp jitter ≤ 0.1 ms p99; within 20 s up to 3 ms p99" | 96/96 at budget (worst 9.9 s). Jitter grid worst 18.5 s at ≤ 3 ms |
| TH-7 | ±5 ppm | "±5 ppm for constant drift at the TH-6 jitter budget; ±10 ppm while the drift ramps at ≤ 1 ppm/s" | Constant 80/80 at budget (worst 4.8 ppm, thin margin). Ramp worst 7.0 ppm, bound a/(ζω) = 9.3 ppm |
| TH-10 | ±0.5 ms of `target_ms` | Unchanged wording; `target_ms` per the new §5.6.4 | 96/96, worst 0.055 ms |
| TH-15 | ±0.5 ms of target within 5 s, no clamp | Unchanged wording; `target_ms` per the new §5.6.4 | 200 ms dropout: 0.02 s, max 101 ppm |

The round-1 proposals TH-6 "20 s at 1 ms", TH-7 "20 ppm peak / 10 ppm rms"
and "TH-10/TH-15 against the effective target" are withdrawn.
