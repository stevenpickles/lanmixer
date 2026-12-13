//! The reopen log rule shared by the server's output device and the client's
//! capture supervisor (SPEC §6.1, §6.2): a failed attempt is logged when its
//! message differs from the previous attempt's, and at least once every
//! [`REOPEN_LOG_INTERVAL`]; at most [`REOPEN_LOG_BURST`] such lines come in
//! any [`REOPEN_LOG_INTERVAL`] window, whatever the messages (stories
//! e28dc3, fabce7). The window slides: a line counts against the cap until
//! it is [`REOPEN_LOG_INTERVAL`] old.

use std::time::{Duration, Instant};

/// A repeated reopen failure (same message) is logged at most this often
/// (SPEC §6.1; `server::runtime` module docs, "Output device"), and
/// this is the length of the sliding window that [`REOPEN_LOG_BURST`]
/// counts in.
pub const REOPEN_LOG_INTERVAL: Duration = Duration::from_secs(60);

/// The most failure lines in any [`REOPEN_LOG_INTERVAL`] window, so that
/// alternating messages (A, B, A, B) cannot log every attempt. The window
/// slides: a line counts until it is [`REOPEN_LOG_INTERVAL`] old, so any
/// half-open span `[t, t + REOPEN_LOG_INTERVAL)` holds at most this many
/// lines. The once-a-minute line is not held back by the cap (when it is
/// due, no line is inside the last interval).
pub const REOPEN_LOG_BURST: u32 = 5;

/// [`REOPEN_LOG_BURST`] as an array length.
const BURST: usize = REOPEN_LOG_BURST as usize;

/// The least time between the begin of an attempt and the begin of one
/// that a device notification starts early (SPEC §6.1, §6.2, Appendix B.1:
/// provisional): the server's output device reopens and the client's
/// capture reopens. It keeps a burst of notifications from storming
/// reopens.
pub const NOTIFY_REOPEN_GAP: Duration = Duration::from_millis(100);

/// What began a reopen attempt: the `trigger` field of the server's
/// "output device reopened" line and of the client's "capture reopened"
/// line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReopenTrigger {
    /// A device notification while no device was open (begun early,
    /// [`NOTIFY_REOPEN_GAP`]).
    Notification,
    /// The timed schedule: the server's 1 s poll; on the client every
    /// other attempt, the at-once attempt after a fault included.
    Poll,
    /// The default endpoint changed away from the open device
    /// (`output_device = "default"` or `capture_device = "default"`
    /// only).
    Default,
}

impl ReopenTrigger {
    /// The log field's value.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Notification => "notification",
            Self::Poll => "poll",
            Self::Default => "default",
        }
    }

    /// A non-zero code, for an atomic.
    pub(crate) fn code(self) -> u8 {
        match self {
            Self::Notification => 1,
            Self::Poll => 2,
            Self::Default => 3,
        }
    }

    /// The trigger of [`Self::code`]; `None` for 0 (no reopen yet).
    pub(crate) fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Notification),
            2 => Some(Self::Poll),
            3 => Some(Self::Default),
            _ => None,
        }
    }
}

/// The reopen log rule (SPEC §6.1 and §6.2; `server::runtime` module docs,
/// "Output device"), used by the server's output device and the client's
/// capture supervisor, without a clock: the caller passes the time.
#[derive(Debug)]
pub(crate) struct ReopenLog {
    /// When the device was lost.
    lost_at: Instant,
    /// Failed attempts since the loss.
    failed: u64,
    /// Failed attempts since the last logged line.
    unlogged: u64,
    /// The previous attempt's message.
    last_message: Option<String>,
    /// When the last [`REOPEN_LOG_BURST`] failures were logged, oldest
    /// first; `None` until that many lines exist.
    lines: [Option<Instant>; BURST],
}

impl ReopenLog {
    pub(crate) fn new(lost_at: Instant) -> Self {
        Self {
            lost_at,
            failed: 0,
            unlogged: 0,
            last_message: None,
            lines: [None; BURST],
        }
    }

    /// A failed attempt at `now`. Returns the attempts since the last
    /// logged line (this one included) when this one is to be logged: no
    /// line was logged for [`REOPEN_LOG_INTERVAL`] or more (which always
    /// logs, and finds no line inside the last interval), or its message
    /// differs from the previous attempt's and fewer than
    /// [`REOPEN_LOG_BURST`] lines were logged less than
    /// [`REOPEN_LOG_INTERVAL`] before `now`.
    pub(crate) fn failed(&mut self, message: &str, now: Instant) -> Option<u64> {
        self.failed += 1;
        self.unlogged += 1;
        let changed = self.last_message.as_deref() != Some(message);
        if changed {
            self.last_message = Some(message.to_owned());
        }
        let expired = |t: Option<Instant>| {
            t.is_none_or(|t| now.saturating_duration_since(t) >= REOPEN_LOG_INTERVAL)
        };
        let due = expired(self.lines[BURST - 1]);
        // The oldest of the last five lines is out of the window.
        if !((changed && expired(self.lines[0])) || due) {
            return None;
        }
        self.lines.rotate_left(1);
        self.lines[BURST - 1] = Some(now);
        Some(std::mem::take(&mut self.unlogged))
    }

    /// The device reopened at `now`: the failed attempts since the loss and
    /// how long the device was away.
    pub(crate) fn reopened(&self, now: Instant) -> (u64, Duration) {
        (self.failed, now.saturating_duration_since(self.lost_at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The probe for the sliding window: "a" at 0 s, repeats to 56 s, then
    /// alternating messages. A window that began at a logged line let 8
    /// lines through in 8 s (57 to 64 s).
    #[test]
    fn cap_holds_across_a_window_boundary() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut log = ReopenLog::new(t0);
        assert_eq!(log.failed("a", at(0)), Some(1));
        for s in 1..=56 {
            assert_eq!(log.failed("a", at(s)), None, "repeat at {s} s");
        }
        let mut logged = Vec::new();
        for s in 57..=121 {
            let m = if s % 2 == 1 { "b" } else { "a" };
            if let Some(n) = log.failed(m, at(s)) {
                logged.push(s);
                if s == 117 {
                    assert_eq!(n, 56, "attempts since the line at 61 s");
                }
            }
        }
        println!("logged at {logged:?} s");
        assert_eq!(logged, [57, 58, 59, 60, 61, 117, 118, 119, 120, 121]);
    }

    /// Story e28dc3, sliding window (fabce7): two alternating messages log
    /// five lines, then the once-a-minute line, then five more.
    #[test]
    fn alternating_reopen_failures_are_capped() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let msg = |s: u64| if s % 2 == 1 { "a" } else { "b" };
        let mut log = ReopenLog::new(t0);
        for s in 1..=5 {
            assert!(log.failed(msg(s), at(s)).is_some(), "line at {s} s");
        }
        for s in 6..=60 {
            assert_eq!(log.failed(msg(s), at(s)), None, "capped at {s} s");
        }
        // The line at 1 s is exactly 60 s old at 61 s: out of the window.
        assert_eq!(log.failed(msg(61), at(61)), Some(56));
        for s in 62..=65 {
            assert_eq!(log.failed(msg(s), at(s)), Some(1), "line at {s} s");
        }
        for s in 66..=120 {
            assert_eq!(log.failed(msg(s), at(s)), None, "capped at {s} s");
        }
        assert!(log.failed(msg(121), at(121)).is_some());
        let (failed, _) = log.reopened(at(122));
        assert_eq!(failed, 121, "every failed attempt since the loss");
    }

    /// No 60 s span holds more than the burst, and no 60 s goes by without
    /// a line, whatever the messages.
    #[test]
    fn no_60_s_span_holds_more_than_the_burst() {
        // Attempts every 1 s; `msg` is the message id of attempt `s`.
        fn run(msg: impl Fn(u64) -> u64) -> Vec<u64> {
            let t0 = Instant::now();
            let mut log = ReopenLog::new(t0);
            (0..=600u64)
                .filter(|&s| {
                    let m = msg(s).to_string();
                    log.failed(&m, t0 + Duration::from_secs(s)).is_some()
                })
                .collect()
        }
        let mut runs: Vec<(String, Vec<u64>)> = vec![("alternating".into(), run(|s| s % 2))];
        for k in 2..=7u64 {
            runs.push((format!("change every {k}"), run(move |s| s / k)));
        }
        for repeat in 50..=64u64 {
            runs.push((
                format!("{repeat} s of repeats then alternating"),
                run(move |s| if s <= repeat { 0 } else { 1 + s % 2 }),
            ));
        }
        for (name, logged) in runs {
            for w in logged.windows(BURST + 1) {
                assert!(w[BURST] - w[0] >= 60, "{name}: 6 lines in {w:?}");
            }
            for w in logged.windows(2) {
                assert!(w[1] - w[0] <= 60, "{name}: gap in {w:?}");
            }
        }
    }

    /// Story e28dc3: a capped window still logs a repeated message once a
    /// minute after the last line.
    #[test]
    fn a_capped_window_still_logs_once_a_minute() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut log = ReopenLog::new(t0);
        for s in 1..=5 {
            let m = if s % 2 == 1 { "a" } else { "b" };
            assert!(log.failed(m, at(s)).is_some(), "line at {s} s");
        }
        // The last message was "a"; repeating it is no change.
        let logged: Vec<u64> = (6..=124)
            .filter(|&s| log.failed("a", at(s)).is_some())
            .collect();
        assert_eq!(logged, [65]);
    }

    /// R2, without a clock.
    #[test]
    fn reopen_failures_log_on_change_and_once_a_minute() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut log = ReopenLog::new(t0);
        // Attempts every 1 s from 1 s after the loss.
        assert_eq!(log.failed("gone", at(1)), Some(1), "the first is logged");
        for s in 2..61 {
            assert_eq!(log.failed("gone", at(s)), None, "repeat at {s} s");
        }
        // 60 s after the last line: logged with the attempts since then.
        assert_eq!(log.failed("gone", at(61)), Some(60));
        assert_eq!(log.failed("gone", at(62)), None);
        // A changed message at once, and a change back too.
        assert_eq!(log.failed("in use", at(63)), Some(2));
        assert_eq!(log.failed("gone", at(64)), Some(1));
        assert_eq!(log.failed("gone", at(65)), None);
        let (failed, away) = log.reopened(at(66) + Duration::from_millis(250));
        assert_eq!(failed, 65, "every failed attempt since the loss");
        assert_eq!(away, Duration::from_millis(66_250));
        // A fresh loss starts over.
        let log = ReopenLog::new(at(100));
        assert_eq!(log.reopened(at(101)), (0, Duration::from_secs(1)));
    }
}
