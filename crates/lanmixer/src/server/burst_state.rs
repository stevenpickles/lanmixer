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
//!   ignores the whole file. A symbolic link at the path is followed (a
//!   user may link the file).
//! * On Unix the file is opened with `O_NONBLOCK`, so a FIFO put at the
//!   path after the `metadata()` check cannot block the open (and the
//!   server's startup); the check on the opened handle then rejects it, or
//!   a socket or device, as "not a regular file". `O_NONBLOCK` has no
//!   effect on a regular file. On Windows a FIFO cannot exist in a
//!   directory; a link to a pipe or device is not checked beyond the
//!   regular-file test (accepted, SPEC §5.6.5).
//! * An ignored file gives one warning and an empty table; it is never a
//!   startup error. The file is left in place; the next successful save
//!   replaces it (a save happens once the table is not empty, and fails
//!   while the path cannot be replaced, for example by a directory). The
//!   warning's reason never quotes the file's source line, and is escaped
//!   to printable ASCII and cut to [`BURST_STATE_REASON_MAX`] bytes.
//! * [`Saver`] runs on the control thread only: from the 1 Hz summary and
//!   once at the end of the stop sequence. [`SaveSchedule`] decides when a
//!   save is due (the encoding changed, and at most once per
//!   [`BURST_STATE_SAVE_PERIOD`] except at shutdown). [`save`] writes
//!   `burst-memory.toml.tmp` in the same directory and renames it over the
//!   file, without `fsync`: the file is advisory, and a torn file after a
//!   power loss is caught by [`load`]. The rename replaces a link at the
//!   final path itself and never writes through it.
//! * The temporary name is never followed (2d474c): [`save`] first removes
//!   whatever is there (a leftover file, or a symbolic or hard link that
//!   someone with write access to the directory put there), then creates
//!   it exclusively (`create_new`: `O_CREAT | O_EXCL` on Unix, `CREATE_NEW`
//!   on Windows), so no link target is written or chmod-ed. If the name
//!   still exists at the open (a directory, a Windows junction or a
//!   read-only file that cannot be removed, or a link put back in
//!   between), the save fails with `AlreadyExists` like any other failed
//!   save: one warning, a retry every 10 s, never fatal. Nothing removes a
//!   directory and nothing retries in a loop. On Windows `remove_file`
//!   deletes a file symbolic link itself, not its target. A link put back
//!   between the removal and the open makes the exclusive create fail: on
//!   Windows Rust's `create_new` itself adds `FILE_FLAG_OPEN_REPARSE_POINT`
//!   (std, checked at the pinned 1.100.1), and `open_tmp` also sets it
//!   explicitly so the protection does not depend on that std detail.
//!   Measured on the `windows-latest` CI runner (PR #108), that open of a
//!   dangling file symbolic link fails with `AlreadyExists` (OS error 80)
//!   and creates no target. `CREATE_NEW` without the flag was not measured.
//!   The Windows-only test `open_tmp_does_not_follow_a_file_symlink` plants
//!   a dangling file symbolic link and asserts that `open_tmp` fails with
//!   `AlreadyExists` and creates no target, and that std's `create_new`
//!   without the explicit flag still refuses another dangling link by
//!   itself. Creating a file symbolic link
//!   needs a privilege: the test prints a `SKIPPED` line without it,
//!   panics without it when `GITHUB_ACTIONS` is set, and the
//!   `check (windows-latest)` CI step requires that it ran.
//! * On Unix, directories created here get mode 0700 and the temporary
//!   file is created 0600 (the mode of the open; the umask may only
//!   remove bits), which the rename keeps. On Windows the file inherits the
//!   directory's ACL (`%LOCALAPPDATA%` is per-user).
//! * The saves run on the control thread and the stop waits for the last
//!   one without a limit, so `state_dir` should be on a local disk (SPEC
//!   §5.6.5): on a file system that hangs, a save stalls the control
//!   thread, and the stop waits behind it.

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
/// Bytes of an ignored file's reason at most ([`LoadOutcome::Ignored`] and
/// its warning), the last three being `...` when it was cut.
pub const BURST_STATE_REASON_MAX: usize = 200;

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
    /// The file was ignored for this reason: an empty table. The reason is
    /// printable ASCII of at most [`BURST_STATE_REASON_MAX`] bytes.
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
    let ignored = |reason: String| {
        (
            BurstMemory::new(),
            LoadOutcome::Ignored(bounded_reason(&reason)),
        )
    };
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (BurstMemory::new(), LoadOutcome::Missing);
        }
        Err(e) => return ignored(format!("cannot read its metadata: {e}")),
        Ok(m) if !m.is_file() => return ignored("not a regular file".to_owned()),
        Ok(_) => {}
    }
    let file = match open_regular(path) {
        Ok(f) => f,
        Err(reason) => return ignored(reason),
    };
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

/// Opens `path` for reading and checks that the opened handle is a
/// regular file; the error is the reason the file is ignored. On Unix the
/// open does not block (`O_NONBLOCK`), so a FIFO at the path is rejected
/// here instead of hanging the startup.
fn open_regular(path: &Path) -> Result<File, String> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options
        .open(path)
        .map_err(|e| format!("cannot open: {e}"))?;
    // On the opened file: the path may have changed since `metadata()`.
    match file.metadata() {
        Ok(m) if m.is_file() => Ok(file),
        Ok(_) => Err("not a regular file".to_owned()),
        Err(e) => Err(format!("cannot read its metadata: {e}")),
    }
}

/// `reason` escaped to printable ASCII (`str::escape_default`) and cut to
/// at most [`BURST_STATE_REASON_MAX`] bytes, the last three being `...`
/// when it was cut.
fn bounded_reason(reason: &str) -> String {
    let mut out = String::with_capacity(BURST_STATE_REASON_MAX);
    for c in reason.escape_default() {
        if out.len() == BURST_STATE_REASON_MAX {
            out.truncate(BURST_STATE_REASON_MAX - 3);
            out.push_str("...");
            break;
        }
        out.push(c);
    }
    out
}

/// Writes `text` to the state file at `path` atomically: the whole text to
/// [`BURST_STATE_TMP_NAME`] in the same directory (created if missing),
/// then a rename over the file. No `fsync`. Whatever is at the temporary
/// name is removed first and the name is then created exclusively, so a
/// link there is never written through.
///
/// # Errors
///
/// The I/O error of the directory creation, the exclusive create
/// (`AlreadyExists` when the temporary name could not be removed), the
/// write or the rename.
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
    // A leftover file or a link: removed (a link itself, not its target).
    // The result is not checked: a name that is still there (a directory,
    // say) makes the exclusive open below fail, which is the error.
    let _ = std::fs::remove_file(&tmp);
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

/// `FILE_FLAG_OPEN_REPARSE_POINT` (`winbase.h`): open a symbolic link or
/// junction itself instead of following it.
#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// Creates the temporary file exclusively: fails with `AlreadyExists` on
/// any existing name, a link included, and never opens a link's target.
/// On Unix the new file gets mode 0600 from the open. On Windows the open
/// carries `FILE_FLAG_OPEN_REPARSE_POINT` (std's `create_new` adds it too;
/// setting it here keeps the protection if std ever stops), so a dangling
/// file symbolic link at the name fails the create with `AlreadyExists`
/// (measured on CI by `open_tmp_does_not_follow_a_file_symlink`).
fn open_tmp(tmp: &Path) -> std::io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(tmp)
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

    /// The state file at `path` is a regular file (not a link) holding
    /// `text`, and no temporary name is left beside it.
    fn assert_saved(path: &Path, text: &str) {
        let meta = std::fs::symlink_metadata(path).expect("state file");
        assert!(meta.file_type().is_file(), "a regular file");
        assert_eq!(std::fs::read_to_string(path).unwrap(), text);
        assert!(
            std::fs::symlink_metadata(path.with_file_name(BURST_STATE_TMP_NAME)).is_err(),
            "no temporary name left"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        }
    }

    #[cfg(unix)]
    #[test]
    fn save_never_writes_through_a_link_at_the_tmp_path() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let d = scratch("tmp-link");
        let path = d.join(BURST_STATE_FILE_NAME);
        let tmp = d.join(BURST_STATE_TMP_NAME);
        let target = d.join("victim");
        let known = b"known bytes\n";
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        std::fs::write(&target, known).unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).unwrap();

        // A symbolic link, then a hard link, to the victim.
        for (what, text) in [
            ("symlink", "version = 1\n"),
            ("hard link", "version = 1\n\n"),
        ] {
            if what == "symlink" {
                symlink(&target, &tmp).unwrap();
            } else {
                std::fs::hard_link(&target, &tmp).unwrap();
            }
            save(&path, text).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(
                std::fs::read(&target).unwrap(),
                known,
                "{what}: target bytes"
            );
            assert_eq!(mode(&target), 0o644, "{what}: target mode");
            assert_saved(&path, text);
        }

        // A dangling symbolic link: its target is not created.
        let absent = d.join("absent");
        symlink(&absent, &tmp).unwrap();
        save(&path, "version = 1\n").expect("dangling link");
        assert!(
            std::fs::symlink_metadata(&absent).is_err(),
            "target created"
        );
        assert_saved(&path, "version = 1\n");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn open_tmp_is_exclusive() {
        let d = scratch("tmp-exclusive");
        let tmp = d.join(BURST_STATE_TMP_NAME);
        std::fs::write(&tmp, b"existing").unwrap();
        let e = open_tmp(&tmp).expect_err("an existing file");
        assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&tmp).unwrap(), b"existing");
        #[cfg(unix)]
        {
            let target = d.join("target");
            std::fs::write(&target, b"target").unwrap();
            std::fs::remove_file(&tmp).unwrap();
            std::os::unix::fs::symlink(&target, &tmp).unwrap();
            let e = open_tmp(&tmp).expect_err("a symlink");
            assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists);
            assert_eq!(std::fs::read(&target).unwrap(), b"target");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Windows only; needs the symbolic-link privilege (OS error 1314
    /// without it): skipped with a `SKIPPED` line locally, a panic on CI,
    /// where the `check (windows-latest)` step also rejects a `SKIPPED` line.
    #[cfg(windows)]
    #[test]
    fn open_tmp_does_not_follow_a_file_symlink() {
        const NAME: &str = "open_tmp_does_not_follow_a_file_symlink";
        const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;
        let d = scratch("tmp-symlink");
        let link = |target: &Path, at: &Path| match std::os::windows::fs::symlink_file(target, at) {
            Ok(()) => true,
            Err(e) if e.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD) => {
                assert!(
                    std::env::var_os("GITHUB_ACTIONS").is_none(),
                    "the symlink privilege is missing on CI; this test must run here"
                );
                eprintln!("SKIPPED {NAME}: no symlink privilege (OS error 1314)");
                false
            }
            Err(e) => panic!("symlink_file: {e}"),
        };

        // The open under test: the link is kept and its target not created.
        let tmp = d.join(BURST_STATE_TMP_NAME);
        let target = d.join("target");
        if !link(&target, &tmp) {
            let _ = std::fs::remove_dir_all(&d);
            return;
        }
        let e = open_tmp(&tmp).expect_err("a dangling file symlink");
        assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists, "{e}");
        assert!(!target.exists(), "open_tmp created the link's target");
        assert!(
            std::fs::symlink_metadata(&tmp)
                .unwrap()
                .file_type()
                .is_symlink(),
            "the link is gone"
        );

        // std check, not a no-flag control: Rust's `create_new` adds
        // `FILE_FLAG_OPEN_REPARSE_POINT` itself on Windows (1.100.1), so
        // this open refuses the link too (OS error 80 on the windows-latest
        // runner). If it ever succeeds, std stopped setting the flag and
        // `open_tmp`'s explicit flag is the only guard.
        let control_link = d.join("control-link");
        let control_target = d.join("control-target");
        assert!(link(&control_target, &control_link));
        let plain = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&control_link);
        eprintln!("std check: create_new (no explicit flag) on a dangling link: {plain:?}");
        assert!(
            matches!(&plain, Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists),
            "std's create_new no longer refuses the link: {plain:?}"
        );
        assert!(
            !control_target.exists(),
            "the plain open created the target"
        );
        drop(plain);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_leftover_tmp_file_is_replaced() {
        let d = scratch("tmp-leftover");
        let path = d.join(BURST_STATE_FILE_NAME);
        // Longer than the new text: no stale tail may remain.
        std::fs::write(d.join(BURST_STATE_TMP_NAME), "stale ".repeat(100)).unwrap();
        save(&path, "version = 1\n").expect("save");
        assert_saved(&path, "version = 1\n");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_directory_at_the_tmp_path_fails_the_save_without_harm() {
        let d = scratch("tmp-dir");
        let path = d.join(BURST_STATE_FILE_NAME);
        let tmp = d.join(BURST_STATE_TMP_NAME);
        std::fs::create_dir(&tmp).unwrap();
        let inner = tmp.join("inside");
        std::fs::write(&inner, b"inside").unwrap();
        let m = table(&[("win-c", 1)]);
        assert!(save(&path, &encode_state(&m).unwrap()).is_err());
        assert!(tmp.is_dir(), "directory kept");
        assert_eq!(std::fs::read(&inner).unwrap(), b"inside");
        assert!(!path.exists(), "no state file");
        // Through the saver: reported, retried, no panic.
        let t0 = Instant::now();
        let mut s = Saver::new(path.clone(), &BurstMemory::new(), &LoadOutcome::Missing);
        assert!(!s.tick(&m, t0, false));
        assert!(s.failing);
        assert!(!s.tick(&m, t0 + BURST_STATE_SAVE_PERIOD, true), "retried");
        assert!(tmp.is_dir());
        assert_eq!(std::fs::read(&inner).unwrap(), b"inside");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn load_does_not_block_on_a_fifo() {
        use std::sync::mpsc;
        let d = scratch("fifo");
        let path = d.join(BURST_STATE_FILE_NAME);
        let status = std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .expect("mkfifo runs");
        assert!(status.success(), "mkfifo: {status}");
        let (tx, rx) = mpsc::channel();
        let p = path.clone();
        // No writer on the FIFO: a blocking open would never return.
        std::thread::spawn(move || {
            let opened = open_regular(&p).map(|_| ());
            let loaded = load(&p).1;
            let _ = tx.send((opened, loaded));
        });
        let (opened, loaded) = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the open blocked on the FIFO");
        assert_eq!(opened, Err("not a regular file".to_owned()));
        assert_eq!(
            loaded,
            LoadOutcome::Ignored("not a regular file".to_owned())
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_ignored_reason_is_bounded_and_escaped() {
        let d = scratch("reason");
        let path = d.join(BURST_STATE_FILE_NAME);
        let key: String = (0..9000)
            .map(|i| char::from(b'a' + u8::try_from(i % 26).unwrap()))
            .collect();
        let garbage: String = (0..8000)
            .map(|i| char::from(b"ab\x01\x07\x1b[c\x7f=\"\x00"[i % 11]))
            .collect();
        let cases = [
            ("long unknown key", format!("version = 1\n{key} = 1\n")),
            (
                "escape sequences in a quoted key",
                "version = 1\n\"\\u001b[31m\\n\" = 1\n".to_owned(),
            ),
            ("garbage line", format!("version = 1\n{garbage}\n")),
        ];
        for (what, text) in cases {
            std::fs::write(&path, &text).unwrap();
            let (m, outcome) = load(&path);
            assert!(m.is_empty());
            let LoadOutcome::Ignored(r) = outcome else {
                panic!("{what}: {outcome:?}");
            };
            assert!(
                r.len() <= BURST_STATE_REASON_MAX,
                "{what}: {} bytes",
                r.len()
            );
            assert!(
                r.bytes().all(|b| (0x20..=0x7e).contains(&b)),
                "{what}: not printable ASCII: {r:?}"
            );
            for w in r.as_bytes().windows(100) {
                let w = std::str::from_utf8(w).unwrap();
                assert!(!text.contains(w), "{what}: quotes the source: {r}");
            }
        }
        // The cut itself.
        let long = bounded_reason(&"x".repeat(1000));
        assert_eq!(long.len(), BURST_STATE_REASON_MAX);
        assert!(long.ends_with("..."));
        let exact = "y".repeat(BURST_STATE_REASON_MAX);
        assert_eq!(bounded_reason(&exact), exact, "not cut at the limit");
        assert_eq!(bounded_reason("a\u{1b}b"), "a\\u{1b}b");
        let _ = std::fs::remove_dir_all(&d);
    }
}
