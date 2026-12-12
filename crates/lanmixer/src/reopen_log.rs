//! The reopen log rule shared by the server's output device and the client's
//! capture supervisor (SPEC §6.1, §6.2): a failed attempt is logged when its
//! message differs from the previous attempt's, and at least once every
//! [`REOPEN_LOG_INTERVAL`]; at most [`REOPEN_LOG_BURST`] such lines come in
//! any one [`REOPEN_LOG_INTERVAL`] window, whatever the messages (story
//! e28dc3).

use std::time::{Duration, Instant};

/// A repeated reopen failure (same message) is logged at most this often
/// (SPEC §6.1; `server::runtime` module docs, "Output device"), and
/// this is the length of the window that [`REOPEN_LOG_BURST`] counts in.
pub const REOPEN_LOG_INTERVAL: Duration = Duration::from_secs(60);

/// The most failure lines in one window of [`REOPEN_LOG_INTERVAL`], so
/// that alternating messages (A, B, A, B) cannot log every attempt. A
/// window begins at a logged line when none is open or the open one began
/// [`REOPEN_LOG_INTERVAL`] or more before; the once-a-minute line is not
/// held back by the cap.
pub const REOPEN_LOG_BURST: u32 = 5;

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
    /// When a failure was last logged.
    last_line: Option<Instant>,
    /// When the open window of [`REOPEN_LOG_BURST`] began.
    window_began: Option<Instant>,
    /// The lines logged in that window.
    window_lines: u32,
}

impl ReopenLog {
    pub(crate) fn new(lost_at: Instant) -> Self {
        Self {
            lost_at,
            failed: 0,
            unlogged: 0,
            last_message: None,
            last_line: None,
            window_began: None,
            window_lines: 0,
        }
    }

    /// A failed attempt at `now`. Returns the attempts since the last
    /// logged line (this one included) when this one is to be logged: its
    /// message differs from the previous attempt's and the open window has
    /// had fewer than [`REOPEN_LOG_BURST`] lines, or no failure was logged
    /// for [`REOPEN_LOG_INTERVAL`] (which always logs: the last line is
    /// never before its window's begin, so that window has ended).
    pub(crate) fn failed(&mut self, message: &str, now: Instant) -> Option<u64> {
        self.failed += 1;
        self.unlogged += 1;
        let changed = self.last_message.as_deref() != Some(message);
        if changed {
            self.last_message = Some(message.to_owned());
        }
        let due = self
            .last_line
            .is_none_or(|t| now.saturating_duration_since(t) >= REOPEN_LOG_INTERVAL);
        // The open window keeps its count until the next logged line
        // replaces it (a line 60 s or more after its begin).
        if !((changed && self.window_lines < REOPEN_LOG_BURST) || due) {
            return None;
        }
        let window_open = self
            .window_began
            .is_some_and(|t| now.saturating_duration_since(t) < REOPEN_LOG_INTERVAL);
        if window_open {
            self.window_lines += 1;
        } else {
            self.window_began = Some(now);
            self.window_lines = 1;
        }
        self.last_line = Some(now);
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

    /// Story e28dc3: two alternating messages log five lines a window, then
    /// the once-a-minute line, then a new window.
    #[test]
    fn alternating_reopen_failures_are_capped() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let msg = |s: u64| if s % 2 == 1 { "a" } else { "b" };
        let mut log = ReopenLog::new(t0);
        for s in 1..=5 {
            assert!(log.failed(msg(s), at(s)).is_some(), "line at {s} s");
        }
        for s in 6..=64 {
            assert_eq!(log.failed(msg(s), at(s)), None, "capped at {s} s");
        }
        // 60 s after the line at 5 s: the attempts since it (6 to 65 s).
        assert_eq!(log.failed(msg(65), at(65)), Some(60));
        // That line began a new window.
        for s in 66..=69 {
            assert!(log.failed(msg(s), at(s)).is_some(), "new window, {s} s");
        }
        assert_eq!(log.failed(msg(70), at(70)), None);
        let (failed, _) = log.reopened(at(71));
        assert_eq!(failed, 70, "every failed attempt since the loss");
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
