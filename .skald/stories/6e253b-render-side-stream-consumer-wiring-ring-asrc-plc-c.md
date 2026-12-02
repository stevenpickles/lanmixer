---
title: "Per-slot SlotRenderer (ring + ASRC + PLC + clock)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["0b18ec", "5e4660", "8cf6ce", "a24577", "acdf5f", "ed78ef"]
assignee: "opus-render"
created_at: "2026-12-01T17:34:46Z"
updated_at: "2026-12-02T01:10:37Z"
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

- [ ] `lanmixer_dsp::render::SlotRenderer` implements the SPEC §5.5 per-block order 1-8 for one slot; `cargo fmt --check`, `clippy -D warnings` and `cargo test --workspace` pass
- [ ] End-to-end test rig: encoded datagrams → `SlotIngest::on_datagram` (with `ArrivalClock::hook`) → ring/events → `SlotRenderer::render` → output frames, single-threaded, virtual ns clock, deterministic
- [ ] Scenarios assert on output samples (ramp or sine input, sample-position checked): first prime (silence, then 2 ms fade-in, aligned start); Gap (silence across it, fades on both sides); EOS play-out to `at` then Idle; same-generation Reset play-out then re-prime; foreign-generation Reset (fade from current level, ASRC reset, no old-session samples after it); low watermark → Concealing → resume (output sample index matches input index after resume); debt > 50 ms → Stalled, `restart_request` stored, next datagram's Reset primes; re-buffer from Streaming and from Concealing; final-segment play-out after a re-buffer (`Cause::FinalSegment`: no skip, loop frozen, tail `R..at` audible); device reopen re-prime at the same and at a different `fs_out`
- [ ] Format change 48 → 96 kHz within a generation: the first Streaming block after the rebind renders at the new `ρ_nom` (pitch checked on a tone), with the new kernel and `H`
- [ ] TH-11 asserted per Streaming block (`W − (R+φ) ≥ ρ·B` at block start, occupancy < `SLOT_RING_FRAMES`) in a loss-free 10 s run at B ∈ {48, 480} with 48 → 48 and 44.1 → 48; TH-12: `underrun == 0`, ingest `overrun == 0`, `rebuffers == 0`, `reacquires == 0` after warm-up
- [ ] TH-13: NaN/Inf/1e30 payloads plus 2 % loss give finite output with `|out| ≤ 4.0` (pre-limiter bound)
- [ ] TH-14 on audio: with a DC 1.0 input, `|out[k] − out[k−1]| ≤ 1/F + 1e-6` across every scenario above, including B = 48 < F and overlapping fade-in/fade-out/gap ramps
- [ ] Fade/ASRC alignment: no output frame whose window `[floor(P_k)−H+1, floor(P_k)+H]` contains a Gap frame has nonzero gain; the gap fade-in starts at the first frame whose window is wholly ≥ `at+len`; with `zero_from = at` the gain is 0 from the first frame with `P_k ≥ at`, and no sample of index ≥ `at` contributes to earlier output (impulse placed at `at`); checked at H = 32, 35 and 64 and with a ±2000 ppm ρ step during the fade
- [ ] After every `process`/`seek`/`reset`, ring read index == `Asrc::next_input()` (debug assertion plus test probe); `render_faults == 0` in every scenario; a forced SeekBackward or short-input fault test shows silence, a reset, the count, and no panic
- [ ] δ lag: block j+1 renders with `ρ_nom·(1+δ_j)`; `ρ_nom` used before the first PI update, after a new generation and after reopen; the PI error uses post-skip `(R, φ)` (Primed block with skip > 0 has `e = 0`)
- [ ] Every `render`, `on_device_open` and drain call in the tests runs inside `assert_no_alloc`; no locks, logging or unchecked indexing
- [ ] Counters exposed as a plain `Copy` struct: `underrun`, `rebuffers`, `reacquires`, `pending_overflow` (PlcCore drops + Gap-list drops), `render_faults`; plus `state`, `fill_ms`, `target_ms`, `delta_ppm`; each asserted in at least one scenario
- [ ] `KernelSet` (all six `fs_in` for one `fs_out`) is built off the render path; the renderer only borrows it; a missing kernel gives a silent slot plus `render_faults`, no panic
- [ ] Module docs state the per-block order and all invariants; the `plc.rs` module-doc step list is updated where it differs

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
