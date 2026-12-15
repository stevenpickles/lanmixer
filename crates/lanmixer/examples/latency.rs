//! Latency measurement tool (story `1a0079`, SPEC §1.2 goal 2, §7 M2).
//!
//! Measures `L_mix`, "mix point to mix point": the time from a pulse's
//! appearance in the engine mix of the endpoint a lanmixer client captures
//! to its appearance in the engine mix of the server's output endpoint,
//! each read at a WASAPI loopback tap. No cable, line-in or microphone.
//!
//! Build with `cargo build --release -p lanmixer --example latency`. It is
//! not part of `lanmixer.exe` and is not packaged.
//!
//! ```text
//! latency local  --probe-device <name> --listen-device <name> [common]
//! latency listen --device <name> --bind <ipv4:port> --peer <ipv4> [common]
//! latency probe  --device <name> --bind <ipv4> --connect <ipv4:port> [common]
//! common: --duration <s, default 30> --level-dbfs <default -20> --seed <n> --csv <path>
//! ```
//!
//! * `probe` plays a pulse train into its endpoint and detects each pulse
//!   in its own loopback of that endpoint; pulse times come from that
//!   detection, never from the write call.
//! * `listen` detects the same pulses in a loopback of the server's output
//!   endpoint and answers the probe's time requests over UDP.
//! * `local` runs both in one process on one clock, with no socket.
//!
//! The arithmetic (pulse, detector, time lines, clock offset, matching,
//! statistics, validity, datagrams) is `lanmixer_testkit::latency`.
//!
//! Exit code: 0 for a valid run, 1 for an invalid run (or a device or
//! socket error), 2 for a usage error or an unsupported platform. Outside
//! Windows every mode prints `not supported on this platform`.
//!
//! The tool never changes a volume, a mute, the default device or a device
//! format. The pulses are audible on the endpoints unless the user muted
//! them.
//!
//! # Real-time rules
//!
//! The playback callback reads a pulse table and a schedule built before
//! `start`; a capture callback pushes its block (downmixed to mono) and
//! timestamp into `rtrb` rings allocated before `start`, and counts what
//! does not fit. Neither allocates, locks, blocks or logs; detection and
//! all arithmetic run on the main thread.
//!
//! # Network surface
//!
//! The UDP socket exists only while `listen` or `probe` runs. `listen`
//! binds exactly `--bind` (a unicast or loopback IPv4 address, never
//! `0.0.0.0`) and answers only datagrams whose source IP is `--peer`;
//! anything else is dropped without a reply and counted. `probe` binds
//! `--bind` with an ephemeral port and connects to `--connect`. Two
//! fixed-size datagrams (64 and 224 bytes), at most one reply per request;
//! the layout is in `lanmixer_testkit::latency`.

#![forbid(unsafe_code)]
#![warn(clippy::unwrap_used)]

use std::ffi::OsString;
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};

/// Measures the latency lanmixer adds between a client's captured endpoint
/// and the server's output endpoint, from loopback taps on both.
#[derive(Debug, Parser)]
#[command(name = "latency")]
struct Cli {
    #[command(subcommand)]
    mode: Mode,
    #[command(flatten)]
    common: Common,
}

/// Flags of every mode.
#[derive(Debug, Clone, Args)]
struct Common {
    /// Run length after the quiet check, seconds (10 to 600). Long runs
    /// need a steady clock: the run is invalid when the time line bows by
    /// 0.1 ms, which a rate drifting by about 1.4 ppm (rising) to 2.1 ppm
    /// (falling) over 600 s (about 28 to 42 ppm over 30 s) does.
    #[arg(long, global = true, default_value_t = 30.0)]
    duration: f64,
    /// Pulse peak level, dBFS (-60 to -6).
    #[arg(
        long = "level-dbfs",
        global = true,
        default_value_t = -20.0,
        allow_negative_numbers = true
    )]
    level_dbfs: f64,
    /// Seed of the pulse spacing.
    #[arg(long, global = true, default_value_t = 1)]
    seed: u64,
    /// Write one line per matched pulse to this CSV file.
    #[arg(long, global = true)]
    csv: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
enum Mode {
    /// Both sides in one process on one clock, no socket (Computer A alone,
    /// the null check).
    Local {
        /// Render endpoint to play the pulses into and tap (the client's
        /// capture device).
        #[arg(long)]
        probe_device: String,
        /// Render endpoint to tap after lanmixer (the server's output
        /// device).
        #[arg(long)]
        listen_device: String,
    },
    /// The server side: tap the output endpoint, answer the probe.
    Listen {
        /// Render endpoint to tap (the server's output device).
        #[arg(long)]
        device: String,
        /// Address and port to bind exactly (unicast or loopback IPv4).
        #[arg(long)]
        bind: SocketAddrV4,
        /// The only source IP answered (the probe machine).
        #[arg(long)]
        peer: Ipv4Addr,
    },
    /// The client side: play and tap the pulses, ask the listen side.
    Probe {
        /// Render endpoint to play the pulses into and tap.
        #[arg(long)]
        device: String,
        /// Local IPv4 address to bind (ephemeral port).
        #[arg(long)]
        bind: Ipv4Addr,
        /// The listen side's address and port.
        #[arg(long)]
        connect: SocketAddrV4,
    },
}

fn main() -> ExitCode {
    let mut out = std::io::stdout();
    let mut err = std::io::stderr();
    ExitCode::from(run(std::env::args_os(), &mut out, &mut err))
}

/// Parses `args`, checks them and runs the mode. Returns the exit code.
fn run<I, T>(args: I, out: &mut dyn Write, err: &mut dyn Write) -> u8
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(e) => {
            let text = e.render().to_string();
            let code = u8::try_from(e.exit_code()).unwrap_or(2);
            let _ = if e.use_stderr() {
                write!(err, "{text}")
            } else {
                write!(out, "{text}")
            };
            return code;
        }
    };
    if let Err(msg) = validate(&cli) {
        let _ = writeln!(err, "error: {msg}");
        return 2;
    }
    platform::run(&cli, out, err)
}

/// Longest `--duration`, seconds. It bounds the time lines (about 86,000
/// points at 336 frames), which `listen` refits every 250 ms.
const MAX_DURATION_S: f64 = 600.0;

/// A unicast or loopback IPv4 address.
fn unicast(ip: Ipv4Addr) -> bool {
    !(ip.is_unspecified() || ip.is_multicast() || ip.is_broadcast())
}

/// The usage checks clap does not make.
fn validate(cli: &Cli) -> Result<(), String> {
    let c = &cli.common;
    if !(c.duration.is_finite() && (10.0..=MAX_DURATION_S).contains(&c.duration)) {
        return Err(format!(
            "--duration must be 10 to 600 s, not {}",
            c.duration
        ));
    }
    if !(c.level_dbfs.is_finite() && (-60.0..=-6.0).contains(&c.level_dbfs)) {
        return Err(format!(
            "--level-dbfs must be -60 to -6, not {}",
            c.level_dbfs
        ));
    }
    match &cli.mode {
        Mode::Local { .. } => {}
        Mode::Listen { bind, peer, .. } => {
            if !unicast(*bind.ip()) || bind.port() == 0 {
                return Err(format!(
                    "--bind must be a unicast or loopback IPv4 address with a port, not {bind}"
                ));
            }
            if !unicast(*peer) {
                return Err(format!(
                    "--peer must be a unicast or loopback IPv4 address, not {peer}"
                ));
            }
        }
        Mode::Probe { bind, connect, .. } => {
            if !unicast(*bind) {
                return Err(format!(
                    "--bind must be a unicast or loopback IPv4 address, not {bind}"
                ));
            }
            if !unicast(*connect.ip()) || connect.port() == 0 {
                return Err(format!(
                    "--connect must be a unicast or loopback IPv4 address with a port, not \
                     {connect}"
                ));
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Audio-thread callbacks (portable, so they are tested on every OS)
// ---------------------------------------------------------------------------

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
mod rt {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    use lanmixer_audio::BlockInfo;
    use rtrb::{Consumer, Producer, RingBuffer};

    /// One delivered capture block.
    #[derive(Debug, Clone, Copy, Default)]
    pub struct BlockMeta {
        /// Frames in the block.
        pub frames: u32,
        /// The block's wake time, ns.
        pub ts_ns: u64,
    }

    /// The consumer side of a capture tap's rings.
    pub struct TapRings {
        /// Mono samples, in order.
        pub samples: Consumer<f32>,
        /// One entry per block, pushed after its samples.
        pub blocks: Consumer<BlockMeta>,
        /// Blocks dropped because a ring was full.
        pub overflow: Arc<AtomicU64>,
    }

    /// Ring capacity, seconds of mono samples.
    const RING_S: u32 = 2;
    /// Ring capacity, blocks.
    const RING_BLOCKS: usize = 4096;

    /// The capture callback and its rings, allocated here (before
    /// `start`).
    pub fn capture_pair(
        rate: u32,
        channels: u16,
    ) -> (impl FnMut(&[f32], &BlockInfo) + Send + 'static, TapRings) {
        let (samples_tx, samples) = RingBuffer::new((rate * RING_S) as usize);
        let (blocks_tx, blocks) = RingBuffer::new(RING_BLOCKS);
        let overflow = Arc::new(AtomicU64::new(0));
        let cb = capture_callback(
            samples_tx,
            blocks_tx,
            Arc::clone(&overflow),
            usize::from(channels.max(1)),
        );
        (
            cb,
            TapRings {
                samples,
                blocks,
                overflow,
            },
        )
    }

    /// Pushes each block's mono downmix and its timestamp; a block that
    /// does not fit is dropped and counted. No allocation, lock, block or
    /// log.
    fn capture_callback(
        mut samples: Producer<f32>,
        mut blocks: Producer<BlockMeta>,
        overflow: Arc<AtomicU64>,
        channels: usize,
    ) -> impl FnMut(&[f32], &BlockInfo) + Send + 'static {
        let scale = 1.0 / channels as f32;
        move |data: &[f32], info: &BlockInfo| {
            let frames = data.len() / channels;
            if frames == 0 {
                return;
            }
            if samples.slots() < frames || blocks.slots() == 0 {
                overflow.fetch_add(1, Ordering::Relaxed);
                return;
            }
            if let Ok(chunk) = samples.write_chunk_uninit(frames) {
                chunk.fill_from_iter(
                    data.chunks_exact(channels)
                        .map(|f| f.iter().sum::<f32>() * scale),
                );
            }
            let _ = blocks.push(BlockMeta {
                frames: u32::try_from(frames).unwrap_or(u32::MAX),
                ts_ns: info.timestamp_ns,
            });
        }
    }

    /// Plays the pulse table at each scheduled start (frames after the
    /// pulses are armed), silence elsewhere.
    pub struct PulsePlayer {
        table: Vec<f32>,
        schedule: Vec<u64>,
        channels: usize,
        go: Arc<AtomicBool>,
        played: Arc<AtomicU64>,
        frame: u64,
        go_at: Option<u64>,
        next: usize,
    }

    impl PulsePlayer {
        /// A player; `schedule` holds pulse start frames, increasing and
        /// at least a table length apart.
        pub fn new(
            table: Vec<f32>,
            schedule: Vec<u64>,
            channels: u16,
            go: Arc<AtomicBool>,
            played: Arc<AtomicU64>,
        ) -> Self {
            Self {
                table,
                schedule,
                channels: usize::from(channels.max(1)),
                go,
                played,
                frame: 0,
                go_at: None,
                next: 0,
            }
        }

        fn sample(&mut self, rel: u64) -> f32 {
            while let Some(&start) = self.schedule.get(self.next) {
                let end = start + self.table.len() as u64;
                if rel >= end {
                    self.next += 1;
                    self.played.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                if rel >= start {
                    return usize::try_from(rel - start)
                        .ok()
                        .and_then(|i| self.table.get(i))
                        .copied()
                        .unwrap_or(0.0);
                }
                return 0.0;
            }
            0.0
        }

        /// The playback callback body: overwrites every sample of `out`.
        /// No allocation, lock, block or log.
        pub fn render(&mut self, out: &mut [f32]) {
            if self.go_at.is_none() && self.go.load(Ordering::Acquire) {
                self.go_at = Some(self.frame);
            }
            let mut frames = out.chunks_exact_mut(self.channels);
            for f in &mut frames {
                let v = match self.go_at {
                    Some(g) => self.sample(self.frame - g),
                    None => 0.0,
                };
                f.fill(v);
                self.frame += 1;
            }
            frames.into_remainder().fill(0.0);
        }
    }
}

// ---------------------------------------------------------------------------
// Sockets (portable, so the accept rule is tested on every OS)
// ---------------------------------------------------------------------------

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
mod net {
    use std::io;
    use std::net::{IpAddr, Ipv4Addr, SocketAddrV4, UdpSocket};
    use std::time::{Duration, Instant};

    use lanmixer_audio::monotonic_ns;
    use lanmixer_testkit::latency::{FLAG_END, OffsetSample, Reply, Request};

    /// What one [`ListenNet::serve_once`] did.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Served {
        /// Nothing arrived.
        Idle,
        /// A datagram from another source IP: dropped, counted.
        Foreign,
        /// A datagram from the peer that is not a request: dropped,
        /// counted.
        Invalid,
        /// A request answered; `end` if the probe said the run is over.
        Replied {
            /// The run is over.
            end: bool,
        },
    }

    /// Receive buffer, bytes: larger than any UDP payload, so a datagram
    /// of any size is received whole and then dropped by length (a smaller
    /// buffer fails the receive on Windows with WSAEMSGSIZE).
    const RECV_BUF: usize = 65_536;
    /// How long one time exchange waits for its reply.
    const EXCHANGE_WAIT: Duration = Duration::from_millis(40);

    /// The probe waits this long for the listen side to be ready, and the
    /// listen side ends after this long without a request once the first
    /// request has come.
    pub const PEER_TIMEOUT: Duration = Duration::from_secs(10);
    /// The listen side waits this long for the first request after its
    /// quiet check, then ends.
    const FIRST_REQUEST_WAIT: Duration = Duration::from_secs(120);

    /// True when the listen side gives up: `since_start` is the time since
    /// its quiet check ended, `since_last_request` the time since the last
    /// request (`None` before the first). Before the first request it
    /// waits `FIRST_REQUEST_WAIT`, afterwards `PEER_TIMEOUT`.
    pub fn listen_idle(since_start: Duration, since_last_request: Option<Duration>) -> bool {
        match since_last_request {
            Some(t) => t >= PEER_TIMEOUT,
            None => since_start >= FIRST_REQUEST_WAIT,
        }
    }

    /// WSAEMSGSIZE: a datagram larger than the buffer (Windows). Only
    /// possible if `RECV_BUF` were smaller than a datagram; such a datagram
    /// is dropped, never an error.
    fn oversize(e: &io::Error) -> bool {
        cfg!(target_os = "windows") && e.raw_os_error() == Some(10040)
    }

    fn quiet_error(e: &io::Error) -> bool {
        // A Windows UDP socket reports an ICMP port unreachable for an
        // earlier send as ConnectionReset on the next receive.
        matches!(
            e.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::ConnectionReset
        )
    }

    /// The listen side's socket.
    pub struct ListenNet {
        socket: UdpSocket,
        peer: Ipv4Addr,
        /// Datagrams from another source IP.
        pub foreign: u64,
        /// Datagrams from the peer that were not a request (any length,
        /// magic, version or kind other than a request's).
        pub invalid: u64,
        buf: Box<[u8]>,
    }

    impl ListenNet {
        /// Binds exactly `addr`; answers only `peer`.
        pub fn bind(addr: SocketAddrV4, peer: Ipv4Addr) -> io::Result<Self> {
            let socket = UdpSocket::bind(addr)?;
            socket.set_read_timeout(Some(Duration::from_millis(100)))?;
            Ok(Self {
                socket,
                peer,
                foreign: 0,
                invalid: 0,
                buf: vec![0u8; RECV_BUF].into_boxed_slice(),
            })
        }

        /// The bound address.
        #[cfg(test)]
        pub fn local_addr(&self) -> io::Result<std::net::SocketAddr> {
            self.socket.local_addr()
        }

        /// Waits up to 100 ms for one datagram and answers it if it is a
        /// request from the peer; `fill` completes the reply. `t2` is read
        /// right after the receive and `t3` right before the send.
        pub fn serve_once(&mut self, fill: impl FnOnce(&mut Reply)) -> io::Result<Served> {
            let (n, src) = match self.socket.recv_from(&mut self.buf) {
                Ok(v) => v,
                Err(e) if quiet_error(&e) => return Ok(Served::Idle),
                Err(e) if oversize(&e) => return Ok(Served::Invalid),
                Err(e) => return Err(e),
            };
            let t2 = monotonic_ns();
            if src.ip() != IpAddr::V4(self.peer) {
                self.foreign += 1;
                return Ok(Served::Foreign);
            }
            let Ok(req) = Request::decode(self.buf.get(..n).unwrap_or(&[])) else {
                self.invalid += 1;
                return Ok(Served::Invalid);
            };
            let mut reply = Reply {
                seq: req.seq,
                t1: req.t1,
                t2,
                ..Reply::default()
            };
            fill(&mut reply);
            reply.t3 = monotonic_ns();
            self.socket.send_to(&reply.encode(), src)?;
            Ok(Served::Replied {
                end: req.flags & FLAG_END != 0,
            })
        }
    }

    /// The probe side's socket, connected to the listen side.
    pub struct ProbeNet {
        socket: UdpSocket,
        seq: u32,
        buf: Box<[u8]>,
    }

    impl ProbeNet {
        /// Binds `ip` with an ephemeral port and connects to `listen`.
        pub fn bind(ip: Ipv4Addr, listen: SocketAddrV4) -> io::Result<Self> {
            let socket = UdpSocket::bind(SocketAddrV4::new(ip, 0))?;
            socket.connect(listen)?;
            socket.set_read_timeout(Some(EXCHANGE_WAIT))?;
            Ok(Self {
                socket,
                seq: 0,
                buf: vec![0u8; RECV_BUF].into_boxed_slice(),
            })
        }

        /// One time exchange: `None` if no matching reply came within
        /// 40 ms of the request, however many other datagrams arrived.
        pub fn exchange(&mut self, end: bool) -> io::Result<Option<(OffsetSample, Reply)>> {
            self.seq = self.seq.wrapping_add(1);
            let t1 = monotonic_ns();
            let req = Request {
                flags: if end { FLAG_END } else { 0 },
                seq: self.seq,
                t1,
            };
            if let Err(e) = self.socket.send(&req.encode()) {
                return if quiet_error(&e) { Ok(None) } else { Err(e) };
            }
            let deadline = Instant::now() + EXCHANGE_WAIT;
            loop {
                let Some(left) = deadline
                    .checked_duration_since(Instant::now())
                    .filter(|d| !d.is_zero())
                else {
                    return Ok(None);
                };
                self.socket.set_read_timeout(Some(left))?;
                let n = match self.socket.recv(&mut self.buf) {
                    Ok(n) => n,
                    Err(e) if quiet_error(&e) => return Ok(None),
                    Err(e) if oversize(&e) => continue,
                    Err(e) => return Err(e),
                };
                let t4 = monotonic_ns();
                if let Ok(reply) = Reply::decode(self.buf.get(..n).unwrap_or(&[]))
                    && reply.seq == self.seq
                    && reply.t1 == t1
                {
                    let s = OffsetSample {
                        t1,
                        t2: reply.t2,
                        t3: reply.t3,
                        t4,
                    };
                    return Ok(Some((s, reply)));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Platforms
// ---------------------------------------------------------------------------

#[cfg(not(target_os = "windows"))]
mod platform {
    use std::io::Write;

    use super::Cli;

    /// Every mode needs WASAPI loopback.
    pub fn run(_cli: &Cli, _out: &mut dyn Write, err: &mut dyn Write) -> u8 {
        let _ = writeln!(err, "not supported on this platform");
        2
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use std::collections::BTreeMap;
    use std::fs::File;
    use std::io::{BufWriter, Write};
    use std::net::{Ipv4Addr, SocketAddrV4};
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, PoisonError};
    use std::thread;
    use std::time::{Duration, Instant};

    use lanmixer_audio::win_capture::WasapiCapture;
    use lanmixer_audio::win_playback::WasapiPlayback;
    use lanmixer_audio::{AudioCapture, AudioPlayback, monotonic_ns};
    use lanmixer_testkit::latency::{
        ClockInput, DETECT_FRACTION, Detection, Detector, Invalid, MAX_REPLY_DETECTIONS,
        OFFSET_WINDOW_NS, OffsetSample, QUIET_FRACTION, Reply, Report, RunInput,
        STATUS_DISCONTINUITY, STATUS_FAULT, STATUS_OVERFLOW, STATUS_QUIET_DONE,
        STATUS_QUIET_FAILED, Side, TapInput, Timeline, TimelineFit, WireDetection, analyze,
        db_to_amplitude, fit_offset, pulse_half_frames, pulse_schedule, pulse_table,
    };

    use super::net::{ListenNet, PEER_TIMEOUT, ProbeNet, Served, listen_idle};
    use super::rt::{PulsePlayer, TapRings, capture_pair};
    use super::{Cli, Common, Mode};

    /// Settling time after the streams start, before the quiet check.
    const WARMUP: Duration = Duration::from_millis(500);
    /// The quiet check.
    const QUIET: Duration = Duration::from_secs(1);
    /// How often the main thread drains the rings.
    const PUMP: Duration = Duration::from_millis(5);
    /// Time-request interval (20 per second).
    const REQUEST_EVERY: Duration = Duration::from_millis(50);
    /// The probe keeps asking this long after its run, so the listen side
    /// reports the last pulse.
    const TAIL: Duration = Duration::from_secs(1);
    /// The listen side refits its time line this often.
    const REFIT_EVERY: Duration = Duration::from_millis(250);

    pub fn run(cli: &Cli, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
        let c = &cli.common;
        let result = match &cli.mode {
            Mode::Local {
                probe_device,
                listen_device,
            } => local(probe_device, listen_device, c, out),
            Mode::Listen { device, bind, peer } => listen(device, *bind, *peer, c, out),
            Mode::Probe {
                device,
                bind,
                connect,
            } => probe(device, *bind, *connect, c, out),
        };
        match result {
            Ok(code) => code,
            Err(msg) => {
                let _ = writeln!(err, "error: {msg}");
                let _ = writeln!(out, "invalid: {msg}");
                1
            }
        }
    }

    /// One loopback tap and its detector.
    struct Tap {
        side: Side,
        capture: WasapiCapture,
        rings: TapRings,
        detector: Detector,
        timeline: Timeline,
        frames: u64,
        collecting: bool,
        accept_from: Option<u64>,
        detections: Vec<f64>,
        scratch: Vec<Detection>,
        disc_base: u64,
        rate: u32,
        block: u32,
        expected: f64,
        quiet_failed: bool,
    }

    impl Tap {
        /// Opens the loopback on `device` and starts it.
        fn open(
            device: &str,
            side: Side,
            expected: f64,
            out: &mut dyn Write,
        ) -> Result<Self, String> {
            let mut capture = WasapiCapture::open(device)
                .map_err(|e| format!("{side} tap on {device:?}: {e}"))?;
            let fmt = AudioCapture::format(&capture);
            let block = AudioCapture::period_frames(&capture);
            let i = capture.open_info();
            let _ = writeln!(
                out,
                "{side} tap: {:?}, {} Hz, {} ch, period {} frames, mix format {}",
                i.name, fmt.sample_rate, fmt.channels, block, i.mix_format
            );
            let (cb, rings) = capture_pair(fmt.sample_rate, fmt.channels);
            capture
                .start(Box::new(cb))
                .map_err(|e| format!("{side} tap on {device:?}: {e}"))?;
            Ok(Self {
                side,
                capture,
                rings,
                detector: Detector::new(fmt.sample_rate, DETECT_FRACTION * expected),
                timeline: Timeline::new(),
                frames: 0,
                collecting: false,
                accept_from: None,
                detections: Vec::new(),
                scratch: Vec::new(),
                disc_base: 0,
                rate: fmt.sample_rate,
                block,
                expected,
                quiet_failed: false,
            })
        }

        /// Drains the rings into the detector and the time line.
        fn pump(&mut self) {
            while let Ok(meta) = self.rings.blocks.pop() {
                let n = meta.frames as usize;
                if let Ok(chunk) = self.rings.samples.read_chunk(n) {
                    let (a, b) = chunk.as_slices();
                    self.detector.push(a, &mut self.scratch);
                    self.detector.push(b, &mut self.scratch);
                    chunk.commit_all();
                }
                self.frames += u64::from(meta.frames);
                if self.collecting {
                    self.timeline.push(self.frames, meta.ts_ns);
                }
                for d in self.scratch.drain(..) {
                    if let Some(from) = self.accept_from
                        && d.position >= from as f64
                    {
                        self.detections.push(d.position);
                    }
                }
            }
        }

        fn check(&self) -> Result<(), String> {
            if self.capture.is_faulted() {
                Err(format!("the {} capture failed", self.side))
            } else {
                Ok(())
            }
        }

        /// Starts the quiet check and the time line; discontinuities
        /// count from here, so the whole time line is covered.
        fn begin_quiet(&mut self) {
            self.collecting = true;
            self.detector.reset_max();
            self.disc_base = self.capture.discontinuities();
        }

        fn end_quiet(&mut self) -> bool {
            self.quiet_failed = self.detector.max_abs() > QUIET_FRACTION * self.expected;
            self.quiet_failed
        }

        fn arm(&mut self) {
            self.accept_from = Some(self.frames);
        }

        fn discontinuity(&self) -> bool {
            self.capture.discontinuities() > self.disc_base
        }

        fn finish(mut self) -> TapInput {
            let discontinuity = self.discontinuity();
            let _ = self.capture.stop();
            self.pump();
            TapInput {
                detections: self.detections,
                fit: self.timeline.fit(),
                nominal_rate: self.rate,
                block_frames: self.block,
                quiet_failed: self.quiet_failed,
                discontinuity,
                overflows: self.rings.overflow.load(Ordering::Relaxed),
            }
        }
    }

    /// The pulse playback.
    struct Player {
        playback: WasapiPlayback,
        go: Arc<AtomicBool>,
        played: Arc<AtomicU64>,
    }

    impl Player {
        fn open(device: &str, c: &Common, out: &mut dyn Write) -> Result<Self, String> {
            let mut playback =
                WasapiPlayback::open(device).map_err(|e| format!("playback on {device:?}: {e}"))?;
            let fmt = AudioPlayback::format(&playback);
            let i = playback.open_info();
            let _ = writeln!(
                out,
                "probe playback: {:?}, {} Hz, {} ch, period {} frames, {}",
                i.name, fmt.sample_rate, fmt.channels, i.period_frames, i.init
            );
            let table = pulse_table(fmt.sample_rate, db_to_amplitude(c.level_dbfs));
            let half = pulse_half_frames(fmt.sample_rate) as u64;
            let schedule: Vec<u64> = pulse_schedule(c.seed, fmt.sample_rate, c.duration)
                .into_iter()
                .map(|centre| centre.saturating_sub(half))
                .collect();
            let go = Arc::new(AtomicBool::new(false));
            let played = Arc::new(AtomicU64::new(0));
            let mut player = PulsePlayer::new(
                table,
                schedule,
                fmt.channels,
                Arc::clone(&go),
                Arc::clone(&played),
            );
            playback
                .start(Box::new(move |buf: &mut [f32], _| player.render(buf)))
                .map_err(|e| format!("playback on {device:?}: {e}"))?;
            Ok(Self {
                playback,
                go,
                played,
            })
        }

        fn check(&self) -> Result<(), String> {
            if self.playback.is_faulted() {
                Err("the probe playback failed".to_owned())
            } else {
                Ok(())
            }
        }

        /// Stops; returns the pulses played.
        fn stop(mut self) -> u64 {
            let _ = self.playback.stop();
            self.played.load(Ordering::Relaxed)
        }
    }

    /// Pumps `taps` for `d`, checking for device faults.
    fn pump_for(taps: &mut [&mut Tap], player: Option<&Player>, d: Duration) -> Result<(), String> {
        let end = Instant::now() + d;
        loop {
            for t in taps.iter_mut() {
                t.pump();
                t.check()?;
            }
            if let Some(p) = player {
                p.check()?;
            }
            if Instant::now() >= end {
                return Ok(());
            }
            thread::sleep(PUMP);
        }
    }

    fn finish(report: &Report, csv: Option<&Path>, out: &mut dyn Write) -> Result<u8, String> {
        report
            .write_summary(out)
            .map_err(|e| format!("writing the summary: {e}"))?;
        if let Some(path) = csv {
            let file = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let mut w = BufWriter::new(file);
            report
                .write_csv(&mut w)
                .and_then(|()| w.flush())
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(if report.is_valid() { 0 } else { 1 })
    }

    fn quiet_verdict(reasons: &[Invalid], out: &mut dyn Write) -> u8 {
        let text: Vec<String> = reasons.iter().map(ToString::to_string).collect();
        let _ = writeln!(out, "invalid: {}", text.join("; "));
        1
    }

    fn local(
        probe_dev: &str,
        listen_dev: &str,
        c: &Common,
        out: &mut dyn Write,
    ) -> Result<u8, String> {
        let amp = db_to_amplitude(c.level_dbfs);
        let player = Player::open(probe_dev, c, out)?;
        let mut ptap = Tap::open(probe_dev, Side::Probe, amp, out)?;
        let mut ltap = Tap::open(listen_dev, Side::Listen, amp, out)?;
        pump_for(&mut [&mut ptap, &mut ltap], Some(&player), WARMUP)?;
        ptap.begin_quiet();
        ltap.begin_quiet();
        pump_for(&mut [&mut ptap, &mut ltap], Some(&player), QUIET)?;
        let mut quiet = Vec::new();
        if ptap.end_quiet() {
            quiet.push(Invalid::QuietCheck(Side::Probe));
        }
        if ltap.end_quiet() {
            quiet.push(Invalid::QuietCheck(Side::Listen));
        }
        if !quiet.is_empty() {
            return Ok(quiet_verdict(&quiet, out));
        }
        ptap.arm();
        ltap.arm();
        player.go.store(true, Ordering::Release);
        pump_for(
            &mut [&mut ptap, &mut ltap],
            Some(&player),
            Duration::from_secs_f64(c.duration),
        )?;
        let sent = player.stop();
        let report = analyze(&RunInput {
            pulses_sent: sent,
            probe: ptap.finish(),
            listen: ltap.finish(),
            clock: ClockInput::Local,
            extra: Vec::new(),
        });
        finish(&report, c.csv.as_deref(), out)
    }

    /// What the probe's network thread has learnt.
    #[derive(Default)]
    struct ProbeShared {
        samples: Vec<OffsetSample>,
        last: Option<Reply>,
        detections: BTreeMap<u32, f64>,
        error: Option<String>,
    }

    fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn probe_net_thread(mut net: ProbeNet, shared: Arc<Mutex<ProbeShared>>, stop: Arc<AtomicBool>) {
        let record = |r: std::io::Result<Option<(OffsetSample, Reply)>>| match r {
            Ok(Some((s, reply))) => {
                let mut g = lock(&shared);
                g.samples.push(s);
                for d in reply.carried() {
                    g.detections.insert(d.index, d.position);
                }
                g.last = Some(reply);
            }
            Ok(None) => {}
            Err(e) => {
                lock(&shared).error.get_or_insert_with(|| e.to_string());
            }
        };
        let mut next = Instant::now();
        while !stop.load(Ordering::Acquire) {
            record(net.exchange(false));
            next += REQUEST_EVERY;
            if let Some(wait) = next.checked_duration_since(Instant::now()) {
                thread::sleep(wait);
            }
        }
        for _ in 0..3 {
            record(net.exchange(true));
        }
    }

    fn probe(
        device: &str,
        bind: Ipv4Addr,
        connect: SocketAddrV4,
        c: &Common,
        out: &mut dyn Write,
    ) -> Result<u8, String> {
        let amp = db_to_amplitude(c.level_dbfs);
        let net = ProbeNet::bind(bind, connect).map_err(|e| format!("socket {bind}: {e}"))?;
        let _ = monotonic_ns();
        let shared = Arc::new(Mutex::new(ProbeShared::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let net_thread = {
            let (shared, stop) = (Arc::clone(&shared), Arc::clone(&stop));
            thread::Builder::new()
                .name("latency-probe-net".to_owned())
                .spawn(move || probe_net_thread(net, shared, stop))
                .map_err(|e| format!("spawning the network thread: {e}"))?
        };
        let result = probe_run(device, c, amp, &shared, out);
        stop.store(true, Ordering::Release);
        let _ = net_thread.join();
        let (player, ptap) = match result? {
            ProbeRun::Done(done) => *done,
            ProbeRun::Verdict(code) => return Ok(code),
        };
        let sent = player.stop();
        let probe_tap = ptap.finish();
        let g = lock(&shared);
        let last = g.last.unwrap_or_default();
        let listen_tap = TapInput {
            detections: g.detections.values().copied().collect(),
            fit: last.fit(),
            nominal_rate: last.sample_rate,
            block_frames: last.block_frames,
            quiet_failed: last.status & STATUS_QUIET_FAILED != 0,
            discontinuity: last.status & STATUS_DISCONTINUITY != 0,
            overflows: u64::from(last.status & STATUS_OVERFLOW != 0),
        };
        let mut extra = Vec::new();
        if last.status & STATUS_FAULT != 0 {
            extra.push(Invalid::Other("the listen capture failed".to_owned()));
        }
        if let Some(e) = &g.error {
            extra.push(Invalid::Other(format!("socket error: {e}")));
        }
        let report = analyze(&RunInput {
            pulses_sent: sent,
            probe: probe_tap,
            listen: listen_tap,
            clock: ClockInput::Remote(fit_offset(&g.samples, OFFSET_WINDOW_NS)),
            extra,
        });
        drop(g);
        finish(&report, c.csv.as_deref(), out)
    }

    enum ProbeRun {
        Done(Box<(Player, Tap)>),
        Verdict(u8),
    }

    fn probe_run(
        device: &str,
        c: &Common,
        amp: f64,
        shared: &Mutex<ProbeShared>,
        out: &mut dyn Write,
    ) -> Result<ProbeRun, String> {
        let player = Player::open(device, c, out)?;
        let mut ptap = Tap::open(device, Side::Probe, amp, out)?;
        pump_for(&mut [&mut ptap], Some(&player), WARMUP)?;
        ptap.begin_quiet();
        pump_for(&mut [&mut ptap], Some(&player), QUIET)?;
        let probe_quiet_failed = ptap.end_quiet();
        // Wait for the listen side's quiet check.
        let deadline = Instant::now() + PEER_TIMEOUT;
        let status = loop {
            if let Some(r) = lock(shared).last
                && r.status & STATUS_QUIET_DONE != 0
            {
                break r.status;
            }
            if Instant::now() >= deadline {
                return Err(
                    "the listen side did not answer within 10 s (is it running, with --peer \
                     set to this machine and --bind matching --connect?)"
                        .to_owned(),
                );
            }
            pump_for(&mut [&mut ptap], Some(&player), Duration::from_millis(50))?;
        };
        let mut quiet = Vec::new();
        if probe_quiet_failed {
            quiet.push(Invalid::QuietCheck(Side::Probe));
        }
        if status & STATUS_QUIET_FAILED != 0 {
            quiet.push(Invalid::QuietCheck(Side::Listen));
        }
        if !quiet.is_empty() {
            return Ok(ProbeRun::Verdict(quiet_verdict(&quiet, out)));
        }
        ptap.arm();
        player.go.store(true, Ordering::Release);
        pump_for(
            &mut [&mut ptap],
            Some(&player),
            Duration::from_secs_f64(c.duration) + TAIL,
        )?;
        Ok(ProbeRun::Done(Box::new((player, ptap))))
    }

    /// What the listen side publishes to its network thread.
    #[derive(Default)]
    struct ListenShared {
        status: u32,
        fit: Option<TimelineFit>,
        recent: Vec<WireDetection>,
        total: u32,
        block: u32,
        rate: u32,
    }

    impl ListenShared {
        fn fill(&self, r: &mut Reply) {
            r.status = self.status;
            r.detections_total = self.total;
            r.block_frames = self.block;
            r.sample_rate = self.rate;
            if let Some(f) = self.fit {
                r.slope_ns_per_frame = f.slope_ns_per_frame;
                r.frame0_ns = f.frame0_ns;
                r.envelope_ns = f.envelope_ns;
                r.resid_p99_ns = f.resid_p99_ns;
                r.resid_max_ns = f.resid_max_ns;
            }
            let n = self.recent.len().min(MAX_REPLY_DETECTIONS);
            for (dst, src) in r
                .detections
                .iter_mut()
                .zip(&self.recent[self.recent.len() - n..])
            {
                *dst = *src;
            }
            r.count = u8::try_from(n).unwrap_or(0);
        }
    }

    /// How the listen side's network thread ended.
    struct ListenEnd {
        ended: bool,
        foreign: u64,
        invalid: u64,
        error: Option<String>,
    }

    fn listen_net_thread(
        mut net: ListenNet,
        shared: Arc<Mutex<ListenShared>>,
        stop: Arc<AtomicBool>,
    ) -> ListenEnd {
        let started = Instant::now();
        let mut last_request: Option<Instant> = None;
        let mut end = ListenEnd {
            ended: false,
            foreign: 0,
            invalid: 0,
            error: None,
        };
        while !stop.load(Ordering::Acquire) {
            match net.serve_once(|r| lock(&shared).fill(r)) {
                Ok(Served::Replied { end: true }) => {
                    end.ended = true;
                    break;
                }
                Ok(Served::Replied { end: false }) => last_request = Some(Instant::now()),
                Ok(Served::Idle | Served::Foreign | Served::Invalid) => {}
                Err(e) => {
                    end.error = Some(e.to_string());
                    break;
                }
            }
            if listen_idle(started.elapsed(), last_request.map(|t| t.elapsed())) {
                break;
            }
        }
        end.foreign = net.foreign;
        end.invalid = net.invalid;
        end
    }

    fn listen(
        device: &str,
        bind: SocketAddrV4,
        peer: Ipv4Addr,
        c: &Common,
        out: &mut dyn Write,
    ) -> Result<u8, String> {
        let amp = db_to_amplitude(c.level_dbfs);
        let net = ListenNet::bind(bind, peer).map_err(|e| format!("socket {bind}: {e}"))?;
        let _ = writeln!(out, "listen: bound {bind}, answering {peer} only");
        let mut tap = Tap::open(device, Side::Listen, amp, out)?;
        let shared = Arc::new(Mutex::new(ListenShared {
            block: tap.block,
            rate: tap.rate,
            ..ListenShared::default()
        }));
        pump_for(&mut [&mut tap], None, WARMUP)?;
        tap.begin_quiet();
        pump_for(&mut [&mut tap], None, QUIET)?;
        let quiet_failed = tap.end_quiet();
        tap.arm();
        lock(&shared).status =
            STATUS_QUIET_DONE | if quiet_failed { STATUS_QUIET_FAILED } else { 0 };
        let _ = writeln!(
            out,
            "listen: quiet check {}; waiting for the probe",
            if quiet_failed { "FAILED" } else { "ok" }
        );
        let stop = Arc::new(AtomicBool::new(false));
        let net_thread = {
            let (shared, stop) = (Arc::clone(&shared), Arc::clone(&stop));
            thread::Builder::new()
                .name("latency-listen-net".to_owned())
                .spawn(move || listen_net_thread(net, shared, stop))
                .map_err(|e| format!("spawning the network thread: {e}"))?
        };
        let mut last_fit = Instant::now();
        let mut fault = false;
        while !net_thread.is_finished() {
            tap.pump();
            fault |= tap.check().is_err();
            if last_fit.elapsed() >= REFIT_EVERY || fault {
                last_fit = Instant::now();
                let fit = tap.timeline.fit();
                let mut g = lock(&shared);
                g.fit = fit;
                g.total = u32::try_from(tap.detections.len()).unwrap_or(u32::MAX);
                g.recent = tap
                    .detections
                    .iter()
                    .enumerate()
                    .rev()
                    .take(MAX_REPLY_DETECTIONS)
                    .rev()
                    .map(|(i, &p)| WireDetection {
                        index: u32::try_from(i).unwrap_or(u32::MAX),
                        position: p,
                    })
                    .collect();
                if tap.discontinuity() {
                    g.status |= STATUS_DISCONTINUITY;
                }
                if tap.rings.overflow.load(Ordering::Relaxed) > 0 {
                    g.status |= STATUS_OVERFLOW;
                }
                if fault {
                    g.status |= STATUS_FAULT;
                }
            }
            thread::sleep(PUMP);
        }
        stop.store(true, Ordering::Release);
        let end = net_thread
            .join()
            .map_err(|_| "the network thread panicked".to_owned())?;
        let input = tap.finish();
        let _ = writeln!(
            out,
            "listen: {} detections (positions in frames, times on this machine's clock):",
            input.detections.len()
        );
        for (i, &p) in input.detections.iter().enumerate() {
            let t = input.fit.map_or(f64::NAN, |f| f.time_ns(p) / 1e6);
            let _ = writeln!(out, "  {i}: frame {p:.3}, {t:.3} ms");
        }
        if let Some(f) = input.fit {
            let _ = writeln!(
                out,
                "listen tap: rate {:.3} Hz (nominal {}), block {} frames, fit residual p99 \
                 {:.3} ms, max {:.3} ms, envelope {:.3} ms",
                f.rate_hz(),
                input.nominal_rate,
                input.block_frames,
                f.resid_p99_ns / 1e6,
                f.resid_max_ns / 1e6,
                f.envelope_ns / 1e6
            );
        }
        let _ = writeln!(
            out,
            "listen: datagrams dropped: {} from other addresses, {} malformed",
            end.foreign, end.invalid
        );
        let mut problems = Vec::new();
        if !end.ended {
            problems.push(match end.error {
                Some(e) => format!("socket error: {e}"),
                None => "no request for 120 s after the quiet check, or for 10 s during \
                         the run; the probe did not end the run"
                    .to_owned(),
            });
        }
        if input.quiet_failed {
            problems.push(Invalid::QuietCheck(Side::Listen).to_string());
        }
        if input.discontinuity {
            problems.push(Invalid::Discontinuity(Side::Listen).to_string());
        }
        if input.overflows > 0 {
            problems.push(Invalid::RingOverflow(Side::Listen, input.overflows).to_string());
        }
        if fault {
            problems.push("the listen capture failed".to_owned());
        }
        if problems.is_empty() {
            let _ = writeln!(out, "listen: done (the probe prints the result)");
            Ok(0)
        } else {
            let _ = writeln!(out, "invalid: {}", problems.join("; "));
            Ok(1)
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use std::net::{SocketAddr, UdpSocket};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::time::Duration;

    use lanmixer_audio::BlockInfo;
    use lanmixer_testkit::latency::{REPLY_LEN, Reply, Request, pulse_table};
    use lanmixer_testkit::no_alloc::assert_no_alloc;

    use super::net::{ListenNet, ProbeNet, Served};
    use super::rt::{PulsePlayer, capture_pair};
    use super::*;

    fn run_args(args: &[&str]) -> (u8, String, String) {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(args.iter().copied(), &mut out, &mut err);
        (
            code,
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        )
    }

    #[test]
    fn help_lists_modes_and_common_flags() {
        let (code, out, _) = run_args(&["latency", "--help"]);
        assert_eq!(code, 0);
        for word in [
            "local",
            "listen",
            "probe",
            "--duration",
            "--level-dbfs",
            "--seed",
            "--csv",
            "ppm",
        ] {
            assert!(out.contains(word), "--help lacks {word}:\n{out}");
        }
    }

    #[test]
    fn listen_idle_waits_120_s_then_10_s() {
        use super::net::listen_idle;
        let s = Duration::from_secs;
        let ms = Duration::from_millis;
        // No request yet: 120 s from the start.
        assert!(!listen_idle(ms(119_999), None));
        assert!(listen_idle(s(120), None));
        // After a request: 10 s from it, whatever the time since the start.
        for start in [s(5), s(500)] {
            assert!(!listen_idle(start, Some(ms(9_999))));
            assert!(listen_idle(start, Some(s(10))));
        }
    }

    #[test]
    fn usage_errors_exit_2() {
        // --bind 0.0.0.0 is refused before anything opens.
        let (code, _, err) = run_args(&[
            "latency",
            "listen",
            "--device",
            "x",
            "--bind",
            "0.0.0.0:47000",
            "--peer",
            "127.0.0.1",
        ]);
        assert_eq!(code, 2);
        assert!(err.contains("0.0.0.0"), "{err}");
        let (code, _, _) = run_args(&[
            "latency",
            "probe",
            "--device",
            "x",
            "--bind",
            "0.0.0.0",
            "--connect",
            "127.0.0.1:47000",
        ]);
        assert_eq!(code, 2);
        let (code, _, _) = run_args(&["latency", "local", "--probe-device", "x"]);
        assert_eq!(code, 2);
        let (code, _, _) = run_args(&[
            "latency",
            "local",
            "--probe-device",
            "x",
            "--listen-device",
            "y",
            "--level-dbfs",
            "0",
        ]);
        assert_eq!(code, 2);
        let (code, _, _) = run_args(&["latency"]);
        assert_eq!(code, 2);
        let (code, _, err) = run_args(&[
            "latency",
            "local",
            "--probe-device",
            "x",
            "--listen-device",
            "y",
            "--duration",
            "601",
        ]);
        assert_eq!(code, 2);
        assert!(err.contains("10 to 600"), "{err}");
    }

    #[test]
    fn negative_level_parses() {
        let cli = Cli::try_parse_from([
            "latency",
            "local",
            "--probe-device",
            "x",
            "--listen-device",
            "y",
            "--level-dbfs",
            "-30",
            "--duration",
            "12",
        ])
        .expect("parse");
        assert!((cli.common.level_dbfs + 30.0).abs() < 1e-9);
        assert!(validate(&cli).is_ok());
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn every_mode_unsupported_off_windows() {
        for args in [
            &[
                "latency",
                "local",
                "--probe-device",
                "x",
                "--listen-device",
                "y",
            ][..],
            &[
                "latency",
                "listen",
                "--device",
                "x",
                "--bind",
                "127.0.0.1:47000",
                "--peer",
                "127.0.0.1",
            ][..],
            &[
                "latency",
                "probe",
                "--device",
                "x",
                "--bind",
                "127.0.0.1",
                "--connect",
                "127.0.0.1:47000",
            ][..],
        ] {
            let (code, _, err) = run_args(args);
            assert_eq!(code, 2, "{args:?}");
            assert!(err.contains("not supported on this platform"), "{err}");
        }
    }

    #[test]
    fn listen_answers_only_its_peer() {
        let loopback = Ipv4Addr::LOCALHOST;
        let sender = UdpSocket::bind((loopback, 0)).expect("bind");
        sender
            .set_read_timeout(Some(Duration::from_millis(300)))
            .expect("timeout");
        let req = Request {
            flags: 0,
            seq: 5,
            t1: 77,
        }
        .encode();

        // Peer is another address: no reply, counted.
        let mut net = ListenNet::bind(SocketAddrV4::new(loopback, 0), Ipv4Addr::new(127, 0, 0, 9))
            .expect("bind");
        let addr = net.local_addr().expect("addr");
        sender.send_to(&req, addr).expect("send");
        assert_eq!(net.serve_once(|_| {}).expect("serve"), Served::Foreign);
        assert_eq!(net.foreign, 1);
        let mut buf = [0u8; 512];
        assert!(
            sender.recv_from(&mut buf).is_err(),
            "a foreign source got a reply"
        );

        // Peer is the sender: a malformed datagram is dropped and counted,
        // a request is answered once.
        let mut net = ListenNet::bind(SocketAddrV4::new(loopback, 0), loopback).expect("bind");
        let addr = net.local_addr().expect("addr");
        sender.send_to(&req[..10], addr).expect("send");
        assert_eq!(net.serve_once(|_| {}).expect("serve"), Served::Invalid);
        assert_eq!(net.invalid, 1);
        assert!(
            sender.recv_from(&mut buf).is_err(),
            "a malformed datagram got a reply"
        );
        sender.send_to(&req, addr).expect("send");
        let served = net.serve_once(|r| r.detections_total = 3).expect("serve");
        assert_eq!(served, Served::Replied { end: false });
        let (n, _) = sender.recv_from(&mut buf).expect("reply");
        assert_eq!(n, REPLY_LEN);
        let reply = Reply::decode(&buf[..n]).expect("decode");
        assert_eq!((reply.seq, reply.t1, reply.detections_total), (5, 77, 3));
        assert!(reply.t3 >= reply.t2);

        // A probe socket gets a usable time sample.
        let mut net = ListenNet::bind(SocketAddrV4::new(loopback, 0), loopback).expect("bind");
        let SocketAddr::V4(addr) = net.local_addr().expect("addr") else {
            panic!("not IPv4");
        };
        let server = std::thread::spawn(move || {
            for _ in 0..20 {
                if let Ok(Served::Replied { end: true }) = net.serve_once(|_| {}) {
                    return true;
                }
            }
            false
        });
        let mut probe = ProbeNet::bind(loopback, addr).expect("bind");
        let mut got = None;
        for _ in 0..10 {
            if let Some(x) = probe.exchange(false).expect("exchange") {
                got = Some(x);
                break;
            }
        }
        let (sample, _) = got.expect("a reply");
        let (_, offset, rtt) = sample.eval().expect("usable");
        // One clock: the offset is within the round trip of zero.
        assert!(
            offset.abs() <= rtt,
            "offset {offset} ns, round trip {rtt} ns"
        );
        let mut ended = false;
        for _ in 0..10 {
            if probe.exchange(true).expect("exchange").is_some() {
                ended = true;
                break;
            }
        }
        assert!(ended);
        assert!(server.join().expect("join"));
    }

    #[test]
    fn large_datagrams_are_dropped() {
        let loopback = Ipv4Addr::LOCALHOST;
        let sender = UdpSocket::bind((loopback, 0)).expect("bind");
        sender
            .set_read_timeout(Some(Duration::from_millis(300)))
            .expect("timeout");
        let req = Request {
            flags: 0,
            seq: 9,
            t1: 99,
        }
        .encode();
        let mut buf = [0u8; 512];
        for size in [600usize, 2000] {
            let big = vec![0xA5u8; size];

            // From a source other than the peer: dropped, counted as
            // foreign, no reply, and the socket keeps serving.
            let mut net =
                ListenNet::bind(SocketAddrV4::new(loopback, 0), Ipv4Addr::new(127, 0, 0, 9))
                    .expect("bind");
            let addr = net.local_addr().expect("addr");
            sender.send_to(&big, addr).expect("send");
            assert_eq!(net.serve_once(|_| {}).expect("serve"), Served::Foreign);
            assert_eq!(net.foreign, 1);
            assert!(
                sender.recv_from(&mut buf).is_err(),
                "{size} bytes got a reply"
            );
            sender.send_to(&big, addr).expect("send");
            assert_eq!(net.serve_once(|_| {}).expect("serve"), Served::Foreign);
            assert_eq!(net.foreign, 2);

            // From the peer: dropped, counted as malformed, no reply; the
            // next valid request is answered.
            let mut net = ListenNet::bind(SocketAddrV4::new(loopback, 0), loopback).expect("bind");
            let addr = net.local_addr().expect("addr");
            sender.send_to(&big, addr).expect("send");
            assert_eq!(net.serve_once(|_| {}).expect("serve"), Served::Invalid);
            assert_eq!(net.invalid, 1);
            assert!(
                sender.recv_from(&mut buf).is_err(),
                "{size} bytes got a reply"
            );
            sender.send_to(&req, addr).expect("send");
            assert_eq!(
                net.serve_once(|_| {}).expect("serve"),
                Served::Replied { end: false }
            );
            let (n, _) = sender.recv_from(&mut buf).expect("reply");
            assert_eq!(n, REPLY_LEN);
        }

        // The probe ignores an oversize datagram and still takes the reply,
        // and gives up 40 ms after its request however much else arrives.
        let listen = UdpSocket::bind((loopback, 0)).expect("bind");
        let SocketAddr::V4(laddr) = listen.local_addr().expect("addr") else {
            panic!("not IPv4");
        };
        let mut probe = ProbeNet::bind(loopback, laddr).expect("bind");
        let server = std::thread::spawn(move || {
            let mut b = vec![0u8; 65_536];
            let (n, src) = listen.recv_from(&mut b).expect("request");
            let req = Request::decode(&b[..n]).expect("decode");
            listen.send_to(&[0x5Au8; 2000], src).expect("send");
            let reply = Reply {
                seq: req.seq,
                t1: req.t1,
                t2: req.t1,
                t3: req.t1,
                ..Reply::default()
            };
            listen.send_to(&reply.encode(), src).expect("send");
            // Second request: answered only with junk, every 5 ms.
            let (_, src) = listen.recv_from(&mut b).expect("request");
            for _ in 0..40 {
                let _ = listen.send_to(&[0u8; 700], src);
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        assert!(probe.exchange(false).expect("exchange").is_some());
        let t = std::time::Instant::now();
        assert!(probe.exchange(false).expect("exchange").is_none());
        assert!(
            t.elapsed() < Duration::from_millis(150),
            "{:?}",
            t.elapsed()
        );
        server.join().expect("join");
    }

    #[test]
    fn capture_callback_does_not_allocate() {
        let (cb, mut rings) = capture_pair(48_000, 2);
        let mut cb: lanmixer_audio::CaptureCallback = Box::new(cb);
        let blocks: Vec<Vec<f32>> = [128usize, 336, 480]
            .iter()
            .map(|&n| (0..2 * n).map(|i| i as f32 * 1e-4).collect())
            .collect();
        let mut ts = 0;
        // Never drained: the rings fill and later blocks are counted.
        for round in 0..1000 {
            for b in &blocks {
                ts += 1_000_000;
                let info = BlockInfo::new(ts);
                assert_no_alloc(|| cb(b, &info));
            }
            if round == 0 {
                assert_eq!(rings.overflow.load(Ordering::Relaxed), 0);
            }
        }
        assert!(
            rings.overflow.load(Ordering::Relaxed) > 0,
            "the ring never filled"
        );
        // What was pushed is the mono downmix, with the block sizes.
        let meta = rings.blocks.pop().expect("block");
        assert_eq!((meta.frames, meta.ts_ns), (128, 1_000_000));
        let first = rings.samples.pop().expect("sample");
        let second = rings.samples.pop().expect("sample");
        assert!((first - 0.5e-4).abs() < 1e-9);
        assert!((second - 2.5e-4).abs() < 1e-9);
    }

    #[test]
    fn playback_callback_does_not_allocate() {
        let table = pulse_table(48_000, 0.1);
        let len = table.len();
        let go = Arc::new(AtomicBool::new(false));
        let played = Arc::new(AtomicU64::new(0));
        let mut player = PulsePlayer::new(
            table.clone(),
            vec![100, 1_000, 2_000],
            2,
            Arc::clone(&go),
            Arc::clone(&played),
        );
        let mut rendered: Vec<f32> = Vec::with_capacity(20_000);
        let mut bufs: Vec<Vec<f32>> = [128usize, 336, 480]
            .iter()
            .map(|&n| vec![9.0; 2 * n])
            .collect();
        // Silence before the pulses are armed.
        for b in &mut bufs {
            assert_no_alloc(|| player.render(b));
            assert!(b.iter().all(|&v| v == 0.0));
        }
        go.store(true, Ordering::Release);
        for _ in 0..6 {
            for b in &mut bufs {
                b.fill(9.0);
                assert_no_alloc(|| player.render(b));
                rendered.extend(b.as_chunks::<2>().0.iter().map(|f| {
                    assert_eq!(f[0], f[1]);
                    f[0]
                }));
            }
        }
        assert_eq!(played.load(Ordering::Relaxed), 3);
        assert_eq!(&rendered[100..100 + len], &table[..]);
        assert_eq!(&rendered[1_000..1_000 + len], &table[..]);
        assert!(rendered[..100].iter().all(|&v| v == 0.0));
        assert!(rendered[100 + len..1_000].iter().all(|&v| v == 0.0));
        // A block that is not a whole number of frames is still overwritten.
        let mut odd = vec![9.0f32; 5];
        assert_no_alloc(|| player.render(&mut odd));
        assert!(odd.iter().all(|&v| v == 0.0));
    }
}
