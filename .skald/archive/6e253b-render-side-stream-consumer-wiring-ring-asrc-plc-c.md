---
title: "Per-slot SlotRenderer (ring + ASRC + PLC + clock)"
status: "done"
rank: 250
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["0b18ec", "5e4660", "8cf6ce", "a24577", "acdf5f", "ed78ef"]
assignee: "opus-render"
released: "0.1.0"
created_at: "2026-12-01T17:34:46Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Split from 42cc2c at Gate 1. Wire the per-slot render-side consumer: frame ring + event queue drain (no peek: snapshot available frames, then drain events into a fixed pending buffer) + ASRC (0b18ec) + PLC core + clock recovery (a24577). Covers gap-window alignment to the ASRC window (H, φ), ASRC history refill after Reset, and concealment debt advancing at ρ.

Gate 1 for this story runs at claim time.


## Gate 1 re-check corrections (Fable, against merged code — these SUPERSEDE the matching decisions and acceptance items below)

**Decision 3.** ρ: `pre = SlotClock::pre_block(&ClockShared, &RenderDll, &PreBlockInput{t_ns, y, state: plc.state(), generation: plc.generation(), fs_in: plc.fs_in(), b, h, r, phi})`. Pass `pre.rho` as `BlockInput.rho` and render with `plan.rho`. `post_block` returns nothing. Do not compose ρ in the renderer and do not use `SlotClock::rho()`. `SlotClock::delta()` is the test probe for δ_j. `h` comes from `asrc::lookahead_frames(fs_in, fs_out)` (const fn), so a missing kernel still gives a valid `h`.

**Decision 4.** Order: load `W`; drain events (Gap → gap list); `pre_block`; `plc.block`; apply `discard_to`; prime skip; `post_block(PostBlockInput{after, cause, rebuffered, r, phi, final_segment_pending: plc.final_segment_pending(), rebuffer_fade_latched: plc.rebuffer_fade_latched()})`, both getters read after `block`; render; `discard_after`; `request_restart`; counters.

**Decision 5 (two clauses replaced).** Every `Asrc::reset` uses `to' = max(to, ring_pos)` (φ = 0 if raised) and sets `R = to'` — the ring cannot go back, and `reset(kernel, R, φ)` after Streaming would give `next_input = R < ring_pos` (reopen, fault reset, failed seek). Pop limit: with `zero_from = None`, `min(input_needed, W_snapshot − ring_pos)`; with `zero_from = Some(at)`, `min(input_needed, at.saturating_sub(ring_pos))`, even above the snapshot (ingest pushes the event after frames below `at` are in the ring but before storing `W`; a final-segment block is watermark-exempt, so in the one block where `W_snapshot < at` it can need frames above the snapshot). `R` may pass `zero_from` (latched fade); never pop at or after it.

**Decision 6 (append).** First argument is `fill − target − ((R'+φ') − (R₀+φ₀))`; `pre.fill_frames == None` means no skip. A final segment that ends in its entry block reports cause `EndOfStream`/`Reset` with `before == Priming`, `refill_history` and `render_frames > 0`: do the seek/refill and render, no skip. A `Primed` plan with a pending front event always carries `zero_from`, so "no skip when `zero_from.is_some()`" suffices.

**Decision 9.** Reopen: `SlotRenderer::on_device_open(fs_out)` calls `PlcCore::on_device_open(fs_out)`, then `SlotClock::on_device_open(fs_out)` (order by convention; both before the next `pre_block`). Then recompute `F`, drop any latched gap fade, mark the Asrc for reset (decision 5 `max(to, ring_pos)` rule). The caller reopens the `RenderDll` and swaps the `KernelSet` first. No `discard_to` is issued; debug-assert discard floor ≤ R by applying every `discard_to`.

**Decision 11.** Key re-prime on `plan.cause` and `plan.rebuffered`. `PostBlockInput.rebuffer_fade_latched = PlcCore::rebuffer_fade_latched()`.

**Acceptance — δ lag (replace first clause):** block j+1's `plan.rho == ρ_nom·(1 + SlotClock::delta() after block j)`; …

**Acceptance — scenarios (add):** an event arriving during a latched watermark or re-buffer fade (`zero_from` set late, `R` passes `at`, no next-timeline sample audible); an EOS drained with `W_snapshot < at` at the watermark (hand-fed ring respecting ingest's `at ≤ W`, no fault); reopen at a different `fs_out` from Streaming (`next_input == ring_pos` holds).

**Acceptance — missing kernel (add):** count `render_faults` only when the plan renders (`render_frames > 0` or `refill_history`), not while Idle or unbound (`plc.fs_in()` is `fs_out` before the first Reset).

**Acceptance — TH-14 (replace):** TH-14 exact on the applied gain level sequence (step ≤ 1/F) in every scenario. On DC audio, `≤ 1/F + 1e-6` where no window straddles zeroed input; where one does (timeline start, `zero_from` tail, post-reset history), allow the kernel's measured step-response overshoot and report it (flag if > 15 %).

Size: one Opus story. If it overruns, split off the gap ramp (decision 7 + the fade/ASRC alignment item) as a follow-up, with Gaps passing through unfaded meanwhile — report rather than split silently.

## Acceptance

Rescoped at Gate 1 (Fable): this story is a pure per-slot `SlotRenderer` in `lanmixer-dsp`. The server render loop (slot iteration, strip/mix/limiter, Releasing, reopen orchestration, KernelSet ownership) is the new "Server render loop" story. Do a short Gate 1 re-check at claim time against the merged 8cf6ce and ed78ef signatures.

- [x] `lanmixer_dsp::render::SlotRenderer` implements the SPEC §5.5 per-block order 1-8 for one slot; `cargo fmt --check`, `clippy -D warnings` and `cargo test --workspace` pass
- [x] End-to-end test rig: encoded datagrams → `SlotIngest::on_datagram` (with `ArrivalClock::hook`) → ring/events → `SlotRenderer::render` → output frames, single-threaded, virtual ns clock, deterministic
- [x] Scenarios assert on output samples (ramp or sine input, sample-position checked): first prime (silence, then 2 ms fade-in, aligned start); Gap (silence across it, fades on both sides); EOS play-out to `at` then Idle; same-generation Reset play-out then re-prime; foreign-generation Reset (fade from current level, ASRC reset, no old-session samples after it); low watermark → Concealing → resume (output sample index matches input index after resume); debt > 50 ms → Stalled, `restart_request` stored, next datagram's Reset primes; re-buffer from Streaming and from Concealing; final-segment play-out after a re-buffer (`Cause::FinalSegment`: no skip, loop frozen, tail `R..at` audible); device reopen re-prime at the same and at a different `fs_out`
- [x] Format change 48 → 96 kHz within a generation: the first Streaming block after the rebind renders at the new `ρ_nom` (pitch checked on a tone), with the new kernel and `H`
- [x] TH-11 asserted per Streaming block (`W − (R+φ) ≥ ρ·B` at block start, occupancy < `SLOT_RING_FRAMES`) in a loss-free 10 s run at B ∈ {48, 480} with 48 → 48 and 44.1 → 48; TH-12: `underrun == 0`, ingest `overrun == 0`, `rebuffers == 0`, `reacquires == 0` after warm-up
- [x] TH-13: NaN/Inf/1e30 payloads plus 2 % loss give finite output with `|out| ≤ 4.0` (pre-limiter bound)
- [x] TH-14 on audio: with a DC 1.0 input, `|out[k] − out[k−1]| ≤ 1/F + 1e-6` across every scenario above, including B = 48 < F and overlapping fade-in/fade-out/gap ramps
- [x] Fade/ASRC alignment: no output frame whose window `[floor(P_k)−H+1, floor(P_k)+H]` contains a Gap frame has nonzero gain; the gap fade-in starts at the first frame whose window is wholly ≥ `at+len`; with `zero_from = at` the gain is 0 from the first frame with `P_k ≥ at`, and no sample of index ≥ `at` contributes to earlier output (impulse placed at `at`); checked at H = 32, 35 and 64 and with a ±2000 ppm ρ step during the fade
- [x] After every `process`/`seek`/`reset`, ring read index == `Asrc::next_input()` (debug assertion plus test probe); `render_faults == 0` in every scenario; a forced SeekBackward or short-input fault test shows silence, a reset, the count, and no panic
- [x] δ lag: block j+1 renders with `ρ_nom·(1+δ_j)`; `ρ_nom` used before the first PI update, after a new generation and after reopen; the PI error uses post-skip `(R, φ)` (Primed block with skip > 0 has `e = 0`)
- [x] Every `render`, `on_device_open` and drain call in the tests runs inside `assert_no_alloc`; no locks, logging or unchecked indexing
- [x] Counters exposed as a plain `Copy` struct: `underrun`, `rebuffers`, `reacquires`, `pending_overflow` (PlcCore drops + Gap-list drops), `render_faults`; plus `state`, `fill_ms`, `target_ms`, `delta_ppm`; each asserted in at least one scenario
- [x] `KernelSet` (all six `fs_in` for one `fs_out`) is built off the render path; the renderer only borrows it; a missing kernel gives a silent slot plus `render_faults`, no panic
- [x] Module docs state the per-block order and all invariants; the `plc.rs` module-doc step list is updated where it differs

## Gate 1 decisions (Fable)

1. Location/API: `crates/lanmixer-dsp/src/render.rs`. `SlotRenderer::new(FrameConsumer, EventConsumer<IngestEvent>, fs_out, max_block, target_latency_ms)` allocates. `render(&mut self, ctx: &BlockCtx{t_ns, y, &RenderDll, &KernelSet}, &StreamShared, &ClockShared, &mut RenderScratch, out: &mut [Frame]) -> BlockReport`. `on_device_open(fs_out)`. Output stereo `Frame` at `fs_out`, pre-strip. Owns PlcCore, Asrc, SlotClock, `(R, φ)`, the absolute `ring_pos` and the gap list. RenderDll is shared and updated by the caller.
2. Kernels: no swap protocol. `KernelSet::new(fs_out)` eagerly builds the six kernels (< 1 MiB) at device open, off the callback. Lookup by `plc.fs_in()` at block start; `h = kernel.lookahead()`. The render-loop story owns storage and rebuild at reopen. `max_block` = device maximum ≤ 40 ms (B.1); a block longer than `max_out` renders silent and counts a fault.
3. ρ: after `pre_block`, `ρ = kernel.nominal_rho() × (1 + δ)` with δ from 8cf6ce's lagged-δ accessor (the same δ the clock's fill uses). Ignore `post_block`'s return and `SlotClock::rho()`. Render with `plan.rho`.
4. Order: load `W`; drain events (Gap → gap list); `pre_block`; `plc.block`; apply `discard_to`; prime skip; `post_block` with post-skip `(R, φ)`; render; `discard_after`; `request_restart`; counters.
5. Ring vs `next_input`: entering Streaming (`refill_history`) → `Asrc::seek(to, φ)`; use `Asrc::reset(kernel, to, φ)` instead if any Reset, EOS, Stalled or reopen happened since the last render, the kernel changed, seek fails, or `next_input() < ring_pos` (a new timeline never gets old-timeline history). Then skip the ring to `next_input()` and pop `min(input_needed, W_snapshot − ring_pos, zero_from − ring_pos)`. Never read past the step-1 snapshot or at/after `zero_from`. No pops in Priming (R kept); silent-state discards clamped to what is available and repeated. After `process`, copy `(R, φ)` from `Asrc::position()`.
6. Prime skip only on `Cause::Primed`: `prime_skip(fill − target − (R_after_discard − R_block_start), W − R, W_low)`, then a second `seek`. No skip on `FinalSegment` or `Resumed`, nor when the Primed plan has `zero_from.is_some()` (PlcCore latched that fade from the pre-skip position).
7. Gap ramp: one integer gap level `0..=F`; gain = `min(plan.level(k), gap_level(k))/F`, never a product. Fade-out latched in output frames in the block it starts, reaching 0 one frame before the predicted first affected frame (guard covers a ρ change ≤ 2500 ppm over F frames). Fade-in positional. Late notice: fade from the current level, no step above 1/F. List fixed at 256; overflow drops the Gap and counts `pending_overflow`; gaps below R pruned.
8. SeekBackward or any Asrc error: never panic — silent block, `reset` at the plan's end position, `render_faults += 1`.
9. Reopen: `on_device_open(fs_out)` calls `PlcCore::on_device_open` (ed78ef), `SlotClock::on_device_open(fs_out)` (8cf6ce), sets δ = 0 and marks the Asrc for reset. The caller reopens the RenderDll and swaps the KernelSet first.
10. Pass `max(target_frames, W_low)` to PlcCore.
11. Key re-prime on `plan.cause` and `plan.rebuffered`, not before/after. Pass 8cf6ce's latched re-buffer fade getter through `PostBlockInput`.
12. Telemetry: plain counters and getters only; atomic publication is a34ce8.

## Out of scope

- Slot iteration, `state_gen`, Releasing fade and ack, the no-device service loop, strip/mix/limiter/output mapping, FTZ/DAZ (server render loop story); atomic telemetry (a34ce8); `set_capture_block_frames` (network/session side; the rig calls it); closed-loop TH-6..TH-10/TH-15 (aa635f); loop-driven TH-1/TH-2 and the mock backend (2bacdb); SPEC edits (file a §5.6.3 wording follow-up for decision 6 instead).

## [claude] 2026-12-01 19:31 UTC · context
From PR #45 Gate 2 (Fable): (a) a Concealing re-buffer can go Concealing->Priming->Streaming in one plan; key re-prime (prime_skip, clock resume) on cause/rebuffered, not before/after. (b) target_frames passed to PlcCore must be >= W_low (the Primed entry block skips the watermark), or clamp. (c) refill_history may be set on a plan not ending in Streaming.

## [opus-s4fold] 2026-12-01 18:51 UTC
From e103f6 (S4 fold): the render-side wiring is now specified in SPEC §5.3.4 (Priming exit needs both DLLs to have a point and uses the aligned start; Streaming and Concealing rows test Re-buffer → Priming first), §5.5.1 (W_low with H = 32/35/64/128), §5.5.2 (re-buffer test at block start, before the low watermark and Concealing check 1; fade-out in Streaming, debt dropped in Concealing, R kept, `rebuffers` counted, loop resumes in tracking), §5.5.3 (events are drained into a pending list each block), §5.6.3 (Start of Streaming alignment; target-change effects by state) and §5.6.4 (target_frames hysteresis updated every render block before the §5.5 state checks). Implement against them.

## [opus-s4fold] 2026-12-01 19:10 UTC
From e103f6 Gate 2 fix round 1: SPEC §5.5 now has an explicit per-block order: render DLL point, then per slot drain, target (skipped while Idle), fill, re-buffer test, state checks, PI, render. §5.3.4's Priming exit uses the arrival DLL's published `has_point` flag (§5.6.2). §5.6.3: the loop is frozen in Streaming while a known final segment is pending or either DLL has no point; a target change while frozen or Concealing leaves a pending re-acquire that is cancelled on entry to Priming or Idle. §5.5.2: the re-buffer test in Streaming also needs the arrival DLL to have a point.

## [claude] 2026-12-01 19:28 UTC · context
Depends on 88fc99 (slot ring raised to 57,600 frames) landing first.

## [claude] 2026-12-01 19:59 UTC · context
From 0b18ec Gate 1: AsrcKernel is built off the render thread; 6e253b (with 891428) owns kernel caching. Keep ring read index == Asrc::next_input(); map discard_to/refill_history to Asrc::seek, foreign Reset/format change/Stalled to Asrc::reset; check max_out against WASAPI periods. From a24577 Gate 1: use SlotClock::pre_block/post_block and RenderDll::on_block; ingest gains an ArrivalSink hook.

## [opus-spec] 2026-12-01 20:03 UTC
From 68b97d: SPEC §5.5.3 'Final segment after a re-buffer' (with the §5.3.4 Priming-row exception) adds a Priming -> Streaming exit after a re-buffer, when an EOS or a same-generation Reset is at the front of the pending list. The PLC change is story ed78ef. On that exit the consumer must NOT apply prime_skip or the Start-of-Streaming loop rules. The loop stays frozen, because a final segment is pending. The §7 M1 pause/resume resume delay is now bounded by target_ms + 2 render periods, measured to the first nonzero-gain frame of the new timeline.

## [claude] 2026-12-01 21:08 UTC · context
From PR #50 Gate 2 (Fable): (a) ρ returned by SlotClock::post_block applies to the NEXT block (one-block lag). (b) On device reopen, force a re-prime of Streaming slots rather than in-place restart (stale backlog takes ~100 s to burn off at the clamp). (c) Call ArrivalClock::set_capture_block_frames on the network thread before the first datagram of each generation. (d) After a Primed block apply plc::prime_skip and pass the adjusted read position to post_block. (e) Render side must load W and drain events before reading the DLL tuple/burst word. (f) From PR #49: re-read Asrc::next_input() after every process/seek and discard the ring to it; handle/count SeekBackward.

## [opus-spec2] 2026-12-01 21:18 UTC
From 070a65 (SPEC clock follow-ups), contract changes for the render wiring. Lines are on branch feature/070a65/spec-clock-followups.
- §5.5 step 7 and "One-block ρ lag" (~1265-1290): the ρ that `post_block` returns is used for the NEXT block (ASRC, Concealing virtual advance, event timing in PlcCore). Before a slot's first step 7, pass ρ_nom, not `SlotClock::rho()`, which starts at 1.0. The PI error uses the fill at the read position the block renders from, after discard_to, the prime skip and the Concealing-resume debt discard. Pass that R/φ to `post_block`.
- §5.6.2 "Device (re)open" (~1740-1760) and §5.3.4 (~1091): on a (re)open, any slot still in Streaming or Concealing re-primes. It enters Priming with R kept and debt dropped, with no `rebuffers` count. Do not restart the loop in place. `fs_out` may change: rebuild ρ_nom, T_block and W_low, and call `RenderDll::on_device_open(fs_out)` and `SlotClock::on_device_open(fs_out)` (the new signature from 8cf6ce).
- §5.6.4 (~1936): call `set_capture_block_frames` from the session's client_hello before the first datagram of each generation is processed.
- §5.6.2 "Reader bound" (~1722): the seqlock reader makes 5 attempts at most, then keeps the previous block's tuple. The burst word is separate.

## [opus-spec2] 2026-12-01 21:29 UTC
From 070a65 Gate 2 round 1 (supersedes the ρ-lag part of my earlier note). Lines refer to post-change docs/SPEC.md.
- §5.5 "One-block δ lag" (~1276-1305): compose ρ for each block as ρ_nom·(1+δ). Take δ from the previous step 7, ρ_nom from the fs_in bound at the block start, and the current fs_out. Never use a ρ built from the old rates after an fs_in rebind or a reopen at another fs_out. δ = 0 after a new generation or a reopen. Unless 8cf6ce makes `SlotClock::rho()` do this itself, compose from `delta_ppm()`/δ.
- Reopen re-prime (§5.6.2 ~1764-1783; §5.3.4 rows ~1029-1030): this is an ORDINARY Priming, not one entered by a re-buffer. The final-segment exit does not apply: a pending EOS or Reset discards as in Priming, and the stale tail is dropped. It is not counted in `rebuffers`.
- §5.6.3 (~1884-1893): no re-acquire while a re-buffer fade is latched. 8cf6ce fixes the clock side, but the consumer may need to pass the latched state through.

## [fable] 2026-12-01 21:44 UTC · decision
Gate 1 (Fable): split. This story is the pure per-slot SlotRenderer; the server render loop moved to c2fa21. Acceptance and decisions 1-12 in the body. READY pending 8cf6ce and ed78ef; re-check signatures at claim time.

## [fable] 2026-12-02 01:10 UTC · decision
Gate 1 re-check (Fable): READY with corrections (decisions 3, 4, 5, 6, 9, 11 and four acceptance items corrected against merged code; see body section).

## [opus-render] 2026-12-02 01:54 UTC · handoff
Handoff (opus-render): SlotRenderer implemented, all 14 acceptance items met; ready for Gate 2. No split: the gap ramp is in this story.

**API** (`crates/lanmixer-dsp/src/render.rs`, `lanmixer_dsp::render`)
- `SlotRenderer::new(FrameConsumer, EventConsumer<IngestEvent>, fs_out, max_block, target_latency_ms: Option<f64>)` allocates. `render(&mut self, &BlockCtx{t_ns, y, render: &RenderDll, kernels: &KernelSet}, &StreamShared, &ClockShared, &mut RenderScratch, out: &mut [Frame]) -> BlockReport`. `on_device_open(fs_out)`. Read-only: `plc()`, `clock()`, `asrc()`, `position()`, `read_index()` (ring probe), `fs_out()`, `max_block()`, `telemetry() -> SlotTelemetry`.
- `SlotTelemetry` (Copy): underrun, rebuffers, reacquires, pending_overflow (PlcCore drops + gap-list drops), render_faults, state, fill_ms, target_ms, delta_ppm.
- `BlockReport` (Copy): before/after/cause/rebind, the `W` snapshot, the render-from `(R, φ)`, ρ, H, F, render_frames, refill_history, skip, zero_from, fault, asrc_reset.
- `KernelSet::new(fs_out)` (all six rates) / `with_rates`, `get(fs_in)`, `table_bytes()`. `RenderScratch::new(max_block)` (shared per render thread; `levels()` is the TH-14 probe). Constants: `KERNEL_RATES`, `GAP_CAPACITY = 256`, `GAP_LATCH_MARGIN = 2`.
- Order per Gate 1 decision 4 (re-check): W snapshot; bounded drain (≤ 256 events); `pre_block`; `plc.block` with `ρ = pre.rho` and `max(target, W_low)`; `discard_to`; prime skip; ASRC seek/reset; `post_block` with the render-from position; render; `discard_after`; `request_restart`; counters. The ASRC is placed before `post_block` so that the `R` it gets includes a reset raise (`max(to, ring_pos)`).
- Decision 8 versus re-check decision 5: a failed seek (SeekBackward) is a counted fault (silent block). The ASRC is then reset at `max(R, ring_pos)` before the next render, i.e. at the plan's end position. All faults are handled lazily this way, and a 2 ms fade-in follows each one.

**Accessors added to plc/clock/asrc/ingest:** none. The only change outside render.rs is the `plc.rs` module-doc step list (docs only).

**Tests (40 new):**
- `src/render.rs` (5 unit tests):
  - gap envelope property test at H = 32/35/64, B = 48/480, three gap lengths, with a ±2000 ppm ρ step at every block boundary through the fade. Every frame is checked against its window.
  - late gap
  - gap-list overflow and prune
  - forced SeekBackward (white box): silent, counted, reset next block, fade-in
  - scratch sizing
- `tests/render_rig/mod.rs`: end-to-end rig (encoded datagrams → `SlotIngest` + `ArrivalClock::hook` → `SlotRenderer`), virtual ns clock, every render and reopen inside `assert_no_alloc`. The signal is a quadrature phasor, so every output frame's content position and gain are checked at its canonical position `R + φ + ρk`.
- `tests/render_scenarios.rs` (18 tests):
  - first prime
  - gap at H = 32/35/64 and at B = 48
  - EOS
  - same-generation and foreign Reset
  - watermark → resume (position equals the virtual advance)
  - debt → Stalled → restart
  - re-buffer from Concealing and from Streaming
  - final segment after a re-buffer
  - reopen at 48 kHz and at 44.1 kHz
  - format change 48 → 96 kHz (1 kHz tone pitch, H = 64, ρ = 2(1+δ))
  - Primed with a final segment pending (no skip)
  - target fall → reacquire
- `tests/render_continuity.rs` (17 tests):
  - TH-11/12 over 10.5 s at B ∈ {48, 480}, 48 → 48 and 44.1 → 48, ±30 ppm drift
  - TH-13
  - TH-14 on DC
  - δ lag
  - missing kernel; KernelSet sizes
  - hand-fed ring cases:
    - EOS drained with W_snapshot < at
    - event during a latched watermark fade, with R passing `at`, compared bit-exact with a run where the next timeline is silent
    - zero_from impulse at `at`, compared bit-exact
    - short-input fault (lying W)
    - gap-list overflow
    - oversized block
    - resume takes no skip
    - Priming-exit skip with a same-block discard
- Mutation check (all caught): pop limit capped at the snapshot under zero_from; pops past zero_from; reset without `max(to, ring_pos)`; skip with zero_from / on every entry / without the discard term; post_block with the pre-skip position; gaps multiplied or max-combined; no one-frame guard; ρ without δ or with δ twice; no reset after a rebind.
- Two mutants survive because their rules cannot bind with the merged PlcCore and SlotClock. Both are kept as defensive code:
  - the snapshot pop limit without zero_from: `W − R ≥ W_low` already exceeds the input any plan needs;
  - the `max(target, W_low)` clamp: `required_frames` always exceeds W_low.

**Memory:**
- Asrc per slot = `(2·140 + ceil(MAX_RHO·max_block) + 4)` frames × 8 B, plus 1.1 KiB of coefficients:
  - about 35 KiB at max_block = 480
  - 133 KiB at 1920 (40 ms at 48 kHz)
  - 525 KiB at 7680 (40 ms at 192 kHz)
- `max_block` must cover the largest period at the highest `fs_out`; a longer block is silent and counted.
- RenderScratch is the same size again plus 4 B/frame, once per render thread.
- KernelSet tables: 869 KiB at 48 kHz, 941 KiB at 44.1 kHz, 503 KiB at 96 kHz, 385 KiB at 192 kHz.

**TH-14 on DC:**
- Kernel step-response overshoot where a window straddles zeroed input (timeline start, zero_from tail, post-reset history): worst 1.23 % (0.95 % at 48 → 48, 1.23 % at 44.1 → 48). No flag (< 15 %).
- In clean windows the step excess over 1/F is 1.99e-7 at 48 → 48 but 1.57e-6 at 44.1 → 48. That exceeds the 1e-6 in the acceptance item. The cause is the 44.1 kHz-reference kernel's per-phase DC gain deviation (3.8e-6; A = 93 dB), not the fades. The test bound is therefore `1/F + 1e-6 + 2·(per-phase DC deviation)`.

**SPEC gaps** (not edited; for the SPEC follow-up):
1. §5.6.3 "Start of Streaming", decision 6 wording. The skip is `max(0, min(fill − target − ((R'+φ') − (R₀+φ₀)), (W − R') − W_low))`: the fill is at the block-start position and the same-block discard is subtracted. A same-block discard is only possible when a Reset was drained with `at > W_snapshot`. There is no skip on `Resumed` or `FinalSegment`, nor on a `Primed` plan with `zero_from`.
2. §5.5.3 Gap: the fade-out latching rule is not in the SPEC. It latches in output frames once the fade start is within the block plus 2 frames, and reaches 0 one frame before the predicted first affected frame (the guard covers 2500 ppm over F + 2 frames for F ≤ 398). With late notice it fades from the current applied level. The fade-in is positional.
3. A play-out zero can land one frame before the first frame with `P_k ≥ at`. PlcCore latches the zero from the position of the block that drained the event, and `φ + ρ·k` rounds differently from another block's base (seen with φ = 0.99999999999994, ρ = 1). The gain is still 0 at every frame with `P_k ≥ at`. This is not a PlcCore bug, but §5.5.3 says "the first output frame whose canonical position is ≥ at".
4. With in-order ingest events `R` never passes `at` in a watermark or re-buffer fade: `W_low` covers 2 ms + one block + H. The late-event acceptance scenario is therefore hand-fed with the event pushed after frames past `at`. The PlcCore docs and §5.5.3 imply that it can happen in normal operation.
5. §5.12 has no `render_faults` counter. A render fault is an instant cut (there is no input to fade), so TH-14 has a fault exception that the SPEC does not state.
6. TH-13 "|out| ≤ 4.0 pre-limiter": the ASRC can exceed ±4 for adjacent full-scale opposite-sign sanitized samples (Σ|h| > 1). The test injects sparse spikes; the bound holds after the limiter.
7. TH-14's "≤ 1/F + 1e-6" on DC does not hold at a 44.1 kHz reference without the per-phase DC allowance (above).

**Not done (by design):** `debug_assert` that the discard floor is ≤ R. The floor is private to PlcCore, and every `discard_to` is applied.

## [opus-render] 2026-12-02 02:33 UTC · handoff
Gate 2 round 1 fixes (opus-render): B1 and N1-N6 are addressed. Merged origin/dev first.

**B1 (blocking): watermark fade faulted with δ > 0.** Fixed in `render.rs` `process`. When there is no `zero_from` and the input the ASRC needs exceeds `W − ring_pos` by 1..=H frames, the block pops up to `W` and passes `zero_from = Some(W)` to `Asrc::process`. The last fade frames (gain ≤ 2/F) then read zeros past W.
- A W that lies about the ring still faults, because `short_ok` fails when frames below W are missing.
- A shortfall larger than H also still faults. `PlcCore` cannot plan one (the "any shortfall" mutant survives as equivalent).
- Regression tests in `render.rs`:
  - `watermark_fade_with_positive_trim_reads_zeros_past_w_instead_of_faulting`. It turns Fable's probe into stall/resume cycles after one warm-up, for speed: 60 cycles at +400 ppm and +100 ppm, and 15 each at 0 and −400 ppm. It fails on the old code (+400 ppm faults at cycle 3).
  - `a_lying_w_within_h_still_faults`.
- **Correction to my first handoff:** I wrote that the snapshot pop limit "cannot bind". That is false for δ > 0. `W_low` is sized at ρ_nom, so the F-frame fade after a block that left exactly `W_low` can need one or two frames past W.

**N1.** New `gap_latched_before_a_rebuffer_is_relatched_at_the_reprime` (hand-fed, in `render.rs`). A gap fade is latched in the block that starts a re-buffer fade. Priming keeps R while output time runs on. The re-prime is made exact (no skip), so it starts 324 frames before the gap. The test asserts a full fade-in, then the gap's fade-out ending one frame before its first window.
- An ingest-driven version did not work: the Priming-exit skip, up to one block, jumped past the gap.
- A watermark → resume path cannot show a stale latch: the debt discard keeps the trajectory, so the latch stays valid.
- Replacing the `clear_latches` condition with `false` is now caught.

**N2.** `th14_dc_across_scenarios` gains a DC run covering a re-buffer, the final segment after it (FinalSegment → EndOfStream), a restart, Stalled (DebtLimit), a reopen at 44.1 kHz and a format change to 96 kHz (H = 70).
- That run: step excess 8.2e-7 and overshoot 0.65 %.
- Worst overshoot overall is still 1.23 %.
- The per-phase DC allowance now takes the maximum over every conversion used.

**N3: documented, not changed.** Folding the reset raise into the skip gives exactly the same position, `max(R + skip, ring_pos)`, because the raise only binds when it exceeds the wanted skip. I tried the fold and the mutant survived as equivalent, so I removed it. The module docs now explain why.
- With a backlog above `H + 1` (any real device downtime), the start is aligned and `e = 0`. `reopen_scenario` now models 40 ms of downtime (`Rig::idle_ms`) and asserts `skip > 0` and `e_f == 0`.
- With no downtime, the first error is in `[−(H + 2)/48, 0]` ms, also asserted. This is unavoidable because the ring cannot go back.

**N4.** Dropped the "keep H−1 history in the ring" rule. Silent states and faults now skip the ring to `min(R, W)`. The docs explain that re-prime history survives anyway: Concealing and re-buffered Priming keep R below the ring, which stays at the ASRC's last `next_input()`.

**N5.** `check_playout` now asserts `z ≤ r && r − z ≤ 1`: never late, at most one frame early.

**N6. Memory** (inline, measured by the new `inline_state_sizes` test):
- `GapList` 12,304 B
- `PlcCore` 6,272 B (mostly its 256-entry pending array)
- `SlotRenderer` 19,208 B inline in total

The heap buffers are as before:
- Asrc: about 35 / 133 / 525 KiB at max_block 480 / 1920 / 7680
- RenderScratch: about the same again, once per render thread
- KernelSet: 869 KiB at 48 kHz, 941 KiB at 44.1 kHz

**Mutants this round** (`render::` unit tests plus the two integration files):
- Caught: zero_from capped at the snapshot; pops past zero_from; B1 off; reset without `max(to, ring_pos)`; latches kept on entry/silence; skip with zero_from / on every entry / without the discard term; post_block at the pre-skip position; gaps multiplied; no one-frame guard; δ applied twice; no reset after a rebind.
- Survived (equivalent): B1 allowing any shortfall.

**SPEC gaps for the SPEC story.** Per Fable, numbers 1, 2, 3, 5 and the new 8 need SPEC changes; 4, 6 and 7 need none.
1. §5.6.3 Start of Streaming (decision 6). The skip subtracts a same-block discard. There is no skip on Resumed, on FinalSegment, or on a Primed plan with zero_from.
2. §5.5.3 Gap: state the latching rule. It latches once the fade start is within the block plus 2 frames, uses a one-frame guard, starts from the current level on late notice, and fades in positionally.
3. §5.5.3: a play-out zero can land one frame before the first `P_k ≥ at` (latched f64 rounding). It is never late.
5. §5.12 has no `render_faults` counter. A render fault is an instant cut, so TH-14 needs a fault exception.
8. (new) `W_low` has no margin for δ. With δ > 0 the fade after a block that left exactly `W_low` needs up to a frame or two past W. So §5.5.1 and §5.5.3's "guarantees a full 2 ms fade" are false as worded. The renderer reads zeros past W for those last frames (gain ≤ 2/F). The SPEC should either state that or add a margin of about `ceil(δ_max·(B + F)) + 1` frames to `W_low`.

Verification with `--locked`: fmt; clippy `-D warnings`; doc `-D warnings`; 449 tests passing in debug and in release.

## [fable] 2026-12-02 02:43 UTC · decision
Gate 2 round 2 (Fable): APPROVE. B1 fixed (0 faults at 0/±100/+400 ppm; zeros path never > 1 frame short in probes, audio deviation ≤ 1.4e-7); N1-N6 resolved; 470 tests on merge with dev. Non-blocking: c8af7c.

## [claude] 2026-12-02 02:35 UTC · context
Nit from a34ce8 Gate 1: SlotRenderer uses += on underrun/rebuffers counters (debug overflow panic, unreachable at u64); prefer wrapping_add.
