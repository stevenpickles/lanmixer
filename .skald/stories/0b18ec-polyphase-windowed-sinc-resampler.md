---
title: "Polyphase windowed-sinc resampler"
status: "ready"
rank: 180
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["1d69af", "d24d2d", "e103f6", "f5826f"]
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-01T18:51:56Z"
---
## Requirements

Continuous-ratio resampler per S4 decision (rubato or custom), with cutoff scaling for
downsampling, sanitized input assumed.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] 997 Hz @ -1 dBFS THD+N ≤ -100 dB for 48k+100ppm→48k and 44.1k→48k
- [ ] 19 kHz THD+N ≤ -90 dB; passband ripple ≤ 0.1 dB to 20 kHz
- [ ] 96k→48k alias products ≤ -90 dB
- [ ] Ratio changes produce no clicks (step test)
- [ ] No allocation in process (harness)

## [opus-s4fold] 2026-12-01 18:51 UTC
From e103f6 (S4 fold): SPEC §5.7 now specifies the custom polyphase windowed-sinc ASRC (N = 64, L = 256 phases with linear interpolation, Kaiser design rule with A capped at 140 dB, cutoff scaling by fs_out/fs_in, H = ceil(N·max(1, fs_in/fs_out)/2), f32 data / f64 position and ratio, R and φ observable, no allocation, checked indexing) and the measurement method (§5.7 "Measurement": ±12-bin notch = ±12·fs/N_fft, blind zone ±19·fs/N_fft, minimum N_fft per TH row, close-in level definition). §5.11 TH-1/TH-2 add loop-driven limits (±2 Hz notch at N_fft = 2^20; close-in ≤ −80 dBc at 997 Hz, ≤ −54 dBc at 19 kHz); TH-4 is in-band (20 Hz–20 kHz) only, with the 20–24 kHz level reported. N = 80 for downsampling is a non-normative option. Implement against these sections. Gap left for you: testkit `thd_n_db` has no notch-width parameter, so the ±2 Hz notch and the close-in level need one. Port notes: docs/design/clock-asrc.md §3.9 (run_flat per-tap cost).
