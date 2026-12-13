//! The server mixer (SPEC §5.5, §5.8, §5.9): the render thread's per-block
//! loop over every slot, the master bus and the output channel mapping.
//!
//! [`Mixer`] is pure and single-threaded. The render host (story 5380bb)
//! owns it, calls [`Mixer::process`] from the device callback,
//! [`Mixer::service`] every 10 ms while it has no device, and
//! [`Mixer::on_device_open`] / [`Mixer::on_device_lost`] around device
//! changes. It allocates only in [`Mixer::new`].
//!
//! # Per-callback order ([`Mixer::process`])
//!
//! 1. [`RenderDll::on_block`]`(t_ns, y)`, once per callback.
//! 2. The callback is split into sub-blocks of at most
//!    [`MIXER_MAX_BLOCK`] frames (40 ms at 192 kHz), all with the same
//!    `t_ns` and with `y` advanced by the frames before them. Per sub-block:
//!    1. zero the bus;
//!    2. for each slot, in index order: one gate poll
//!       ([`RenderGate::poll`]), then
//!       * `Off`: [`SlotRenderer::park`], no render;
//!       * `Bind(g)`: [`SlotRenderer::bind`]`(g)`, the strip jumps to the
//!         slot's parameters with [`ChannelStrip::reset_to`]
//!         ([`StripParams::default`](crate::channel::StripParams::default) when the strip cell is not tagged
//!         with `g` yet), then as `Run`;
//!       * `Run(g)`: as `Bind(g)` first if the renderer is not bound to
//!         `g` (a guard; the gate and the renderer never disagree), then
//!         [`ChannelStrip::set_params`] (ramped) if the strip cell holds
//!         parameters for `g`, render, strip, [`mix_into`];
//!       * `Release(g)`: [`SlotRenderer::release`] if the renderer is bound
//!         to `g`, else [`SlotRenderer::park`] (a release with no bind:
//!         nothing of `g` was ever rendered); render, strip, mix; then
//!         [`RenderGate::ack`]`(g)` if [`SlotRenderer::is_parked`];
//!       * publish the slot's render telemetry, tagged with the gate's
//!         bound generation (after the gate, bind and park handling, so a
//!         new generation's first publish is its baseline), with
//!         `gate_off` for an `Off` block and for a `Release(g)` the gate
//!         never bound (the tag is then a previous generation's);
//!    3. [`MasterBus::process`] (master gain, limiter, clamp), then
//!       [`RenderDevice::publish_limiter_gr`] with the sub-block's largest
//!       gain reduction;
//!    4. output mapping into the interleaved `f32` buffer (below).
//!
//! # Output mapping
//!
//! `channels == 1`: `(L + R) / 2`. `channels == 2`: `L, R`. `channels > 2`:
//! `L, R` on channels 0 and 1, zero on the others. Every sample of the
//! callback buffer is written, including a trailing partial frame (zero).
//! Integer PCM and channel masks are the backend's.
//!
//! # Device changes
//!
//! [`Mixer::on_device_open`]`(fs_out, channels, kernels)` swaps the
//! [`KernelSet`] in and returns the previous one (the host drops it on its
//! own thread), re-initialises the render DLL, calls every renderer's
//! [`SlotRenderer::on_device_open`] and every strip's
//! [`ChannelStrip::on_device_open`], rebuilds the [`MasterBus`] at the new
//! rate (the limiter release follows `fs_out`), resets `y` to 0 and only
//! then stores `device_open = true`. [`Mixer::on_device_lost`] stores
//! `device_open = false` first (the control thread's safety valve may then
//! free a releasing slot) and re-primes every renderer
//! ([`SlotRenderer::on_device_lost`]).
//!
//! [`Mixer::service`] is one no-device pass: per slot the same gate
//! handling as a block, then [`SlotRenderer::service`] instead of a
//! render (drain, apply `Reset` / `EndOfStream`, leave the ring empty,
//! never leave Priming), the ack of a release (a releasing slot is silent
//! without a device, so it parks at once) and a telemetry publish.
//!
//! # Invariants
//!
//! * No sample of a session reaches the output after the renderer was
//!   parked or bound to another generation (see [`crate::render`],
//!   "Sessions"). `render_ack = g` is stored only after the renderer parked,
//!   which is in the block holding the release fade's zero frame.
//! * Gains change by at most `1/F` per frame inside a session (TH-14). A
//!   park without the release cap, an instant cut (the four cases of SPEC
//!   §5.5, "Session cut after the safety valve"), happens only after the
//!   safety valve, which needs the device closed.
//! * `|out| ≤ ceiling` for every sample, whatever the input (TH-13).
//! * A sub-block never exceeds the renderers' `max_block`, so the mixer
//!   itself never causes a render fault.
//!
//! # Real time
//!
//! [`Mixer::process`], [`Mixer::service`], [`Mixer::on_device_open`] and
//! [`Mixer::on_device_lost`] never allocate, lock, log or panic, and every
//! index is checked. The `KernelSet` returned by `on_device_open` is moved
//! out, not dropped.

use std::sync::Arc;

use crate::channel::{ChannelStrip, MeterReader};
use crate::clock::RenderDll;
use crate::limiter::{CEILING_DB_DEFAULT, MASTER_GAIN_DB_DEFAULT, MasterBus, mix_into};
use crate::render::{BlockCtx, BlockReport, KernelSet, RenderScratch, SlotRenderer};
use crate::ringbuf::Frame;
use crate::slot::{GateAction, RenderDevice, RenderGate, RenderSlots, SlotShared};
use crate::telemetry::{RenderSample, RenderTelemetryPublisher};

/// Largest sub-block, output frames: 40 ms at 192 kHz (Appendix B.1). Every
/// renderer and every scratch buffer is sized for it.
pub const MIXER_MAX_BLOCK: usize = 7680;

/// Mixer settings that do not change with the device.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MixerConfig {
    /// The output rate the renderers and strips are built for before the
    /// first [`Mixer::on_device_open`].
    pub fs_out: u32,
    /// The configured target floor (SPEC §3.3), ms.
    pub target_latency_ms: Option<f64>,
    /// The configured target cap (`server.max_target_ms`, SPEC §3.3,
    /// §5.6.4), ms; `None` for no cap.
    pub max_target_ms: Option<f64>,
    /// Limiter ceiling, dBFS (`server.limiter_ceiling_db`).
    pub ceiling_db: f32,
    /// Master gain, dB (`server.master_gain_db`).
    pub master_gain_db: f32,
}

impl Default for MixerConfig {
    fn default() -> Self {
        Self {
            fs_out: 48_000,
            target_latency_ms: None,
            max_target_ms: None,
            ceiling_db: CEILING_DB_DEFAULT,
            master_gain_db: MASTER_GAIN_DB_DEFAULT,
        }
    }
}

/// One slot's render-side state.
#[derive(Debug)]
struct MixerSlot {
    shared: Arc<SlotShared>,
    gate: RenderGate,
    telemetry: RenderTelemetryPublisher,
    renderer: SlotRenderer,
    strip: ChannelStrip,
    /// The last render report (test probe).
    last: Option<BlockReport>,
    /// The last gate action (test probe).
    action: GateAction,
}

/// The server render loop. See the module docs.
#[derive(Debug)]
pub struct Mixer {
    slots: Box<[MixerSlot]>,
    device: RenderDevice,
    dll: RenderDll,
    kernels: Option<KernelSet>,
    /// An empty set, borrowed while no device was ever opened.
    no_kernels: KernelSet,
    scratch: RenderScratch,
    bus: Box<[Frame]>,
    buf: Box<[Frame]>,
    master: MasterBus,
    cfg: MixerConfig,
    fs_out: u32,
    channels: usize,
    y: u64,
    device_open: bool,
}

impl Mixer {
    /// Builds the mixer from the render bundle. Allocates everything: one
    /// [`SlotRenderer`] per slot sized for [`MIXER_MAX_BLOCK`], one metered
    /// [`ChannelStrip`] per slot, the bus, the slot buffer and the shared
    /// [`RenderScratch`]. Returns the slots' [`MeterReader`]s in slot order
    /// (for [`ControlSlots::set_meter_reader`](crate::slot::ControlSlots::set_meter_reader)).
    ///
    /// No device is open: `device_open` stays false and [`Self::process`]
    /// has no kernels until [`Self::on_device_open`].
    #[must_use]
    pub fn new(slots: RenderSlots, cfg: MixerConfig) -> (Self, Vec<MeterReader>) {
        let (parts, device) = slots.into_parts();
        let mut readers = Vec::with_capacity(parts.len());
        let slots: Vec<MixerSlot> = parts
            .into_vec()
            .into_iter()
            .map(|slot| {
                let (frames, events, shared, gate, telemetry) = slot.into_parts();
                let (strip, reader) = ChannelStrip::new_metered(cfg.fs_out);
                readers.push(reader);
                MixerSlot {
                    shared,
                    gate,
                    telemetry,
                    renderer: SlotRenderer::new(
                        frames,
                        events,
                        cfg.fs_out,
                        MIXER_MAX_BLOCK,
                        cfg.target_latency_ms,
                    )
                    .with_max_target_ms(cfg.max_target_ms),
                    strip,
                    last: None,
                    action: GateAction::Off,
                }
            })
            .collect();
        let mixer = Self {
            slots: slots.into_boxed_slice(),
            device,
            dll: RenderDll::new(cfg.fs_out),
            kernels: None,
            no_kernels: KernelSet::with_rates(cfg.fs_out, &[]),
            scratch: RenderScratch::new(MIXER_MAX_BLOCK),
            bus: vec![[0.0; 2]; MIXER_MAX_BLOCK].into_boxed_slice(),
            buf: vec![[0.0; 2]; MIXER_MAX_BLOCK].into_boxed_slice(),
            master: MasterBus::new(cfg.fs_out, cfg.ceiling_db, cfg.master_gain_db),
            cfg,
            fs_out: cfg.fs_out,
            channels: 2,
            y: 0,
            device_open: false,
        };
        (mixer, readers)
    }

    /// Number of slots.
    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Always false: a slot table has at least one slot.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// The device is open (the value last stored in `device_open`).
    #[must_use]
    pub fn device_open(&self) -> bool {
        self.device_open
    }

    /// Current output rate.
    #[must_use]
    pub fn fs_out(&self) -> u32 {
        self.fs_out
    }

    /// Current output channel count.
    #[must_use]
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Output frames rendered since the last device open (`Y`).
    #[must_use]
    pub fn frames_rendered(&self) -> u64 {
        self.y
    }

    /// The render DLL.
    #[must_use]
    pub fn render_dll(&self) -> &RenderDll {
        &self.dll
    }

    /// The master bus (limiter state).
    #[must_use]
    pub fn master(&self) -> &MasterBus {
        &self.master
    }

    /// The kernel set in use, if a device was ever opened.
    #[must_use]
    pub fn kernels(&self) -> Option<&KernelSet> {
        self.kernels.as_ref()
    }

    /// Slot `i`'s renderer (read only).
    #[must_use]
    pub fn renderer(&self, i: usize) -> Option<&SlotRenderer> {
        self.slots.get(i).map(|s| &s.renderer)
    }

    /// Slot `i`'s strip (read only).
    #[must_use]
    pub fn strip(&self, i: usize) -> Option<&ChannelStrip> {
        self.slots.get(i).map(|s| &s.strip)
    }

    /// Slot `i`'s last render report (`None` before its first render).
    #[must_use]
    pub fn last_report(&self, i: usize) -> Option<BlockReport> {
        self.slots.get(i).and_then(|s| s.last)
    }

    /// The concealment levels (`0..=F`, gain = level / `F`) of the frames
    /// of the last slot rendered by the last [`Self::process`] sub-block:
    /// with one slot, that slot's. A test probe (TH-14, c11f29's no-gap
    /// run): `pipeline_sim` asserts the level step of every run on it and
    /// bounds frames over zeroed history by their level (0af2c8).
    #[must_use]
    pub fn last_levels(&self) -> &[u32] {
        self.scratch.levels()
    }

    /// Slot `i`'s last gate action.
    #[must_use]
    pub fn last_action(&self, i: usize) -> Option<GateAction> {
        self.slots.get(i).map(|s| s.action)
    }

    /// The output device was opened at `fs_out` with `channels` interleaved
    /// `f32` channels, with `kernels` built for `fs_out` off the render
    /// thread. Returns the previous kernel set for the host to drop on its
    /// own thread. See the module docs for the order; `device_open = true`
    /// is stored last.
    pub fn on_device_open(
        &mut self,
        fs_out: u32,
        channels: usize,
        kernels: KernelSet,
    ) -> Option<KernelSet> {
        let old = self.kernels.replace(kernels);
        self.fs_out = fs_out;
        self.channels = channels;
        self.dll.on_device_open(fs_out);
        for s in self.slots.iter_mut() {
            s.renderer.on_device_open(fs_out);
            s.strip.on_device_open(fs_out);
        }
        self.master = MasterBus::new(fs_out, self.cfg.ceiling_db, self.cfg.master_gain_db);
        self.y = 0;
        self.device_open = true;
        self.device.set_open(true);
        old
    }

    /// The output device was lost: stores `device_open = false`, then
    /// re-primes every renderer. Call [`Self::service`] every 10 ms until
    /// the next [`Self::on_device_open`].
    pub fn on_device_lost(&mut self) {
        self.device_open = false;
        self.device.set_open(false);
        for s in self.slots.iter_mut() {
            s.renderer.on_device_lost();
        }
    }

    /// One no-device service pass (see the module docs).
    pub fn service(&mut self) {
        for s in self.slots.iter_mut() {
            let action = s.gate(GatePass::Service);
            let shared = &s.shared;
            s.renderer
                .service(shared.stream(), &|| shared.load_state().1);
            if let GateAction::Release(g) = action
                && s.renderer.is_parked()
            {
                s.gate.ack(&s.shared, g);
            }
            s.publish(action);
        }
    }

    /// Renders one device callback into `out`: interleaved `f32`, the
    /// channel count of the last [`Self::on_device_open`] (2 before it),
    /// `t_ns` the callback's timestamp. See the module docs.
    pub fn process(&mut self, t_ns: u64, out: &mut [f32]) {
        let ch = self.channels;
        if ch == 0 {
            out.fill(0.0);
            return;
        }
        self.dll.on_block(t_ns, self.y);
        let frames = out.len() / ch;
        let Some((body, rest)) = out.split_at_mut_checked(frames.saturating_mul(ch)) else {
            out.fill(0.0);
            return;
        };
        rest.fill(0.0);
        for chunk in body.chunks_mut(MIXER_MAX_BLOCK.saturating_mul(ch)) {
            let n = chunk.len() / ch;
            self.sub_block(t_ns, n);
            if let Some(bus) = self.bus.get(..n) {
                map_output(bus, chunk, ch);
            } else {
                chunk.fill(0.0);
            }
            self.y = self.y.saturating_add(n as u64);
        }
    }

    /// One sub-block of `n ≤ MIXER_MAX_BLOCK` frames into `bus[..n]`.
    fn sub_block(&mut self, t_ns: u64, n: usize) {
        let (Some(bus), Some(buf)) = (self.bus.get_mut(..n), self.buf.get_mut(..n)) else {
            return;
        };
        bus.fill([0.0; 2]);
        let ctx = BlockCtx {
            t_ns,
            y: self.y,
            render: &self.dll,
            kernels: self.kernels.as_ref().unwrap_or(&self.no_kernels),
        };
        for s in self.slots.iter_mut() {
            let action = s.gate(GatePass::Block);
            if action != GateAction::Off {
                let shared = &s.shared;
                let rep = s.renderer.render(
                    &ctx,
                    shared.stream(),
                    shared.clock(),
                    &|| shared.load_state().1,
                    &mut self.scratch,
                    buf,
                );
                s.last = Some(rep);
                s.strip.process(buf);
                mix_into(bus, buf);
                if let GateAction::Release(g) = action
                    && s.renderer.is_parked()
                {
                    s.gate.ack(&s.shared, g);
                }
            }
            s.publish(action);
        }
        self.master.process(bus);
        self.device
            .publish_limiter_gr(self.master.gain_reduction_db());
    }
}

/// Which pass a gate poll belongs to (the strip is only touched in blocks
/// and binds).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GatePass {
    Block,
    Service,
}

impl MixerSlot {
    /// One gate poll and the bind / park / release / strip handling before
    /// the render (module docs, step 2.2).
    fn gate(&mut self, pass: GatePass) -> GateAction {
        let action = self.gate.poll(&self.shared);
        self.action = action;
        match action {
            GateAction::Off => self.renderer.park(),
            GateAction::Bind(g) => {
                self.renderer.bind(g);
                self.strip
                    .reset_to(self.gate.strip(&self.shared).unwrap_or_default());
            }
            GateAction::Run(g) => {
                if self.renderer.expected_generation() != Some(g) {
                    // Guard: the gate reports Bind(g) once per generation
                    // and the renderer stays bound to it until a park, and
                    // a park comes only with Off, Release or a held Reset
                    // of another generation (which the gate then reports
                    // as Bind). Should the two ever disagree, rebind
                    // rather than render or drop the session.
                    self.renderer.bind(g);
                    self.strip
                        .reset_to(self.gate.strip(&self.shared).unwrap_or_default());
                }
                if pass == GatePass::Block
                    && let Some(p) = self.gate.strip(&self.shared)
                {
                    self.strip.set_params(p);
                }
            }
            GateAction::Release(g) => {
                if self.renderer.expected_generation() == Some(g) {
                    self.renderer.release();
                } else {
                    self.renderer.park();
                }
            }
        }
        action
    }

    /// The slot's telemetry publish for this block or pass, tagged with the
    /// gate's bound generation. `gate_off` is set for an `Off` block and
    /// for a `Release(g)` of a generation the gate never bound (a release
    /// with no bind): the tag is then the previous generation's, which the
    /// control side no longer reads, and the parked renderer has no stream
    /// state of `g` to report.
    fn publish(&mut self, action: GateAction) {
        let sample = RenderSample::from(self.renderer.telemetry());
        let bound = self.gate.bound();
        let off = match action {
            GateAction::Off => true,
            GateAction::Release(g) => bound != g,
            GateAction::Bind(_) | GateAction::Run(_) => false,
        };
        self.telemetry.publish(bound, off, &sample);
    }
}

/// Writes `bus` into the interleaved `out` with `ch ≥ 1` channels (module
/// docs, "Output mapping"); `out` holds `bus.len()` frames.
fn map_output(bus: &[Frame], out: &mut [f32], ch: usize) {
    for (f, o) in bus.iter().zip(out.chunks_exact_mut(ch)) {
        match o {
            [m] => *m = (f[0] + f[1]) * 0.5,
            [l, r, rest @ ..] => {
                *l = f[0];
                *r = f[1];
                rest.fill(0.0);
            }
            [] => {}
        }
    }
}

#[cfg(test)]
mod tests {
    //! White-box: a `Bind(g)` whose strip cell is not tagged with `g`, the
    //! `Run(g)` guard and the tag of a release with no bind.

    use super::*;
    use crate::channel::{StripCommand, StripParams};
    use crate::slot::{SlotTable, Store};
    use lanmixer_testkit::no_alloc::assert_no_alloc;
    use std::net::Ipv4Addr;

    #[test]
    fn bind_with_no_strip_for_the_generation_uses_defaults() {
        let (mut control, _net, render) = SlotTable::new(1).unwrap().split();
        let (mut mixer, _readers) = Mixer::new(render, MixerConfig::default());
        let quiet = StripParams {
            gain_db: -20.0,
            pan: 0.5,
            muted: true,
        };
        let a = control
            .admit(7, Ipv4Addr::LOCALHOST, 48_000, 2, quiet)
            .unwrap();
        // The valve path between `gate()` and `strip()`: the cell already
        // carries a later generation's command.
        let slot = mixer.slots.first().unwrap();
        slot.shared.apply(Store::Strip(StripCommand {
            generation: a.generation + 1,
            params: quiet,
        }));
        let old = mixer.on_device_open(48_000, 2, KernelSet::with_rates(48_000, &[]));
        assert!(old.is_none());
        let mut out = vec![1.0f32; 960];
        assert_no_alloc(|| mixer.process(0, &mut out));
        assert_eq!(mixer.last_action(0), Some(GateAction::Bind(a.generation)));
        let strip = mixer.strip(0).unwrap();
        assert_eq!(strip.params(), StripParams::default());
        assert_eq!(strip.current_gain(), [1.0, 1.0]);
        assert!(out.iter().all(|&x| x == 0.0));
    }

    /// One callback of 480 frames at `t`.
    fn cb(mixer: &mut Mixer, t: u64) -> Vec<f32> {
        let mut out = vec![1.0f32; 960];
        assert_no_alloc(|| mixer.process(t, &mut out));
        out
    }

    #[test]
    fn run_for_a_generation_the_renderer_is_not_bound_to_rebinds() {
        let (mut control, _net, render) = SlotTable::new(1).unwrap().split();
        let (mut mixer, _readers) = Mixer::new(render, MixerConfig::default());
        mixer.on_device_open(48_000, 2, KernelSet::with_rates(48_000, &[]));
        let quiet = StripParams {
            gain_db: -20.0,
            pan: 0.0,
            muted: false,
        };
        let a = control
            .admit(7, Ipv4Addr::LOCALHOST, 48_000, 2, quiet)
            .unwrap();
        cb(&mut mixer, 0);
        assert_eq!(mixer.last_action(0), Some(GateAction::Bind(a.generation)));
        // Break the agreement behind the gate's back.
        mixer.slots.first_mut().unwrap().renderer.park();
        mixer
            .slots
            .first_mut()
            .unwrap()
            .strip
            .reset_to(StripParams::default());
        // A block shorter than the strip's ramp (240 frames at 48 kHz): after
        // 64 frames a strip that was not reset to `quiet` would still be
        // mid-ramp from the 0 dB it was left at.
        let mut out = vec![1.0f32; 128];
        assert_no_alloc(|| mixer.process(10_000_000, &mut out));
        assert_eq!(mixer.last_action(0), Some(GateAction::Run(a.generation)));
        let ren = mixer.renderer(0).unwrap();
        assert_eq!(ren.expected_generation(), Some(a.generation), "rebound");
        let strip = mixer.strip(0).unwrap();
        assert_eq!(strip.params(), quiet, "strip jumped");
        assert_eq!(
            strip.current_gain(),
            strip.target_gain(),
            "the strip jumped, no ramp"
        );
        let mut fresh = ChannelStrip::new(48_000);
        fresh.reset_to(quiet);
        assert_eq!(
            strip.current_gain(),
            fresh.current_gain(),
            "the strip is where a reset to the session's parameters leaves it"
        );
        assert!(out.iter().all(|&x| x == 0.0));
    }

    #[test]
    fn release_with_no_bind_publishes_gate_off_under_the_old_tag() {
        let (mut control, _net, render) = SlotTable::new(1).unwrap().split();
        let (mut mixer, _readers) = Mixer::new(render, MixerConfig::default());
        mixer.on_device_open(48_000, 2, KernelSet::with_rates(48_000, &[]));
        let p = StripParams::default();
        let a = control.admit(7, Ipv4Addr::LOCALHOST, 48_000, 2, p).unwrap();
        cb(&mut mixer, 0);
        control.release(0, a.generation, 0).unwrap();
        cb(&mut mixer, 10_000_000);
        assert!(control.poll_releases(10).contains(0), "acked and freed");
        // Admitted and released before the render thread saw it.
        let b = control.admit(8, Ipv4Addr::LOCALHOST, 48_000, 2, p).unwrap();
        control.release(0, b.generation, 20).unwrap();
        cb(&mut mixer, 20_000_000);
        assert_eq!(
            mixer.last_action(0),
            Some(GateAction::Release(b.generation))
        );
        let shared = &mixer.slots.first().unwrap().shared;
        assert_eq!(shared.load_render_ack(), b.generation);
        let cell = shared
            .render_telemetry()
            .read(a.generation)
            .expect("old tag");
        assert_eq!(cell.state, None, "gate_off: no stream state for b");
        assert!(shared.render_telemetry().read(b.generation).is_none());
    }
}
