//! `RenderHost` (5380bb): FTZ/DAZ in the callback, open validation, the
//! `Mixer` hand-off, device loss with service passes and reopen at another
//! rate, `KernelSet` build and reuse, and shutdown.
//!
//! Sessions are fed through the real ingest path (encoded datagrams into a
//! `SlotIngest` + `ArrivalClock`) on the mock's virtual clock; the mock's
//! output tap records what the callback rendered.

use std::collections::BTreeMap;
use std::hint::black_box;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lanmixer::config::{OutputBackend, ServerConfig, StateDir};
use lanmixer::server::render_host::{OpenError, RenderHost, max_period_frames};
use lanmixer_audio::mock::{MockPlayback, MockPlaybackParams, Pacing, VirtualClock};
use lanmixer_audio::{
    AudioError, AudioPlayback, DeviceInfo, PlaybackCallback, StreamFormat, denormals,
};
use lanmixer_dsp::channel::StripParams;
use lanmixer_dsp::clock::ArrivalClock;
use lanmixer_dsp::ingest::SlotIngest;
use lanmixer_dsp::plc::StreamState;
use lanmixer_dsp::render::{KERNEL_RATES, KernelSet};
use lanmixer_dsp::slot::{ControlSlots, NetSlot, SlotShared, SlotTable};
use lanmixer_protocol::packet::{Header, decode, encode};
use lanmixer_testkit::no_alloc::assert_no_alloc;

const MS: u64 = 1_000_000;

fn server_config() -> ServerConfig {
    ServerConfig {
        control_port: 47_100,
        audio_port: 47_101,
        mdns_enabled: false,
        output_device: "default".to_owned(),
        output_backend: OutputBackend::Wasapi,
        target_latency_ms: None,
        max_target_ms: None,
        max_clients: 1,
        master_gain_db: 0.0,
        limiter_ceiling_db: -0.3,
        api_bind: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 47_102),
        clients: BTreeMap::new(),
        state_dir: StateDir::None,
        wav: None,
    }
}

/// A host on a one-slot table, plus the control and network bundles.
fn host() -> (RenderHost, ControlSlots, NetSlot) {
    let (mut control, net, render) = SlotTable::new(1).unwrap().split();
    let (host, readers) = RenderHost::new(render, &server_config());
    assert_eq!(readers.len(), 1);
    for (i, r) in readers.into_iter().enumerate() {
        control.set_meter_reader(i, r).unwrap();
    }
    let net = net.into_parts().0.into_vec().pop().unwrap();
    (host, control, net)
}

// ------------------------------------------------------------- playback

/// What the output tap saw.
#[derive(Default)]
struct TapLog {
    blocks: AtomicU64,
    /// Blocks where FTZ/DAZ was not set or a subnormal product survived.
    not_flushed: AtomicU64,
    /// `left` has capacity: record into it.
    record: bool,
    /// Channel 0 of every frame.
    left: Mutex<Vec<f32>>,
}

/// A mock playback stream with an output tap. The tap runs on the
/// callback's thread right after the callback returns, so it sees the
/// floating-point environment the callback left.
fn mock(fs: u32, block: u32, pacing: &Pacing, log: &Arc<TapLog>) -> Box<dyn AudioPlayback> {
    let mut play = MockPlayback::new(
        &MockPlaybackParams {
            sample_rate: fs,
            channels: 2,
            block_frames: block,
            ..Default::default()
        },
        pacing,
    )
    .unwrap();
    let log = Arc::clone(log);
    play.set_output_tap(Box::new(move |x, _| {
        log.blocks.fetch_add(1, Ordering::Relaxed);
        // FTZ: a normal input with a subnormal result. DAZ: a subnormal
        // input with a normal result (FTZ cannot mask it).
        let ftz = (black_box(f32::MIN_POSITIVE) * black_box(0.5f32)).to_bits() == 0;
        let daz = (black_box(f32::from_bits(0x007F_FFFF)) * black_box(4.0f32)).to_bits() == 0;
        if !(denormals::is_enabled() && ftz && daz) {
            log.not_flushed.fetch_add(1, Ordering::Relaxed);
        }
        // Capacity is reserved up front: no allocation on the tap. A log
        // with no capacity records nothing and takes no lock.
        if log.record
            && let Ok(mut left) = log.left.lock()
        {
            let room = left.capacity() - left.len();
            left.extend(x.as_chunks::<2>().0.iter().take(room).map(|f| f[0]));
        }
    }));
    Box::new(play)
}

fn tap_log(capacity: usize) -> Arc<TapLog> {
    Arc::new(TapLog {
        record: capacity > 0,
        left: Mutex::new(Vec::with_capacity(capacity)),
        ..TapLog::default()
    })
}

/// A playback stream the mock cannot model: any rate, channel count and
/// period, and an optional start failure.
struct Stub {
    format: StreamFormat,
    period: u32,
    fail_start: bool,
    started: Arc<AtomicBool>,
    callback: Option<PlaybackCallback>,
}

fn stub(fs: u32, channels: u16, period: u32) -> (Box<Stub>, Arc<AtomicBool>) {
    let started = Arc::new(AtomicBool::new(false));
    let s = Stub {
        format: StreamFormat {
            sample_rate: fs,
            channels,
        },
        period,
        fail_start: false,
        started: Arc::clone(&started),
        callback: None,
    };
    (Box::new(s), started)
}

impl DeviceInfo for Stub {
    fn name(&self) -> &str {
        "stub"
    }
    fn id(&self) -> &str {
        "stub"
    }
    fn is_default(&self) -> bool {
        false
    }
}

impl AudioPlayback for Stub {
    fn format(&self) -> StreamFormat {
        self.format
    }
    fn period_frames(&self) -> u32 {
        self.period
    }
    fn start(&mut self, callback: PlaybackCallback) -> Result<(), AudioError> {
        if self.fail_start {
            return Err(AudioError::InvalidParameter {
                name: "stub",
                message: "start refused".to_owned(),
            });
        }
        self.started.store(true, Ordering::Relaxed);
        self.callback = Some(callback);
        Ok(())
    }
    fn stop(&mut self) -> Result<(), AudioError> {
        self.callback = None;
        Ok(())
    }
}

// --------------------------------------------------------------- sender

/// One session sending a 48 kHz stereo tone (`L = R`) in 48-frame
/// datagrams through the real ingest path, with no network delay.
struct Sender {
    ing: SlotIngest,
    arrival: ArrivalClock,
    shared: Arc<SlotShared>,
    peer: Ipv4Addr,
    session: u32,
    freq: f64,
    amp: f32,
    seq: u32,
    fi: u32,
    t_send: u64,
}

impl Sender {
    const FS: u32 = 48_000;
    const FC: u16 = 48;

    fn admit(control: &mut ControlSlots, net: NetSlot, freq: f64, t_ns: u64) -> Self {
        let session = 0x5EED_0001;
        let peer = Ipv4Addr::new(10, 0, 0, 1);
        control
            .admit(session, peer, Self::FS, 2, StripParams::default())
            .unwrap();
        let (fp, ep, shared, _tel) = net.into_parts();
        let mut arrival = ArrivalClock::new();
        arrival.set_capture_block_frames(u32::from(Self::FC));
        Self {
            ing: SlotIngest::new(fp, ep),
            arrival,
            shared,
            peer,
            session,
            freq,
            amp: 0.25,
            seq: 0,
            fi: 0,
            t_send: t_ns,
        }
    }

    /// Delivers every datagram due by `t`, then the ingest stall poll.
    fn pump(&mut self, t: u64) {
        let ns_per_dgram = u64::from(Self::FC) * 1_000_000_000 / u64::from(Self::FS);
        while self.t_send <= t {
            let header = Header {
                flags: 0,
                client_id: 0,
                channels: 2,
                session_id: self.session,
                seq: self.seq,
                frame_index: self.fi,
                frame_count: Self::FC,
                stream_epoch: 0,
            };
            let mut samples = Vec::with_capacity(usize::from(Self::FC) * 2);
            for k in 0..u32::from(Self::FC) {
                let c = f64::from(self.fi.wrapping_add(k));
                let x = (std::f64::consts::TAU * self.freq * c / f64::from(Self::FS)).sin() as f32
                    * self.amp;
                samples.extend_from_slice(&[x, x]);
            }
            let mut buf = vec![0u8; 1500];
            let n = encode(&header, &samples, &mut buf).expect("encode");
            let (h, p) = decode(&buf[..n]).expect("decode");
            let snap = self.shared.snapshot();
            let mut hook = self.arrival.hook(self.shared.clock());
            self.ing.on_datagram(
                self.shared.stream(),
                &snap,
                self.peer,
                &h,
                p,
                self.t_send,
                &mut hook,
            );
            self.seq = self.seq.wrapping_add(1);
            self.fi = self.fi.wrapping_add(u32::from(Self::FC));
            self.t_send += ns_per_dgram;
        }
        let snap = self.shared.snapshot();
        self.ing.poll(self.shared.stream(), &snap, t);
    }
}

/// Runs the virtual clock to `until` in 1 ms steps: datagrams first, then
/// the device callbacks due, which run inside `assert_no_alloc` (the
/// callback body, `Mixer::process` included, and the tap).
fn run(clock: &VirtualClock, sender: &mut Sender, control: &mut ControlSlots, until: u64) {
    let mut t = clock.now_ns();
    while t < until {
        t = (t + MS).min(until);
        sender.pump(t);
        assert_no_alloc(|| clock.run_until(t));
        let _ = control.poll_releases(u32::try_from(t / MS).unwrap());
    }
}

/// Frequency of `x` at `fs` from its upward zero crossings.
fn pitch_hz(x: &[f32], fs: u32) -> f64 {
    let ups: Vec<usize> = (1..x.len())
        .filter(|&k| x[k - 1] < 0.0 && x[k] >= 0.0)
        .collect();
    assert!(ups.len() > 10, "a tone plays: {} crossings", ups.len());
    let periods = (ups.len() - 1) as f64;
    periods * f64::from(fs) / (ups[ups.len() - 1] - ups[0]) as f64
}

// ---------------------------------------------------------------- tests

#[test]
fn virtual_callback_sets_ftz_daz_and_does_not_allocate() {
    std::thread::spawn(|| {
        assert!(!denormals::is_enabled(), "fresh thread: FTZ/DAZ off");
        let (mut host, mut control, net) = host();
        let clock = VirtualClock::new();
        let pacing = Pacing::Virtual(clock.clone());
        let log = tap_log(48_000 * 2);
        host.open(mock(48_000, 480, &pacing, &log)).unwrap();
        assert!(control.device_open(), "device_open before the first block");
        assert!(!denormals::is_enabled(), "open does not set FTZ/DAZ");
        let mut s = Sender::admit(&mut control, net, 1000.0, 0);
        run(&clock, &mut s, &mut control, 1000 * MS);
        assert!(log.blocks.load(Ordering::Relaxed) >= 99);
        if cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
            assert_eq!(log.not_flushed.load(Ordering::Relaxed), 0);
        }
        let left = log.left.lock().unwrap().clone();
        let hz = pitch_hz(&left[left.len() - 24_000..], 48_000);
        assert!((hz - 1000.0).abs() < 1.0, "the session plays: {hz} Hz");
        host.device_lost().unwrap();
        let mixer = host.shutdown();
        assert!(!mixer.device_open());
        assert_eq!(mixer.renderer(0).unwrap().telemetry().render_faults, 0);
    })
    .join()
    .unwrap();
}

#[test]
fn wall_clock_callback_sets_ftz_daz_on_the_driver_thread() {
    let (mut host, control, _net) = host();
    let log = tap_log(0);
    host.open(mock(48_000, 480, &Pacing::WallClock, &log))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while log.blocks.load(Ordering::Relaxed) < 10 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    host.device_lost().unwrap();
    assert!(log.blocks.load(Ordering::Relaxed) >= 10, "callbacks ran");
    if cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
        assert_eq!(log.not_flushed.load(Ordering::Relaxed), 0);
    }
    assert!(!control.device_open());
    assert!(host.mixer().is_some(), "the Mixer came home");
    drop(host.shutdown());
}

#[test]
fn open_rejects_unsupported_rates_and_periods_over_40_ms() {
    assert_eq!(max_period_frames(48_000), 1920);
    assert_eq!(max_period_frames(44_100), 1764);
    let (mut host, control, _net) = host();
    let cases: [(u32, u16, u32); 5] = [
        (32_000, 2, 320),
        (48_000, 2, 1921),
        (44_100, 2, 1765),
        (192_000, 2, 7681),
        (48_000, 0, 480),
    ];
    for (fs, ch, period) in cases {
        let (s, started) = stub(fs, ch, period);
        match host.open(s).unwrap_err() {
            OpenError::UnsupportedRate(r) => assert_eq!(r, fs),
            OpenError::PeriodTooLong {
                period_frames,
                max_frames,
            } => {
                assert_eq!(period_frames, period);
                assert_eq!(max_frames, max_period_frames(fs));
            }
            OpenError::NoChannels => assert_eq!(ch, 0),
            other => panic!("{other}"),
        }
        assert!(!started.load(Ordering::Relaxed), "{fs}/{ch}/{period}");
        assert!(!host.is_open());
        let mixer = host.mixer().expect("the Mixer is kept");
        assert!(!mixer.device_open());
        assert!(mixer.kernels().is_none());
        assert!(!control.device_open());
    }
    assert_eq!(host.kernel_builds(), 0);
    // The boundary is accepted, on the stub and on the mock.
    let (s, started) = stub(44_100, 2, 1764);
    host.open(s).unwrap();
    assert!(started.load(Ordering::Relaxed));
    host.device_lost().unwrap();
    let clock = VirtualClock::new();
    let log = tap_log(0);
    host.open(mock(48_000, 1920, &Pacing::Virtual(clock.clone()), &log))
        .unwrap();
    assert!(host.is_open());
    assert!(control.device_open());
    clock.run_for(100 * MS);
    assert!(log.blocks.load(Ordering::Relaxed) >= 2);
    assert!(matches!(
        host.open(stub(48_000, 2, 480).0),
        Err(OpenError::AlreadyOpen)
    ));
    assert!(host.is_open(), "still open after AlreadyOpen");
    drop(host.shutdown());
}

#[test]
fn a_failed_start_returns_the_mixer_with_no_device() {
    let (mut host, control, _net) = host();
    let (mut s, started) = stub(48_000, 2, 480);
    s.fail_start = true;
    assert!(matches!(host.open(s), Err(OpenError::Start(_))));
    assert!(!started.load(Ordering::Relaxed));
    assert!(!host.is_open());
    let mixer = host.mixer().expect("the Mixer came home");
    assert!(!mixer.device_open());
    assert!(!control.device_open());
    assert!(host.service());
}

#[test]
fn loss_service_and_reopen_at_44k1_keeps_the_pitch() {
    let (mut host, mut control, net) = host();
    let clock = VirtualClock::new();
    let pacing = Pacing::Virtual(clock.clone());

    // Stream A, 48 kHz.
    let log_a = tap_log(48_000 * 2);
    host.open(mock(48_000, 480, &pacing, &log_a)).unwrap();
    assert_eq!(host.kernel_builds(), 1);
    let mut s = Sender::admit(&mut control, net, 1000.0, 0);
    run(&clock, &mut s, &mut control, 1000 * MS);
    let a = log_a.left.lock().unwrap().clone();
    assert!(a.len() >= 47_000);
    let hz = pitch_hz(&a[a.len() - 24_000..], 48_000);
    assert!((hz - 1000.0).abs() < 1.0, "stream A pitch {hz} Hz");

    // Loss: the stream stops and the Mixer comes back over the channel.
    host.device_lost().unwrap();
    assert!(!host.is_open());
    assert!(!control.device_open());
    let blocks_a = log_a.blocks.load(Ordering::Relaxed);
    {
        let mixer = host.mixer().expect("the Mixer came home");
        assert!(!mixer.device_open());
        assert_eq!(mixer.kernels().unwrap().fs_out(), 48_000);
    }

    // The owner's 10 ms service tick, run here by hand.
    for _ in 0..5 {
        let t = clock.now_ns() + 10 * MS;
        s.pump(t);
        clock.run_until(t);
        assert!(assert_no_alloc(|| host.service()));
        let _ = control.poll_releases(u32::try_from(t / MS).unwrap());
        let ren = host.mixer().unwrap().renderer(0).unwrap();
        assert_eq!(ren.plc().state(), StreamState::Priming, "kept priming");
    }
    assert_eq!(log_a.blocks.load(Ordering::Relaxed), blocks_a, "A stopped");

    // Stream B, 44.1 kHz.
    let log_b = tap_log(44_100 * 2);
    host.open(mock(44_100, 441, &pacing, &log_b)).unwrap();
    assert_eq!(host.kernel_builds(), 2, "a new rate builds a set");
    assert!(control.device_open());
    let end = clock.now_ns() + 1500 * MS;
    run(&clock, &mut s, &mut control, end);
    let b = log_b.left.lock().unwrap().clone();
    assert!(b.len() >= 66_000, "{}", b.len());
    let hz = pitch_hz(&b[b.len() - 44_100..], 44_100);
    assert!((hz - 1000.0).abs() < 1.0, "stream B pitch {hz} Hz");
    let peak = b[b.len() - 44_100..]
        .iter()
        .fold(0.0f32, |m, x| m.max(x.abs()));
    assert!((peak - 0.25).abs() < 0.02, "level {peak}");

    let mixer = host.shutdown();
    assert_eq!(mixer.fs_out(), 44_100);
    assert_eq!(mixer.kernels().unwrap().fs_out(), 44_100);
    assert_eq!(mixer.renderer(0).unwrap().telemetry().render_faults, 0);
}

#[test]
fn reopen_at_the_same_rate_reuses_the_kernel_set() {
    let (mut host, control, _net) = host();
    let clock = VirtualClock::new();
    let pacing = Pacing::Virtual(clock.clone());
    let log = tap_log(0);
    let expect = |host: &mut RenderHost, fs: u32, block: u32, builds: u64| {
        host.open(mock(fs, block, &pacing, &log)).unwrap();
        assert_eq!(host.kernel_builds(), builds, "open at {fs}");
        clock.run_for(50 * MS);
        host.device_lost().unwrap();
        assert!(host.service());
        let k = host.mixer().unwrap().kernels().unwrap();
        assert_eq!(k.fs_out(), fs);
        assert!(k.get(48_000).is_some(), "a full set, not an empty one");
    };
    expect(&mut host, 48_000, 480, 1);
    expect(&mut host, 48_000, 480, 1);
    expect(&mut host, 44_100, 441, 2);
    expect(&mut host, 44_100, 441, 2);
    expect(&mut host, 48_000, 480, 3);
    assert!(!control.device_open());
}

#[test]
fn shutdown_returns_the_mixer_with_no_device() {
    let (host, control, _net) = host();
    let mixer = host.shutdown();
    assert!(!mixer.device_open());
    assert!(mixer.kernels().is_none());
    assert!(!control.device_open());
}

#[test]
fn shutdown_returns_the_mixer_while_open() {
    let (mut host, control, _net) = host();
    let clock = VirtualClock::new();
    let log = tap_log(0);
    host.open(mock(48_000, 480, &Pacing::Virtual(clock.clone()), &log))
        .unwrap();
    clock.run_for(50 * MS);
    let blocks = log.blocks.load(Ordering::Relaxed);
    assert!(blocks >= 5);
    assert!(!host.service(), "no service pass while open");
    let mixer = host.shutdown();
    assert!(!mixer.device_open(), "shutdown runs on_device_lost");
    assert!(!control.device_open());
    assert_eq!(mixer.fs_out(), 48_000);
    clock.run_for(50 * MS);
    assert_eq!(log.blocks.load(Ordering::Relaxed), blocks, "stopped");
}

#[test]
fn dropping_an_open_host_stops_the_stream() {
    let (mut host, _control, _net) = host();
    let clock = VirtualClock::new();
    let log = tap_log(0);
    host.open(mock(48_000, 480, &Pacing::Virtual(clock.clone()), &log))
        .unwrap();
    clock.run_for(20 * MS);
    let blocks = log.blocks.load(Ordering::Relaxed);
    drop(host);
    clock.run_for(50 * MS);
    assert_eq!(log.blocks.load(Ordering::Relaxed), blocks);
}

/// `KernelSet::new` build time per output rate (5380bb reports it; over
/// 50 ms is flagged). Run with
/// `cargo test --release -p lanmixer --test render_host -- --ignored --nocapture`.
#[test]
#[ignore = "timing report"]
fn kernel_set_build_time() {
    for fs in KERNEL_RATES {
        drop(KernelSet::new(fs)); // warm-up
        let n = 5;
        let t0 = Instant::now();
        for _ in 0..n {
            black_box(KernelSet::new(black_box(fs)));
        }
        let ms = t0.elapsed().as_secs_f64() * 1e3 / f64::from(n);
        let flag = if ms > 50.0 { "  OVER 50 ms" } else { "" };
        println!("KernelSet::new({fs}): {ms:.2} ms{flag}");
    }
}
