//! The burst memory (SPEC §5.6.5; story c11f29 D8/D9): the last
//! `observed_burst` of each client name, kept while the server process
//! runs, and handed to the next session with that name as its *burst
//! seed*.
//!
//! * A fixed table of [`BURST_MEMORY_ENTRIES`] entries, allocated once.
//!   Each entry is a `client_name` (already validated by the client-name
//!   rule at admission; compared as a string and never used to build a
//!   path) and that name's last `observed_burst`, in ns, at most 50 ms.
//! * Control thread only: the session manager updates the entry of each
//!   live session from the 1 Hz telemetry sample and at session end, and
//!   looks it up at admission. Nothing here runs on the network or render
//!   thread; the seed reaches the network thread through the hint words.
//! * A new name in a full table replaces the least recently updated entry
//!   whose name has no live session. If every entry has one (impossible
//!   with at most 16 slots) the update is dropped.
//! * No time expiry and no state file: the table lives as long as the
//!   server process.

use lanmixer_dsp::clock::BURST_MAX_NS;

/// Entries in the table (SPEC §5.6.5).
pub const BURST_MEMORY_ENTRIES: usize = 64;

#[derive(Debug, Clone)]
struct Entry {
    name: String,
    burst_ns: u32,
    /// Update counter value of the last update (larger is more recent).
    updated: u64,
}

/// The burst memory table. See the module docs.
#[derive(Debug, Clone)]
pub struct BurstMemory {
    entries: Vec<Entry>,
    clock: u64,
}

impl Default for BurstMemory {
    fn default() -> Self {
        Self::new()
    }
}

impl BurstMemory {
    /// An empty table with room for [`BURST_MEMORY_ENTRIES`] entries.
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: Vec::with_capacity(BURST_MEMORY_ENTRIES),
            clock: 0,
        }
    }

    /// Entries in use.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// The table is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The remembered `observed_burst` of `name`, ns; `None` for a name the
    /// table does not hold (no seed).
    #[must_use]
    pub fn lookup(&self, name: &str) -> Option<u32> {
        self.entries
            .iter()
            .find(|e| e.name == name)
            .map(|e| e.burst_ns)
    }

    /// Stores `burst_ns` (capped at 50 ms) for `name`. A name not in the
    /// table takes a free entry, or replaces the least recently updated
    /// entry whose name `live` says has no live session. Returns `false`
    /// when nothing could be replaced.
    pub fn update(&mut self, name: &str, burst_ns: u32, live: impl Fn(&str) -> bool) -> bool {
        self.clock = self.clock.wrapping_add(1);
        let burst_ns = burst_ns.min(BURST_MAX_NS);
        if let Some(e) = self.entries.iter_mut().find(|e| e.name == name) {
            e.burst_ns = burst_ns;
            e.updated = self.clock;
            return true;
        }
        let entry = Entry {
            name: name.to_owned(),
            burst_ns,
            updated: self.clock,
        };
        if self.entries.len() < BURST_MEMORY_ENTRIES {
            self.entries.push(entry);
            return true;
        }
        let victim = self
            .entries
            .iter_mut()
            .filter(|e| !live(&e.name))
            .min_by_key(|e| e.updated);
        match victim {
            Some(v) => {
                *v = entry;
                true
            }
            None => false,
        }
    }
}

/// `burst_ms` as published in telemetry, back to whole ns (at most 50 ms;
/// 0 for a non-finite or negative value).
#[must_use]
pub fn burst_ms_to_ns(ms: f64) -> u32 {
    if ms.is_finite() && ms > 0.0 {
        let ns = (ms * 1e6).round();
        if ns >= f64::from(BURST_MAX_NS) {
            BURST_MAX_NS
        } else {
            ns as u32
        }
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_and_update_by_name() {
        let mut m = BurstMemory::new();
        assert_eq!(m.lookup("win-c"), None, "an unknown name has no seed");
        assert!(m.update("win-c", 23_500_000, |_| false));
        assert!(m.update("mac-b", 10_000_000, |_| false));
        assert_eq!(m.lookup("win-c"), Some(23_500_000));
        assert_eq!(m.lookup("mac-b"), Some(10_000_000));
        // Names are compared as strings, case-sensitive (§3.3).
        assert_eq!(m.lookup("WIN-C"), None);
        // An update overwrites (the last value, not the maximum).
        assert!(m.update("win-c", 12_000_000, |_| false));
        assert_eq!(m.lookup("win-c"), Some(12_000_000));
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn values_above_50_ms_are_stored_as_50_ms() {
        let mut m = BurstMemory::new();
        m.update("a", 80_000_000, |_| false);
        assert_eq!(m.lookup("a"), Some(50_000_000));
        m.update("a", u32::MAX, |_| false);
        assert_eq!(m.lookup("a"), Some(BURST_MAX_NS));
        assert_eq!(burst_ms_to_ns(23.5), 23_500_000);
        assert_eq!(burst_ms_to_ns(f64::from(26_300_001u32) / 1e6), 26_300_001);
        assert_eq!(burst_ms_to_ns(80.0), BURST_MAX_NS);
        assert_eq!((burst_ms_to_ns(f64::NAN), burst_ms_to_ns(-1.0)), (0, 0));
    }

    #[test]
    fn the_65th_name_replaces_the_least_recently_updated_entry_without_a_live_session() {
        let mut m = BurstMemory::new();
        for k in 0..BURST_MEMORY_ENTRIES {
            assert!(m.update(&format!("c{k}"), 1_000_000, |_| false));
        }
        assert_eq!(m.len(), BURST_MEMORY_ENTRIES);
        // c0 is the least recently updated; refresh it, so c1 is.
        m.update("c0", 2_000_000, |_| false);
        // c1 has a live session: the oldest without one is c2.
        let live = |n: &str| n == "c1";
        assert!(m.update("new", 3_000_000, live));
        assert_eq!(m.len(), BURST_MEMORY_ENTRIES);
        assert_eq!(m.lookup("new"), Some(3_000_000));
        assert_eq!(m.lookup("c2"), None, "replaced");
        assert_eq!(m.lookup("c1"), Some(1_000_000), "live: kept");
        assert_eq!(m.lookup("c0"), Some(2_000_000), "recently updated: kept");
        // Every name live: nothing is replaced.
        assert!(!m.update("other", 1, |_| true));
        assert_eq!(m.lookup("other"), None);
        assert_eq!(m.len(), BURST_MEMORY_ENTRIES);
    }
}
