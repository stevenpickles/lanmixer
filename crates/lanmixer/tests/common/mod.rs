//! Helpers shared by the integration tests that run a real server.

// Each test binary compiles its own copy and uses a part of it.
#![allow(dead_code)]

pub mod parts;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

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
/// of a missed gate (the rule of 9e8f77).
pub const STALL: Duration = Duration::from_millis(20);

/// A sleep that ends this much late (one WAV block) may break the audio.
pub const BREAKING_STALL: Duration = Duration::from_millis(10);

/// Samples host scheduling until `stop` with 2 ms sleeps, at the priority of
/// the WAV driver and of the sender; returns the worst overshoot and the
/// number of overshoots of [`BREAKING_STALL`] or more, and prints those (the
/// ms since the start at which each ended). It observes nothing of the
/// server, so no server defect can make it report a stall (short of one that
/// hogs the CPUs).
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
