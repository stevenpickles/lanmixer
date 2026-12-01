# Clock recovery and ASRC: design note (spike S4)

Skald story `f5826f`. This note decides the values that SPEC.md marks
`TBD (spike S4)`: OI-4 (DLLs), OI-5 (PI loop) and OI-6 (ASRC), plus the
look-ahead `H` that §5.5.1 needs. It is backed by a simulation in
`spikes/s4-clock-asrc/`. SPEC.md is **not** edited here. The last section,
"Proposed SPEC changes", gives replacement text for a later fold story.

All numbers below come from the committed tables in
`spikes/s4-clock-asrc/results/` (`asrc.md`, `clock.md`, one CSV per table).
The commands in §1 regenerate them from fixed seeds.

## 0. Summary

**Decisions**

* **ASRC: custom polyphase windowed-sinc, not rubato.** N = 64 taps per
  phase, L = 256 phases, linear interpolation between adjacent phases, Kaiser
  window. β and cutoff follow from a stopband rule (§3.2). Look-ahead
  `H = ceil(N · max(1, fs_in/fs_out) / 2)`, which is 32 input frames for
  every fs_in ≤ fs_out (0.67 ms at 48 kHz). rubato 5.1.0 is allocation-free
  and clean. It cannot expose the fractional phase φ, though, and Gate 1
  decision 5 makes that decisive. It also has no Kaiser window, and at
  64 taps it fails TH-3 by up to 45 dB.
* **DLLs:** a second-order DLL on each side. Gains are per unit time
  (`K1 = 2ζω`, `K2 = ω²`, multiplied by the update interval). Closed-loop
  −3 dB bandwidth is 0.02 Hz with ζ = 0.7. They start on least-squares
  (growing-memory) gains, so the start-up transient is gone. The arrival
  DLL merges each burst (updates < 0.5 ms apart) into one point, the write
  index after the burst. After a loss that starts a new timeline, it is
  **shifted** by the frame-index jump, not re-seeded.
* **PI:** acquisition is f₃dB 1.0 Hz with ζ 0.8 (Kp 4603 ppm/ms, Ki 8277
  ppm/(ms·s)). Tracking uses a design of f₃dB 0.065 Hz, ζ 1.2 (Kp 349 ppm/ms,
  Ki 21.1 ppm/(ms·s)), plus a 1 s first-order low-pass on the error. With
  the low-pass in place it measures 0.085 Hz and an equivalent ζ of 0.91.
  The clamps are 2000 and 500 ppm. Slew is 20000 ppm/s in acquisition and
  8 ppm/s in tracking. The lock criterion uses the DLLs' own rate standard
  error (≤ 3 ppm). A 3 s blend follows, with the integrator seeded from the
  DLL rate ratio. **Lock is the end of the blend.**
* **Effective target:** after lock, the PI follows an effective target. It
  starts at the fill at lock and moves toward `target_ms` at ≤ 0.002 ms/s.
  A rise of more than 2 ms above it triggers re-acquisition. Without this,
  jitter-driven jumps of `target_ms` (±0.7 ms) push the trim up to
  135 ppm off the true drift (§5.6).
* **Priming exit** discards the excess above target, so the loop starts at
  e ≈ 0. A re-prime within a locked session resumes in tracking with the
  last locked trim.

**Threshold results** (baseline: arrival jitter 1 ms p99, render-timestamp
jitter 0.1 ms p99, 96 scenarios of 60 s each)

| ID | Result | Worst | Notes |
| :--- | :--- | :--- | :--- |
| TH-1 | **pass** (fixed ratio, N = 2^20) | −118.9 dB (44.1k) | 48k+100 ppm: −141.5 dB |
| TH-1, loop-driven | **fail** with the ±12-bin notch (±0.55 Hz): −84.7 dB. **Pass** with a ±2 Hz notch: −112.5 dB | | Close-in FM from trim noise at 0.55–2 Hz. Identical for rubato, so it is not the resampler (§6.7) |
| TH-2 | **pass** | −106.2 dB (44.1k) | |
| TH-3 | **pass** | 0.0003 dB | rubato at 64 taps: 44.75 dB |
| TH-4 | **pass in band** (aliases landing in 20 Hz–20 kHz ≤ −139.9 dB). **Fail as literally worded** (tones at 24.5–26 kHz alias to 22–23.5 kHz at −18 dB) | | N = 80 with an output-Nyquist stopband passes the literal reading at −110.6 dB (§3.5) |
| TH-5 | **pass** | acq 1.03 Hz / ζ 0.79; trk 0.085 Hz / ζ 0.91 | |
| TH-6 | **fail** 49/96 | 17.7 s | Information limit of 1 ms p99 jitter (§4.6). All 96 lock within 20 s |
| TH-7 | **fail** 59/96 | 18.5 ppm peak, ≤ 8.8 ppm rms | Same cause. All 96 are within 20 ppm peak and 10 ppm rms |
| TH-8 | **pass** | 8.0 ppm/s | the slew limit |
| TH-9 | **pass** | 2000 / 310 ppm | |
| TH-10 | **pass** against the loop's effective target (0.127 ms). **Fail** against `target_ms` as written (1.23 ms) | | `target_ms` itself jumps with jitter (§4.9) |
| TH-11 | **pass** | 136 frames above one block | |
| TH-12 | **pass** 96/96 | 0 | fails only at 3 ms + 3 ms jitter with C 1024 (2 underruns) |
| TH-15 | **pass** | 0.02 s, no clamp | against the effective target. 17.5 s against raw `target_ms`, for the same reason as TH-10 |

**Proposed threshold revisions** (§8.9): TH-4 measured in band; TH-6 lock
≤ 20 s at ≤ 1 ms p99 arrival jitter; TH-7 ≤ 20 ppm peak and ≤ 10 ppm rms;
TH-10 and TH-15 against the effective target; the loop-driven TH-1 with a
±2 Hz notch and the close-in level reported. The alternative to revising
TH-6 and TH-7 is a stated jitter budget: ≤ 0.5 ms p99 arrival jitter for
10 ms bursts (§4.6).

## 1. Reproduction

```sh
cd spikes/s4-clock-asrc
cargo run --release -- all        # about 35 s; rewrites results/*.md and results/*.csv
git diff --exit-code results/     # the committed tables are reproduced exactly
cargo fmt --check
cargo clippy --release --all-targets -- -D warnings

# One scenario, printing metrics (arguments: fs_in C B drift_ppm ramp_ppm_s
# arrival_p99_ms render_p99_ms [dropout_ms at t = 30 s]); S4_TRACE=1 prints
# a 0.5 s trace of trim, fill and target.
cargo run --release -- one 48000 480 480 100 0 1.0 0.1
cargo run --release -- one 48000 480 480 100 0 1.0 0.1 200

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
* Runtime: about 31 s for the whole set (release, Windows, x86-64). The
  96-scenario clock matrix is under 2 s. The 2^20-point THD+N runs take
  most of the time.
* Reproducibility: two runs on Windows produce byte-identical tables. A
  Linux run (`rust:1.100` container) matches every table except two rubato
  `len=256` THD+N cells, which differ by 0.1 dB. rubato picks its SIMD
  kernel at run time. Every custom-ASRC and clock-simulation number is
  identical across the two platforms.
* Exploration overrides: `S4_DLL` (DLL f3dB), `S4_ELP` (tracking error
  low-pass), `S4_ZT` and `S4_FT` (tracking ζ and f3dB), `S4_FF` (1 = continuous
  DLL-rate feed-forward) and `S4_OUT` (output directory). The committed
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
| custom N=64 (in-band rule) | **−139.9 dB** | −18.2 dB (24.5 kHz tone → 23.5 kHz) |
| custom N=64, f_stop = fs_out/2 | −95.4 dB | −86.6 dB |
| custom N=80, f_stop = fs_out/2 | −111.6 dB | **−110.6 dB** |
| rubato len=64 / 128 / 256 | −107.4 / −138.5 / −135.7 dB | −43.6 / −49.6 / −64.3 dB |

Levels are dB relative to the −1 dBFS input tone, for tones at 24.5, 25, 26,
28, 30, 34, 40 and 47 kHz.

TH-4 says "alias products of input tones above 24 kHz ≤ −90 dB". Read
literally, a 24.5 kHz tone must not appear at 23.5 kHz above −90 dB. With
f_pass = 20 kHz that needs a 4 kHz transition at fs_ref = 48 kHz. Kaiser
then gives A = 8 + 14.36·N·(4/48), which is 84.6 dB at N = 64 and 103.7 dB at
N = 80. So the literal reading **cannot be met at 64 taps without moving
the passband edge below 20 kHz**. TH-1 and TH-2 measure 20 Hz–20 kHz, and
products in 20–24 kHz are inaudible, so this note proposes reading TH-4 in
band (§8.9). The option of meeting the literal wording instead is to use
N = 80 with f_stop = fs_out/2 for conversions where fs_in > fs_out. That
adds 0.17 ms and 25 % more MACs, but only for downsampling streams. With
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
allocation in `process`. Its indexing is proven in bounds but still uses
`[]`; the production port should use checked slices (§5.1).

## 4. Clock recovery

### 4.1 Plant

With ρ = (fs_in/fs_out)(1 + δ) and a client clock that runs at
fs_in·(1 + d) in server time, the fill F (in input frames) obeys
`dF/dt = fs_in·(d − δ)`. In ms, `dF_ms/dt = 1000·(d − δ)`. A trim error of
1 ppm moves the fill by 1 µs per second. A PI controller
`δ = Kp·e + Ki∫e dt` on e = F_ms − target_ms closes a type-2 loop:

```text
s² + 1000·Kp·s + 1000·Ki = 0   =>   ωn² = 1000·Ki,   2ζωn = 1000·Kp
Kp = 2ζωn / 1000   [per ms of error],   Ki = ωn² / 1000   [per ms·s]
```

**Bandwidth** in this note means the −3 dB frequency of the closed loop
`H(s) = (2ζωn s + ωn²)/(s² + 2ζωn s + ωn²)` (target → fill, which is also
client phase → read position). It is `f3dB = κ(ζ)·fn` with
`κ(ζ) = √(1 + 2ζ² + √((1 + 2ζ²)² + 1))`. For example κ(0.8) = 2.184.

### 4.2 Timestamp DLLs (OI-4)

Each DLL tracks a line `X̂(t) = p + r·(t − t_p)` through (time, cumulative
frames) pairs. The arrival DLL uses `(t_k, W_k)`. The render DLL uses
`(t_j, Y_j)`. On an update at time t with value X:

```text
e  = X − (p + r·(t − t_p))
p ← p + r·(t − t_p) + k1·e
r ← r + k2·e,   t_p ← t
steady state:   k1 = min(K1·Δt, 1), k2 = K2·Δt,  K1 = 2ζω, K2 = ω²
start-up (n = update count, T̄ = mean update spacing):
                k1 = 2(2n − 1)/(n(n + 1)),  k2 = 6/(n(n + 1)·T̄)
```

* **Per-unit-time gains.** Updates arrive irregularly (datagrams in
  bursts, render wakes that vary). Scaling the gains by the elapsed Δt keeps
  the loop bandwidth independent of the update rate.
* **Least-squares start-up.** The start-up pair above is the growing-memory
  least-squares line fit in α-β form. It is used while k1 exceeds the
  steady-state k1, then hands over. The first version used a geometric
  bandwidth glide (2 Hz → 0.02 Hz over 8 s) instead. It narrowed faster
  than the initial 100 ppm rate error decayed, and left a −27 ppm rate
  error at lock that took 30 s to decay (first spike runs). Least squares
  removes the initial condition exactly.
* **Burst merge (arrival only).** The client sends each capture block as
  back-to-back datagrams. Updates closer than 0.5 ms to the previous one
  belong to the same burst. The DLL restores its pre-burst state and redoes
  the update with the latest (t, W). It therefore tracks the write index
  **after** each burst, which is the assumption §5.6.4's floor relies on.
  It also counts one point per burst, not per datagram.
* **Bandwidth 0.02 Hz, ζ 0.7** (K1 = 0.0859 s⁻¹, K2 = 0.00376 s⁻²). DLL
  phase noise inside the tracking bandwidth is differentiated into trim
  noise. With τ_e = 2 s, 0.05 Hz against 0.02 Hz gave 8/96 against 15/96
  passes of the strict ±5 ppm TH-7, and loop-driven close-in levels of
  −83 against −91 dB. Narrower than 0.02 Hz makes no difference within
  60 s, because the DLLs are still on least-squares gains. Under a 1 ppm/s ramp, a type-2 DLL lags in phase
  by a/ω² = 0.048 frames/s² ÷ 0.00376 s⁻² ≈ 13 frames (0.27 ms) and has no
  rate error. That phase lag lowers the true fill relative to the
  estimate, and it is far inside the 1 ms floor margin of §5.6.4.
* **Rate and standard error.** Both DLLs report the rate r and an estimate
  of its standard error, `σ_r = σ_e·√(12/(n·T²))/r`. Here σ_e is the RMS
  prediction error and T the DLL age. This is the least-squares slope
  error for n evenly spaced points over T. The ratio
  `d̂ = (r_W/fs_in)/(r_Y/fs_out) − 1` estimates the drift directly.
* **Timeline resets.** When a loss starts a new timeline (gap > 50 ms), the
  frame-index jump fd is known. Those frames never enter W, so the arrival
  DLL is shifted by −fd and keeps its rate, age and gains. Re-seeding it
  instead loses the phase to the jitter of one datagram, and in the 200 ms
  dropout the fill then never returns within ±0.5 ms (§6.5). A new session,
  epoch or format re-initialises the DLL.

### 4.3 Fill at a common instant

At render wake t_j, before the block is processed:

```text
fill(t_j) = Ŵ(t_j) − ( R + φ + ρ·(Ŷ(t_j) − Y_j) )        [input frames]
```

ρ is the ratio of the previous block. Ŷ(t_j) − Y_j is how far the device
has run past the start of this block at t_j. Scaling it by ρ projects the
playhead to the same instant at which Ŵ is evaluated. Wake jitter
therefore cancels to first order (§6.4).

### 4.4 PI controller (OI-5)

| Item | Acquisition | Tracking |
| :--- | :--- | :--- |
| Design f3dB / ζ | 1.0 Hz / 0.8 | 0.065 Hz / 1.2 |
| fn, ωn | 0.458 Hz, 2.877 rad/s | 0.0231 Hz, 0.1454 rad/s |
| Kp | 4603 ppm per ms | 349.0 ppm per ms |
| Ki | 8277 ppm per ms·s | 21.15 ppm per ms·s |
| Error low-pass τ_e | none | 1.0 s |
| Measured f3dB / equivalent ζ (B 480) | 1.028 Hz / 0.794 | 0.0847 Hz / 0.910 |
| Clamp | ±2000 ppm | ±500 ppm |
| Slew limit | 20 000 ppm/s | 8 ppm/s |

* **Tracking error low-pass.** Without it, block-to-block DLL noise
  passes through Kp. With a 0.05 Hz DLL, the 8 ppm/s slew limiter then
  clamps 74 % of tracking blocks (bang-bang chatter). With the chosen
  0.02 Hz DLL and no low-pass, the loop-driven THD+N is −72 dB with a
  ±0.55 Hz notch. With τ_e = 1 s the limiter never clamps and that figure
  improves to −85 dB. The low-pass lowers the loop's damping, so the
  tracking design uses ζ = 1.2 and f3dB = 0.065 Hz. The measured loop
  (the actual `ClockLoop` code, sinusoidal target modulation) then has
  f3dB = 0.085 Hz and a 15.3 % step overshoot. That is the overshoot of a
  pure PI loop with ζ = 0.91.
* **Lock criterion.** All of the following, held for 0.5 s: at least 1 s in
  acquisition; |e| averaged over 0.5 s ≤ 0.05 ms; and the combined DLL rate
  standard error `√(σ_r,W² + σ_r,Y²)` ≤ 3 ppm. The third condition is the
  one that matters. It ties lock to the information actually available
  (§4.6), not to a timer.
* **Blend.** When the criterion is met, the integrator is set to d̂ (the DLL
  rate ratio). Over 3 s, ωn, ζ and the slew limit glide geometrically (ζ
  linearly) from their acquisition to their tracking values, and τ_e
  glides in from 0. Gain changes are bumpless: the integrator absorbs
  (Kp_old − Kp_new)·e. The clamp stays at 2000 ppm during the blend.
  **Lock is declared at the end of the blend.** TH-6 is measured to that
  point, and TH-7 to TH-10 apply from it.
* **Anti-windup**, as in SPEC: the integrator does not accumulate in a
  block where δ is at the clamp or at the slew limit.
* **Effective target.** In acquisition the PI error uses target_ms. At lock
  the effective target is set to the current filtered fill, so e = 0 and
  δ does not step. After that it moves toward target_ms at ≤ 0.002 ms/s.
  If target_ms rises more than 2 ms above it, the loop re-acquires (back
  to acquisition, integrator kept, effective target = target_ms). §4.9
  explains why.
* **Priming exit.** When available ≥ target_frames, the render thread
  advances the playhead by `max(0, min(fill − target_frames,
  available − W_low))` and sets φ to the fractional part, then starts the
  loop. Without this, the fill at the start of Streaming is up to one burst
  above target (21 ms for a 1024-frame quantum), and the 2000 ppm clamp
  needs 10 s to work it off.
* **Re-prime within a session** (after a stall): if the loop had locked, it
  resumes in tracking with the last locked trim. Otherwise it starts in
  acquisition. With the DLL shift and the priming alignment, both work for
  a 200 ms dropout (§6.5). Tracking avoids the acquisition noise.

### 4.5 Discrete-time check

The loop runs once per render block (T = B/fs_out). The z-domain closed
loop is `F[j+1] = F[j] − 1000·T·δ[j]` with
`C(z) = Kp + Ki·T·z/(z − 1)`. Its characteristic polynomial is
`z² + (−2 + 1000T·Kp + 1000Ki·T²)·z + (1 − 1000T·Kp)`. For acquisition at
B = 480 (T = 10 ms): f3dB = 1.028 Hz, fn = 0.463 Hz, ζ = 0.809. At B = 128:
1.007 Hz and 0.802. These agree with the continuous design. ωn·T ≤ 0.03,
so block sampling does not matter.

### 4.6 What limits lock time and trim accuracy

The trim after lock can be no better than the DLLs' estimate of the
fs_in/fs_out ratio. For a least-squares line through n points spread
evenly over T seconds, with independent timing noise σ_t, the slope error
is

```text
σ_r = σ_t · √(12 / (n·T²)) = σ_t · √(12·T_b) / T^1.5        (T_b = burst period)
```

For a one-sided exponential delay with p99 = 1 ms, σ_t = 1/ln(100) ms =
0.217 ms. With 10 ms bursts: σ_r = 2.4 ppm at T = 10 s, and 3 ppm is
reached at T = 8.6 s. Add the 1 s minimum, the 0.5 s hold and the 3 s
blend, and lock comes at about 12 s, as measured (11.4–12.5 s for C = 480).
For a 1024-frame quantum (T_b = 21.3 ms) 3 ppm takes 11 s, so lock is at
about 14.5 s (measured 13.4–17.7 s). For 1 ms bursts it takes 4 s (lock
6.7–7.2 s).

So **TH-6 (≤ 10 s) and TH-7 (±5 ppm) cannot both be met at 1 ms p99
arrival jitter with 10–21 ms bursts**, by any estimator that averages
timestamps. To reach 3 ppm by 6.5 s (lock at 10 s) with 10 ms bursts needs
σ_t ≤ 0.14 ms, which is about 0.66 ms p99. The jitter table agrees: with
0.1 ms arrival jitter, C 480 locks in 5.3 s with a 2.9 ppm peak error.

One option was tried and dropped: weighting "late" errors down to follow
the low-delay edge of a one-sided delay distribution. At a weight of 0.3
it improved the peak error from 6.4 to 3.9 ppm. At 0.1 it was worse, and at
0.03 the loop never locked. It also breaks the least-squares start-up. Its
benefit depends on the delay distribution really being one-sided, so it
was not adopted.

### 4.7 W_low and H (§5.5.1)

With N = 64: `H = ceil(N·max(1, fs_in/fs_out)/2)`. That is 32 for fs_in ≤
fs_out, 35 for 48k → 44.1k, 64 for 96k → 48k and 128 for 192k → 48k.

| fs_in | B @ 48k | H | W_low (frames) | W_low (ms) |
| :--- | :--- | :--- | :--- | :--- |
| 44 100 | 128 | 32 | 238 | 5.397 |
| 44 100 | 480 | 32 | 562 | 12.744 |
| 48 000 | 128 | 32 | 256 | 5.333 |
| 48 000 | 480 | 32 | 608 | 12.667 |
| 96 000 | 128 | 64 | 512 | 5.333 |
| 96 000 | 480 | 64 | 1216 | 12.667 |

The §5.6.4 worked examples become: 1015 + 32 = **1047** frames (23.74 ms),
1104 + 32 = **1136** (23.67 ms), 400 + 32 = **432** (9.00 ms), and for the
`target_latency_ms = 10.0` row max(480, 432) = **480**.

### 4.8 Slew values

Tracking 8 ppm/s gives TH-8 (≤ 10 ppm/s) a 20 % margin. It is also well
above the 1 ppm/s ramp the loop must follow. Acquisition 20 000 ppm/s
(200 ppm per 10 ms block) only stops single-block jumps. A 1000 ppm/s
acquisition slew was tried first. It throttled a 1 Hz loop into a ±1200 ppm
limit cycle.

### 4.9 Why the effective target

§5.6.4 sets `observed_burst_ms` as the largest inter-arrival interval in a
trailing 10 s window. With 1 ms p99 jitter, the maximum of about 1000
exponential samples moves by several tenths of a millisecond each time an
extreme sample enters or leaves the window. In the runs, target_ms steps
by up to 0.79 ms (24.0–25.3 ms for 48k/480/480). But a 1 ms fill change
needs ∫(δ − d)dt = 1 ms. At the ±5 ppm TH-7 allows, that takes 200 s.
Feeding target_ms straight to the PI therefore makes the trim chase the
burst estimator. Measured with that policy, the peak trim error is 60–135 ppm
(§6.6). The effective target keeps the trim on the drift, and its 0.002 ms/s
rate costs at most 2 ppm. A real increase in burst size (> 2 ms) still
re-acquires at once. The price is that the filtered fill can sit up to 2 ms
below a newly risen target_ms, and in the matrix it is within 1.23 ms. That
fill is still above the floor, because the rise came from jitter the floor
already budgets 1 ms for. The matrix shows 0 underruns.

## 5. Simulation model (`src/sim.rs`)

* **Client:** the capture clock runs at fs_in·(1 + d(t)), with
  d(t) = d0 + ramp·t. Capture block k completes when the clock reaches
  (k + 1)·C frames, solved by Newton iteration. Each block is split by the
  §4.B.6 packetizer (m = 1). The block's datagrams leave at
  `t_k + 0.3 ms + J + i·5 µs`, where J is one exponential delay per block
  with the stated p99. J lumps together the capture callback, sender wake,
  network and receive-thread wake. Arrivals are clamped to be
  non-decreasing (FIFO; the SPSC ring cannot reorder).
* **Network thread:** §5.4 reduced to what clock recovery sees: seq and
  frame continuity, gap fill (≤ 50 ms), timeline reset (> 50 ms, or the 50 ms
  inter-arrival timer, or a render restart request), the overrun check, the
  burst estimator in 100 fixed 100 ms buckets, and the arrival DLL.
* **Render thread:** device block j is due at `t0 + j·B/fs_out`. The server
  DAC is the reference clock. It wakes at due + exponential jitter, clamped
  non-decreasing. States are Priming, Streaming, Concealing (with debt) and
  Stalled, following §5.3.4 and §5.5.2. The low watermark is checked at
  block start, and an underrun means an entry into Concealing. The adaptive
  target follows §5.6.4. The playhead advances by ρ·B per block, which is
  exactly what `asrc.rs` does. No audio is computed in the clock matrix.
* **Not modelled:** reordering, the OS scheduler's correlated wake
  patterns, device-period changes, and fades. The fades do not move the
  read position. Jitter is i.i.d. per block, which is optimistic if real
  jitter is bursty.
* **Metrics:** "after lock" starts at the end of the blend. TH-7 uses the
  true d(t), not the DLL's. TH-11 checks the raw fill W − P at each
  Streaming block start against ρ·B. Warm-up is 10 s.

## 6. Results

### 6.1 TH-5

| Mode | B | Design f3dB | Discrete f3dB | Measured f3dB | Overshoot | Equivalent ζ | TH-5 |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| acquisition | 128 | 1.000 | 1.007 | 1.007 | 18.0 % | 0.799 | pass |
| acquisition | 480 | 1.000 | 1.028 | 1.028 | 18.1 % | 0.794 | pass |
| tracking | 128 | 0.065 | 0.065 | 0.0847 | 15.3 % | 0.911 | pass |
| tracking | 480 | 0.065 | 0.065 | 0.0847 | 15.3 % | 0.910 | pass |

"Discrete" is the z-domain PI alone. "Measured" runs the actual `ClockLoop`
code, which includes the tracking error low-pass. The pass bands used are
0.7–1.4 Hz, 0.05–0.1 Hz and ζ 0.7–1.0.

### 6.2 Scenario matrix

96 scenarios: 48k → 48k and 44.1k → 48k; render B 128 and 480; capture
C 48, 128, 480 and 1024; drift 0, ±100 and ±300 ppm, plus −30 ppm with a
1 ppm/s ramp. Each runs 60 s with 1 ms p99 arrival jitter and 0.1 ms p99
render-timestamp jitter. Every row is in `results/clock.md`
(`clock_matrix.csv`).

| Threshold | Passing | Worst | Limit |
| :--- | :--- | :--- | :--- |
| TH-6 lock | 47/96 | 17.7 s | ≤ 10 s |
| TH-7 trim error | 37/96 | 18.5 ppm | ≤ 5 ppm |
| TH-8 slew | 96/96 | 8.00 ppm/s | ≤ 10 ppm/s |
| TH-9 clamp | 96/96 | 2000 / 310 ppm | 2000 / 500 ppm |
| TH-10 fill | 96/96 | 0.127 ms (1.232 ms against target_ms) | ≤ 0.5 ms |
| TH-11 raw fill | 96/96 | 136 frames above one block | ≥ 0 |
| TH-12 underruns | 96/96 | 0 | 0 after 10 s |

With the proposed limits, lock ≤ 20 s in 96/96, peak trim error ≤ 20 ppm
in 96/96, and rms ≤ 10 ppm in 96/96.

The TH-6 failures are exactly the C 480 and C 1024 rows, plus one C 128 row
at 10.4 s (§4.6). The TH-7 failures with a peak above 10 ppm are mostly the
1 ppm/s ramp (rms 4.4–8.8 ppm) and C 1024 rows. The worst is 18.5 ppm
(48k, C 480, B 128, ramp).

### 6.3 Jitter sensitivity

The full grid (`clock_jitter.csv`) varies arrival and render p99 over
{0.1, 1, 3} ms for 48k/C480/B480/+100 ppm and 44.1k/C1024/B128/−100 ppm.
Main points:

* **Arrival 0.1 ms, render 0.1 ms:** lock 5.3 s, peak 2.9 ppm (C 480). All
  of TH-6 to TH-12 pass. The C 1024 case fails TH-7 by 0.04 ppm (5.04 ppm).
* **Arrival 1 ms:** lock 11.4–15.7 s, peak 3.1–7.6 ppm.
* **Arrival 3 ms:** lock 21–29 s, peak 11–17.5 ppm, and the target rises by
  3 ms (28.1 ms against 25.0 ms for C 480). With 3 ms render jitter as well
  and C 1024 / B 128, there are 2 underruns: the 1 ms floor margin is
  exceeded by jitter outliers that the 10 s burst window has not seen yet.

### 6.4 Render-timestamp jitter (OI-3)

48k/C480/+100 ppm with 1 ms arrival jitter:

| Render p99 | 0.03 | 0.1 | 0.3 | 1.0 | 2.0 | 3.0 | 5.0 ms |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| Lock (s), B 480 | 13.0 | 11.4 | 12.1 | 14.4 | 18.4 | 23.8 | 31.2 |
| Peak trim error (ppm), B 480 | 8.6 | 3.1 | 4.5 | 5.3 | 14.2 | 13.1 | 16.6 |
| Lock (s), B 128 | 12.8 | 12.4 | 12.5 | 13.8 | 16.8 | 18.2 | 28.1 |
| Peak trim error (ppm), B 128 | 4.3 | 3.8 | 9.5 | 4.8 | 8.8 | 14.7 | 26.5 |

No underruns at any setting. Up to 1 ms p99, render jitter costs little
next to 1 ms arrival jitter. Above 2 ms it dominates. **Tolerable render
timestamp jitter for OI-3: ≤ 1 ms p99.** The device-clock position
(`IAudioClock::GetPosition` with its QPC timestamp), with jitter far below
0.1 ms, is preferred. The wake time is acceptable if spike S1 measures it
at ≤ 1 ms p99.

### 6.5 Loss (TH-15)

48k/C480/B480/+100 ppm, with a dropout at t = 30 s:

| Dropout | Variant | Stalls / re-primes | Back within ±0.5 ms of loop target | Against target_ms | Max \|δ\| | Clamp |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| 200 ms | proposed | 1 / 1 | **0.02 s** | 17.5 s | 102.8 ppm | no |
| 200 ms | re-prime in acquisition | 1 / 1 | 0.02 s | 17.5 s | 107.7 ppm | no |
| 200 ms | DLL re-seeded, not shifted | 1 / 1 | **never** | never | 320.5 ppm | no |
| 20 ms | all variants | 0 / 0 | 0.01 s | 0.01 s | 101.7 ppm | no |

A 200 ms dropout runs Concealing → Stalled (debt > 50 ms) → restart request
→ Reset → Priming → aligned Streaming. **TH-15 passes**, measured against
the loop's effective target. The 17.5 s against raw target_ms is not loss
recovery: target_ms jumps by 0.73 ms at t = 38 s from jitter (§4.9).
Shifting the arrival DLL is essential.

### 6.6 Effective target against target_ms

| Case | Policy | Peak \|δ − d\| | rms | Max \|fill − target_ms\| |
| :--- | :--- | :--- | :--- | :--- |
| 48k/480/480/+100 | target_ms (as written) | 60.0 ppm | 26.3 | 0.790 ms |
| | effective target | **3.1 ppm** | 1.7 | 0.592 ms |
| 44.1k/1024/128/−100 | target_ms | 88.4 ppm | 37.4 | 0.558 ms |
| | effective target | **7.3 ppm** | 3.5 | 0.425 ms |
| 48k/128/128/+300 | target_ms | 134.8 ppm | 76.8 | 1.445 ms |
| | effective target | **4.0 ppm** | 2.6 | 1.196 ms |
| 48k/480/480/ramp | target_ms | 77.6 ppm | 34.0 | 0.981 ms |
| | effective target | **10.7 ppm** | 6.9 | 0.931 ms |

Neither policy keeps the fill within ±0.5 ms of target_ms, because
target_ms moves faster than any loop allowed by TH-7 and TH-8 can follow.

### 6.7 TH-1 with ρ from the locked loop

The ρ sequence of a 90 s run (C 480, B 480, baseline jitter) drives the
ASRC with a 997 Hz tone. THD+N uses N = 2^20 over the last 22 s.

| Conversion | ρ spread after lock | ±12 bins (±0.55 Hz) | ±2 Hz notch |
| :--- | :--- | :--- | :--- |
| 48k+100 ppm → 48k, custom | 6.25 ppm p-p | **−84.7 dB** | −114.8 dB |
| same, rubato len 64 | | −84.7 dB | −114.8 dB |
| 44.1k−100 ppm → 48k, custom | 9.51 ppm p-p | **−87.6 dB** | −112.5 dB |
| same, rubato len 64 | | −87.6 dB | −113.6 dB |

**TH-1 fails with the standard notch when ρ comes from the loop.** Both
resamplers read the same, so the cause is not the resampler. It is close-in
FM: trim noise at 0.5–2 Hz modulates the output phase. For −100 dB at
997 Hz, the output phase noise above 0.55 Hz must stay below 10⁻⁵ rad rms.
That is 1.6 ns of read-position jitter. Every step of trim smoothing helped. With the 0.02 Hz DLL, no error
low-pass gives −72 dB and τ_e = 1 s gives −85 dB. τ_e = 5 s gives −90 dB
at a 21 ppm ρ spread, and τ_e = 10 s gives −96 dB, but the loop then rings
(47 ppm spread). A continuous DLL-rate feed-forward was also tried. It
passed DLL rate bias straight into δ and made the peak error worse, so
the DLL rate only seeds the integrator at the blend. With a
±2 Hz notch, which at N = 2^20 still counts the 4.8 Hz ASRC products,
everything passes with 12 dB of margin. Sidebands within 2 Hz of a tone are
"wow", not harmonic distortion. They are masked, and conventional
measurement treats them separately. §8.9 proposes measuring the
loop-driven TH-1 with a ±2 Hz notch and reporting the 0.55–2 Hz level
separately (currently −85 dB).

## 7. Open points handed on

* S1 must measure the arrival-path jitter (capture callback + sender +
  receive wake) and the render wake jitter. TH-6/TH-7 feasibility depends
  on them (§4.6, §6.3).
* Real jitter may be bursty or correlated. The sim draws it i.i.d. per
  block. The M2 soak should log the DLL residuals and `σ_r`.
* §5.6.4's 10 s maximum is a noisy statistic. The effective target makes
  the loop tolerate it. A smoother estimator (a longer window, or a high
  quantile plus margin) would also make `target_ms` itself stable. That is
  left for the fold story.

## 8. Proposed SPEC changes

The fold story applies the replacement text below. Each block replaces the
named section or row entirely. Text in [brackets] is an editorial note, not
SPEC text.

### 8.1 Appendix B, OI-4

```text
| OI-4 | DLL bandwidths and coefficients (§5.6.2) | Decided by S4 (`f5826f`, docs/design/clock-asrc.md): 0.02 Hz, ζ 0.7, least-squares start-up, burst merge 0.5 ms |
```

### 8.2 Appendix B, OI-5

```text
| OI-5 | PI gains, lock criterion, acquisition → tracking switch, slew-limit values (§5.6.3) | Decided by S4 (`f5826f`): acquisition 1 Hz / ζ 0.8; tracking design 0.065 Hz / ζ 1.2 with a 1 s error low-pass (measured 0.085 Hz, ζ 0.91); slew 20000 / 8 ppm/s; lock on DLL rate s.e. ≤ 3 ppm; 3 s blend |
```

### 8.3 Appendix B, OI-6

```text
| OI-6 | `rubato` vs custom; phases, Kaiser β, transition band, tap count, look-ahead `H` (§5.5.1, §5.7) | Decided by S4 (`f5826f`): custom; N = 64, L = 256, β and cutoff per §5.7 (β 14.47 at 48 kHz, 9.34 at 44.1 kHz), H = ceil(N·max(1, fs_in/fs_out)/2) = 32 for fs_in ≤ fs_out |
```

[Also suggested for OI-3: "S4: render-timestamp jitter up to 1 ms p99 is
tolerated; device-clock position preferred; the final choice is S1's".]

### 8.4 §5.5.1 Low watermark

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

[Companion edit to §5.6.4: replace `H` with 32 in the worked-example table:
1047 (23.74 ms), 1136 (23.67 ms), 432 (9.00 ms), and max(480, 432) = 480.]

### 8.5 §5.6.2 Two DLLs and fill at a common instant

```text
#### 5.6.2 Two DLLs and fill at a common instant

* **DLL form** (both DLLs). A second-order DLL tracks a line
  `X̂(t) = p + r·(t − t_p)` through (time, cumulative frames) pairs. On an
  update at time `t` with value `X`: `e = X − X̂(t)`,
  `p ← X̂(t) + k1·e`, `r ← r + k2·e`, `t_p ← t`. The gains are per unit
  time: `k1 = min(K1·Δt, 1)` and `k2 = K2·Δt`, with `Δt` the time since the
  previous update, `K1 = 2ζω` and `K2 = ω²`. `ω = 2π·f3dB / κ(ζ)` with
  `κ(ζ) = √(1 + 2ζ² + √((1 + 2ζ²)² + 1))`. Values: **f3dB = 0.02 Hz,
  ζ = 0.7** (K1 = 0.0859 s⁻¹, K2 = 0.00376 s⁻²). All state is f64.
* **Start-up.** For the n-th update (n ≥ 2) the DLL uses the least-squares
  gains `k1 = 2(2n − 1)/(n(n + 1))` and `k2 = 6/(n(n + 1)·T̄)`, where `T̄`
  is the mean update spacing so far, while this `k1` exceeds `K1·Δt`. It
  then uses the steady-state gains. The DLL is seeded at its first update
  with `p = X` and `r` = the nominal rate.
* **Rate and standard error.** Each DLL publishes `r` and
  `σ_r = σ_e·√(12/(n·T²)) / r`. `σ_e` is the RMS of `e` over the last
  2 s (exponential average) and `T` is the time since seeding.
  `d̂ = (r_W / fs_in) / (r_Y / fs_out) − 1` is the DLL estimate of the
  clock drift, with standard error `√(σ_r,W² + σ_r,Y²)` (§5.6.3).
* **Arrival DLL** (network thread) over `(t_k, W_k)`. `t_k` is the
  datagram arrival time (monotonic clock) and `W_k` the write index after
  the write. **Burst merge:** an update less than 0.5 ms after the previous
  one belongs to the same burst. The DLL restores the state it had before
  the burst's first update and applies one update with the latest
  `(t_k, W_k)`, so it tracks the write index after each burst. Inside the
  seeding burst, the seed moves to the latest point. The DLL is updated
  only when frames were written (§5.4 step 8). When an accepted datagram
  starts a new timeline and the frame-index jump `fd` from `next_frame` is
  known, the DLL is shifted by `−fd` (`p ← p − fd`), keeping its rate,
  gains and age. A new session, epoch or format re-initialises it. It is
  published to the render thread lock-free (seqlock or triple buffer of
  atomics: `p`, `r`, `t_p`, `σ_r`).
* **Render DLL** (render thread) over `(t_j, Y_j)`. `t_j` is the
  render-block timestamp and `Y_j` the cumulative output frames. Same
  parameters, no burst merge. The timestamp source SHOULD be the device
  clock position (WASAPI `IAudioClock::GetPosition` with its QPC
  timestamp). A wake-up timestamp is acceptable if its jitter is ≤ 1 ms p99
  (spike S4; source confirmed by S1).
* **Fill** at the render block's instant `t = t_j`, before the block is
  processed:
  `fill(t) = Ŵ(t) − (R + φ + ρ·(Ŷ(t) − Y_j))`, in input frames. `φ` is the
  ASRC fractional read phase and `ρ` the ratio of the previous block. Both
  DLLs are evaluated at the **same instant `t`**. Fill is converted to ms
  with `/ fs_in × 1000`.
```

### 8.6 §5.6.3 PI controller

```text
#### 5.6.3 PI controller

* **Plant and gains.** `d(fill_ms)/dt = 1000·(d − δ)` for a client clock
  drift `d`. The controller is
  `δ = clamp(Kp·e_f + I, −δ_max, +δ_max)`, slew-limited, with
  `I ← I + Ki·e_f·T_block`. `e = fill_ms − target_eff_ms` and `e_f` is `e`
  through the mode's error low-pass. `Kp = 2ζω/1000` (per ms of error) and
  `Ki = ω²/1000`, with `ω = 2π·f3dB/κ(ζ)` (§5.6.2).

  | Mode | f3dB | ζ (design) | Kp (ppm/ms) | Ki (ppm/(ms·s)) | Error low-pass | Clamp δ_max | Slew |
  | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
  | Acquisition | 1.0 Hz | 0.8 | 4603 | 8277 | none | 2000 ppm | 20000 ppm/s |
  | Tracking | 0.065 Hz | 1.2 | 349.0 | 21.15 | first order, τ = 1.0 s | 500 ppm | 8 ppm/s |

  With the low-pass, the tracking loop measures f3dB = 0.085 Hz, with a
  15 % step overshoot (the overshoot of a pure PI loop with ζ = 0.91), so it
  meets TH-5.
* **Anti-windup:** `I` does not accumulate in a block where `δ` is at the
  clamp or at the slew limit.
* **Lock criterion** (acquisition → blend). All of the following, held
  continuously for 0.5 s: at least 1 s in acquisition; the error averaged
  over 0.5 s is within ±0.05 ms; and the DLLs' combined rate standard
  error (§5.6.2) is ≤ 3 ppm.
* **Blend.** When the criterion is met, set `I = d̂` (§5.6.2). Over 3 s, ω
  and the slew limit glide geometrically from their acquisition to their
  tracking values, ζ glides linearly, and the error low-pass time
  constant glides linearly from 0 to 1 s. At each gain change, add
  `(Kp_old − Kp_new)·e_f` to `I`, so `δ` stays continuous. The clamp stays
  at 2000 ppm. **The loop is locked when the blend ends** (TH-6 to TH-10).
* **Effective target.** In acquisition, `target_eff_ms = target_ms`
  (§5.6.4). When the blend starts, `target_eff_ms` is set to the current
  fill. After that, at each block it moves toward `target_ms` by at most
  `0.002 ms/s × T_block`. If `target_ms − target_eff_ms > 2 ms`, the loop
  returns to acquisition (with `I` kept and `target_eff_ms = target_ms`).
* **Start of Streaming.** On Priming → Streaming, the render thread
  advances the read position by
  `max(0, min(fill − target_frames, (W − R) − W_low))` frames, the integer
  part discarded from the ring and the fraction set as `φ`, so the loop
  starts with zero error. The first Streaming of a session starts in
  acquisition with `I = 0`. A re-prime within the same session (after a
  stall, gap reset or EndOfStream) resumes in tracking with `I` = the last
  locked trim if the loop had locked, and otherwise starts in acquisition
  with that seed. Either way, `target_eff_ms = target_ms`.
* Frozen (no update) in Priming, Concealing, Stalled and Idle.
* Each block, `ρ` is computed in f64 and handed to the ASRC.
```

### 8.7 §5.7 ASRC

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
  −∞ dB.
```

### 8.8 Companion edits (outside the required list, recommended)

* **§5.3.4, Priming row, Exit column:** "When available frames ≥ target
  frames (§5.6.4): Streaming, with a 2 ms fade-in, after discarding the
  excess above target (§5.6.3); clock loop as in §5.6.3 (acquisition, or
  tracking on a locked re-prime)."
* **§5.5.3, last bullet:** "On a re-prime within the same session, the
  clock loop resumes as in §5.6.3 (tracking with the last locked trim if
  it had locked)."
* **§5.4 step 5:** when a timeline starts with a known frame-index jump,
  shift the arrival DLL by `−fd` (§5.6.2).

### 8.9 Threshold revisions (§5.11)

| ID | Current | Proposed | Justification |
| :--- | :--- | :--- | :--- |
| TH-1 | measured at a fixed ratio | add: "With `ρ` driven by the locked loop, THD+N ≤ −100 dB with a ±2 Hz notch at N = 2^20; the level of products within 0.55–2 Hz of the tone is reported (−85 dB in S4)" | §6.7: the standard notch counts loop wow. ±2 Hz still sees the 4.8 Hz ASRC products |
| TH-4 | "alias products of input tones above 24 kHz are ≤ −90 dB" | "...alias products **that land in 20 Hz–20 kHz** are ≤ −90 dB" | Consistent with TH-1/TH-2. The literal reading needs N ≥ 69 (§3.5). Alternative: keep the wording and use N = 80 with f_stop = fs_out/2 when downsampling |
| TH-6 | lock within 10 s | "lock within 20 s with arrival-timestamp jitter ≤ 1 ms p99 (within 10 s at ≤ 0.5 ms p99)" | §4.6 information limit. 96/96 pass at 20 s |
| TH-7 | ±5 ppm | "peak ≤ 20 ppm and rms ≤ 10 ppm (60 s scenario after lock)" | 96/96 pass. 20 ppm is 0.035 cents. TH-10 holds the fill regardless |
| TH-10 | within ±0.5 ms of target_ms | "within ±0.5 ms of the loop's effective target (§5.6.3), which is never more than 2 ms below target_ms" | §4.9 and §6.6: target_ms itself steps by up to 0.8 ms with 1 ms jitter |
| TH-15 | "fill returns to within ±0.5 ms of target" | "...of the loop's effective target..." | Same as TH-10. The measured return is 0.02 s |

If TH-6 and TH-7 are to stay as written, the alternative is a jitter
budget. With 10 ms bursts both pass at an arrival jitter of 0.1 ms p99
(lock 5.3 s, 2.9 ppm). The budget for TH-6 is about 0.66 ms p99 (§4.6), to
be checked against spike S1's measurements.
