//! The burst memory's state file (SPEC §5.6.5 "State file", story 9c2f1b):
//! loading it once at startup and saving it from the control thread.
//!
//! * The path is `<server.state_dir>/burst-memory.toml`
//!   ([`BURST_STATE_FILE_NAME`]); the runtime receives it resolved. No
//!   part of it comes from a client name or from the network.
//! * [`load`] runs once, on the thread that binds the server, before the
//!   control thread starts. The file is untrusted input (PLAN §6 item 15):
//!   it must be a regular file, at most [`BURST_STATE_MAX_BYTES`] are read
//!   (`Read::take`, so the limit holds on the bytes read, not on the
//!   metadata), and any defect ([`super::burst_memory::decode_state`])
//!   ignores the whole file. An ignored file gives one warning and an
//!   empty table; it is never a startup error, and the next save replaces
//!   it.
//! * [`Saver`] runs on the control thread only: from the 1 Hz summary and
//!   once at the end of the stop sequence. [`SaveSchedule`] decides when a
//!   save is due (the encoding changed, and at most once per
//!   [`BURST_STATE_SAVE_PERIOD`] except at shutdown). [`save`] writes
//!   `burst-memory.toml.tmp` in the same directory and renames it over the
//!   file, without `fsync`: the file is advisory, and a torn file after a
//!   power loss is caught by [`load`].
//! * On Unix, directories created here get mode 0700 and the file 0600.
//!   On Windows the file inherits the directory's ACL (`%LOCALAPPDATA%` is
//!   per-user).

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tracing::{info, warn};

use super::burst_memory::{BurstMemory, decode_state, encode_state};

/// The state file's name in `server.state_dir`.
pub const BURST_STATE_FILE_NAME: &str = crate::config::STATE_FILE_NAME;
/// The temporary file a save writes before the rename.
pub const BURST_STATE_TMP_NAME: &str = "burst-memory.toml.tmp";
/// Bytes read from the state file at most (provisional, SPEC Appendix
/// B.1); a longer file is ignored. A full table encodes to about 5 KiB.
pub const BURST_STATE_MAX_BYTES: u64 = 16 * 1024;
/// Shortest time between two saves while running (provisional, SPEC
/// Appendix B.1); the save at shutdown ignores it.
pub const BURST_STATE_SAVE_PERIOD: Duration = Duration::from_secs(10);

/// What [`load`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadOutcome {
    /// No state file is used (`state_dir = "none"`, or `"default"` on the
    /// library entry points or without a per-user directory).
    Disabled,
    /// No file at the path: an empty table.
    Missing,
    /// The file was loaded with this many entries.
    Loaded(usize),
    /// The file was ignored for this reason: an empty table.
    Ignored(String),
}

/// Reads the state file at `path` and returns its table, or an empty one,
/// with what happened. Logs the outcome (a warning only for an ignored
/// file). Never panics and never fails the startup.
#[must_use]
pub fn load(path: &Path) -> (BurstMemory, LoadOutcome) {
    let (memory, outcome) = read_state(path);
    match &outcome {
        LoadOutcome::Loaded(n) => {
            info!(path = %path.display(), entries = n, "burst memory loaded");
        }
        LoadOutcome::Missing => {
            info!(path = %path.display(), "no burst memory state file; starting empty");
        }
        LoadOutcome::Ignored(reason) => {
            warn!(path = %path.display(), reason = %reason, "burst memory state file ignored; starting empty");
        }
        LoadOutcome::Disabled => {}
    }
    (memory, outcome)
}

fn read_state(path: &Path) -> (BurstMemory, LoadOutcome) {
    let ignored = |reason: String| (BurstMemory::new(), LoadOutcome::Ignored(reason));
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (BurstMemory::new(), LoadOutcome::Missing);
        }
        Err(e) => return ignored(format!("cannot read its metadata: {e}")),
        Ok(m) if !m.is_file() => return ignored("not a regular file".to_owned()),
        Ok(_) => {}
    }
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) => return ignored(format!("cannot open: {e}")),
    };
    // Again on the opened file, in case the path changed in between.
    match file.metadata() {
        Ok(m) if m.is_file() => {}
        Ok(_) => return ignored("not a regular file".to_owned()),
        Err(e) => return ignored(format!("cannot read its metadata: {e}")),
    }
    let mut bytes = Vec::new();
    if let Err(e) = file.take(BURST_STATE_MAX_BYTES + 1).read_to_end(&mut bytes) {
        return ignored(format!("read failed: {e}"));
    }
    if bytes.len() as u64 > BURST_STATE_MAX_BYTES {
        return ignored(format!("larger than {BURST_STATE_MAX_BYTES} bytes"));
    }
    let text = match String::from_utf8(bytes) {
        Ok(t) => t,
        Err(_) => return ignored("not valid UTF-8".to_owned()),
    };
    match decode_state(&text) {
        Ok(m) => {
            let n = m.len();
            (m, LoadOutcome::Loaded(n))
        }
        Err(e) => ignored(e.to_string()),
    }
}

/// Writes `text` to the state file at `path` atomically: the whole text to
/// [`BURST_STATE_TMP_NAME`] in the same directory (created if missing),
/// then a rename over the file. No `fsync`.
///
/// # Errors
///
/// The I/O error of the directory creation, the write or the rename.
pub fn save(path: &Path, text: &str) -> std::io::Result<()> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty());
    if let Some(dir) = dir
        && !dir.is_dir()
    {
        create_dir(dir)?;
    }
    let tmp = match dir {
        Some(d) => d.join(BURST_STATE_TMP_NAME),
        None => PathBuf::from(BURST_STATE_TMP_NAME),
    };
    let mut f = open_tmp(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.flush()?;
    drop(f);
    std::fs::rename(&tmp, path)
}

#[cfg(unix)]
fn create_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
fn create_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new().recursive(true).create(dir)
}

#[cfg(unix)]
fn open_tmp(tmp: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(tmp)?;
    // A leftover temporary file keeps its mode on open: set it.
    f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    Ok(f)
}

#[cfg(not(unix))]
fn open_tmp(tmp: &Path) -> std::io::Result<File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(tmp)
}

/// When a save is due (pure; the time is passed in).
#[derive(Debug, Clone, Default)]
pub struct SaveSchedule {
    /// The encoding last saved, or loaded from the file.
    saved: Option<String>,
    /// When the last save was attempted.
    attempted: Option<Instant>,
}

impl SaveSchedule {
    /// A schedule whose file holds `saved` (the loaded table's encoding),
    /// or `None` when no file was loaded.
    #[must_use]
    pub fn new(saved: Option<String>) -> Self {
        Self {
            saved,
            attempted: None,
        }
    }

    /// Is a save of `encoding` (of a table that `empty` says is empty) due
    /// at `now`? Not when it equals what the file holds; not for an empty
    /// table when no file was loaded or saved; not within
    /// [`BURST_STATE_SAVE_PERIOD`] of the last attempt unless `shutdown`.
    #[must_use]
    pub fn due(&self, encoding: &str, empty: bool, now: Instant, shutdown: bool) -> bool {
        match &self.saved {
            Some(s) if s == encoding => return false,
            None if empty => return false,
            _ => {}
        }
        shutdown
            || self
                .attempted
                .is_none_or(|t| now.saturating_duration_since(t) >= BURST_STATE_SAVE_PERIOD)
    }

    /// Records an attempt at `now`; `Some(encoding)` when it succeeded.
    pub fn attempted(&mut self, now: Instant, saved: Option<String>) {
        self.attempted = Some(now);
        if saved.is_some() {
            self.saved = saved;
        }
    }
}

/// The control thread's saver: a [`SaveSchedule`] over one file path.
#[derive(Debug)]
pub struct Saver {
    path: PathBuf,
    schedule: SaveSchedule,
    /// Saving is failing (warned once until it works again).
    failing: bool,
}

impl Saver {
    /// A saver for `path`, after [`load`] gave `memory` with `outcome`.
    #[must_use]
    pub fn new(path: PathBuf, memory: &BurstMemory, outcome: &LoadOutcome) -> Self {
        let saved = match outcome {
            LoadOutcome::Loaded(_) => encode_state(memory).ok(),
            _ => None,
        };
        Self {
            path,
            schedule: SaveSchedule::new(saved),
            failing: false,
        }
    }

    /// The state file's path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Saves `memory` if a save is due at `now` (always considered at
    /// `shutdown`, see [`SaveSchedule::due`]). A failure warns once when
    /// saving starts to fail and is retried at the next period. Returns
    /// whether a file was written.
    pub fn tick(&mut self, memory: &BurstMemory, now: Instant, shutdown: bool) -> bool {
        let encoding = match encode_state(memory) {
            Ok(e) => e,
            Err(e) => {
                self.failed(&e.to_string());
                return false;
            }
        };
        if !self
            .schedule
            .due(&encoding, memory.is_empty(), now, shutdown)
        {
            return false;
        }
        match save(&self.path, &encoding) {
            Ok(()) => {
                if self.failing {
                    info!(path = %self.path.display(), "burst memory saved again");
                    self.failing = false;
                }
                self.schedule.attempted(now, Some(encoding));
                true
            }
            Err(e) => {
                self.failed(&e.to_string());
                self.schedule.attempted(now, None);
                false
            }
        }
    }

    fn failed(&mut self, error: &str) {
        if !self.failing {
            warn!(path = %self.path.display(), error, "burst memory not saved; retrying every 10 s");
            self.failing = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh directory under the system temp directory.
    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "lanmixer-burst-state-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        d
    }

    fn table(pairs: &[(&str, u32)]) -> BurstMemory {
        let mut m = BurstMemory::new();
        for (n, v) in pairs {
            m.update(n, *v, |_| false);
        }
        m
    }

    #[test]
    fn load_of_a_missing_file_is_empty_and_not_a_warning() {
        let d = scratch("missing");
        let (m, outcome) = load(&d.join(BURST_STATE_FILE_NAME));
        assert_eq!(outcome, LoadOutcome::Missing);
        assert!(m.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn load_reads_a_valid_file() {
        let d = scratch("valid");
        let path = d.join(BURST_STATE_FILE_NAME);
        let text = encode_state(&table(&[("win-c", 23_500_000), ("mac-b", 1)])).unwrap();
        std::fs::write(&path, text).unwrap();
        let (m, outcome) = load(&path);
        assert_eq!(outcome, LoadOutcome::Loaded(2));
        assert_eq!(m.lookup("win-c"), Some(23_500_000));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn load_ignores_an_oversized_file() {
        let d = scratch("oversized");
        let path = d.join(BURST_STATE_FILE_NAME);
        let limit = usize::try_from(BURST_STATE_MAX_BYTES).unwrap();
        // Valid TOML of exactly `size` bytes: one entry and a long comment.
        let sized = |size: usize| {
            let mut t = String::from("version = 1\n[[entry]]\nname = \"win-c\"\nburst_ns = 1\n#");
            t.push_str(&"x".repeat(size - t.len() - 1));
            t.push('\n');
            assert_eq!(t.len(), size);
            assert!(decode_state(&t).is_ok(), "syntactically valid");
            t
        };
        std::fs::write(&path, sized(limit)).unwrap();
        assert_eq!(load(&path).1, LoadOutcome::Loaded(1), "at the limit");
        for size in [limit + 1, 1 << 20] {
            std::fs::write(&path, sized(size)).unwrap();
            let (m, outcome) = load(&path);
            assert!(
                matches!(&outcome, LoadOutcome::Ignored(r) if r.contains("larger than")),
                "{size}: {outcome:?}"
            );
            assert!(m.is_empty());
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn load_ignores_a_directory_and_non_utf8() {
        let d = scratch("dir-utf8");
        let path = d.join(BURST_STATE_FILE_NAME);
        std::fs::create_dir(&path).unwrap();
        let (m, outcome) = load(&path);
        assert!(matches!(outcome, LoadOutcome::Ignored(_)), "{outcome:?}");
        assert!(m.is_empty());
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, b"version = 1\n# \xff\xfe\n").unwrap();
        let (m, outcome) = load(&path);
        assert_eq!(outcome, LoadOutcome::Ignored("not valid UTF-8".to_owned()));
        assert!(m.is_empty());
        // Garbage is ignored too.
        std::fs::write(&path, b"\x00garbage").unwrap();
        assert!(matches!(load(&path).1, LoadOutcome::Ignored(_)));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn save_replaces_atomically_and_leaves_no_temp_file() {
        let d = scratch("save");
        // A missing directory (two levels) is created.
        let path = d.join("a").join("b").join(BURST_STATE_FILE_NAME);
        save(&path, &encode_state(&table(&[("old", 5)])).unwrap()).expect("first save");
        let new = table(&[("win-c", 23_500_000), ("mac-b", 7)]);
        save(&path, &encode_state(&new).unwrap()).expect("save over");
        let (m, outcome) = load(&path);
        assert_eq!(outcome, LoadOutcome::Loaded(2));
        assert_eq!(m.lookup("old"), None);
        assert_eq!(m.lookup("mac-b"), Some(7));
        assert!(!path.with_file_name(BURST_STATE_TMP_NAME).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_failed_save_is_reported_and_not_fatal() {
        let d = scratch("failed");
        let file = d.join("plain-file");
        std::fs::write(&file, b"x").unwrap();
        let bad = file.join("state").join(BURST_STATE_FILE_NAME);
        let m = table(&[("win-c", 1)]);
        assert!(save(&bad, &encode_state(&m).unwrap()).is_err());
        // Through the saver: no file, no panic, and the server goes on.
        let t0 = Instant::now();
        let mut s = Saver::new(bad, &BurstMemory::new(), &LoadOutcome::Missing);
        assert!(!s.tick(&m, t0, false));
        assert!(s.failing);
        assert!(!s.tick(&m, t0 + BURST_STATE_SAVE_PERIOD, false), "retried");
        // A later save to a good directory works.
        let good = d.join("good").join(BURST_STATE_FILE_NAME);
        let mut s = Saver::new(good.clone(), &BurstMemory::new(), &LoadOutcome::Missing);
        assert!(s.tick(&m, t0, false));
        assert_eq!(load(&good).1, LoadOutcome::Loaded(1));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn saves_are_rate_limited_and_only_when_changed() {
        let t0 = Instant::now();
        let p = BURST_STATE_SAVE_PERIOD;
        let empty = encode_state(&BurstMemory::new()).unwrap();
        let a = encode_state(&table(&[("a", 1)])).unwrap();
        let b = encode_state(&table(&[("a", 2)])).unwrap();

        // No file was found: an empty table is never saved.
        let s = SaveSchedule::new(None);
        assert!(!s.due(&empty, true, t0, false));
        assert!(!s.due(&empty, true, t0, true));

        // A loaded file: unchanged is not saved, a change is, once.
        let mut s = SaveSchedule::new(Some(a.clone()));
        assert!(!s.due(&a, false, t0, false));
        assert!(!s.due(&a, false, t0, true), "unchanged at shutdown");
        assert!(s.due(&b, false, t0, false));
        s.attempted(t0, Some(b.clone()));
        assert!(!s.due(&b, false, t0 + p, false), "saved");
        // Another change: not before 10 s, then due.
        assert!(!s.due(&a, false, t0 + p - Duration::from_millis(1), false));
        assert!(
            s.due(&a, false, t0 + p - Duration::from_millis(1), true),
            "shutdown ignores the period"
        );
        assert!(s.due(&a, false, t0 + p, false));
        // A failed attempt is retried after the period, not before.
        s.attempted(t0 + p, None);
        assert!(!s.due(&a, false, t0 + p + Duration::from_secs(1), false));
        assert!(s.due(&a, false, t0 + 2 * p, false));

        // Through the saver, on disk.
        let d = scratch("schedule");
        let path = d.join(BURST_STATE_FILE_NAME);
        let mut saver = Saver::new(path.clone(), &BurstMemory::new(), &LoadOutcome::Missing);
        assert!(!saver.tick(&BurstMemory::new(), t0, true));
        assert!(!path.exists(), "no file for an empty table");
        let mut m = table(&[("a", 1)]);
        assert!(saver.tick(&m, t0, false));
        assert!(!saver.tick(&m, t0 + p, false), "unchanged");
        m.update("a", 2, |_| false);
        assert!(
            !saver.tick(&m, t0 + Duration::from_secs(1), false),
            "within 10 s"
        );
        assert!(
            saver.tick(&m, t0 + Duration::from_secs(1), true),
            "at shutdown"
        );
        assert_eq!(load(&path).0.lookup("a"), Some(2));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn the_state_file_is_0600_and_a_created_directory_0700() {
        use std::os::unix::fs::PermissionsExt;
        let d = scratch("modes");
        let dir = d.join("new");
        let path = dir.join(BURST_STATE_FILE_NAME);
        save(&path, "version = 1\n").expect("save");
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(&dir), 0o700);
        // A second save keeps 0600.
        save(&path, "version = 1\n").expect("save again");
        assert_eq!(mode(&path), 0o600);
        let _ = std::fs::remove_dir_all(&d);
    }
}
