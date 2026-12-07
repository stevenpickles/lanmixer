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
//! * No time expiry. The table outlives the server process only through
//!   the state file (story 9c2f1b): [`encode_state`] and [`decode_state`]
//!   are its format, pure and without I/O; reading and writing the file is
//!   [`super::burst_state`]'s.
//!
//! # State file format (SPEC §5.6.5)
//!
//! ```toml
//! version = 1
//!
//! [[entry]]
//! name = "win-c"
//! burst_ns = 23500000
//! ```
//!
//! `version` is required and is 1; `entry` is optional, at most
//! [`BURST_MEMORY_ENTRIES`] items, each a name that passes the client-name
//! rule (unique in the file) and a `burst_ns` integer in
//! `0..=BURST_MAX_NS`. Unknown keys are errors. Entries are written least
//! recently updated first, and loading keeps that order as the recency
//! order. Any defect rejects the whole input: values are rejected, never
//! clamped.

use lanmixer_dsp::clock::BURST_MAX_NS;
use lanmixer_protocol::control::is_valid_client_name;
use serde::{Deserialize, Serialize};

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

/// The state file's version (SPEC §5.6.5).
pub const BURST_STATE_VERSION: i64 = 1;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StateFile {
    version: i64,
    #[serde(default)]
    entry: Vec<StateEntry>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StateEntry {
    name: String,
    burst_ns: i64,
}

/// Why [`decode_state`] rejected its input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateError(String);

impl std::fmt::Display for StateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StateError {}

/// The state file text of `memory`: entries least recently updated first.
///
/// # Errors
///
/// The TOML serializer's error (not expected for a valid table).
pub fn encode_state(memory: &BurstMemory) -> Result<String, StateError> {
    let mut order: Vec<&Entry> = memory.entries.iter().collect();
    order.sort_by_key(|e| e.updated);
    let file = StateFile {
        version: BURST_STATE_VERSION,
        entry: order
            .into_iter()
            .map(|e| StateEntry {
                name: e.name.clone(),
                burst_ns: i64::from(e.burst_ns),
            })
            .collect(),
    };
    toml::to_string(&file).map_err(|e| StateError(format!("encoding failed: {e}")))
}

/// Characters of file text a [`StateError`] quotes at most.
const STATE_ERROR_EXCERPT_CHARS: usize = 48;

/// Characters of the TOML parser's message a [`StateError`] keeps at most.
/// Longer than [`STATE_ERROR_EXCERPT_CHARS`] so that a short message such
/// as "unknown field `foo`, expected `version` or `entry`" (49 characters)
/// keeps its tail (3bd216); still far below a 100-character run of the
/// file's text.
const STATE_ERROR_MESSAGE_CHARS: usize = 96;

/// At most `limit` characters of `text`, with `...` when it was cut: an
/// error quotes a key or name from the file, never a long run of it.
fn excerpt(text: &str, limit: usize) -> String {
    let mut chars = text.chars();
    let mut out: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        out.push_str("...");
    }
    out
}

/// The table a state file holds, in its recency order (the first entry is
/// the least recently updated). Untrusted input: any defect rejects the
/// whole text, and nothing here panics.
///
/// # Errors
///
/// What is wrong with the text: TOML, an unknown or missing key, a wrong
/// `version`, more than [`BURST_MEMORY_ENTRIES`] entries, a name that
/// fails the client-name rule or appears twice, or a `burst_ns` outside
/// `0..=BURST_MAX_NS`.
pub fn decode_state(text: &str) -> Result<BurstMemory, StateError> {
    // `message()`, not `Display`: the latter quotes the offending source
    // line, which is untrusted text and may be long. The message itself may
    // still quote a key or value (serde's "unknown field"), so it is cut
    // too (2d474c), at its own, longer limit.
    let file: StateFile = toml::from_str(text).map_err(|e| {
        StateError(format!(
            "invalid state file: {}",
            excerpt(e.message(), STATE_ERROR_MESSAGE_CHARS)
        ))
    })?;
    if file.version != BURST_STATE_VERSION {
        return Err(StateError(format!(
            "version {} is not {BURST_STATE_VERSION}",
            file.version
        )));
    }
    if file.entry.len() > BURST_MEMORY_ENTRIES {
        return Err(StateError(format!(
            "{} entries, more than {BURST_MEMORY_ENTRIES}",
            file.entry.len()
        )));
    }
    let mut memory = BurstMemory::new();
    for (i, e) in file.entry.iter().enumerate() {
        if !is_valid_client_name(&e.name) {
            return Err(StateError(format!(
                "entry {i}: name {:?} is not a valid client name",
                excerpt(&e.name, STATE_ERROR_EXCERPT_CHARS)
            )));
        }
        let burst_ns = match u32::try_from(e.burst_ns) {
            Ok(ns) if ns <= BURST_MAX_NS => ns,
            _ => {
                return Err(StateError(format!(
                    "entry {i}: burst_ns {} is out of range 0..={BURST_MAX_NS}",
                    e.burst_ns
                )));
            }
        };
        if memory.lookup(&e.name).is_some() {
            return Err(StateError(format!(
                "entry {i}: name {:?} appears twice",
                excerpt(&e.name, STATE_ERROR_EXCERPT_CHARS)
            )));
        }
        if !memory.update(&e.name, burst_ns, |_| true) {
            // Not reached: at most BURST_MEMORY_ENTRIES unique names.
            return Err(StateError(format!("entry {i}: table full")));
        }
    }
    Ok(memory)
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

    // ----- state file codec (story 9c2f1b) -------------------------------

    /// A full table of 32-character names, `c0` least recently updated.
    fn full_table(burst_ns: u32) -> BurstMemory {
        let mut m = BurstMemory::new();
        for k in 0..BURST_MEMORY_ENTRIES {
            assert!(m.update(&format!("{k:0>32}"), burst_ns, |_| false));
        }
        m
    }

    /// The names of `m`, least recently updated first, with their values.
    fn ordered(m: &BurstMemory) -> Vec<(String, u32)> {
        let mut v: Vec<&Entry> = m.entries.iter().collect();
        v.sort_by_key(|e| e.updated);
        v.into_iter()
            .map(|e| (e.name.clone(), e.burst_ns))
            .collect()
    }

    #[test]
    fn state_round_trips_and_keeps_recency_order() {
        let mut m = BurstMemory::new();
        m.update("win-c", 23_500_000, |_| false);
        m.update("mac-b", 0, |_| false);
        m.update("linux-d", 50_000_000, |_| false);
        m.update("win-c", 12_000_000, |_| false); // now the most recent
        let text = encode_state(&m).expect("encode");
        let back = decode_state(&text).expect("decode");
        assert_eq!(ordered(&back), ordered(&m));
        assert_eq!(ordered(&back)[0].0, "mac-b");
        assert_eq!(back.lookup("win-c"), Some(12_000_000));
        assert_eq!(
            decode_state(&encode_state(&back).unwrap()).map(|b| ordered(&b)),
            Ok(ordered(&m))
        );

        // A full table: the 65th name replaces the same entry before and
        // after the round trip.
        let mut before = full_table(1_000_000);
        // Refresh the first two, so the third is the least recent.
        before.update(&format!("{:0>32}", 0), 2_000_000, |_| false);
        before.update(&format!("{:0>32}", 1), 2_000_000, |_| false);
        let mut after = decode_state(&encode_state(&before).unwrap()).expect("decode");
        assert_eq!(ordered(&after), ordered(&before));
        let live = |n: &str| n == format!("{:0>32}", 2);
        assert!(before.update("new", 3_000_000, live));
        assert!(after.update("new", 3_000_000, live));
        let names = |m: &BurstMemory| {
            let mut v: Vec<String> = m.entries.iter().map(|e| e.name.clone()).collect();
            v.sort();
            v
        };
        assert_eq!(names(&after), names(&before));
        assert_eq!(before.lookup(&format!("{:0>32}", 3)), None, "replaced");
        assert_eq!(after.lookup(&format!("{:0>32}", 3)), None, "replaced");

        // An empty table and a file without entries.
        let empty = encode_state(&BurstMemory::new()).unwrap();
        assert!(decode_state(&empty).unwrap().is_empty());
        assert!(decode_state("version = 1\n").unwrap().is_empty());
    }

    #[test]
    fn state_decode_rejects_the_whole_file() {
        let ok = "version = 1\n[[entry]]\nname = \"a\"\nburst_ns = 1\n";
        assert_eq!(decode_state(ok).unwrap().len(), 1);
        let entry = |name: &str, ns: &str| {
            format!(
                "version = 1\n[[entry]]\nname = \"ok\"\nburst_ns = 5\n[[entry]]\nname = {name}\nburst_ns = {ns}\n"
            )
        };
        let many = {
            let mut t = String::from("version = 1\n");
            for k in 0..=BURST_MEMORY_ENTRIES {
                t.push_str(&format!("[[entry]]\nname = \"c{k}\"\nburst_ns = 1\n"));
            }
            t
        };
        let cases: Vec<(&str, String)> = vec![
            ("invalid TOML", "version = 1\n[[entry]\n".to_owned()),
            ("empty input", String::new()),
            (
                "missing version",
                "[[entry]]\nname = \"a\"\nburst_ns = 1\n".to_owned(),
            ),
            ("version 2", "version = 2\n".to_owned()),
            ("version as string", "version = \"1\"\n".to_owned()),
            (
                "unknown top-level key",
                "version = 1\nextra = 1\n".to_owned(),
            ),
            (
                "unknown entry key",
                "version = 1\n[[entry]]\nname = \"a\"\nburst_ns = 1\nx = 2\n".to_owned(),
            ),
            (
                "missing burst_ns",
                "version = 1\n[[entry]]\nname = \"a\"\n".to_owned(),
            ),
            ("65 entries", many),
            ("empty name", entry("\"\"", "1")),
            (
                "33 characters",
                entry(&format!("\"{}\"", "a".repeat(33)), "1"),
            ),
            ("path name", entry("\"../x\"", "1")),
            ("space in name", entry("\"a b\"", "1")),
            ("non-ASCII name", entry("\"caf\u{e9}\"", "1")),
            ("duplicate name", entry("\"ok\"", "1")),
            ("burst_ns 50_000_001", entry("\"b\"", "50000001")),
            ("burst_ns -1", entry("\"b\"", "-1")),
            ("burst_ns 1.5", entry("\"b\"", "1.5")),
            ("burst_ns string", entry("\"b\"", "\"1\"")),
            (
                "entry not a table array",
                "version = 1\nentry = 3\n".to_owned(),
            ),
            // Deep nesting stops at the parser's recursion limit (the
            // `toml` feature `unbounded` stays off), not at a stack
            // overflow (2d474c).
            (
                "8000 nested arrays",
                format!("version = 1\nx = {}", "[".repeat(8000)),
            ),
            (
                "4000 dotted key segments",
                format!("version = 1\n{}a = 1\n", "a.".repeat(4000)),
            ),
        ];
        for (what, text) in cases {
            assert!(decode_state(&text).is_err(), "{what}: accepted");
        }
        // The bounds themselves are fine.
        assert!(decode_state(&entry("\"b\"", "50000000")).is_ok());
        assert!(decode_state(&entry("\"b\"", "0")).is_ok());
        assert!(decode_state(&entry(&format!("\"{}\"", "a".repeat(32)), "0")).is_ok());
    }

    /// xorshift64, fixed seed.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n.max(1) as u64) as usize
        }
    }

    #[test]
    fn state_decode_never_panics_on_mutated_input() {
        let valid = encode_state(&full_table(BURST_MAX_NS))
            .unwrap()
            .into_bytes();
        let interesting = b"\"[]=.\n\\#-+0123456789ex_ \x00\xff\xc3";
        let mut rng = Rng(0x2545_F491_4F6C_DD1D);
        let (mut ok, mut err) = (0usize, 0usize);
        for _ in 0..10_000 {
            let mut b = valid.clone();
            for _ in 0..1 + rng.below(4) {
                match rng.below(4) {
                    0 if !b.is_empty() => {
                        let i = rng.below(b.len());
                        b[i] ^= 1 << rng.below(8);
                    }
                    1 => {
                        let i = rng.below(b.len() + 1);
                        b.truncate(i);
                    }
                    2 => {
                        let i = rng.below(b.len() + 1);
                        let c = interesting[rng.below(interesting.len())];
                        b.insert(i, c);
                    }
                    _ if !b.is_empty() => {
                        let i = rng.below(b.len());
                        b.remove(i);
                    }
                    _ => {}
                }
            }
            // The loader rejects invalid UTF-8 before decoding; here such a
            // mutation is decoded with replacement characters instead.
            let text = String::from_utf8_lossy(&b);
            match decode_state(&text) {
                Ok(m) => {
                    ok += 1;
                    assert!(m.len() <= BURST_MEMORY_ENTRIES);
                    let mut names: Vec<&str> = m.entries.iter().map(|e| e.name.as_str()).collect();
                    for e in &m.entries {
                        assert!(is_valid_client_name(&e.name), "{:?}", e.name);
                        assert!(e.burst_ns <= BURST_MAX_NS);
                    }
                    names.sort_unstable();
                    names.dedup();
                    assert_eq!(names.len(), m.len(), "names are unique");
                }
                Err(_) => err += 1,
            }
        }
        eprintln!("mutations: {ok} decoded, {err} rejected");
        assert!(ok > 0 && err > 0, "{ok} / {err}");
    }

    #[test]
    fn a_full_table_fits_the_size_limit() {
        let text = encode_state(&full_table(BURST_MAX_NS)).unwrap();
        eprintln!("full table: {} bytes", text.len());
        assert!(text.len() as u64 <= crate::server::burst_state::BURST_STATE_MAX_BYTES);
        assert_eq!(decode_state(&text).unwrap().len(), BURST_MEMORY_ENTRIES);
    }

    #[test]
    fn a_short_unknown_field_diagnostic_keeps_its_tail() {
        let top = decode_state(
            "version = 1
foo = 1
",
        )
        .expect_err("unknown key");
        let entry = decode_state(
            "version = 1
[[entry]]
name = \"a\"
burst_ns = 1
foo = 2
",
        )
        .expect_err("unknown entry key");
        for (what, e) in [("top level", top), ("entry", entry)] {
            let text = e.to_string();
            assert!(text.contains("`foo`"), "{what}: {text}");
            assert!(text.contains("expected"), "{what}: {text}");
            assert!(!text.contains("..."), "{what}: cut: {text}");
        }
        let key = "k".repeat(9000);
        let text = decode_state(&format!(
            "version = 1
{key} = 1
"
        ))
        .expect_err("long unknown key")
        .to_string();
        let message = text.strip_prefix("invalid state file: ").expect("prefix");
        assert!(message.ends_with("..."), "{text}");
        assert_eq!(message.chars().count(), STATE_ERROR_MESSAGE_CHARS + 3);
    }
}
