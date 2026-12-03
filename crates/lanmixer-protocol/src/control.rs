//! TCP control-plane messages, including format updates and stream epochs.
//!
//! Implements SPEC §4.A: length-prefixed JSON frames, the six control
//! messages, and a sans-I/O incremental [`FrameDecoder`]. Nothing here
//! touches sockets, timers or an async runtime; the session layer owns those.
//!
//! Known limitation: JSON integer literals of 2^64 or more are
//! indistinguishable from floats once parsed, so they report
//! [`ProtocolError::NotInteger`] rather than an out-of-range error. Both map
//! to `protocol_error`.
//!
//! A payload is parsed up to three times. The first pass reads only `type`
//! (its first occurrence, plus whether it repeats) and skips everything else.
//! For `client_hello` and `server_welcome` a version-only pass follows, which
//! retains just `protocol_version`, so the version check (SPEC §4.A.2) runs
//! before any other field's value is decoded. The last pass retains only the
//! fields the identified message type declares, except `type`, which pass 1
//! settled. Every other key's value, whether the key is undeclared or declared
//! only by a different message type, and every repeat of a retained field
//! after the first, is skipped with `IgnoredAny`. That allocates almost
//! nothing and is iterative, so serde_json's 128-level recursion limit does
//! not apply to skipped values; the 4096 B frame cap bounds their depth
//! instead.
//!
//! Every pass checks the whole payload's syntax, so the errors of pass 1
//! precede any field-value error: malformed JSON, trailing data, and a
//! repeated `type` (`DuplicateField`) are reported before an unknown type or
//! a bad own-field value.
//!
//! Skipped values are checked for JSON syntax only, not for value validity,
//! and this does not depend on position or on which message type is being
//! decoded: `"x":1e999` (a number that overflows `f64`) and a lone surrogate
//! escape such as `"x":"\ud800"` decode successfully in an unknown field or
//! in a field another message type declares (for example `"os":1e999` in a
//! `ping`). Such values are still rejected where the message type itself
//! declares the field. A repeated field is `DuplicateField` only if the
//! message type declares it; a repeat of any other key is ignored.
//!
//! An own field (one the message type retains) holding an object has its keys
//! decoded as strings, so `{"\ud800":1}` there is `MalformedJson`, whereas an
//! array such as `["\ud800"]` is skipped and is merely `WrongType`. A skipped
//! value never fails on a key's content.
//!
//! Allocation per frame is bounded by the number of retained fields and the
//! number of passes, independent of the number of skipped keys: one vector per
//! pass, one `String` per retained string value (plus one per owned output
//! string), and serde_json's growing scratch buffer. That buffer doubles from
//! 8 to at most 4096 bytes, so it costs at most 9 reallocs per pass. It grows
//! while a pass skips deep nesting (its skip stack: at most 8 per pass), and
//! also while it decodes escaped keys and escaped retained strings, which is
//! the worst case (9 per pass).
//!
//! Measured worst cases for accepted 4096 B frames, as allocations/reallocs
//! (asserted in `hostile_frames_allocate_little`; the 3/0 to 5/0 shapes need
//! no scratch growth):
//!
//! | message | worst case |
//! |---|---|
//! | `client_hello` | 14/27 |
//! | `server_welcome` | 7/27 |
//! | `goodbye` | 8/18 |
//! | `ping`, `pong` | 5/18 |
//! | `format_update` | 5/18 |
//!
//! Rejected frames whose own fields arrive as strings allocate more: hello
//! 15/27, welcome 12/27, format_update 9/18, ping 8/18.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Number;

/// Maximum control frame payload in bytes (SPEC §4.A.1).
pub const MAX_PAYLOAD: usize = 4096;
/// The only supported protocol version.
pub const PROTOCOL_VERSION: u32 = 1;
/// Maximum `goodbye.message` length in characters. The message must also
/// contain no C0 control characters (U+0000..=U+001F).
pub const MAX_GOODBYE_MESSAGE_CHARS: usize = 256;

/// Reason code carried by `goodbye` (SPEC §4.A.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoodbyeReason {
    VersionMismatch,
    ServerFull,
    BadFormat,
    Timeout,
    ProtocolError,
    NameInUse,
    Replaced,
    Shutdown,
    /// Any reason code this version does not know. Decodes, is never sent.
    #[serde(other)]
    Unknown,
}

/// Client operating system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Os {
    Windows,
    Macos,
    Linux,
}

/// `client_hello` (C->S). Format fields are not validated here: an
/// out-of-set value must surface as `bad_format`, not `protocol_error`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClientHello {
    pub protocol_version: u32,
    pub client_uuid: String,
    pub client_name: String,
    pub os: Os,
    pub sample_rate: u32,
    pub channels: u8,
    pub sample_format: String,
    pub packet_duration_ms: u8,
    pub capture_block_frames: u32,
}

/// `server_welcome` (S->C).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServerWelcome {
    pub protocol_version: u32,
    pub client_id: u16,
    pub session_id: u32,
    pub udp_port: u16,
    pub server_sample_rate: u32,
    pub heartbeat_interval_ms: u32,
}

/// `format_update` (C->S). Format fields are not validated here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FormatUpdate {
    pub session_id: u32,
    pub stream_epoch: u8,
    pub sample_rate: u32,
    pub channels: u8,
}

/// `ping` (C->S).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Ping {
    pub seq: u32,
    pub client_monotonic_us: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_rtt_us: Option<u64>,
}

/// `pong` (S->C).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pong {
    pub seq: u32,
    pub client_monotonic_us: u64,
}

/// `goodbye` (either direction).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Goodbye {
    pub reason: GoodbyeReason,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Any control message, internally tagged by `type`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlMessage {
    ClientHello(ClientHello),
    ServerWelcome(ServerWelcome),
    FormatUpdate(FormatUpdate),
    Ping(Ping),
    Pong(Pong),
    Goodbye(Goodbye),
}

/// A message type that carries `protocol_version`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Versioned {
    ClientHello,
    ServerWelcome,
}

impl Versioned {
    /// The wire name of the message type.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClientHello => "client_hello",
            Self::ServerWelcome => "server_welcome",
        }
    }
}

/// Why a frame or payload was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    /// Length prefix `N = 0`.
    EmptyFrame,
    /// Length prefix `N > 4096`.
    FrameTooLarge(u32),
    /// The decoder already failed and accepts no more input.
    Poisoned,
    InvalidUtf8,
    /// Not valid JSON.
    MalformedJson,
    /// Valid JSON, but not a single object.
    NotAnObject,
    /// Extra data after the JSON object.
    TrailingData,
    /// `type` is not a known message name.
    UnknownType,
    /// `protocol_version` is a valid integer other than 1. `message` names
    /// the message that carried it: a receiver reports `version_mismatch`
    /// only for the message it expects (SPEC §4.A.2), so the server checks
    /// for [`Versioned::ClientHello`] and the client for
    /// [`Versioned::ServerWelcome`].
    VersionMismatch {
        message: Versioned,
        version: u64,
    },
    MissingField(&'static str),
    /// Field has the wrong JSON type.
    WrongType(&'static str),
    /// Integer field given as a float, fraction or exponent.
    NotInteger(&'static str),
    /// Integer outside the width or range of the field.
    OutOfRange(&'static str),
    /// A declared field (including `type`) appears more than once.
    DuplicateField(&'static str),
    /// Stateless field rule violated (UUID form, name rule, os, ranges, lengths).
    InvalidField(&'static str),
}

impl ProtocolError {
    /// The `goodbye` reason to send for this error, without context. A
    /// receiver sends `version_mismatch` only for the message type it
    /// expects (see [`ProtocolError::VersionMismatch`]); for any other it
    /// sends `protocol_error`.
    #[must_use]
    pub fn goodbye_reason(&self) -> GoodbyeReason {
        match self {
            Self::VersionMismatch { .. } => GoodbyeReason::VersionMismatch,
            _ => GoodbyeReason::ProtocolError,
        }
    }
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyFrame => write!(f, "frame length is 0"),
            Self::FrameTooLarge(n) => write!(f, "frame length {n} exceeds {MAX_PAYLOAD}"),
            Self::Poisoned => write!(f, "decoder poisoned by an earlier error"),
            Self::InvalidUtf8 => write!(f, "payload is not valid UTF-8"),
            Self::MalformedJson => write!(f, "payload is not valid JSON"),
            Self::NotAnObject => write!(f, "payload is not a JSON object"),
            Self::TrailingData => write!(f, "trailing data after JSON object"),
            Self::UnknownType => write!(f, "unknown message type"),
            Self::VersionMismatch { message, version } => {
                write!(
                    f,
                    "unsupported protocol_version {version} in {}",
                    message.as_str()
                )
            }
            Self::MissingField(n) => write!(f, "missing field `{n}`"),
            Self::WrongType(n) => write!(f, "field `{n}` has the wrong JSON type"),
            Self::NotInteger(n) => write!(f, "field `{n}` is not a JSON integer"),
            Self::OutOfRange(n) => write!(f, "field `{n}` is out of range"),
            Self::DuplicateField(n) => write!(f, "duplicate field `{n}`"),
            Self::InvalidField(n) => write!(f, "field `{n}` is invalid"),
        }
    }
}

impl std::error::Error for ProtocolError {}

/// Why a message could not be encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodeError {
    /// The JSON payload exceeds 4096 bytes.
    PayloadTooLarge(usize),
    /// `GoodbyeReason::Unknown` is receive-only.
    UnsendableReason,
    /// A field breaks the stateless rules the decoder enforces.
    InvalidField(&'static str),
    /// Serialization failed (not expected for these types).
    Serialize,
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PayloadTooLarge(n) => write!(f, "payload of {n} bytes exceeds {MAX_PAYLOAD}"),
            Self::UnsendableReason => write!(f, "goodbye reason `unknown` is never sent"),
            Self::InvalidField(n) => write!(f, "field `{n}` is invalid"),
            Self::Serialize => write!(f, "serialization failed"),
        }
    }
}

impl std::error::Error for EncodeError {}

/// Client-name rule (SPEC §3.3): 1-32 characters from `[A-Za-z0-9._-]`.
#[must_use]
pub fn is_valid_client_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// 36-char lowercase hyphenated UUID form (8-4-4-4-12).
fn is_valid_uuid(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, &c)| match i {
            8 | 13 | 18 | 23 => c == b'-',
            _ => c.is_ascii_digit() || (b'a'..=b'f').contains(&c),
        })
}

fn check_message(m: &str) -> bool {
    m.chars().count() <= MAX_GOODBYE_MESSAGE_CHARS && !m.chars().any(|c| c < ' ')
}

fn validate_outgoing(msg: &ControlMessage) -> Result<(), EncodeError> {
    let bad = |n: &'static str| Err(EncodeError::InvalidField(n));
    match msg {
        ControlMessage::ClientHello(h) => {
            if h.protocol_version != PROTOCOL_VERSION {
                return bad("protocol_version");
            }
            if !is_valid_uuid(&h.client_uuid) {
                return bad("client_uuid");
            }
            if !is_valid_client_name(&h.client_name) {
                return bad("client_name");
            }
        }
        ControlMessage::ServerWelcome(w) => {
            if w.protocol_version != PROTOCOL_VERSION {
                return bad("protocol_version");
            }
            if w.session_id == 0 {
                return bad("session_id");
            }
            if !(100..=10_000).contains(&w.heartbeat_interval_ms) {
                return bad("heartbeat_interval_ms");
            }
        }
        ControlMessage::FormatUpdate(f) => {
            if f.session_id == 0 {
                return bad("session_id");
            }
        }
        ControlMessage::Ping(_) | ControlMessage::Pong(_) => {}
        ControlMessage::Goodbye(g) => {
            if g.reason == GoodbyeReason::Unknown {
                return Err(EncodeError::UnsendableReason);
            }
            if g.session_id == Some(0) {
                return bad("session_id");
            }
            if g.message.as_deref().is_some_and(|m| !check_message(m)) {
                return bad("message");
            }
        }
    }
    Ok(())
}

/// Serialize a message to its JSON payload (no length prefix).
///
/// The stateless field rules are the same ones the decoder enforces
/// (SPEC §4.A): non-zero `session_id`, `heartbeat_interval_ms` in 100..=10000,
/// `goodbye.message` at most 256 characters without C0 control characters,
/// UUID form, client-name rule, and `protocol_version` equal to
/// [`PROTOCOL_VERSION`]. Format fields are not validated, as on decode.
///
/// # Errors
/// [`EncodeError`] if the payload exceeds 4096 bytes, the reason is `Unknown`,
/// or a field breaks a stateless rule ([`EncodeError::InvalidField`]).
pub fn encode_payload(msg: &ControlMessage) -> Result<Vec<u8>, EncodeError> {
    validate_outgoing(msg)?;
    let payload = serde_json::to_vec(msg).map_err(|_| EncodeError::Serialize)?;
    if payload.len() > MAX_PAYLOAD {
        return Err(EncodeError::PayloadTooLarge(payload.len()));
    }
    Ok(payload)
}

/// Serialize a message to a full frame: `u32` big-endian length plus payload.
///
/// # Errors
/// As [`encode_payload`].
pub fn encode_frame(msg: &ControlMessage) -> Result<Vec<u8>, EncodeError> {
    let payload = encode_payload(msg)?;
    let len =
        u32::try_from(payload.len()).map_err(|_| EncodeError::PayloadTooLarge(payload.len()))?;
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

/// Every field name any message declares. A key is retained only if the
/// identified message type declares it; all other keys and their values are
/// skipped without allocating.
const KNOWN_FIELDS: &[&str] = &[
    "type",
    "protocol_version",
    "client_uuid",
    "client_name",
    "os",
    "sample_rate",
    "channels",
    "sample_format",
    "packet_duration_ms",
    "capture_block_frames",
    "client_id",
    "session_id",
    "udp_port",
    "server_sample_rate",
    "heartbeat_interval_ms",
    "stream_epoch",
    "seq",
    "client_monotonic_us",
    "last_rtt_us",
    "reason",
    "message",
];

/// A retained field value. Numbers and strings are kept; any other JSON
/// value (null, bool, array, object) is skipped and recorded as `Other`, so a
/// hostile nested value never gets materialized.
enum Val {
    Num(Number),
    Str(String),
    Other,
}

impl<'de> Deserialize<'de> for Val {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Val;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any JSON value")
            }
            fn visit_u64<E>(self, n: u64) -> Result<Val, E> {
                Ok(Val::Num(n.into()))
            }
            fn visit_i64<E>(self, n: i64) -> Result<Val, E> {
                Ok(Val::Num(n.into()))
            }
            fn visit_f64<E>(self, n: f64) -> Result<Val, E> {
                Ok(Number::from_f64(n).map_or(Val::Other, Val::Num))
            }
            fn visit_str<E>(self, s: &str) -> Result<Val, E> {
                Ok(Val::Str(s.to_owned()))
            }
            fn visit_bool<E>(self, _: bool) -> Result<Val, E> {
                Ok(Val::Other)
            }
            fn visit_unit<E>(self) -> Result<Val, E> {
                Ok(Val::Other)
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut a: A) -> Result<Val, A::Error> {
                while a.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                Ok(Val::Other)
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut m: A) -> Result<Val, A::Error> {
                while m
                    .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                    .is_some()
                {}
                Ok(Val::Other)
            }
        }
        d.deserialize_any(V)
    }
}

/// A key, resolved to its declared name if it is one.
struct Key(Option<(usize, &'static str)>);

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl serde::de::Visitor<'_> for V {
            type Value = Key;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string key")
            }
            fn visit_str<E>(self, s: &str) -> Result<Key, E> {
                Ok(Key(KNOWN_FIELDS
                    .iter()
                    .copied()
                    .enumerate()
                    .find(|&(_, k)| k == s)))
            }
        }
        d.deserialize_str(V)
    }
}

/// A JSON object reduced to the first value of each field in `own`, plus a
/// bitmask (over the `KNOWN_FIELDS` index) of `own` fields that appeared more
/// than once, so duplicates stay detectable. Repeats, and every key outside
/// `own`, are validated and skipped via `IgnoredAny`, so retained memory is
/// bounded by `own`; duplicates among other keys are ignored (recorded SPEC
/// gap).
struct RawObject {
    pairs: Vec<(&'static str, Val)>,
    dups: u32,
}

/// Seed carrying `own`, the bitmask of `KNOWN_FIELDS` indices to retain.
struct ObjectSeed {
    own: u32,
}

const fn str_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Bitmask over `KNOWN_FIELDS` indices of the names in `fields`.
const fn mask_of(fields: &[&str]) -> u32 {
    let mut m = 0;
    let mut f = 0;
    while f < fields.len() {
        let mut k = 0;
        while k < KNOWN_FIELDS.len() {
            if str_eq(fields[f], KNOWN_FIELDS[k]) {
                m |= 1 << k;
            }
            k += 1;
        }
        f += 1;
    }
    m
}

/// Pass 1 retains `type` only.
const TYPE_MASK: u32 = mask_of(&["type"]);
/// The version-only pass for hello/welcome retains `protocol_version` only
/// (`type` is already known, so it is not retained again).
const VERSION_MASK: u32 = mask_of(&["protocol_version"]);
/// Full-pass masks: every declared field except `type`, which pass 1 settled.
const HELLO_MASK: u32 = mask_of(HELLO_FIELDS) & !TYPE_MASK;
const WELCOME_MASK: u32 = mask_of(WELCOME_FIELDS) & !TYPE_MASK;
const FORMAT_MASK: u32 = mask_of(FORMAT_FIELDS) & !TYPE_MASK;
const PING_MASK: u32 = mask_of(PING_FIELDS) & !TYPE_MASK;
const PONG_MASK: u32 = mask_of(PONG_FIELDS) & !TYPE_MASK;
const GOODBYE_MASK: u32 = mask_of(GOODBYE_FIELDS) & !TYPE_MASK;

impl<'de> serde::de::DeserializeSeed<'de> for ObjectSeed {
    type Value = RawObject;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<RawObject, D::Error> {
        struct V(u32);
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = RawObject;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut m: A,
            ) -> Result<RawObject, A::Error> {
                let own = self.0;
                let mut pairs = Vec::with_capacity(own.count_ones() as usize);
                let (mut seen, mut dups) = (0u32, 0u32);
                while let Some(Key(k)) = m.next_key::<Key>()? {
                    match k {
                        Some((i, name)) if own & (1 << i) != 0 => {
                            if seen & (1 << i) == 0 {
                                seen |= 1 << i;
                                pairs.push((name, m.next_value::<Val>()?));
                            } else {
                                dups |= 1 << i;
                                m.next_value::<serde::de::IgnoredAny>()?;
                            }
                        }
                        _ => {
                            m.next_value::<serde::de::IgnoredAny>()?;
                        }
                    }
                }
                Ok(RawObject { pairs, dups })
            }
        }
        d.deserialize_map(V(self.own))
    }
}

const _: () = assert!(KNOWN_FIELDS.len() <= u32::BITS as usize);

/// First value of each declared field, and which declared fields repeated.
struct Pairs<'a> {
    pairs: &'a [(&'static str, Val)],
    dups: u32,
}

fn find<'a>(p: &'a Pairs<'_>, name: &str) -> Option<&'a Val> {
    p.pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v)
}

fn check_duplicates(p: &Pairs<'_>, declared: &[&'static str]) -> Result<(), ProtocolError> {
    for &name in declared {
        let i = KNOWN_FIELDS.iter().position(|&k| k == name);
        if i.is_some_and(|i| p.dups & (1 << i) != 0) {
            return Err(ProtocolError::DuplicateField(name));
        }
    }
    Ok(())
}

fn uint_value(v: &Val, name: &'static str, max: u64) -> Result<u64, ProtocolError> {
    let Val::Num(n) = v else {
        return Err(ProtocolError::WrongType(name));
    };
    if let Some(u) = n.as_u64() {
        if u <= max {
            Ok(u)
        } else {
            Err(ProtocolError::OutOfRange(name))
        }
    } else if n.is_i64() {
        Err(ProtocolError::OutOfRange(name))
    } else {
        Err(ProtocolError::NotInteger(name))
    }
}

fn req_uint(p: &Pairs, name: &'static str, max: u64) -> Result<u64, ProtocolError> {
    let v = find(p, name).ok_or(ProtocolError::MissingField(name))?;
    uint_value(v, name, max)
}

fn req_u8(p: &Pairs, n: &'static str) -> Result<u8, ProtocolError> {
    u8::try_from(req_uint(p, n, u64::from(u8::MAX))?).map_err(|_| ProtocolError::OutOfRange(n))
}
fn req_u16(p: &Pairs, n: &'static str) -> Result<u16, ProtocolError> {
    u16::try_from(req_uint(p, n, u64::from(u16::MAX))?).map_err(|_| ProtocolError::OutOfRange(n))
}
fn req_u32(p: &Pairs, n: &'static str) -> Result<u32, ProtocolError> {
    u32_from(find(p, n).ok_or(ProtocolError::MissingField(n))?, n)
}
fn u32_from(v: &Val, n: &'static str) -> Result<u32, ProtocolError> {
    u32::try_from(uint_value(v, n, u64::from(u32::MAX))?).map_err(|_| ProtocolError::OutOfRange(n))
}
fn req_u64(p: &Pairs, n: &'static str) -> Result<u64, ProtocolError> {
    req_uint(p, n, u64::MAX)
}

fn str_value<'a>(v: &'a Val, name: &'static str) -> Result<&'a str, ProtocolError> {
    match v {
        Val::Str(s) => Ok(s),
        _ => Err(ProtocolError::WrongType(name)),
    }
}

fn req_str<'a>(p: &'a Pairs<'_>, name: &'static str) -> Result<&'a str, ProtocolError> {
    str_value(
        find(p, name).ok_or(ProtocolError::MissingField(name))?,
        name,
    )
}

fn nonzero_session(id: u32) -> Result<u32, ProtocolError> {
    if id == 0 {
        Err(ProtocolError::InvalidField("session_id"))
    } else {
        Ok(id)
    }
}

const HELLO_FIELDS: &[&str] = &[
    "type",
    "protocol_version",
    "client_uuid",
    "client_name",
    "os",
    "sample_rate",
    "channels",
    "sample_format",
    "packet_duration_ms",
    "capture_block_frames",
];
const WELCOME_FIELDS: &[&str] = &[
    "type",
    "protocol_version",
    "client_id",
    "session_id",
    "udp_port",
    "server_sample_rate",
    "heartbeat_interval_ms",
];
const FORMAT_FIELDS: &[&str] = &[
    "type",
    "session_id",
    "stream_epoch",
    "sample_rate",
    "channels",
];
const PING_FIELDS: &[&str] = &["type", "seq", "client_monotonic_us", "last_rtt_us"];
const PONG_FIELDS: &[&str] = &["type", "seq", "client_monotonic_us"];
const GOODBYE_FIELDS: &[&str] = &["type", "reason", "session_id", "message"];

fn decode_hello(p: &Pairs<'_>) -> Result<ControlMessage, ProtocolError> {
    check_duplicates(p, HELLO_FIELDS)?;
    let protocol_version = req_u32(p, "protocol_version")?;
    let client_uuid = req_str(p, "client_uuid")?;
    let client_name = req_str(p, "client_name")?;
    let os_s = req_str(p, "os")?;
    let sample_rate = req_u32(p, "sample_rate")?;
    let channels = req_u8(p, "channels")?;
    let sample_format = req_str(p, "sample_format")?;
    let packet_duration_ms = req_u8(p, "packet_duration_ms")?;
    let capture_block_frames = req_u32(p, "capture_block_frames")?;
    if !is_valid_uuid(client_uuid) {
        return Err(ProtocolError::InvalidField("client_uuid"));
    }
    if !is_valid_client_name(client_name) {
        return Err(ProtocolError::InvalidField("client_name"));
    }
    let os = match os_s {
        "windows" => Os::Windows,
        "macos" => Os::Macos,
        "linux" => Os::Linux,
        _ => return Err(ProtocolError::InvalidField("os")),
    };
    Ok(ControlMessage::ClientHello(ClientHello {
        protocol_version,
        client_uuid: client_uuid.to_owned(),
        client_name: client_name.to_owned(),
        os,
        sample_rate,
        channels,
        sample_format: sample_format.to_owned(),
        packet_duration_ms,
        capture_block_frames,
    }))
}

fn decode_welcome(p: &Pairs<'_>) -> Result<ControlMessage, ProtocolError> {
    check_duplicates(p, WELCOME_FIELDS)?;
    let protocol_version = req_u32(p, "protocol_version")?;
    let client_id = req_u16(p, "client_id")?;
    let session_id = nonzero_session(req_u32(p, "session_id")?)?;
    let udp_port = req_u16(p, "udp_port")?;
    let server_sample_rate = req_u32(p, "server_sample_rate")?;
    let heartbeat_interval_ms = req_u32(p, "heartbeat_interval_ms")?;
    if !(100..=10_000).contains(&heartbeat_interval_ms) {
        return Err(ProtocolError::InvalidField("heartbeat_interval_ms"));
    }
    Ok(ControlMessage::ServerWelcome(ServerWelcome {
        protocol_version,
        client_id,
        session_id,
        udp_port,
        server_sample_rate,
        heartbeat_interval_ms,
    }))
}

fn decode_format_update(p: &Pairs<'_>) -> Result<ControlMessage, ProtocolError> {
    check_duplicates(p, FORMAT_FIELDS)?;
    Ok(ControlMessage::FormatUpdate(FormatUpdate {
        session_id: nonzero_session(req_u32(p, "session_id")?)?,
        stream_epoch: req_u8(p, "stream_epoch")?,
        sample_rate: req_u32(p, "sample_rate")?,
        channels: req_u8(p, "channels")?,
    }))
}

fn decode_ping(p: &Pairs<'_>) -> Result<ControlMessage, ProtocolError> {
    check_duplicates(p, PING_FIELDS)?;
    let last_rtt_us = match find(p, "last_rtt_us") {
        Some(v) => Some(uint_value(v, "last_rtt_us", u64::MAX)?),
        None => None,
    };
    Ok(ControlMessage::Ping(Ping {
        seq: req_u32(p, "seq")?,
        client_monotonic_us: req_u64(p, "client_monotonic_us")?,
        last_rtt_us,
    }))
}

fn decode_pong(p: &Pairs<'_>) -> Result<ControlMessage, ProtocolError> {
    check_duplicates(p, PONG_FIELDS)?;
    Ok(ControlMessage::Pong(Pong {
        seq: req_u32(p, "seq")?,
        client_monotonic_us: req_u64(p, "client_monotonic_us")?,
    }))
}

fn decode_goodbye(p: &Pairs<'_>) -> Result<ControlMessage, ProtocolError> {
    check_duplicates(p, GOODBYE_FIELDS)?;
    let reason_v = find(p, "reason").ok_or(ProtocolError::MissingField("reason"))?;
    let reason = match str_value(reason_v, "reason")? {
        "version_mismatch" => GoodbyeReason::VersionMismatch,
        "server_full" => GoodbyeReason::ServerFull,
        "bad_format" => GoodbyeReason::BadFormat,
        "timeout" => GoodbyeReason::Timeout,
        "protocol_error" => GoodbyeReason::ProtocolError,
        "name_in_use" => GoodbyeReason::NameInUse,
        "replaced" => GoodbyeReason::Replaced,
        "shutdown" => GoodbyeReason::Shutdown,
        _ => GoodbyeReason::Unknown,
    };
    let session_id = match find(p, "session_id") {
        Some(v) => Some(nonzero_session(u32_from(v, "session_id")?)?),
        None => None,
    };
    let message = match find(p, "message") {
        Some(v) => Some(str_value(v, "message")?.to_owned()),
        None => None,
    };
    // At most 256 characters, no C0 control characters (U+0000..=U+001F).
    if message.as_deref().is_some_and(|m| !check_message(m)) {
        return Err(ProtocolError::InvalidField("message"));
    }
    Ok(ControlMessage::Goodbye(Goodbye {
        reason,
        session_id,
        message,
    }))
}

/// Decode one JSON payload (no length prefix) into a message.
///
/// Passes: `type` is probed first (typed `UnknownType`); for `client_hello`
/// and `server_welcome`, a version-only pass retaining just
/// `protocol_version` runs before the full decode, so a version mismatch wins
/// over any error in another field's value (SPEC §4.A.2). Every pass checks
/// the payload's syntax in full, so malformed JSON, trailing data and a
/// repeated `type` are reported before the type or any field is judged.
///
/// # Errors
/// [`ProtocolError`] describing the first violation found.
pub fn decode_payload(payload: &[u8]) -> Result<ControlMessage, ProtocolError> {
    use serde::de::DeserializeSeed;
    let text = std::str::from_utf8(payload).map_err(|_| ProtocolError::InvalidUtf8)?;
    let parse = |own: u32| -> Result<RawObject, ProtocolError> {
        let mut de = serde_json::Deserializer::from_str(text);
        let raw = ObjectSeed { own }.deserialize(&mut de).map_err(|e| {
            if e.classify() == serde_json::error::Category::Data {
                ProtocolError::NotAnObject
            } else {
                ProtocolError::MalformedJson
            }
        })?;
        de.end().map_err(|_| ProtocolError::TrailingData)?;
        Ok(raw)
    };
    // Pass 1: only `type` is retained; this also checks the whole payload's
    // syntax.
    let raw = parse(TYPE_MASK)?;
    let pairs = &Pairs {
        pairs: &raw.pairs,
        dups: raw.dups,
    };
    check_duplicates(pairs, &["type"])?;
    let ty = str_value(
        find(pairs, "type").ok_or(ProtocolError::MissingField("type"))?,
        "type",
    )?;
    let mask = match ty {
        "client_hello" => HELLO_MASK,
        "server_welcome" => WELCOME_MASK,
        "format_update" => FORMAT_MASK,
        "ping" => PING_MASK,
        "pong" => PONG_MASK,
        "goodbye" => GOODBYE_MASK,
        _ => return Err(ProtocolError::UnknownType),
    };
    let versioned = match ty {
        "client_hello" => Some(Versioned::ClientHello),
        "server_welcome" => Some(Versioned::ServerWelcome),
        _ => None,
    };
    if let Some(message) = versioned {
        // Version-only pass (SPEC §4.A.2): nothing but `type` and
        // `protocol_version` is decoded before the version check, so a bad
        // value in any other field cannot mask a version mismatch.
        let raw = parse(VERSION_MASK)?;
        let pairs = &Pairs {
            pairs: &raw.pairs,
            dups: raw.dups,
        };
        check_duplicates(pairs, &["protocol_version"])?;
        let v = find(pairs, "protocol_version")
            .ok_or(ProtocolError::MissingField("protocol_version"))?;
        let Val::Num(n) = v else {
            return Err(ProtocolError::WrongType("protocol_version"));
        };
        match n.as_u64() {
            Some(v) if v == u64::from(PROTOCOL_VERSION) => {}
            Some(version) => return Err(ProtocolError::VersionMismatch { message, version }),
            None if n.is_i64() => {
                return Err(ProtocolError::OutOfRange("protocol_version"));
            }
            None => return Err(ProtocolError::NotInteger("protocol_version")),
        }
    }
    // Full pass: retain only the fields this message type declares.
    let raw = parse(mask)?;
    let pairs = &Pairs {
        pairs: &raw.pairs,
        dups: raw.dups,
    };
    match ty {
        "client_hello" => decode_hello(pairs),
        "server_welcome" => decode_welcome(pairs),
        "format_update" => decode_format_update(pairs),
        "ping" => decode_ping(pairs),
        "pong" => decode_pong(pairs),
        "goodbye" => decode_goodbye(pairs),
        _ => Err(ProtocolError::UnknownType),
    }
}

/// Sans-I/O incremental frame decoder.
///
/// Owns one fixed 4096 B payload buffer allocated in [`FrameDecoder::new`]. A
/// bad length prefix is rejected as soon as its 4 bytes are seen, before any
/// payload byte is buffered. After any error the decoder is poisoned.
pub struct FrameDecoder {
    buf: Box<[u8]>,
    header: [u8; 4],
    header_len: usize,
    /// Payload length once the header is complete (0 until then).
    payload_len: usize,
    filled: usize,
    poisoned: bool,
}

impl Default for FrameDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameDecoder {
    #[must_use]
    pub fn new() -> Self {
        Self {
            buf: vec![0u8; MAX_PAYLOAD].into_boxed_slice(),
            header: [0; 4],
            header_len: 0,
            payload_len: 0,
            filled: 0,
            poisoned: false,
        }
    }

    /// True when some, but not all, bytes of a frame have been received. The
    /// session layer arms its 2 s partial-frame deadline while this holds.
    #[must_use]
    pub fn is_mid_frame(&self) -> bool {
        !self.poisoned && (self.header_len > 0 || self.filled > 0)
    }

    /// True after an error; every later call returns [`ProtocolError::Poisoned`].
    #[must_use]
    pub fn is_poisoned(&self) -> bool {
        self.poisoned
    }

    /// Consume bytes from `input` until one frame completes or input runs out.
    ///
    /// Returns `Ok(Some(msg))` when a frame completed; `input` is advanced past
    /// it and may still hold further frames, so call again until `Ok(None)`.
    /// `Ok(None)` means all of `input` was consumed.
    ///
    /// # Errors
    /// Any [`ProtocolError`]; the decoder is then poisoned.
    pub fn decode(&mut self, input: &mut &[u8]) -> Result<Option<ControlMessage>, ProtocolError> {
        if self.poisoned {
            return Err(ProtocolError::Poisoned);
        }
        let r = self.decode_inner(input);
        if r.is_err() {
            self.poisoned = true;
        }
        r
    }

    fn decode_inner(&mut self, input: &mut &[u8]) -> Result<Option<ControlMessage>, ProtocolError> {
        while self.header_len < 4 {
            let Some((&b, rest)) = input.split_first() else {
                return Ok(None);
            };
            *input = rest;
            self.header[self.header_len] = b;
            self.header_len += 1;
        }
        if self.payload_len == 0 {
            let n = u32::from_be_bytes(self.header);
            if n == 0 {
                return Err(ProtocolError::EmptyFrame);
            }
            if n as usize > MAX_PAYLOAD {
                return Err(ProtocolError::FrameTooLarge(n));
            }
            self.payload_len = n as usize;
        }
        let take = (self.payload_len - self.filled).min(input.len());
        let (head, rest) = input.split_at(take);
        self.buf[self.filled..self.filled + take].copy_from_slice(head);
        *input = rest;
        self.filled += take;
        if self.filled < self.payload_len {
            return Ok(None);
        }
        let len = self.payload_len;
        self.header_len = 0;
        self.payload_len = 0;
        self.filled = 0;
        decode_payload(&self.buf[..len]).map(Some)
    }
}

#[cfg(test)]
#[path = "control_tests.rs"]
mod tests;
