//! Configuration schema, validation and command-line options (SPEC §3).
//!
//! Parsing is two-layered. The TOML text is parsed into a [`toml::Table`]
//! and a hand-written typed extractor takes each known key out of it. Keys
//! left over are unknown-key errors that carry their full dotted path. The
//! extractor reports every problem it finds, not just the first. The result
//! is a validated [`Config`]. The OS-dependent platform check is separate
//! ([`platform_check`]) and takes the OS as a parameter.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use toml::{Table, Value};

/// File name searched for when `--config` is absent.
const CONFIG_FILE_NAME: &str = "lanmixer.toml";

/// Supported stream/sink sample rates (SPEC §4.C). Local copy.
const RATE_SET: [i64; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

// ---------------------------------------------------------------------------
// Command line
// ---------------------------------------------------------------------------

/// lanmixer command-line options (SPEC §3.1).
#[derive(Debug, Parser)]
#[command(name = "lanmixer", version, about = "LAN audio mixer")]
pub struct Cli {
    /// Use this config file instead of searching the default locations.
    #[arg(long, value_name = "PATH")]
    pub config: Option<PathBuf>,
    /// Load and validate the config, print `ok` or the errors, then exit.
    #[arg(long, conflicts_with = "list_devices")]
    pub validate_config: bool,
    /// List the audio devices relevant to the role, then exit.
    #[arg(long)]
    pub list_devices: bool,
}

/// Operating systems the platform check distinguishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    /// Microsoft Windows.
    Windows,
    /// macOS.
    MacOs,
    /// Linux.
    Linux,
    /// Any other OS.
    Other,
}

impl Os {
    /// The OS this binary was compiled for.
    pub fn current() -> Os {
        if cfg!(target_os = "windows") {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::MacOs
        } else if cfg!(target_os = "linux") {
            Os::Linux
        } else {
            Os::Other
        }
    }
}

/// Environment inputs for config file lookup, injected so lookup is pure.
#[derive(Debug, Clone)]
pub struct LookupEnv {
    /// Target OS.
    pub os: Os,
    /// Current working directory.
    pub cwd: PathBuf,
    /// `%APPDATA%` (Windows).
    pub appdata: Option<PathBuf>,
    /// `$XDG_CONFIG_HOME` (Linux and others).
    pub xdg_config_home: Option<PathBuf>,
    /// `%LOCALAPPDATA%` (Windows; the default `server.state_dir`).
    pub localappdata: Option<PathBuf>,
    /// `$XDG_STATE_HOME` (Linux and others; the default
    /// `server.state_dir`).
    pub xdg_state_home: Option<PathBuf>,
    /// Home directory (`$HOME`).
    pub home: Option<PathBuf>,
}

impl LookupEnv {
    /// Read the real process environment.
    pub fn from_process() -> LookupEnv {
        let var = |k: &str| {
            std::env::var_os(k)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        LookupEnv {
            os: Os::current(),
            cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            appdata: var("APPDATA"),
            xdg_config_home: var("XDG_CONFIG_HOME"),
            localappdata: var("LOCALAPPDATA"),
            xdg_state_home: var("XDG_STATE_HOME"),
            home: var("HOME").or_else(|| var("USERPROFILE")),
        }
    }
}

/// Paths searched, in order, when `--config` is absent (SPEC §3.1).
pub fn config_candidates(env: &LookupEnv) -> Vec<PathBuf> {
    let mut out = vec![env.cwd.join(CONFIG_FILE_NAME)];
    let dir = match env.os {
        Os::Windows => env.appdata.as_ref().map(|a| a.join("lanmixer")),
        Os::MacOs => env.home.as_ref().map(|h| {
            h.join("Library")
                .join("Application Support")
                .join("lanmixer")
        }),
        Os::Linux | Os::Other => env
            .xdg_config_home
            .as_ref()
            // The XDG spec says a relative XDG_CONFIG_HOME must be ignored.
            .filter(|x| x.is_absolute())
            .map(|x| x.join("lanmixer"))
            .or_else(|| {
                env.home
                    .as_ref()
                    .map(|h| h.join(".config").join("lanmixer"))
            }),
    };
    if let Some(d) = dir {
        out.push(d.join(CONFIG_FILE_NAME));
    }
    out
}

/// The per-user state directory that `server.state_dir = "default"`
/// names (SPEC §3.1 "State directory"): `%LOCALAPPDATA%\lanmixer` on
/// Windows, `~/Library/Application Support/lanmixer` on macOS, and
/// `$XDG_STATE_HOME/lanmixer` (when absolute) else
/// `~/.local/state/lanmixer` elsewhere. `None` when the variable it needs
/// is missing.
#[must_use]
pub fn default_state_dir(env: &LookupEnv) -> Option<PathBuf> {
    match env.os {
        Os::Windows => env.localappdata.as_ref().map(|a| a.join("lanmixer")),
        Os::MacOs => env.home.as_ref().map(|h| {
            h.join("Library")
                .join("Application Support")
                .join("lanmixer")
        }),
        Os::Linux | Os::Other => env
            .xdg_state_home
            .as_ref()
            // As for XDG_CONFIG_HOME, a relative value is ignored.
            .filter(|x| x.is_absolute())
            .map(|x| x.join("lanmixer"))
            .or_else(|| {
                env.home
                    .as_ref()
                    .map(|h| h.join(".local").join("state").join("lanmixer"))
            }),
    }
}

/// Pick the first candidate for which `exists` is true. On failure returns
/// every path that was tried.
pub fn find_config(
    env: &LookupEnv,
    exists: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf, Vec<PathBuf>> {
    let candidates = config_candidates(env);
    match candidates.iter().find(|p| exists(p)) {
        Some(p) => Ok(p.clone()),
        None => Err(candidates),
    }
}

// ---------------------------------------------------------------------------
// Validated config
// ---------------------------------------------------------------------------

/// Runtime role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Mixer server.
    Server,
    /// Capture client.
    Client,
}

/// Validated configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// Selected role.
    pub role: Role,
    /// Keys shared by both roles.
    pub network: Network,
    /// Present iff `role == Role::Server`.
    pub server: Option<ServerConfig>,
    /// Present iff `role == Role::Client`.
    pub client: Option<ClientConfig>,
}

/// `[network]` keys common to both roles.
#[derive(Debug, Clone, PartialEq)]
pub struct Network {
    /// Address all sockets bind to.
    pub bind_ip: Ipv4Addr,
    /// Mark sockets DSCP EF.
    pub dscp_ef: bool,
}

/// Server output backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputBackend {
    /// WASAPI shared-mode render.
    Wasapi,
    /// WAV file test sink.
    Wav,
}

/// `[server]` plus the server-only `[network]` keys.
#[derive(Debug, Clone, PartialEq)]
pub struct ServerConfig {
    /// `network.control_port`.
    pub control_port: u16,
    /// `network.audio_port`.
    pub audio_port: u16,
    /// `network.mdns_enabled`.
    pub mdns_enabled: bool,
    /// `server.output_device`.
    pub output_device: String,
    /// `server.output_backend`.
    pub output_backend: OutputBackend,
    /// `server.target_latency_ms` (floor, optional).
    pub target_latency_ms: Option<f64>,
    /// `server.max_target_ms` (cap on the adaptive target, optional; SPEC
    /// §3.3, §5.6.4).
    pub max_target_ms: Option<f64>,
    /// `server.max_clients`.
    pub max_clients: u8,
    /// `server.master_gain_db`.
    pub master_gain_db: f64,
    /// `server.limiter_ceiling_db`.
    pub limiter_ceiling_db: f64,
    /// `server.api_bind` (loopback).
    pub api_bind: SocketAddrV4,
    /// `server.clients.<name>`.
    pub clients: BTreeMap<String, ClientDefaults>,
    /// `server.wav`; `Some` iff the backend is `wav`.
    pub wav: Option<WavConfig>,
    /// `server.state_dir`.
    pub state_dir: StateDir,
}

/// `server.state_dir`: where the burst memory's state file lives (SPEC
/// §3.1 "State directory", §5.6.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateDir {
    /// `"default"`: the per-user state directory ([`default_state_dir`]).
    /// Resolved only on the CLI path; the library entry points treat it as
    /// [`StateDir::None`].
    Default,
    /// `"none"`: no state file is read or written.
    None,
    /// A directory, used as given (relative to the working directory).
    Path(PathBuf),
}

impl StateDir {
    /// The state file in this directory: `Some` only for
    /// [`StateDir::Path`] (what the library entry points use).
    #[must_use]
    pub fn explicit_file(&self) -> Option<PathBuf> {
        match self {
            StateDir::Path(d) => Some(d.join(STATE_FILE_NAME)),
            StateDir::Default | StateDir::None => None,
        }
    }
}

/// The burst memory's state file name in `server.state_dir`.
pub const STATE_FILE_NAME: &str = "burst-memory.toml";

/// Saved per-client defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct ClientDefaults {
    /// Initial gain in dB.
    pub gain_db: f64,
    /// Initial mute state.
    pub muted: bool,
    /// Initial pan.
    pub pan: f64,
}

/// `[server.wav]` test sink.
#[derive(Debug, Clone, PartialEq)]
pub struct WavConfig {
    /// Output file path.
    pub path: String,
    /// Sink sample rate.
    pub sample_rate: u32,
    /// Render block size in frames.
    pub block_frames: u32,
}

/// Server endpoint a client connects to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerAddr {
    /// mDNS discovery (planned for 1.0).
    Auto,
    /// Fixed control endpoint.
    Addr(SocketAddrV4),
}

/// Client capture backend selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    /// Pick by OS.
    Auto,
    /// macOS Process Tap.
    ProcessTap,
    /// Windows WASAPI loopback.
    Loopback,
    /// Linux PipeWire virtual sink.
    PipewireSink,
    /// Test tone source.
    Mock,
}

/// `[client]` plus the client-only `[network]` keys.
#[derive(Debug, Clone, PartialEq)]
pub struct ClientConfig {
    /// `network.server_addr`.
    pub server_addr: ServerAddr,
    /// `client.name`.
    pub name: String,
    /// `client.packet_duration_ms` (1.0 or 2.0).
    pub packet_duration_ms: f64,
    /// `client.capture_mode`.
    pub capture_mode: CaptureMode,
    /// `client.capture_device`.
    pub capture_device: String,
    /// `client.mute_local_output`.
    pub mute_local_output: bool,
    /// `client.reconnect_backoff_ms`.
    pub reconnect_backoff_ms: u32,
    /// `client.mock`; `Some` iff `capture_mode` is `mock`.
    pub mock: Option<MockConfig>,
}

/// `[client.mock]` test source.
#[derive(Debug, Clone, PartialEq)]
pub struct MockConfig {
    /// Tone frequency.
    pub frequency_hz: f64,
    /// Tone peak level.
    pub level_dbfs: f64,
    /// Stream rate.
    pub sample_rate: u32,
    /// Channel count (1 or 2).
    pub channels: u8,
    /// Capture block size in frames.
    pub block_frames: u32,
    /// Clock error in ppm.
    pub drift_ppm: f64,
}

// ---------------------------------------------------------------------------
// Extractor
// ---------------------------------------------------------------------------

fn kind(v: &Value) -> &'static str {
    match v {
        Value::String(_) => "a string",
        Value::Integer(_) => "an integer",
        Value::Float(_) => "a float",
        Value::Boolean(_) => "a boolean",
        Value::Datetime(_) => "a datetime",
        Value::Array(_) => "an array",
        Value::Table(_) => "a table",
    }
}

/// `s` as a TOML basic string: quoted, with `"` and `\` escaped and control
/// characters written as `\b \t \n \f \r` or `\uXXXX`. Other characters
/// (including non-ASCII) are kept as is.
fn toml_basic_string(s: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A table being consumed. Keys are removed as they are read; whatever is
/// left in [`Reader::finish`] is unknown.
struct Reader {
    path: String,
    table: Table,
}

impl Reader {
    fn new(path: &str, table: Table) -> Reader {
        Reader {
            path: path.to_owned(),
            table,
        }
    }

    /// Dotted path of `key`. A key that is not a TOML bare key is quoted so
    /// the path stays unambiguous (`server.clients."a.b"`).
    fn key_path(&self, key: &str) -> String {
        let bare = !key.is_empty()
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
        let key = if bare {
            key.to_owned()
        } else {
            toml_basic_string(key)
        };
        if self.path.is_empty() {
            key
        } else {
            format!("{}.{}", self.path, key)
        }
    }

    fn has(&self, key: &str) -> bool {
        self.table.contains_key(key)
    }

    /// Remove `key` without type checking (used for forbidden keys).
    fn discard(&mut self, key: &str) -> bool {
        self.table.remove(key).is_some()
    }

    fn mismatch(&self, key: &str, want: &str, v: &Value, e: &mut Vec<String>) {
        e.push(format!(
            "{}: expected {want}, found {}",
            self.key_path(key),
            kind(v)
        ));
    }

    fn string(&mut self, key: &str, e: &mut Vec<String>) -> Option<String> {
        match self.table.remove(key)? {
            Value::String(s) => Some(s),
            other => {
                self.mismatch(key, "a string", &other, e);
                None
            }
        }
    }

    fn string_len(
        &mut self,
        key: &str,
        min: usize,
        max: usize,
        e: &mut Vec<String>,
    ) -> Option<String> {
        let s = self.string(key, e)?;
        let n = s.chars().count();
        if (min..=max).contains(&n) {
            Some(s)
        } else {
            e.push(format!(
                "{}: length {n} is out of range {min}..={max}",
                self.key_path(key)
            ));
            None
        }
    }

    fn bool(&mut self, key: &str, e: &mut Vec<String>) -> Option<bool> {
        match self.table.remove(key)? {
            Value::Boolean(b) => Some(b),
            other => {
                self.mismatch(key, "a boolean", &other, e);
                None
            }
        }
    }

    fn int(&mut self, key: &str, lo: i64, hi: i64, e: &mut Vec<String>) -> Option<i64> {
        match self.table.remove(key)? {
            Value::Integer(i) if (lo..=hi).contains(&i) => Some(i),
            Value::Integer(i) => {
                e.push(format!(
                    "{}: {i} is out of range {lo}..={hi}",
                    self.key_path(key)
                ));
                None
            }
            other => {
                self.mismatch(key, "an integer", &other, e);
                None
            }
        }
    }

    /// Float key: TOML floats and integers are accepted. NaN and infinities
    /// fall outside every range and are rejected.
    fn float(&mut self, key: &str, lo: f64, hi: f64, e: &mut Vec<String>) -> Option<f64> {
        let v = match self.table.remove(key)? {
            Value::Float(f) => f,
            Value::Integer(i) => i as f64,
            other => {
                self.mismatch(key, "a float", &other, e);
                return None;
            }
        };
        if (lo..=hi).contains(&v) {
            Some(v)
        } else {
            e.push(format!(
                "{}: {v:?} is out of range {lo:?}..={hi:?}",
                self.key_path(key)
            ));
            None
        }
    }

    fn table(&mut self, key: &str, e: &mut Vec<String>) -> Option<Reader> {
        match self.table.remove(key)? {
            Value::Table(t) => Some(Reader::new(&self.key_path(key), t)),
            other => {
                self.mismatch(key, "a table", &other, e);
                None
            }
        }
    }

    fn finish(self, e: &mut Vec<String>) {
        for k in self.table.keys() {
            e.push(format!("{}: unknown key", self.key_path(k)));
        }
    }
}

/// Parse `"IPv4:port"` with a port in 1..=65535.
fn parse_socket_addr(s: &str) -> Result<SocketAddrV4, String> {
    let (ip, port) = s
        .rsplit_once(':')
        .ok_or_else(|| format!("{s:?} is not of the form \"IPv4:port\""))?;
    let ip: Ipv4Addr = ip
        .parse()
        .map_err(|_| format!("{ip:?} is not a valid IPv4 address"))?;
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("{port:?} is not a valid port"));
    }
    match port.parse::<u16>() {
        Ok(p) if p >= 1 => Ok(SocketAddrV4::new(ip, p)),
        _ => Err(format!("port {port} is out of range 1..=65535")),
    }
}

fn valid_client_name(s: &str) -> bool {
    let n = s.chars().count();
    (1..=32).contains(&n)
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

const NAME_RULE: &str = "1-32 characters from [A-Za-z0-9._-]";

fn read_name(r: &mut Reader, key: &str, e: &mut Vec<String>) -> Option<String> {
    let s = r.string(key, e)?;
    if valid_client_name(&s) {
        Some(s)
    } else {
        e.push(format!(
            "{}: {s:?} is not a valid client name ({NAME_RULE})",
            r.key_path(key)
        ));
        None
    }
}

/// Sample rate from the §4.C set.
fn read_rate(r: &mut Reader, key: &str, default: i64, e: &mut Vec<String>) -> Option<u32> {
    let path = r.key_path(key);
    if !r.has(key) {
        return u32::try_from(default).ok();
    }
    match r.table.remove(key) {
        Some(Value::Integer(i)) if RATE_SET.contains(&i) => u32::try_from(i).ok(),
        Some(Value::Integer(i)) => {
            e.push(format!(
                "{path}: {i} is not a supported rate (one of {RATE_SET:?})"
            ));
            None
        }
        Some(other) => {
            e.push(format!(
                "{path}: expected an integer, found {}",
                kind(&other)
            ));
            None
        }
        None => None,
    }
}

/// `block_frames`: 16..=4096 and at most 40 ms at `rate`.
fn read_block_frames(r: &mut Reader, rate: Option<u32>, e: &mut Vec<String>) -> Option<u32> {
    let path = r.key_path("block_frames");
    if !r.has("block_frames") {
        return Some(480);
    }
    let v = r.int("block_frames", 16, 4096, e)?;
    let rate = i64::from(rate?);
    // block_frames / rate <= 0.040 s, in integers.
    if v * 1000 > rate * 40 {
        e.push(format!(
            "{path}: {v} exceeds 40 ms at {rate} Hz (at most {})",
            rate * 40 / 1000
        ));
        return None;
    }
    u32::try_from(v).ok()
}

fn read_wav(mut r: Reader, e: &mut Vec<String>) -> Option<WavConfig> {
    let had_path = r.has("path");
    let path = match r.string("path", e) {
        Some(p) if p.is_empty() => {
            e.push(format!("{}: must not be empty", r.key_path("path")));
            None
        }
        Some(p) => Some(p),
        None => {
            if !had_path {
                e.push(format!("{}: required", r.key_path("path")));
            }
            None
        }
    };
    let sample_rate = read_rate(&mut r, "sample_rate", 48_000, e);
    let block_frames = read_block_frames(&mut r, sample_rate, e);
    r.finish(e);
    Some(WavConfig {
        path: path?,
        sample_rate: sample_rate?,
        block_frames: block_frames?,
    })
}

fn read_mock(mut r: Reader, e: &mut Vec<String>) -> Option<MockConfig> {
    let p = r.has("frequency_hz");
    let frequency_hz = with_default(p, r.float("frequency_hz", 1.0, 20_000.0, e), 997.0);
    let p = r.has("level_dbfs");
    let level_dbfs = with_default(p, r.float("level_dbfs", -120.0, 0.0, e), -20.0);
    let sample_rate = read_rate(&mut r, "sample_rate", 48_000, e);
    let p = r.has("channels");
    let channels = with_default(p, r.int("channels", 1, 2, e), 2);
    let block_frames = read_block_frames(&mut r, sample_rate, e);
    let p = r.has("drift_ppm");
    let drift_ppm = with_default(p, r.float("drift_ppm", -1000.0, 1000.0, e), 0.0);
    r.finish(e);
    Some(MockConfig {
        frequency_hz: frequency_hz?,
        level_dbfs: level_dbfs?,
        sample_rate: sample_rate?,
        channels: u8::try_from(channels?).ok()?,
        block_frames: block_frames?,
        drift_ppm: drift_ppm?,
    })
}

fn with_default<T>(present: bool, got: Option<T>, default: T) -> Option<T> {
    if present { got } else { Some(default) }
}

impl Config {
    /// Parse and validate config text. Returns every error found.
    pub fn parse(text: &str) -> Result<Config, Vec<String>> {
        let table: Table = text
            .parse()
            .map_err(|err: toml::de::Error| vec![format!("invalid TOML: {err}")])?;
        Config::from_table(table)
    }

    fn from_table(table: Table) -> Result<Config, Vec<String>> {
        let mut e: Vec<String> = Vec::new();
        let mut root = Reader::new("", table);

        let had_role = root.has("role");
        let role = match root.string("role", &mut e) {
            Some(s) if s == "server" => Some(Role::Server),
            Some(s) if s == "client" => Some(Role::Client),
            Some(s) => {
                e.push(format!("role: {s:?} is not one of \"server\", \"client\""));
                None
            }
            None => {
                if !had_role {
                    e.push("role: required".to_owned());
                }
                None
            }
        };

        let had_network = root.has("network");
        let network = root.table("network", &mut e);
        if network.is_none() && !had_network {
            e.push("network: required table is missing".to_owned());
        }
        let had_server = root.has("server");
        let server_reader = root.table("server", &mut e);
        let had_client = root.has("client");
        let client_reader = root.table("client", &mut e);
        root.finish(&mut e);

        let Some(role) = role else {
            // Role-dependent checks are meaningless without a role. Still
            // type-check every `[network]` key, flag unknown keys against the
            // union of both roles' keys, and validate whichever role tables
            // are present.
            let mut bind_ip = None;
            let mut control_port = None;
            let mut audio_port = None;
            let mut mdns = None;
            let mut server_addr = None;
            if let Some(mut n) = network {
                bind_ip = read_bind_ip(&mut n, &mut e);
                n.bool("dscp_ef", &mut e);
                control_port = read_port(&mut n, "control_port", 55_101, &mut e);
                audio_port = read_port(&mut n, "audio_port", 55_100, &mut e);
                let present = n.has("mdns_enabled");
                mdns = with_default(present, n.bool("mdns_enabled", &mut e), true);
                if n.has("server_addr") {
                    server_addr = read_server_addr(&mut n, &mut e);
                }
                n.finish(&mut e);
            }
            if let Some(r) = server_reader {
                read_server(r, bind_ip, control_port, audio_port, mdns, &mut e);
            }
            if let Some(r) = client_reader {
                read_client(r, server_addr, &mut e);
            }
            return Err(e);
        };

        let (this, other_name, this_name) = match role {
            Role::Server => (Role::Server, "client", "server"),
            Role::Client => (Role::Client, "server", "client"),
        };
        let (own_reader, other_reader, had_own) = match role {
            Role::Server => (server_reader, client_reader, had_server),
            Role::Client => (client_reader, server_reader, had_client),
        };
        if let Some(r) = &other_reader {
            e.push(format!(
                "{other_name}: not allowed when role = \"{this_name}\""
            ));
            // Name each key too, so a server-only key such as
            // `server.max_target_ms` in a client config is named.
            for key in r.table.keys() {
                e.push(format!(
                    "{}: only valid when role = \"{other_name}\"",
                    r.key_path(key)
                ));
            }
        }
        if own_reader.is_none() && !had_own {
            e.push(format!(
                "{this_name}: required table is missing when role = \"{this_name}\""
            ));
        }

        let mut net = network;
        let bind_ip = net.as_mut().and_then(|n| read_bind_ip(n, &mut e));
        let dscp_ef = net.as_mut().map(|n| {
            let present = n.has("dscp_ef");
            with_default(present, n.bool("dscp_ef", &mut e), true)
        });

        let mut server = None;
        let mut client = None;
        match this {
            Role::Server => {
                let mut control_port = None;
                let mut audio_port = None;
                let mut mdns = None;
                if let Some(n) = net.as_mut() {
                    if n.discard("server_addr") {
                        e.push(format!(
                            "{}: only valid when role = \"client\"",
                            n.key_path("server_addr")
                        ));
                    }
                    control_port = read_port(n, "control_port", 55_101, &mut e);
                    audio_port = read_port(n, "audio_port", 55_100, &mut e);
                    let present = n.has("mdns_enabled");
                    mdns = with_default(present, n.bool("mdns_enabled", &mut e), true);
                }
                if let Some(n) = net.take() {
                    n.finish(&mut e);
                }
                if let Some(r) = own_reader {
                    server = read_server(r, bind_ip, control_port, audio_port, mdns, &mut e);
                }
            }
            Role::Client => {
                let mut server_addr = None;
                if let Some(n) = net.as_mut() {
                    for k in ["control_port", "audio_port", "mdns_enabled"] {
                        if n.discard(k) {
                            e.push(format!(
                                "{}: only valid when role = \"server\"",
                                n.key_path(k)
                            ));
                        }
                    }
                    server_addr = read_server_addr(n, &mut e);
                }
                if let Some(n) = net.take() {
                    n.finish(&mut e);
                }
                if let Some(r) = own_reader {
                    client = read_client(r, server_addr, &mut e);
                }
            }
        }

        if !e.is_empty() {
            return Err(e);
        }
        match (bind_ip, dscp_ef.flatten()) {
            (Some(bind_ip), Some(dscp_ef)) => Ok(Config {
                role,
                network: Network { bind_ip, dscp_ef },
                server,
                client,
            }),
            _ => Err(e),
        }
    }
}

fn read_bind_ip(n: &mut Reader, e: &mut Vec<String>) -> Option<Ipv4Addr> {
    let path = n.key_path("bind_ip");
    let had = n.has("bind_ip");
    let s = n.string("bind_ip", e);
    let Some(s) = s else {
        if !had {
            e.push(format!("{path}: required"));
        }
        return None;
    };
    let ip: Ipv4Addr = match s.parse() {
        Ok(ip) => ip,
        Err(_) => {
            e.push(format!("{path}: {s:?} is not a valid IPv4 address"));
            return None;
        }
    };
    check_unicast(&path, ip, e)
}

/// Accepts only unicast or loopback addresses, pushing an error otherwise.
fn check_unicast(path: &str, ip: Ipv4Addr, e: &mut Vec<String>) -> Option<Ipv4Addr> {
    if ip.is_unspecified() {
        e.push(format!("{path}: 0.0.0.0 is not allowed"));
    } else if ip.is_multicast() {
        e.push(format!("{path}: {ip} is a multicast address"));
    } else if ip.is_broadcast() {
        e.push(format!("{path}: {ip} is a broadcast address"));
    } else if ip.octets()[0] == 0 || ip.octets()[0] >= 240 {
        e.push(format!(
            "{path}: {ip} is not a unicast or loopback address (first octet 0 or 240+)"
        ));
    } else {
        return Some(ip);
    }
    None
}

fn read_port(n: &mut Reader, key: &str, default: i64, e: &mut Vec<String>) -> Option<u16> {
    let present = n.has(key);
    let got = n.int(key, 1, 65_535, e);
    u16::try_from(with_default(present, got, default)?).ok()
}

fn read_server_addr(n: &mut Reader, e: &mut Vec<String>) -> Option<ServerAddr> {
    let path = n.key_path("server_addr");
    let had = n.has("server_addr");
    let Some(s) = n.string("server_addr", e) else {
        if !had {
            e.push(format!("{path}: required"));
        }
        return None;
    };
    if s == "auto" {
        return Some(ServerAddr::Auto);
    }
    match parse_socket_addr(&s) {
        Ok(a) => check_unicast(&path, *a.ip(), e).map(|_| ServerAddr::Addr(a)),
        Err(m) => {
            e.push(format!("{path}: {m} (expected \"IPv4:port\" or \"auto\")"));
            None
        }
    }
}

fn read_server(
    mut r: Reader,
    bind_ip: Option<Ipv4Addr>,
    control_port: Option<u16>,
    audio_port: Option<u16>,
    mdns_enabled: Option<bool>,
    e: &mut Vec<String>,
) -> Option<ServerConfig> {
    let present = r.has("output_device");
    let output_device = with_default(
        present,
        r.string_len("output_device", 1, 256, e),
        "default".to_owned(),
    );

    let backend_path = r.key_path("output_backend");
    let present = r.has("output_backend");
    let output_backend = if present {
        match r.string("output_backend", e).as_deref() {
            Some("wasapi") => Some(OutputBackend::Wasapi),
            Some("wav") => Some(OutputBackend::Wav),
            Some(other) => {
                e.push(format!(
                    "{backend_path}: {other:?} is not one of \"wasapi\", \"wav\""
                ));
                None
            }
            None => None,
        }
    } else {
        Some(OutputBackend::Wasapi)
    };

    let present = r.has("target_latency_ms");
    let target_latency_ms = if present {
        r.float("target_latency_ms", 2.0, 50.0, e).map(Some)
    } else {
        Some(None)
    };
    let present = r.has("max_target_ms");
    let mut max_target_ms = if present {
        r.float("max_target_ms", 10.0, 120.0, e).map(Some)
    } else {
        Some(None)
    };
    if let (Some(Some(cap)), Some(Some(floor))) = (max_target_ms, target_latency_ms)
        && cap < floor
    {
        e.push(format!(
            "{}: {cap:?} is below server.target_latency_ms ({floor:?})",
            r.key_path("max_target_ms")
        ));
        max_target_ms = None;
    }

    let present = r.has("max_clients");
    let max_clients = with_default(present, r.int("max_clients", 1, 16, e), 8);
    let present = r.has("master_gain_db");
    let master_gain_db = with_default(present, r.float("master_gain_db", -60.0, 6.0, e), 0.0);
    let present = r.has("limiter_ceiling_db");
    let limiter_ceiling_db =
        with_default(present, r.float("limiter_ceiling_db", -20.0, 0.0, e), -0.3);

    let api_path = r.key_path("api_bind");
    let present = r.has("api_bind");
    let api_bind = if present {
        match r.string("api_bind", e) {
            Some(s) => match parse_socket_addr(&s) {
                Ok(a) if !a.ip().is_loopback() => {
                    e.push(format!("{api_path}: {} is not a loopback address", a.ip()));
                    None
                }
                Ok(a) => match (bind_ip, control_port) {
                    (Some(ip), Some(p)) if SocketAddrV4::new(ip, p) == a => {
                        e.push(format!(
                            "{api_path}: must not equal network.bind_ip:network.control_port ({a})"
                        ));
                        None
                    }
                    _ => Some(a),
                },
                Err(m) => {
                    e.push(format!("{api_path}: {m} (expected \"IPv4:port\")"));
                    None
                }
            },
            None => None,
        }
    } else {
        let a = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 55_102);
        if matches!((bind_ip, control_port), (Some(ip), Some(p)) if SocketAddrV4::new(ip, p) == a) {
            e.push(format!(
                "{api_path}: default {a} equals network.bind_ip:network.control_port"
            ));
            None
        } else {
            Some(a)
        }
    };

    let mut clients = BTreeMap::new();
    if let Some(mut cr) = r.table("clients", e) {
        let names: Vec<String> = cr.table.keys().cloned().collect();
        for name in names {
            let Some(mut one) = cr.table(&name, e) else {
                continue;
            };
            let path = one.path.clone();
            let present = one.has("gain_db");
            let gain_db = with_default(present, one.float("gain_db", -60.0, 12.0, e), 0.0);
            let present = one.has("muted");
            let muted = with_default(present, one.bool("muted", e), false);
            let present = one.has("pan");
            let pan = with_default(present, one.float("pan", -1.0, 1.0, e), 0.0);
            one.finish(e);
            if !valid_client_name(&name) {
                e.push(format!(
                    "{path}: {name:?} is not a valid client name ({NAME_RULE})"
                ));
                continue;
            }
            if let (Some(gain_db), Some(muted), Some(pan)) = (gain_db, muted, pan) {
                clients.insert(
                    name,
                    ClientDefaults {
                        gain_db,
                        muted,
                        pan,
                    },
                );
            }
        }
        cr.finish(e);
    }

    let present = r.has("state_dir");
    let state_dir = with_default(
        present,
        r.string_len("state_dir", 1, 1024, e)
            .map(|s| match s.as_str() {
                "default" => StateDir::Default,
                "none" => StateDir::None,
                _ => StateDir::Path(PathBuf::from(s)),
            }),
        StateDir::Default,
    );

    let had_wav = r.has("wav");
    let wav_reader = r.table("wav", e);
    let wav = match (output_backend, wav_reader) {
        (Some(OutputBackend::Wav), Some(w)) => read_wav(w, e),
        (Some(OutputBackend::Wav), None) => {
            if !had_wav {
                e.push("server.wav: required when server.output_backend = \"wav\"".to_owned());
            }
            None
        }
        (Some(OutputBackend::Wasapi), Some(_)) => {
            e.push("server.wav: not allowed unless server.output_backend = \"wav\"".to_owned());
            None
        }
        _ => None,
    };
    r.finish(e);

    Some(ServerConfig {
        control_port: control_port?,
        audio_port: audio_port?,
        mdns_enabled: mdns_enabled?,
        output_device: output_device?,
        output_backend: output_backend?,
        target_latency_ms: target_latency_ms?,
        max_target_ms: max_target_ms?,
        max_clients: u8::try_from(max_clients?).ok()?,
        master_gain_db: master_gain_db?,
        limiter_ceiling_db: limiter_ceiling_db?,
        api_bind: api_bind?,
        clients,
        wav: match output_backend? {
            OutputBackend::Wav => Some(wav?),
            OutputBackend::Wasapi => None,
        },
        state_dir: state_dir?,
    })
}

fn read_client(
    mut r: Reader,
    server_addr: Option<ServerAddr>,
    e: &mut Vec<String>,
) -> Option<ClientConfig> {
    let name_present = r.has("name");
    let name = read_name(&mut r, "name", e);
    if name.is_none() && !name_present {
        e.push(format!("{}: required", r.key_path("name")));
    }

    let pd_path = r.key_path("packet_duration_ms");
    let present = r.has("packet_duration_ms");
    let packet_duration_ms = if present {
        r.float("packet_duration_ms", 1.0, 2.0, e).and_then(|v| {
            if v == 1.0 || v == 2.0 {
                Some(v)
            } else {
                e.push(format!("{pd_path}: {v:?} must be exactly 1.0 or 2.0"));
                None
            }
        })
    } else {
        Some(1.0)
    };

    let mode_path = r.key_path("capture_mode");
    let present = r.has("capture_mode");
    let capture_mode = if present {
        match r.string("capture_mode", e).as_deref() {
            Some("auto") => Some(CaptureMode::Auto),
            Some("process_tap") => Some(CaptureMode::ProcessTap),
            Some("loopback") => Some(CaptureMode::Loopback),
            Some("pipewire_sink") => Some(CaptureMode::PipewireSink),
            Some("mock") => Some(CaptureMode::Mock),
            Some(other) => {
                e.push(format!(
                    "{mode_path}: {other:?} is not one of \"auto\", \"process_tap\", \
                     \"loopback\", \"pipewire_sink\", \"mock\""
                ));
                None
            }
            None => None,
        }
    } else {
        Some(CaptureMode::Auto)
    };

    let present = r.has("capture_device");
    let capture_device = with_default(
        present,
        r.string_len("capture_device", 1, 256, e),
        "default".to_owned(),
    );
    let present = r.has("mute_local_output");
    let mute_local_output = with_default(present, r.bool("mute_local_output", e), false);
    let present = r.has("reconnect_backoff_ms");
    let reconnect_backoff_ms =
        with_default(present, r.int("reconnect_backoff_ms", 100, 5000, e), 500);

    let mock_reader = r.table("mock", e);
    let mock = match (capture_mode, mock_reader) {
        (Some(CaptureMode::Mock), Some(m)) => read_mock(m, e),
        (Some(CaptureMode::Mock), None) => read_mock(Reader::new("client.mock", Table::new()), e),
        (Some(_), Some(_)) => {
            e.push("client.mock: not allowed unless client.capture_mode = \"mock\"".to_owned());
            None
        }
        _ => None,
    };
    r.finish(e);

    Some(ClientConfig {
        server_addr: server_addr?,
        name: name?,
        packet_duration_ms: packet_duration_ms?,
        capture_mode: capture_mode?,
        capture_device: capture_device?,
        mute_local_output: mute_local_output?,
        reconnect_backoff_ms: u32::try_from(reconnect_backoff_ms?).ok()?,
        mock: match capture_mode? {
            CaptureMode::Mock => Some(mock?),
            _ => None,
        },
    })
}

// ---------------------------------------------------------------------------
// Platform check
// ---------------------------------------------------------------------------

/// Result of [`platform_check`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PlatformReport {
    /// Fatal problems (exit code 2).
    pub errors: Vec<String>,
    /// Non-fatal notes.
    pub warnings: Vec<String>,
}

/// OS-dependent checks, run after schema validation (SPEC §3.2). `os` is a
/// parameter so every branch is testable on every OS.
pub fn platform_check(cfg: &Config, os: Os) -> PlatformReport {
    let mut rep = PlatformReport::default();
    if let Some(s) = &cfg.server
        && s.output_backend == OutputBackend::Wasapi
        && os != Os::Windows
    {
        rep.errors
            .push("server.output_backend: \"wasapi\" is only supported on Windows".to_owned());
    }
    if let Some(c) = &cfg.client {
        let (mode, needs, needs_name) = match c.capture_mode {
            CaptureMode::Loopback => ("loopback", Os::Windows, "Windows"),
            CaptureMode::ProcessTap => ("process_tap", Os::MacOs, "macOS"),
            CaptureMode::PipewireSink => ("pipewire_sink", Os::Linux, "Linux"),
            CaptureMode::Auto => ("auto", os, ""),
            CaptureMode::Mock => ("mock", os, ""),
        };
        if c.capture_mode == CaptureMode::Auto && os == Os::Other {
            rep.errors
                .push("client.capture_mode: \"auto\" has no capture backend on this OS".to_owned());
        } else if needs != os {
            rep.errors.push(format!(
                "client.capture_mode: \"{mode}\" is only supported on {needs_name}"
            ));
        }
        if c.mute_local_output && os != Os::MacOs {
            rep.warnings
                .push("client.mute_local_output: ignored on this OS (macOS only)".to_owned());
        }
        if os == Os::MacOs && c.capture_device != "default" {
            rep.warnings
                .push("client.capture_device: ignored on macOS".to_owned());
        }
    }
    rep
}

// ---------------------------------------------------------------------------
// CLI driver
// ---------------------------------------------------------------------------

/// Run the CLI against the real process environment. Exit codes follow
/// SPEC §3.1: 0 success, 1 runtime failure, 2 invalid config.
pub fn run(cli: Cli) -> ExitCode {
    let env = LookupEnv::from_process();
    let code = execute(&cli, &env, &mut std::io::stdout(), &mut std::io::stderr());
    ExitCode::from(code)
}

/// Testable driver with injected environment and output streams.
pub fn execute(cli: &Cli, env: &LookupEnv, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let path = match &cli.config {
        Some(p) => p.clone(),
        None => match find_config(env, &|p| p.is_file()) {
            Ok(p) => p,
            Err(tried) => {
                let _ = writeln!(err, "error: no config file found; paths tried:");
                for p in tried {
                    let _ = writeln!(err, "  {}", p.display());
                }
                return 2;
            }
        },
    };
    let text = match std::fs::read(&path)
        .map_err(|x| x.to_string())
        .and_then(|b| String::from_utf8(b).map_err(|x| x.to_string()))
    {
        Ok(t) => t,
        Err(m) => {
            let _ = writeln!(err, "error: cannot read config {}: {m}", path.display());
            return 2;
        }
    };
    let cfg = match Config::parse(&text) {
        Ok(c) => c,
        Err(errors) => {
            for m in errors {
                let _ = writeln!(err, "error: {m}");
            }
            return 2;
        }
    };
    let report = platform_check(&cfg, env.os);
    for m in &report.warnings {
        let _ = writeln!(err, "warning: {m}");
    }
    if !report.errors.is_empty() {
        for m in &report.errors {
            let _ = writeln!(err, "error: {m}");
        }
        return 2;
    }
    if cli.validate_config {
        let _ = writeln!(out, "ok");
        0
    } else if cli.list_devices {
        list_devices(&cfg, env.os, out, err)
    } else {
        match cfg.role {
            Role::Server => crate::server::runtime::run_cli(&cfg, env, err),
            Role::Client => crate::client::run_role(&cfg, err),
        }
    }
}

/// `--list-devices` (SPEC §3.1), after the config was loaded and checked:
/// the active render endpoints on Windows, a "no audio devices" line for
/// the test backends, the M1 stub line elsewhere.
fn list_devices(cfg: &Config, os: Os, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    /// What the config selects: a backend that uses no device (named by
    /// its key and value), the render endpoints under a heading, or
    /// nothing to list here.
    enum Listing {
        NoDevice {
            key: &'static str,
            value: &'static str,
        },
        Render(&'static str),
        Unsupported,
    }
    let listing = match (&cfg.server, &cfg.client) {
        (Some(s), _) => match s.output_backend {
            OutputBackend::Wav => Listing::NoDevice {
                key: "server.output_backend",
                value: "wav",
            },
            OutputBackend::Wasapi => Listing::Render("render endpoints (server.output_device):"),
        },
        (_, Some(c)) => match c.capture_mode {
            CaptureMode::Mock => Listing::NoDevice {
                key: "client.capture_mode",
                value: "mock",
            },
            CaptureMode::Auto | CaptureMode::Loopback if os == Os::Windows => {
                Listing::Render("render endpoints (client.capture_device, loopback):")
            }
            _ => Listing::Unsupported,
        },
        _ => Listing::Unsupported,
    };
    match listing {
        Listing::NoDevice { key, value } => {
            let _ = writeln!(out, "no audio devices: {key} = \"{value}\" uses no device");
            0
        }
        Listing::Render(heading) => list_render_devices(heading, out, err),
        Listing::Unsupported => {
            let _ = writeln!(out, "not supported on this platform/backend");
            0
        }
    }
}

#[cfg(windows)]
fn list_render_devices(heading: &str, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match lanmixer_audio::win_devices::list_render_endpoints() {
        Ok(list) => {
            let _ = out.write_all(lanmixer_audio::format_listing(heading, &list).as_bytes());
            0
        }
        Err(e) => {
            let _ = writeln!(err, "error: {e}");
            1
        }
    }
}

#[cfg(not(windows))]
fn list_render_devices(_heading: &str, out: &mut dyn Write, _err: &mut dyn Write) -> u8 {
    let _ = writeln!(out, "not supported on this platform/backend");
    0
}

/// Parse CLI arguments (for tests and `main`).
pub fn parse_cli<I, T>(args: I) -> Result<Cli, clap::Error>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    Cli::try_parse_from(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVER: &str = include_str!("../../../config/server.example.toml");
    const CLIENT: &str = include_str!("../../../config/client.example.toml");

    fn errs(text: &str) -> Vec<String> {
        Config::parse(text).expect_err("expected errors")
    }

    fn has(errors: &[String], needle: &str) -> bool {
        errors.iter().any(|m| m.contains(needle))
    }

    fn server_with(extra_server: &str) -> String {
        format!("role = \"server\"\n[network]\nbind_ip = \"10.0.10.1\"\n[server]\n{extra_server}\n")
    }

    fn client_with(extra_client: &str) -> String {
        let name = if extra_client.starts_with("name") {
            ""
        } else {
            "name = \"c\"\n"
        };
        format!(
            "role = \"client\"\n[network]\nbind_ip = \"10.0.10.2\"\nserver_addr = \"auto\"\n[client]\n{name}{extra_client}\n"
        )
    }

    #[test]
    fn examples_parse_on_every_os() {
        let s = Config::parse(SERVER).unwrap();
        assert_eq!(s.role, Role::Server);
        let c = Config::parse(CLIENT).unwrap();
        assert_eq!(c.role, Role::Client);
        let srv = s.server.unwrap();
        assert_eq!(srv.clients.len(), 3);
        assert_eq!(srv.clients["linux-d"].gain_db, -3.0);
        assert_eq!(srv.target_latency_ms, None);
    }

    #[test]
    fn missing_role_is_the_only_error_in_examples() {
        for example in [SERVER, CLIENT] {
            let text: String = example
                .lines()
                .filter(|l| !l.starts_with("role"))
                .map(|l| format!("{l}\n"))
                .collect();
            assert_eq!(errs(&text), ["role: required"]);
        }
    }

    #[test]
    fn toml_basic_string_escaping() {
        assert_eq!(toml_basic_string("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(
            toml_basic_string("\u{8}\t\n\u{c}\r\u{1}\u{7f}é"),
            "\"\\b\\t\\n\\f\\r\\u0001\\u007Fé\""
        );
    }

    #[test]
    fn unknown_keys_full_paths() {
        let cases = [
            (
                "bogus = 1\nrole = \"server\"\n[network]\nbind_ip = \"10.0.0.1\"\n[server]\n",
                "bogus",
            ),
            (
                "role = \"server\"\n[network]\nbind_ip = \"10.0.0.1\"\nx = 1\n[server]\n",
                "network.x",
            ),
            (
                "role = \"server\"\n[network]\nbind_ip = \"10.0.0.1\"\n[server]\nsilence_gate_db = -60\n",
                "server.silence_gate_db",
            ),
            (
                "role = \"server\"\n[network]\nbind_ip = \"10.0.0.1\"\n[server]\n[server.clients.a]\nzz = 1\n",
                "server.clients.a.zz",
            ),
            (
                "role = \"server\"\n[network]\nbind_ip = \"10.0.0.1\"\n[server]\noutput_backend = \"wav\"\n[server.wav]\npath = \"x\"\nq = 1\n",
                "server.wav.q",
            ),
        ];
        for (text, key) in cases {
            let e = errs(text);
            assert!(e.contains(&format!("{key}: unknown key")), "{key}: {e:?}");
        }
        let e = errs(&client_with("zz = 1"));
        assert!(e.contains(&"client.zz: unknown key".to_owned()), "{e:?}");
        let e = errs(&client_with(
            "capture_mode = \"mock\"\n[client.mock]\nzz = 1",
        ));
        assert!(
            e.contains(&"client.mock.zz: unknown key".to_owned()),
            "{e:?}"
        );
    }

    #[test]
    fn role_mismatch_and_other_role_keys() {
        let e =
            errs("role = \"server\"\n[network]\nbind_ip = \"10.0.0.1\"\n[client]\nname = \"a\"\n");
        assert!(has(&e, "client: not allowed"), "{e:?}");
        assert!(has(&e, "server: required"), "{e:?}");
        let e = errs(
            "role = \"server\"\n[network]\nbind_ip = \"10.0.0.1\"\nserver_addr = \"auto\"\n[server]\n",
        );
        assert!(has(
            &e,
            "network.server_addr: only valid when role = \"client\""
        ));
        let e = errs(
            "role = \"client\"\n[network]\nbind_ip = \"10.0.0.1\"\nserver_addr = \"auto\"\ncontrol_port = 5\nmdns_enabled = true\n[client]\nname = \"a\"\n",
        );
        assert!(has(
            &e,
            "network.control_port: only valid when role = \"server\""
        ));
        assert!(has(&e, "network.mdns_enabled: only valid"));
        let e = errs("[network]\nbind_ip = \"10.0.0.1\"\n");
        assert!(has(&e, "role: required"));
        // c11f29: a server-only key under role = "client" is named.
        let e = errs(
            "role = \"client\"\n[network]\nbind_ip = \"10.0.0.1\"\nserver_addr = \"auto\"\n[client]\nname = \"a\"\n[server]\nmax_target_ms = 30.0\n",
        );
        assert!(has(&e, "server: not allowed"), "{e:?}");
        assert!(
            has(
                &e,
                "server.max_target_ms: only valid when role = \"server\""
            ),
            "{e:?}"
        );
    }

    #[test]
    fn max_target_ms_is_optional_and_not_below_the_floor() {
        let c = Config::parse(&server_with("")).unwrap();
        assert_eq!(c.server.unwrap().max_target_ms, None);
        let c = Config::parse(&server_with("max_target_ms = 30.0")).unwrap();
        assert_eq!(c.server.unwrap().max_target_ms, Some(30.0));
        // Equal to the floor is accepted; below it is an error naming the key.
        let c = Config::parse(&server_with("target_latency_ms = 20\nmax_target_ms = 20")).unwrap();
        assert_eq!(c.server.unwrap().max_target_ms, Some(20.0));
        let e = errs(&server_with("target_latency_ms = 20.5\nmax_target_ms = 20"));
        assert!(
            has(
                &e,
                "server.max_target_ms: 20.0 is below server.target_latency_ms (20.5)"
            ),
            "{e:?}"
        );
    }

    #[test]
    fn reports_all_errors() {
        let e = errs(&server_with(
            "max_clients = 40\nmaster_gain_db = 7\nlimiter_ceiling_db = 1.0\noutput_backend = \"x\"",
        ));
        assert!(
            e.contains(&"server.max_clients: 40 is out of range 1..=16".to_owned()),
            "{e:?}"
        );
        assert!(
            has(&e, "server.master_gain_db: 7.0 is out of range -60.0..=6.0"),
            "{e:?}"
        );
        assert!(has(&e, "server.limiter_ceiling_db"));
        assert!(has(&e, "server.output_backend"));
    }

    #[test]
    fn ranges() {
        for bad in [
            "target_latency_ms = 1.9",
            "target_latency_ms = 50.1",
            "max_target_ms = 9.99",
            "max_target_ms = 120.01",
            "max_clients = 0",
            "max_clients = 17",
            "master_gain_db = -60.1",
            "limiter_ceiling_db = -20.1",
            "limiter_ceiling_db = 0.1",
            "output_device = \"\"",
        ] {
            let e = errs(&server_with(bad));
            let key = bad.split(' ').next().unwrap();
            assert!(has(&e, &format!("server.{key}:")), "{bad}: {e:?}");
        }
        for ok in [
            "target_latency_ms = 2.0",
            "target_latency_ms = 50",
            "max_target_ms = 10.0",
            "max_target_ms = 120",
            "max_clients = 16",
            "master_gain_db = 6",
            "master_gain_db = -60",
            "limiter_ceiling_db = 0",
        ] {
            Config::parse(&server_with(ok)).unwrap_or_else(|x| panic!("{ok}: {x:?}"));
        }
        for bad in ["control_port = 0", "audio_port = 65536"] {
            let text =
                format!("role = \"server\"\n[network]\nbind_ip = \"10.0.0.1\"\n{bad}\n[server]\n");
            let e = errs(&text);
            let key = bad.split(' ').next().unwrap();
            assert!(has(&e, &format!("network.{key}:")), "{e:?}");
        }
        for bad in [
            "reconnect_backoff_ms = 99",
            "reconnect_backoff_ms = 5001",
            "packet_duration_ms = 1.5",
            "packet_duration_ms = 3",
            "capture_mode = \"x\"",
            "name = \"bad name\"",
        ] {
            let e = errs(&client_with(bad));
            let key = bad.split(' ').next().unwrap();
            assert!(has(&e, &format!("client.{key}:")), "{bad}: {e:?}");
        }
        let c = Config::parse(&client_with("packet_duration_ms = 2")).unwrap();
        assert_eq!(c.client.unwrap().packet_duration_ms, 2.0);
        let long = "a".repeat(33);
        assert!(has(
            &errs(&client_with(&format!("name = \"{long}\""))),
            "client.name"
        ));
        let c = Config::parse(&client_with(&format!("name = \"{}\"", "A.b_-9".repeat(5)))).unwrap();
        assert_eq!(c.client.unwrap().name.len(), 30);
    }

    #[test]
    fn client_default_names_and_pan_gain_ranges() {
        let base = server_with("");
        for (extra, key) in [
            (
                "[server.clients.a]\ngain_db = 12.1",
                "server.clients.a.gain_db",
            ),
            (
                "[server.clients.a]\ngain_db = -60.1",
                "server.clients.a.gain_db",
            ),
            ("[server.clients.a]\npan = 1.1", "server.clients.a.pan"),
            ("[server.clients.a]\nmuted = 1", "server.clients.a.muted"),
            (
                "[server.clients.\"a b\"]\npan = 0.0",
                "server.clients.\"a b\"",
            ),
        ] {
            let e = errs(&format!("{base}{extra}\n"));
            assert!(has(&e, &format!("{key}:")), "{extra}: {e:?}");
        }
        let c = Config::parse(&format!(
            "{base}[server.clients.a]\ngain_db = 12\npan = -1\n"
        ))
        .unwrap();
        assert_eq!(c.server.unwrap().clients["a"].gain_db, 12.0);
    }

    #[test]
    fn ips_and_addresses() {
        for bad in [
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "0.1.2.3",
            "240.0.0.1",
            "250.1.1.1",
            "nope",
            "1.2.3",
            "::1",
        ] {
            let t = format!("role = \"server\"\n[network]\nbind_ip = \"{bad}\"\n[server]\n");
            assert!(has(&errs(&t), "network.bind_ip:"), "{bad}");
        }
        for ok in ["223.255.255.255", "127.0.0.1"] {
            let t = format!("role = \"server\"\n[network]\nbind_ip = \"{ok}\"\n[server]\n");
            assert!(Config::parse(&t).is_ok(), "{ok}");
        }
        for bad in [
            "10.0.0.1:55102",
            "127.0.0.1",
            "127.0.0.1:0",
            "127.0.0.1:65536",
            "x:5",
            "127.0.0.1:+5",
        ] {
            let e = errs(&server_with(&format!("api_bind = \"{bad}\"")));
            assert!(has(&e, "server.api_bind:"), "{bad}: {e:?}");
        }
        let e = errs(
            "role = \"server\"\n[network]\nbind_ip = \"127.0.0.1\"\ncontrol_port = 55102\n[server]\n",
        );
        assert!(has(&e, "server.api_bind: default"), "{e:?}");
        let e = errs(
            "role = \"server\"\n[network]\nbind_ip = \"127.0.0.1\"\ncontrol_port = 5000\n[server]\napi_bind = \"127.0.0.1:5000\"\n",
        );
        assert!(has(&e, "server.api_bind: must not equal"), "{e:?}");
        for bad in [
            "1.2.3.4",
            "1.2.3.4:0",
            "1.2.3.4:70000",
            "host:5",
            "AUTO",
            "0.0.0.0:5",
            "224.0.0.1:5",
            "255.255.255.255:5",
            "0.1.2.3:5",
            "240.0.0.1:5",
        ] {
            let t = format!(
                "role = \"client\"\n[network]\nbind_ip = \"10.0.0.2\"\nserver_addr = \"{bad}\"\n[client]\nname = \"a\"\n"
            );
            assert!(has(&errs(&t), "network.server_addr:"), "{bad}");
        }
        let t = "role = \"client\"\n[network]\nbind_ip = \"10.0.0.2\"\nserver_addr = \"127.0.0.1:5\"\n[client]\nname = \"a\"\n";
        assert!(Config::parse(t).is_ok(), "{:?}", Config::parse(t).err());
        let e =
            errs("role = \"client\"\n[network]\nbind_ip = \"10.0.0.2\"\n[client]\nname = \"a\"\n");
        assert!(has(&e, "network.server_addr: required"));
        let e = errs(
            "role = \"client\"\n[network]\nbind_ip = \"10.0.0.2\"\nserver_addr = \"auto\"\n[client]\n",
        );
        assert!(has(&e, "client.name: required"));
    }

    #[test]
    fn wav_and_mock_conditions() {
        let e = errs(&server_with("output_backend = \"wav\""));
        assert!(has(&e, "server.wav: required"), "{e:?}");
        let e = errs(&server_with(
            "output_backend = \"wav\"\n[server.wav]\nsample_rate = 48000",
        ));
        assert!(has(&e, "server.wav.path: required"), "{e:?}");
        let e = errs(&server_with(
            "output_backend = \"wav\"\n[server.wav]\npath = \"\"",
        ));
        assert!(has(&e, "server.wav.path: must not be empty"), "{e:?}");
        let e = errs(&server_with("[server.wav]\npath = \"x.wav\""));
        assert!(has(&e, "server.wav: not allowed"), "{e:?}");
        let c = Config::parse(&server_with(
            "output_backend = \"wav\"\n[server.wav]\npath = \"x.wav\"",
        ))
        .unwrap();
        let w = c.server.unwrap().wav.unwrap();
        assert_eq!((w.sample_rate, w.block_frames), (48_000, 480));

        let e = errs(&client_with("[client.mock]\nchannels = 2"));
        assert!(has(&e, "client.mock: not allowed"), "{e:?}");
        let c = Config::parse(&client_with("capture_mode = \"mock\"")).unwrap();
        let m = c.client.unwrap().mock.unwrap();
        assert_eq!(
            (m.frequency_hz, m.channels, m.block_frames),
            (997.0, 2, 480)
        );
        for bad in [
            "frequency_hz = 0.5",
            "frequency_hz = 20001",
            "level_dbfs = 0.1",
            "level_dbfs = -121",
            "channels = 3",
            "channels = 0",
            "sample_rate = 8000",
            "drift_ppm = 1000.5",
            "drift_ppm = -1001",
            "block_frames = 15",
        ] {
            let e = errs(&client_with(&format!(
                "capture_mode = \"mock\"\n[client.mock]\n{bad}"
            )));
            let key = bad.split(' ').next().unwrap();
            assert!(has(&e, &format!("client.mock.{key}:")), "{bad}: {e:?}");
        }
    }

    #[test]
    fn block_frames_boundaries() {
        for (rate, max) in [
            (44_100, 1764),
            (48_000, 1920),
            (88_200, 3528),
            (192_000, 4096),
        ] {
            for section in ["wav", "mock"] {
                let mk = |frames: i64| {
                    let body = format!("sample_rate = {rate}\nblock_frames = {frames}");
                    if section == "wav" {
                        server_with(&format!(
                            "output_backend = \"wav\"\n[server.wav]\npath = \"p\"\n{body}"
                        ))
                    } else {
                        client_with(&format!("capture_mode = \"mock\"\n[client.mock]\n{body}"))
                    }
                };
                Config::parse(&mk(max)).unwrap_or_else(|x| panic!("{rate}/{max}: {x:?}"));
                let e = errs(&mk(max + 1));
                assert!(has(&e, "block_frames:"), "{rate}/{section}: {e:?}");
            }
        }
    }

    #[test]
    fn int_for_float_and_nan_inf() {
        Config::parse(&server_with("master_gain_db = 3\ntarget_latency_ms = 10")).unwrap();
        for bad in ["nan", "inf", "-inf", "+nan"] {
            for key in [
                "master_gain_db",
                "limiter_ceiling_db",
                "target_latency_ms",
                "max_target_ms",
            ] {
                let e = errs(&server_with(&format!("{key} = {bad}")));
                assert!(has(&e, &format!("server.{key}:")), "{key}={bad}: {e:?}");
            }
        }
        let e = errs(&client_with("packet_duration_ms = nan"));
        assert!(has(&e, "client.packet_duration_ms:"));
        let e = errs(&client_with(
            "capture_mode = \"mock\"\n[client.mock]\ndrift_ppm = inf",
        ));
        assert!(has(&e, "client.mock.drift_ppm:"));
    }

    #[test]
    fn type_errors_and_bad_toml() {
        let e = errs(&server_with("max_clients = \"8\"\nmuted = 1"));
        assert!(has(
            &e,
            "server.max_clients: expected an integer, found a string"
        ));
        let e = errs("role = [");
        assert!(has(&e, "invalid TOML"));
        let e = errs("role = 5\nnetwork = 1\n");
        assert!(has(&e, "role: expected a string"));
        assert!(has(&e, "network: expected a table"));
    }

    fn cfg(text: &str) -> Config {
        Config::parse(text).unwrap()
    }

    #[test]
    fn platform_check_server() {
        let c = cfg(SERVER);
        for os in [Os::MacOs, Os::Linux, Os::Other] {
            let r = platform_check(&c, os);
            assert!(has(&r.errors, "server.output_backend"), "{os:?}");
        }
        assert!(platform_check(&c, Os::Windows).errors.is_empty());
        let wav = cfg(&server_with(
            "output_backend = \"wav\"\n[server.wav]\npath = \"p\"",
        ));
        for os in [Os::Windows, Os::MacOs, Os::Linux, Os::Other] {
            assert!(platform_check(&wav, os).errors.is_empty());
        }
    }

    #[test]
    fn platform_check_client_modes() {
        let cases = [
            ("loopback", Os::Windows),
            ("process_tap", Os::MacOs),
            ("pipewire_sink", Os::Linux),
        ];
        for (mode, good) in cases {
            let c = cfg(&client_with(&format!("capture_mode = \"{mode}\"")));
            for os in [Os::Windows, Os::MacOs, Os::Linux, Os::Other] {
                let r = platform_check(&c, os);
                assert_eq!(r.errors.is_empty(), os == good, "{mode} on {os:?}");
                if os != good {
                    assert!(has(&r.errors, "client.capture_mode"));
                }
            }
        }
        for mode in ["auto", "mock"] {
            let c = cfg(&client_with(&format!("capture_mode = \"{mode}\"")));
            for os in [Os::Windows, Os::MacOs, Os::Linux] {
                assert!(platform_check(&c, os).errors.is_empty());
            }
        }
        let auto = cfg(&client_with("capture_mode = \"auto\""));
        assert!(!platform_check(&auto, Os::Other).errors.is_empty());
        let mock = cfg(&client_with("capture_mode = \"mock\""));
        assert!(platform_check(&mock, Os::Other).errors.is_empty());
    }

    #[test]
    fn platform_check_warnings() {
        let c = cfg(CLIENT);
        assert!(platform_check(&c, Os::MacOs).warnings.is_empty());
        for os in [Os::Windows, Os::Linux] {
            let r = platform_check(&c, os);
            assert!(r.errors.is_empty());
            assert!(has(&r.warnings, "client.mute_local_output"));
        }
        let d = cfg(&client_with("capture_device = \"X\""));
        assert!(has(
            &platform_check(&d, Os::MacOs).warnings,
            "client.capture_device"
        ));
        assert!(platform_check(&d, Os::Windows).warnings.is_empty());
    }

    fn xdg() -> PathBuf {
        std::env::temp_dir().join("xdg")
    }

    fn env(os: Os) -> LookupEnv {
        LookupEnv {
            os,
            cwd: PathBuf::from("cwd"),
            appdata: Some(PathBuf::from("appdata")),
            xdg_config_home: Some(xdg()),
            localappdata: Some(PathBuf::from("localappdata")),
            xdg_state_home: Some(xdg_state()),
            home: Some(PathBuf::from("home")),
        }
    }

    fn xdg_state() -> PathBuf {
        std::env::temp_dir().join("xdg-state")
    }

    #[test]
    fn default_state_dir_per_os() {
        assert_eq!(
            default_state_dir(&env(Os::Windows)),
            Some(PathBuf::from("localappdata").join("lanmixer"))
        );
        assert_eq!(
            default_state_dir(&env(Os::MacOs)),
            Some(
                PathBuf::from("home")
                    .join("Library")
                    .join("Application Support")
                    .join("lanmixer")
            )
        );
        let local_state = PathBuf::from("home")
            .join(".local")
            .join("state")
            .join("lanmixer");
        for os in [Os::Linux, Os::Other] {
            let mut e = env(os);
            assert_eq!(default_state_dir(&e), Some(xdg_state().join("lanmixer")));
            e.xdg_state_home = Some(PathBuf::from("relative-state"));
            assert_eq!(
                default_state_dir(&e),
                Some(local_state.clone()),
                "relative: ignored"
            );
            e.xdg_state_home = None;
            assert_eq!(default_state_dir(&e), Some(local_state.clone()));
            e.home = None;
            assert_eq!(default_state_dir(&e), None);
        }
        // Missing variables give no directory; APPDATA is not a fallback.
        let mut w = env(Os::Windows);
        w.localappdata = None;
        assert_eq!(default_state_dir(&w), None);
        let mut m = env(Os::MacOs);
        m.home = None;
        assert_eq!(default_state_dir(&m), None);
    }

    #[test]
    fn state_dir_key() {
        let dir = |text: &str| cfg(&server_with(text)).server.unwrap().state_dir;
        assert_eq!(dir(""), StateDir::Default, "absent");
        assert_eq!(dir("state_dir = \"default\""), StateDir::Default);
        assert_eq!(dir("state_dir = \"none\""), StateDir::None);
        assert_eq!(
            dir("state_dir = \"./none\""),
            StateDir::Path(PathBuf::from("./none"))
        );
        assert_eq!(
            dir(r"state_dir = 'C:\state\lanmixer'"),
            StateDir::Path(PathBuf::from(r"C:\state\lanmixer"))
        );
        let long = "d".repeat(1024);
        assert_eq!(
            dir(&format!("state_dir = \"{long}\"")),
            StateDir::Path(PathBuf::from(&long))
        );
        assert_eq!(
            StateDir::Path(PathBuf::from("s")).explicit_file(),
            Some(PathBuf::from("s").join("burst-memory.toml"))
        );
        assert_eq!(StateDir::Default.explicit_file(), None);
        assert_eq!(StateDir::None.explicit_file(), None);

        let e = errs(&server_with("state_dir = \"\""));
        assert!(
            has(&e, "server.state_dir: length 0 is out of range 1..=1024"),
            "{e:?}"
        );
        let e = errs(&server_with(&format!("state_dir = \"{long}d\"")));
        assert!(has(&e, "server.state_dir: length 1025"), "{e:?}");
        let e = errs(&server_with("state_dir = 3"));
        assert!(has(&e, "server.state_dir: expected a string"), "{e:?}");
        let e = errs(&format!(
            "{}[server]
state_dir = \"x\"
",
            client_with("")
        ));
        assert!(
            has(&e, "server.state_dir: only valid when role = \"server\""),
            "{e:?}"
        );
    }

    #[test]
    fn lookup_candidates_per_os() {
        let p = |s: &str| PathBuf::from(s).join(CONFIG_FILE_NAME);
        assert_eq!(
            config_candidates(&env(Os::Windows)),
            vec![
                p("cwd"),
                PathBuf::from("appdata")
                    .join("lanmixer")
                    .join(CONFIG_FILE_NAME)
            ]
        );
        assert_eq!(
            config_candidates(&env(Os::MacOs))[1],
            PathBuf::from("home")
                .join("Library")
                .join("Application Support")
                .join("lanmixer")
                .join(CONFIG_FILE_NAME)
        );
        assert_eq!(
            config_candidates(&env(Os::Linux))[1],
            xdg().join("lanmixer").join(CONFIG_FILE_NAME)
        );
        let mut e = env(Os::Linux);
        e.xdg_config_home = Some(PathBuf::from("relative-xdg"));
        assert_eq!(
            config_candidates(&e)[1],
            PathBuf::from("home")
                .join(".config")
                .join("lanmixer")
                .join(CONFIG_FILE_NAME)
        );
        e.xdg_config_home = None;
        assert_eq!(
            config_candidates(&e)[1],
            PathBuf::from("home")
                .join(".config")
                .join("lanmixer")
                .join(CONFIG_FILE_NAME)
        );
        e.home = None;
        assert_eq!(config_candidates(&e).len(), 1);
    }

    #[test]
    fn lookup_first_existing_wins() {
        let e = env(Os::Linux);
        let all = config_candidates(&e);
        assert_eq!(find_config(&e, &|_| true).unwrap(), all[0]);
        let second = all[1].clone();
        assert_eq!(find_config(&e, &|p| p == second).unwrap(), all[1]);
        assert_eq!(find_config(&e, &|_| false).unwrap_err(), all);
    }

    #[test]
    fn role_less_reports_other_errors() {
        let e = errs(
            "[network]\nbind_ip = \"0.1.2.3\"\ncontrol_port = 0\nmdns_enabled = 1\nserver_addr = 5\nzz = 1\n[server]\nmax_clients = 99\n[client]\nqq = 1\n",
        );
        for needle in [
            "role: required",
            "network.bind_ip:",
            "network.control_port:",
            "network.mdns_enabled: expected a boolean",
            "network.server_addr: expected a string",
            "network.zz: unknown key",
            "server.max_clients:",
            "client.qq: unknown key",
        ] {
            assert!(has(&e, needle), "{needle}: {e:?}");
        }
        // Keys valid for either role are not flagged, and a bad role is
        // reported alongside the rest.
        let e = errs(
            "role = \"x\"\n[network]\nbind_ip = \"10.0.0.1\"\nserver_addr = \"auto\"\ncontrol_port = 5\n",
        );
        assert!(has(&e, "role:"), "{e:?}");
        assert!(!has(&e, "unknown key"), "{e:?}");
    }

    fn count(e: &[String], prefix: &str) -> usize {
        e.iter().filter(|m| m.starts_with(prefix)).count()
    }

    #[test]
    fn no_duplicate_required_or_type_errors() {
        let e = errs("role = 5\n[network]\nbind_ip = \"10.0.0.1\"\n");
        assert_eq!(count(&e, "role:"), 1, "{e:?}");
        let e = errs("role = \"server\"\nserver = 1\n[network]\nbind_ip = \"10.0.0.1\"\n");
        assert_eq!(count(&e, "server:"), 1, "{e:?}");
        let e = errs("role = \"server\"\nnetwork = 1\n[server]\n");
        assert_eq!(count(&e, "network:"), 1, "{e:?}");
        let e = errs(&server_with("output_backend = \"wav\"\nwav = 3"));
        assert_eq!(count(&e, "server.wav:"), 1, "{e:?}");
        let e = errs(&server_with(
            "output_backend = \"wav\"\n[server.wav]\npath = 3",
        ));
        assert_eq!(count(&e, "server.wav.path:"), 1, "{e:?}");
    }

    #[test]
    fn odd_client_names_are_quoted_in_paths() {
        let base = server_with("");
        let e = errs(&format!("{base}[server.clients.\"a.b\"]\nzz = 1\n"));
        assert!(
            e.contains(&"server.clients.\"a.b\".zz: unknown key".to_owned()),
            "{e:?}"
        );
        let e = errs(&format!("{base}[server.clients.\"\"]\npan = 5\n"));
        assert!(has(&e, "server.clients.\"\".pan:"), "{e:?}");
        let e = errs(&format!("{base}[server.clients.ok-1]\npan = 5\n"));
        assert!(has(&e, "server.clients.ok-1.pan:"), "{e:?}");
    }

    #[test]
    fn device_length_limit_and_misc_ranges() {
        let ok = "d".repeat(256);
        let long = "d".repeat(257);
        Config::parse(&server_with(&format!("output_device = \"{ok}\""))).unwrap();
        Config::parse(&client_with(&format!("capture_device = \"{ok}\""))).unwrap();
        let e = errs(&server_with(&format!("output_device = \"{long}\"")));
        assert!(has(&e, "server.output_device: length 257"), "{e:?}");
        let e = errs(&client_with(&format!("capture_device = \"{long}\"")));
        assert!(has(&e, "client.capture_device: length 257"), "{e:?}");
        let e = errs(&server_with(
            "output_backend = \"wav\"\n[server.wav]\npath = \"x\"\nsample_rate = 44101",
        ));
        assert!(has(&e, "server.wav.sample_rate:"), "{e:?}");
        let e = errs(&format!(
            "{}[server.clients.a]\npan = -1.1\n",
            server_with("")
        ));
        assert!(has(&e, "server.clients.a.pan:"), "{e:?}");
    }

    #[test]
    fn execute_server_example_on_linux_exits_2() {
        static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "lanmixer_cfg_unit_{}_{}_{}",
            std::process::id(),
            "execute_server_example_on_linux_exits_2",
            COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("server.toml");
        std::fs::write(&file, SERVER).unwrap();
        let cli = parse_cli([
            "lanmixer",
            "--validate-config",
            "--config",
            file.to_str().unwrap(),
        ])
        .unwrap();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = execute(&cli, &env(Os::Linux), &mut out, &mut err);
        let err = String::from_utf8(err).unwrap();
        assert_eq!(code, 2, "{err}");
        assert!(err.contains("server.output_backend"), "{err}");
        assert!(out.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cli_conflicts() {
        assert!(parse_cli(["lanmixer", "--validate-config", "--list-devices"]).is_err());
        let c = parse_cli(["lanmixer", "--config", "x.toml", "--validate-config"]).unwrap();
        assert!(c.validate_config && c.config.is_some());
    }
}
