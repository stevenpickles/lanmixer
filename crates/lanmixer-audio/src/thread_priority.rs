//! Elevated priority for latency-path threads outside the audio backends
//! (story 1655a2): the server's network receive thread (SPEC §4.D, §5.1),
//! the client's sender thread (SPEC §6.5) and the driver thread of the mock
//! capture of `capture_mode = "mock"` (story a567ca; its outcome is
//! [`AudioCapture::driver_priority`](crate::AudioCapture::driver_priority)).
//!
//! [`elevate_current_thread`] raises the **calling** thread and returns a
//! [`PriorityGuard`] beside the [`Priority`] outcome. The guard is `!Send`
//! and reverts the elevation when it drops, on the same thread. A failure
//! is never fatal: the guard is then empty and the caller reports the
//! outcome on a thread that may log.
//!
//! | OS | What |
//! | :--- | :--- |
//! | Windows | MMCSS task "Pro Audio" (the same registration the WASAPI render and capture threads use) |
//! | Linux, macOS | nothing yet: [`Priority::Unsupported`] (stories 907c1a and 7fcbfa) |
//!
//! The call itself may allocate inside the OS; it belongs before a
//! thread's real-time loop, never inside it. [`Priority`] is `Copy` and
//! allocation-free, so a real-time thread can hand it to another thread.

use std::fmt;
use std::marker::PhantomData;

use crate::wasapi_core::OsError;

/// The OS call that registers a thread with MMCSS.
const MMCSS_CALL: &str = "AvSetMmThreadCharacteristicsW(\"Pro Audio\")";

/// The outcome of [`elevate_current_thread`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    /// The thread runs at elevated priority until its guard drops.
    Elevated,
    /// This OS has no elevation here yet; the thread runs at normal
    /// priority.
    Unsupported,
    /// The OS call failed; the thread runs at normal priority.
    Failed(PriorityError),
}

impl Priority {
    /// The short form for log fields: `ok`, `unsupported` or `failed`.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Elevated => "ok",
            Self::Unsupported => "unsupported",
            Self::Failed(_) => "failed",
        }
    }

    /// A compact encoding for an atomic: never 0, so 0 can mean "no
    /// outcome yet". [`Priority::from_bits`] reverses it.
    #[must_use]
    pub fn to_bits(self) -> u64 {
        match self {
            Self::Elevated => 1,
            Self::Unsupported => 2,
            // The HRESULT's 32 bits above the tag.
            Self::Failed(e) => 3 | (u64::from(e.0.code as u32) << 32),
        }
    }

    /// Decodes [`Priority::to_bits`]; `None` for 0 or an unknown tag.
    #[must_use]
    pub fn from_bits(bits: u64) -> Option<Self> {
        match bits & 0xFFFF_FFFF {
            1 => Some(Self::Elevated),
            2 => Some(Self::Unsupported),
            3 => Some(Self::Failed(PriorityError(OsError {
                call: MMCSS_CALL,
                code: (bits >> 32) as u32 as i32,
            }))),
            _ => None,
        }
    }
}

/// Why elevation failed: the OS call and its error code. Displays as
/// `<call> failed: HRESULT 0x...`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PriorityError(OsError);

impl PriorityError {
    /// The OS error code (an HRESULT on Windows).
    #[must_use]
    pub fn code(&self) -> i32 {
        self.0.code
    }
}

impl fmt::Display for PriorityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for PriorityError {}

/// Keeps the calling thread elevated; reverts on drop, on the same thread
/// (`!Send`).
pub struct PriorityGuard {
    #[cfg(target_os = "windows")]
    _mmcss: crate::win_common::Mmcss,
    _not_send: PhantomData<*const ()>,
}

impl fmt::Debug for PriorityGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PriorityGuard").finish_non_exhaustive()
    }
}

/// Elevates the calling thread (see the [module docs](self)). Hold the
/// guard for as long as the thread should stay elevated.
#[cfg(target_os = "windows")]
#[must_use]
pub fn elevate_current_thread() -> (PriorityGuard, Priority) {
    let (mmcss, result) = crate::win_common::Mmcss::pro_audio();
    let outcome = match result {
        Ok(()) => Priority::Elevated,
        Err(e) => Priority::Failed(PriorityError(e)),
    };
    let guard = PriorityGuard {
        _mmcss: mmcss,
        _not_send: PhantomData,
    };
    (guard, outcome)
}

/// Elevates the calling thread (see the [module docs](self)). Not
/// supported on this OS yet: does nothing.
#[cfg(not(target_os = "windows"))]
#[must_use]
pub fn elevate_current_thread() -> (PriorityGuard, Priority) {
    let guard = PriorityGuard {
        _not_send: PhantomData,
    };
    (guard, Priority::Unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(p: Priority) {
        if cfg!(target_os = "windows") {
            // A CI runner may have no MMCSS service (Gate 1 decision D3).
            assert!(
                matches!(p, Priority::Elevated | Priority::Failed(_)),
                "{p:?}"
            );
        } else {
            assert_eq!(p, Priority::Unsupported);
        }
    }

    #[test]
    fn elevate_reports_a_state_and_reverts() {
        // Block scopes end each guard (it has no Drop off Windows, so
        // `drop(guard)` would trip clippy::drop_non_drop there).
        {
            let (_guard, first) = elevate_current_thread();
            check(first);
        }
        {
            let (_guard, second) = elevate_current_thread();
            check(second);
        }
        // Elevate again on a fresh thread too: the guard is per thread.
        let other = std::thread::spawn(|| {
            let (_g, p) = elevate_current_thread();
            p
        })
        .join()
        .expect("thread");
        check(other);
    }

    #[test]
    fn bits_round_trip_and_labels() {
        let failed = Priority::Failed(PriorityError(OsError {
            call: MMCSS_CALL,
            code: 0x8007_0005_u32 as i32,
        }));
        for p in [Priority::Elevated, Priority::Unsupported, failed] {
            assert_ne!(p.to_bits(), 0);
            assert_eq!(Priority::from_bits(p.to_bits()), Some(p));
        }
        assert_eq!(Priority::from_bits(0), None);
        assert_eq!(Priority::Elevated.label(), "ok");
        assert_eq!(Priority::Unsupported.label(), "unsupported");
        assert_eq!(failed.label(), "failed");
        if let Priority::Failed(e) = failed {
            assert_eq!(
                e.to_string(),
                "AvSetMmThreadCharacteristicsW(\"Pro Audio\") failed: HRESULT 0x80070005"
            );
        }
    }
}
