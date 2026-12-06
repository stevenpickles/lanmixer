//! Two-thread stress test of the ingest telemetry cell (story 8fb7d1): one
//! writer publishes in the server runtime's pattern, one reader reads the
//! slot's telemetry as the control thread does, and the test counts the
//! reads that return no ingest part.
//!
//! The writer models the network thread (`server/runtime/net.rs`): a burst
//! of 10 publishes every 10 ms (one per 1 ms datagram of a 10 ms client
//! block) and one publish every 5 ms (the poll pass), all for one
//! generation. With the generation fixed, an absent part can only be a
//! read whose attempts all overlapped a write (the retry bound ran out).
//!
//! Every publish carries counters derived from one value `k`, so a mixed
//! read (words from two writes) shows as counters that disagree, and `k`
//! never goes backwards.
//!
//! `telemetry_reads_are_never_mixed` is the bounded CI form (about 1.5 s).
//! `telemetry_absent_rate` is the measurement (ignored; run it with
//! `--ignored --nocapture`, and `LANMIXER_TELEMETRY_STRESS_SECS` to change
//! its 30 s).

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use lanmixer_dsp::channel::StripParams;
use lanmixer_dsp::ingest::IngestCounters;
use lanmixer_dsp::slot::SlotTable;

/// Publishes per datagram burst (10 ms of 1 ms packets).
const BURST: u64 = 10;
/// Period of the datagram bursts.
const BURST_PERIOD: Duration = Duration::from_millis(10);
/// Period of the poll pass.
const POLL_PERIOD: Duration = Duration::from_millis(5);
// The writer runs a burst on every other poll tick.
const _: () = assert!(BURST_PERIOD.as_nanos() == 2 * POLL_PERIOD.as_nanos());

/// The counters of publish `k`: each field differs, so a read that mixes
/// two publishes cannot pass [`check`].
fn counters(k: u64) -> IngestCounters {
    IngestCounters {
        wrong_epoch: k,
        lost: k + 1,
        late: k + 2,
        duplicate: k + 3,
        timeline_reset: k + 4,
        overrun: k + 5,
        event_overflow: k + 6,
    }
}

/// Panics unless `c` is exactly the counters of one publish; returns its
/// `k`.
fn check(c: &IngestCounters) -> u64 {
    let k = c.wrong_epoch;
    assert_eq!(*c, counters(k), "a mixed read");
    k
}

#[derive(Debug, Default)]
struct Counts {
    reads: u64,
    absent: u64,
    /// Reads that started while the writer was inside a burst.
    burst_reads: u64,
    burst_absent: u64,
    writes: u64,
}

impl Counts {
    fn per_million(n: u64, of: u64) -> f64 {
        if of == 0 {
            0.0
        } else {
            n as f64 * 1e6 / of as f64
        }
    }

    fn report(&self, what: &str, took: Duration) {
        eprintln!(
            "{what} ({} build, {:.1} s): {} writes; {} reads, {} absent ({:.3} per million); \
             in a burst: {} reads, {} absent ({:.1} per million)",
            if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            },
            took.as_secs_f64(),
            self.writes,
            self.reads,
            self.absent,
            Self::per_million(self.absent, self.reads),
            self.burst_reads,
            self.burst_absent,
            Self::per_million(self.burst_absent, self.burst_reads),
        );
    }
}

/// Runs the writer and the reader for `duration`; panics on a mixed read.
fn run(duration: Duration) -> Counts {
    let (mut control, net, _render) = SlotTable::new(1).expect("table").split();
    let g = control
        .admit(1, Ipv4Addr::LOCALHOST, 48_000, 2, StripParams::default())
        .expect("admit")
        .generation;
    let mut slot = net.into_parts().0.into_vec().pop().expect("slot");
    // Published before the reader starts: from here on every absent part
    // is a read that ran out of retries.
    slot.publish_telemetry(g, &counters(0));

    let done = Arc::new(AtomicBool::new(false));
    let in_burst = Arc::new(AtomicBool::new(false));
    let writer = {
        let (done, in_burst) = (Arc::clone(&done), Arc::clone(&in_burst));
        thread::spawn(move || {
            let start = Instant::now();
            let mut k = 0u64;
            let mut tick = 0u32;
            while start.elapsed() < duration {
                // Every 5 ms a poll publish; every other tick a burst first.
                if tick.is_multiple_of(2) {
                    in_burst.store(true, Ordering::Release);
                    for _ in 0..BURST {
                        k += 1;
                        slot.publish_telemetry(g, &counters(k));
                    }
                    in_burst.store(false, Ordering::Release);
                }
                k += 1;
                slot.publish_telemetry(g, &counters(k));
                tick += 1;
                let next = POLL_PERIOD * tick;
                if let Some(wait) = next.checked_sub(start.elapsed()) {
                    thread::sleep(wait);
                }
            }
            done.store(true, Ordering::Release);
            k
        })
    };

    let mut n = Counts::default();
    let mut last = 0u64;
    while !done.load(Ordering::Acquire) {
        let burst = in_burst.load(Ordering::Acquire);
        let ingest = control.telemetry(0).expect("slot").ingest;
        n.reads += 1;
        n.burst_reads += u64::from(burst);
        match ingest {
            Some(c) => {
                let k = check(&c);
                assert!(k >= last, "went backwards: {k} after {last}");
                last = k;
            }
            None => {
                n.absent += 1;
                n.burst_absent += u64::from(burst);
            }
        }
    }
    let k = writer.join().expect("writer");
    n.writes = k + 1;
    let end = control.telemetry(0).expect("slot").ingest.expect("ingest");
    assert_eq!(check(&end), k, "the last publish");
    n
}

#[test]
fn telemetry_reads_are_never_mixed() {
    let t = Instant::now();
    let n = run(Duration::from_millis(1500));
    n.report("telemetry stress", t.elapsed());
    assert!(n.reads > n.absent, "no read succeeded: {n:?}");
}

#[test]
#[ignore = "measurement; run with --ignored --nocapture"]
fn telemetry_absent_rate() {
    let secs = std::env::var("LANMIXER_TELEMETRY_STRESS_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(30);
    let t = Instant::now();
    let n = run(Duration::from_secs(secs));
    n.report("telemetry absent rate", t.elapsed());
}
