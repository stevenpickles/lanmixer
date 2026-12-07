//! Helpers shared by the integration tests that run a real server.

// Each test binary compiles its own copy and uses a part of it.
#![allow(dead_code)]

pub mod parts;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use lanmixer_audio::mock::{DriverDelays, WorstDelay};

pub const FS: u32 = 48_000;

pub fn scratch(name: &str) -> PathBuf {
    scratch_in("server_runtime", name)
}

/// A fresh empty directory `<prefix>_<name>` under the cargo target tmp dir.
pub fn scratch_in(prefix: &str, name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{prefix}_{name}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Polls `f` every 10 ms until it returns `Some` or `limit` passes.
pub fn wait_for<T>(limit: Duration, mut f: impl FnMut() -> Option<T>) -> Option<T> {
    let t = Instant::now();
    loop {
        if let Some(x) = f() {
            return Some(x);
        }
        if t.elapsed() >= limit {
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A sleep that ends this much late is a host stall, which allows one retry
/// of a missed gate (the rule of 9e8f77). The same bound applies to the WAV
/// driver's own sleeps and file writes ([`host_stall`], story 8e80f2).
pub const STALL: Duration = Duration::from_millis(20);

/// A sleep that ends this much late (one WAV block) may break the audio.
pub const BREAKING_STALL: Duration = Duration::from_millis(10);

/// Samples host scheduling until `stop` with 2 ms sleeps, at the priority of
/// the WAV driver and of the sender; returns the worst overshoot and the
/// number of overshoots of [`BREAKING_STALL`] or more, and prints those (the
/// ms since the start at which each ended). It observes nothing of the
/// server, so no server defect can make it report a stall (short of one that
/// hogs the CPUs). By the same token it cannot see a stall of one server
/// thread alone, such as the WAV driver's blocked file write (story 8e80f2);
/// [`host_stall`] adds the driver's own record for that.
pub fn monitor_stalls(stop: &AtomicBool) -> (Duration, usize) {
    const NAP: Duration = Duration::from_millis(2);
    let start = Instant::now();
    let mut worst = Duration::ZERO;
    let mut stalls = Vec::new();
    while !stop.load(Ordering::Acquire) {
        let t = Instant::now();
        std::thread::sleep(NAP);
        let over = t.elapsed().saturating_sub(NAP);
        worst = worst.max(over);
        if over >= BREAKING_STALL {
            let (at, over) = (start.elapsed().as_millis(), over.as_millis());
            stalls.push(format!("STALL at {at} over {over}"));
        }
    }
    eprintln!("stalls: {}", stalls.join(", "));
    (worst, stalls.len())
}

/// Sets the flag when dropped.
pub struct SetOnDrop<'a>(pub &'a AtomicBool);

impl Drop for SetOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

pub struct Wav {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

/// Parses the sink's 58-byte header and checks that it was finalized.
pub fn read_wav(path: &Path) -> Wav {
    let b = std::fs::read(path).unwrap();
    let u32_at = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    assert_eq!(&b[0..4], b"RIFF");
    assert_eq!(&b[50..54], b"data");
    let len = b.len();
    assert_eq!(u32_at(4) as usize, len - 8, "RIFF size finalized");
    let data = u32_at(54) as usize;
    assert_eq!(data, len - 58, "data size finalized");
    assert_eq!(u32_at(46) as usize, data / 8, "fact frame count");
    assert_eq!(u32_at(24), FS);
    let channel = |at: usize| {
        let frames = b[58..].as_chunks::<8>().0.iter();
        frames
            .map(|f| f32::from_le_bytes([f[at], f[at + 1], f[at + 2], f[at + 3]]))
            .collect()
    };
    Wav {
        left: channel(0),
        right: channel(4),
    }
}

/// 10 ms analysis windows.
pub const WIN: usize = (FS / 100) as usize;

pub fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

/// The RMS of each 10 ms window of `x`.
pub fn levels(x: &[f32]) -> Vec<f64> {
    x.as_chunks::<WIN>().0.iter().map(|w| rms(w)).collect()
}

/// `d` as "N ms, ending T s into the attempt" (`start_ns` is the attempt's
/// start on the `monotonic_ns` clock).
fn delay_text(d: WorstDelay, start_ns: u64) -> String {
    let at = d.at_ns.saturating_sub(start_ns) as f64 * 1e-9;
    format!(
        "{:.1} ms ending {at:.1} s in",
        d.duration.as_secs_f64() * 1e3
    )
}

/// The WAV driver's whole delay record, for the log: which part of its
/// thread's time was long, and when. The wait for the device lock before a
/// block fires is not part of the record (see `DriverDelays`).
pub fn driver_text(driver: Option<DriverDelays>, start_ns: u64) -> String {
    match driver {
        None => "no WAV driver record".to_owned(),
        Some(d) => format!(
            "WAV driver: worst wake-up overshoot {}, longest render callback {}, longest file write {}",
            delay_text(d.wake, start_ns),
            delay_text(d.callback, start_ns),
            delay_text(d.output, start_ns)
        ),
    }
}

/// The evidence of a host stall of [`STALL`] or more during an attempt, if
/// there was one: the 2 ms monitor's worst overshoot ([`monitor_stalls`]),
/// or the server's WAV driver thread waking that late from one of its own
/// sleeps or spending that long in one file write (render side). Neither
/// part is code under test: the monitor observes nothing of the server, and
/// the driver's sleep and write are the host's scheduling and file I/O. The
/// driver's render callback, which is the server's code, is never evidence.
/// A stall in the driver's unrecorded window (the wait for the device lock,
/// and the time from the due check to the block's timestamp) gives no
/// driver evidence; unless the monitor saw the same stall, the attempt is
/// not retried and fails: the conservative side.
/// A server defect can produce this evidence only by starving a whole CPU
/// (as before) or by slowing the disk; see story 8e80f2.
pub fn host_stall(
    monitor: Duration,
    driver: Option<DriverDelays>,
    start_ns: u64,
) -> Option<String> {
    let d = driver.unwrap_or_default();
    let render = |what: &str, w: WorstDelay| {
        (w.duration >= STALL).then(|| {
            format!(
                "render-side stall: a WAV driver {what} {}",
                delay_text(w, start_ns)
            )
        })
    };
    let all: Vec<String> = [
        render("file write took", d.output),
        render("sleep overran by", d.wake),
        (monitor >= STALL)
            .then(|| format!("host stall: a 2 ms monitor sleep overran by {monitor:?}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!all.is_empty()).then(|| all.join("; "))
}
