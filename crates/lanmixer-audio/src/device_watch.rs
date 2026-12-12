//! Watching the audio endpoints (story e89c32, SPEC §6.1): a
//! [`DeviceSignal`] that counts endpoint changes and holds the ID of the
//! default console render endpoint, and a [`DeviceWatch`] that keeps it up
//! to date from the OS.
//!
//! The signal is the seam between the OS and its readers: the Windows
//! backend (`win_notify`, private) is its only writer in production, and
//! tests write it directly with [`DeviceSignal::notify`]. Readers poll it
//! (the server's host loop once per tick): [`DeviceSignal::events`] and
//! [`DeviceSignal::default_changes`] are atomic loads, and only
//! [`DeviceSignal::default_render_id`] takes the signal's mutex.
//!
//! On Windows, [`DeviceWatch::start`] starts the `lanmixer-device-watch`
//! thread, which owns all COM work: it registers an
//! `IMMNotificationClient`, reads the default console render endpoint once
//! before `start` returns, and again after every wake by a callback. The
//! callbacks themselves run on a system thread and do no more than atomic
//! operations and one non-blocking wake of the watch thread. Other
//! operating systems have no watch yet: `start` returns
//! [`AudioError::Unsupported`] without spawning anything.
//!
//! This module has no `unsafe`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::AudioError;

/// What a [`DeviceWatch`] (or a test) reports about the audio endpoints.
/// Shared through `Arc`.
#[derive(Debug, Default)]
pub struct DeviceSignal {
    /// Something about the endpoints changed (each [`Self::notify`]).
    events: AtomicU64,
    /// The default console render endpoint's ID changed.
    default_changes: AtomicU64,
    /// That ID; `None` when there is no default endpoint (or none was
    /// reported yet).
    default_render: Mutex<Option<String>>,
}

impl DeviceSignal {
    /// A signal with no event and no default endpoint.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many times something about the endpoints changed. An atomic
    /// load.
    #[must_use]
    pub fn events(&self) -> u64 {
        self.events.load(Ordering::Acquire)
    }

    /// How many times the ID of the default console render endpoint
    /// changed. An atomic load. When it has grown, the new ID is in
    /// [`Self::default_render_id`].
    #[must_use]
    pub fn default_changes(&self) -> u64 {
        self.default_changes.load(Ordering::Acquire)
    }

    /// The ID of the default console render endpoint (the
    /// `DeviceInfo::id` of a stream open on it), or `None` when there is
    /// none. Takes the signal's mutex and clones the string.
    #[must_use]
    pub fn default_render_id(&self) -> Option<String> {
        self.default_render
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Reports an endpoint change, with the default console render
    /// endpoint's ID as it is now: bumps [`Self::events`], and when the ID
    /// differs from the stored one, stores it and bumps
    /// [`Self::default_changes`]. The ID is stored before either counter
    /// moves, so a reader that sees a counter grow then reads the new ID.
    pub fn notify(&self, default_id: Option<String>) {
        {
            let mut stored = self
                .default_render
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if *stored != default_id {
                *stored = default_id;
                self.default_changes.fetch_add(1, Ordering::AcqRel);
            }
        }
        self.events.fetch_add(1, Ordering::AcqRel);
    }
}

/// A running watch of the audio endpoints that writes a [`DeviceSignal`].
/// Dropping it stops and joins its thread.
#[derive(Debug)]
pub struct DeviceWatch {
    #[cfg(windows)]
    _inner: crate::win_notify::Watch,
}

impl DeviceWatch {
    /// Starts watching. On Windows: the `lanmixer-device-watch` thread
    /// registers for endpoint notifications and reads the default render
    /// endpoint into `signal` (one [`DeviceSignal::notify`]) before this
    /// returns; it waits for that at most 2 s.
    ///
    /// # Errors
    ///
    /// [`AudioError::Unsupported`] off Windows (no thread is spawned). On
    /// Windows, the OS error of COM initialization, of the device
    /// enumerator or of the registration, an [`AudioError::Io`] when the
    /// thread could not be spawned or did not report within 2 s.
    #[cfg(windows)]
    pub fn start(signal: Arc<DeviceSignal>) -> Result<Self, AudioError> {
        crate::win_notify::Watch::start(signal).map(|w| Self { _inner: w })
    }

    /// Starts watching: not available on this OS.
    ///
    /// # Errors
    ///
    /// Always [`AudioError::Unsupported`]; nothing is spawned.
    #[cfg(not(windows))]
    pub fn start(signal: Arc<DeviceSignal>) -> Result<Self, AudioError> {
        drop(signal);
        Err(AudioError::Unsupported(
            "device notifications are only implemented on Windows".to_owned(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn signal_counts_events_and_default_changes() {
        let s = DeviceSignal::new();
        assert_eq!((s.events(), s.default_changes()), (0, 0));
        assert_eq!(s.default_render_id(), None);
        // None after None: an event only.
        s.notify(None);
        assert_eq!((s.events(), s.default_changes()), (1, 0));
        s.notify(Some("A".to_owned()));
        assert_eq!((s.events(), s.default_changes()), (2, 1));
        assert_eq!(s.default_render_id().as_deref(), Some("A"));
        // The same ID: an event only.
        s.notify(Some("A".to_owned()));
        assert_eq!((s.events(), s.default_changes()), (3, 1));
        assert_eq!(s.default_render_id().as_deref(), Some("A"));
        // Another ID: both.
        s.notify(Some("B".to_owned()));
        assert_eq!((s.events(), s.default_changes()), (4, 2));
        assert_eq!(s.default_render_id().as_deref(), Some("B"));
        // None after Some: both.
        s.notify(None);
        assert_eq!((s.events(), s.default_changes()), (5, 3));
        assert_eq!(s.default_render_id(), None);
    }

    /// `start` returns within 2 s with `Ok` or `Err` (a CI runner may have
    /// no audio service), and the drop within 1 s.
    #[cfg(windows)]
    #[test]
    fn device_watch_starts_and_stops_promptly() {
        let signal = Arc::new(DeviceSignal::new());
        let t = Instant::now();
        let watch = DeviceWatch::start(Arc::clone(&signal));
        let started = t.elapsed();
        eprintln!("start: {:?} after {started:?}", watch.as_ref().map(|_| ()));
        assert!(started < Duration::from_millis(2100), "start {started:?}");
        if watch.is_ok() {
            // The first lookup was reported before `start` returned (a
            // real notification since may have added one).
            assert!(signal.events() >= 1, "{}", signal.events());
        }
        let t = Instant::now();
        drop(watch);
        let dropped = t.elapsed();
        eprintln!("drop: {dropped:?}");
        assert!(dropped < Duration::from_secs(1), "drop {dropped:?}");
    }

    #[cfg(not(windows))]
    #[test]
    fn device_watch_is_unsupported_off_windows() {
        let signal = Arc::new(DeviceSignal::new());
        let t = Instant::now();
        let r = DeviceWatch::start(Arc::clone(&signal));
        assert!(matches!(r, Err(AudioError::Unsupported(_))), "{r:?}");
        assert!(t.elapsed() < Duration::from_millis(100));
        // Nothing holds the signal: no thread was spawned.
        assert_eq!(Arc::strong_count(&signal), 1);
        assert_eq!(signal.events(), 0);
    }
}
