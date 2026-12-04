---
title: "Clock: 2 ms minimum head and TH-7 post-lock settle window (aa635f stop-rule fix)"
status: "done"
rank: 230
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-head"
released: "0.1.0"
created_at: "2026-12-01T22:19:25Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Human decisions 2026-12-01 on the aa635f stop rule (closed-loop sim: 1594/1600 loss-free runs; Fable analysis over 32,000 runs):

1. **TH-7 settle window (SPEC only).** Judge TH-7 peak and rms from **5 s after each lock switch**, with a loose **±16 ppm** peak bound inside that window (observed worst 11.6 ppm). Steady-state limits unchanged (±8 ppm peak, ≤ 3 ppm rms; ramp ±10 ppm). Cause: at the switch `δ = I = d̂`, so the error is the DLL rate estimate's own error (sd 1.6 ppm, tails to 9.8 ppm); every excursion is back under 8 ppm within 2.1 s. Fable measured 0/32,000 failures with a 5 s window (worst 5.89 ppm, ramp 8.46 ppm). Update §5.11 ("after lock" exclusions list) and B.1.
2. **Minimum head 1 ms → 2 ms (code + SPEC).** A single late arrival interval after lock raises `required` slightly over the target; the rise rule then re-adds a fresh head (1.5 × burst, min 1 ms), stepping the target ~3 ms and forcing a re-acquire (~14 % per stream-hour in simulation; ±3.5 cents for ~2 s). With the minimum head at 2 ms: 0 re-acquires in 32,000 × 60 s and 800 × 600 s runs; +0.48 ms mean target; start-up underruns halve. Change the one constant in `clock.rs` (`fresh_head`) and the §5.6.4 head formula, worked examples (recompute), head bound, ring-fit check and latency-cost text. The zero-re-acquire rule stays.

Fable also found (not in seeds 1–20; separate stories, not this one): TH-11 start-up underrun in 9/32,000 runs (t ≈ 0.1 s, mostly 44.1k 128/1024); TH-6 worst 14.48 s at 400 seeds.

## Acceptance

- [x] SPEC §5.11: 5 s post-lock-switch settle window for TH-7 (±16 ppm inside), B.1 row; §5.6.4: 2 ms minimum head, worked examples and bounds recomputed (script in the handoff)
- [x] `clock.rs`: minimum head 2 ms; unit tests for `fresh_head` and the worked examples updated and pinned
- [x] Notes on aa635f with the exact window/mask definition the harness must apply
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`

## [steven] 2026-12-01 22:19 UTC · decision
Human decisions 2026-12-01 (aa635f stop rule): TH-7 judged from 5 s after each lock switch with ±16 ppm inside the window; minimum head raised from 1 ms to 2 ms; zero-re-acquire rule kept. Gate 1: Fable-analysed (aa635f stop-rule analysis); treated as pre-reviewed.

## [opus-head] 2026-12-01 22:32 UTC · handoff
Done; ready for Gate 2.

Code (crates/lanmixer-dsp/src/clock.rs): new `pub const MIN_HEAD_NS: u64 = 2_000_000`; `fresh_head` uses `max(3·excess, 2·MIN_HEAD_NS)` quarters (was a literal 1 ms). Tests: `fresh_head_examples_and_25_ms_bound` re-pinned (48 -> 96 frames at 48 kHz; new 2.25 ms case; grid min 2,000 and max 25,000 µs at 1 MHz); new `fresh_head_minimum_is_2_ms` (MIN_HEAD_NS, 89/96/192/384 frames at 44.1/48/96/192 kHz, floor edge 11,333,333 -> 96 and 11,333,334 -> 108); new `worked_example_targets_with_the_2_ms_head`; rig tests updated for the +1 ms pre-lock target (1136 + 96, fill 1232, re-acquire error 2.0 ms, fresh 192 at 96 kHz). The `Target` unit tests that pass synthetic fresh values (48/96) do not depend on the constant and are unchanged.

SPEC §5.6.4 (recomputed with scratch script recompute.py, exact rationals, H from §5.5.1):
- head formula max(2.0, 1.5 × excess); bound 2 ms ≤ head ≤ 25 ms (upper bound unchanged).
- worked examples: required_frames unchanged (1047, 1136, 432, 480; int-ns 433); new target column with the 2 ms head: 1047 + 89 = 1136 (25.76 ms), 1136 + 96 = 1232 (25.67 ms), 432 + 96 = 528 (11.00 ms), 480 + 96 = 576 (12.00 ms); int-ns 433 + 96 = 529 (11.02 ms).
- ring fits rechecked, unchanged (they use the 25 ms max head): Streaming 22,796 / 32,396, margin 25,204; Priming 38,156 / 41,996 / 49,676 (margins 19,444 / 15,604 / 7,924); 24,838 at ≤ 96 kHz.
- new "Why the minimum head is 2 ms" bullet; latency cost: ≥ 2 ms head, about +0.48 ms mean target, start-up underruns roughly halve.

SPEC §5.11: new "Post-lock settle window" (TH-7 only): lock switch definition, extent in output frames (sum of B over blocks j..i-1 < 5·fs_out), ±16 ppm inside, ordered rules 1-4 for combining with the three exclusions and the post-re-phase window; TH-7 table row points to it. B.1 row added with the Fable figures (0/32,000; 5.89 / 8.46 / 2.22). §4.D, §5.4, §5.8 untouched; TH IDs and headings unchanged.

Harness check (scratch only, not committed): aa635f ff3395f + merge of dev 7d5a138 + this diff, with the mask from the aa635f note, plus a minimal adaptation of sim.rs to the 8cf6ce API (block ρ = pre.rho, post_block returns (), rebuffer_fade_latched passed). Release, seeds 1-20 loss-free matrix: 1600/1600 pass, no failures, 0 rebuffers / 0 reacquires / 0 underruns. Worst settle-window peak 8.25 ppm (48k +100 ppm, C 1024 / B 1024, seed 17; the only one above 8); worst steady TH-7 peak 5.39 ppm (44.1k, 1024/48, seed 20), ramp 4.66 ppm, rms 1.71 ppm; worst lock 11.41 s. Thinnest margins are all TH-6 (23.9 % at 11.41 s).

Verify: --locked fmt --check, clippy --workspace --all-targets -D warnings, test --workspace (debug and release), doc --workspace --no-deps with RUSTDOCFLAGS=-D warnings: all clean.

Scratch script (scratchpad/64caf1/recompute.py; run with python -I):

```python
"""64caf1: recompute SPEC §5.6.4 worked examples, head bound and ring fits
with the 2 ms minimum head. Exact rational arithmetic."""
from fractions import Fraction as F
from math import ceil

N_TAPS = 64

def H_of(fs_in, fs_out):
    # §5.5.1 / OI-6: H = ceil(N·max(1, fs_in/fs_out)/2)
    return cdiv(F(N_TAPS) * max(F(1), F(fs_in, fs_out)) / 2)
MIN_HEAD_MS = F(2)

def cdiv(x):  # ceil of a Fraction
    return -((-x.numerator) // x.denominator)

def w_low(fs_in, fs_out, B):
    # W_low = render_period + 2 ms + H, in fs_in frames (as clock.rs w_low_frames)
    return cdiv((F(B, fs_out) + F(2, 1000)) * fs_in) + H_of(fs_in, fs_out)

def required(burst_s, fs_in, fs_out, B, tl_ms=None):
    plan = burst_s + F(B, fs_out) + F(2, 1000)
    if tl_ms is not None:
        plan = max(plan, F(tl_ms) / 1000)
    plan = min(plan, F(1, 10))
    plan_f = cdiv(plan * fs_in)
    floor = cdiv(burst_s * fs_in) + w_low(fs_in, fs_out, B) + (fs_in + 500) // 1000
    return plan_f, floor, max(plan_f, floor)

def head_ms(observed_ms, period_ms):
    o, p = F(observed_ms), F(period_ms)
    size_change = o > F(3, 2) * p and o - p > 5
    excess = F(0) if size_change else max(F(0), o - p)
    return F(cdiv(4 * max(MIN_HEAD_MS, F(3, 2) * excess)), 4)

def fresh(observed_ms, period_ms, fs_in):
    return cdiv(head_ms(observed_ms, period_ms) * fs_in / 1000)

rows = [
    ("44.1 in, 48 out, 10 ms, B=480", F(1, 100), 44100, 48000, 480, None),
    ("48/48, 10 ms, B=480", F(1, 100), 48000, 48000, 480, None),
    ("48/48, 128 fr exact, B=128", F(128, 48000), 48000, 48000, 128, None),
    ("same, tl=10", F(128, 48000), 48000, 48000, 128, 10),
    ("48/48, 2,666,667 ns, B=128", F(2666667, 10**9), 48000, 48000, 128, None),
    ("48/48, 2,666,666 ns, B=128", F(2666666, 10**9), 48000, 48000, 128, None),
]
print("Worked examples (steady burst: observed = period, so excess = 0, head = 2 ms)")
for name, b, fi, fo, B, tl in rows:
    pf, fl, req = required(b, fi, fo, B, tl)
    fr = fresh(b * 1000, b * 1000, fi)
    tgt = req + fr
    print(f"  {name}: plan {pf}, floor {fl}, required {req} ({float(F(req*1000, fi)):.2f} ms), "
          f"fresh {fr}, target {tgt} ({float(F(tgt*1000, fi)):.2f} ms); old 1 ms head target "
          f"{req + cdiv(F(fi,1000))}")

# Head bound over a 0.125 ms grid of observed, period <= 50 ms
grid = [F(k, 8) for k in range(0, 401)]
hs = [head_ms(o, p) for o in grid for p in grid]
print(f"Head bound: min {min(hs)} ms, max {max(hs)} ms")

# Streaming ring fit: floor max (50 ms burst + W_low + 1 ms) + head 25 ms, 192k in, 44.1k out, B = 40 ms
RING = 57600
fi, fo = 192000, 44100
B = 1764  # 40 ms at 44.1 kHz
floor = cdiv(F(1, 20) * fi) + w_low(fi, fo, B) + 192
head = cdiv(F(25, 1000) * fi)
stream = floor + head
print(f"Streaming: floor {floor} + head {head} = {stream}; + burst {9600} = {stream + 9600}; margin {RING - stream - 9600}")
for rp_ms in (10, 20, 40):
    Bp = fo * rp_ms // 1000
    tgt = cdiv(F(1, 20) * fi) + w_low(fi, fo, Bp) + 192 + head
    occ = tgt + 2 * 9600 + cdiv(F(rp_ms, 1000) * fi)
    print(f"Priming {rp_ms} ms: target {tgt}, occupancy {occ}, margin {RING - occ}")
fi = 96000
Bp = fo * 40 // 1000
tgt = cdiv(F(1, 20) * fi) + w_low(fi, fo, Bp) + 96 + cdiv(F(25, 1000) * fi)
print(f"Priming 96k in, 40 ms: {tgt + 2 * 4800 + cdiv(F(40,1000)*fi)}")
```

## [opus-head] 2026-12-01 22:43 UTC · handoff
Gate 2 round 1 (PR #56) fixed; SPEC only.
- B1: §5.6.4 "Latency cost" rewritten: the 2 ms gap holds whenever the target is set (pre-lock blocks, a rise, a fall); after lock required_frames can creep up inside the head (gap towards 0) or fall (gap up to twice the head before the fall timer runs). Upper figure 3.9 -> about 4.0 ms at 0.6 ms p99 (twice the 2 ms head; S4's 3.9 ms was with the 1 ms minimum); 5.0 ms at 1.0 ms p99 unchanged (twice a 2.5 ms head).
- N1: §7 M1 resume-delay text: "1184 to 1283 frames" marked as measured with the former 1 ms head (48 frames lower now); bound unchanged.
- N2: settle-window "Lock switch" bullet and B.1 row: the re-init case is a re-initialisation that starts in acquisition (new session); an in-session re-init resumes in tracking and opens no window.
- N3: Extent bullet says the window deliberately counts frozen blocks, unlike the post-re-phase window, and why that is covered (pause -> re-phase window, rule 2; loss -> rule 1; re-buffer Priming tens of ms).
- N4: "rms worst 2.22 ppm" dropped from the B.1 row (not in the decision record); 5.89 / 8.46 kept.
No code change; branch already had origin/dev merged (782f180).

## [fable] 2026-12-01 22:55 UTC · decision
Gate 2 round 2 (Fable): APPROVE. B1 and N1-N4 resolved; 4.0 / 5.0 ms re-derived from the head rule; no new contradictions. Minor wording nits added to ba6bfb.
