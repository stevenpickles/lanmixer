//! UDP audio packet header and payload: lossless uncompressed transport with a `frame_index` media timeline.
//!
//! Implements SPEC §4.B (header, flags, validation, wrapping deltas,
//! packetizer) and §4.C (supported stream formats). Everything here works on
//! caller-provided buffers and never allocates, so it is safe on audio and
//! network threads (SPEC §5.1).

use std::fmt;

/// Header length in bytes (SPEC §4.B.1).
pub const HEADER_LEN: usize = 24;
/// Largest datagram, header included (SPEC §4.B.1).
pub const MAX_DATAGRAM_LEN: usize = 1400;
/// Largest payload in bytes (`MAX_DATAGRAM_LEN - HEADER_LEN`).
pub const MAX_PAYLOAD_LEN: usize = MAX_DATAGRAM_LEN - HEADER_LEN;
/// Minimum receive buffer size (SPEC §4.B.3).
pub const RECV_BUF_LEN: usize = 1500;
/// `RESET_STREAM` flag: the datagram starts a new timeline.
pub const FLAG_RESET_STREAM: u8 = 0x01;
/// `END_OF_STREAM` flag: the datagram carries the last frames of the timeline.
pub const FLAG_END_OF_STREAM: u8 = 0x02;

const MAGIC: [u8; 2] = *b"LM";
const VERSION: u8 = 1;
const FLAGS_RESERVED_MASK: u8 = 0xFC;
const SAMPLE_BYTES: usize = 4;

/// Supported stream sample rates (SPEC §4.C).
const SUPPORTED_RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

/// Decoded UDP audio header. Magic, version, sample format and the reserved
/// byte are implied: they are fixed on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    /// Flag bits; only [`FLAG_RESET_STREAM`] and [`FLAG_END_OF_STREAM`] are valid.
    pub flags: u8,
    /// Sender's client slot id (range-checked at ingest, not here).
    pub client_id: u16,
    /// Channel count, 1 or 2.
    pub channels: u8,
    /// Session id, nonzero.
    pub session_id: u32,
    /// Wrapping datagram sequence number.
    pub seq: u32,
    /// Wrapping stream-rate index of the first frame of the payload.
    pub frame_index: u32,
    /// Frames in the payload, at least 1.
    pub frame_count: u16,
    /// Format epoch.
    pub stream_epoch: u8,
}

impl Header {
    /// Datagram length implied by `frame_count` and `channels`.
    pub fn datagram_len(&self) -> usize {
        HEADER_LEN + usize::from(self.frame_count) * usize::from(self.channels) * SAMPLE_BYTES
    }
}

/// Why a datagram was rejected by [`decode`] (SPEC §4.B.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// Length below 24 bytes.
    TooShort,
    /// Length above 1400 bytes.
    TooLong,
    /// Magic is not `"LM"`.
    BadMagic,
    /// Version is not 1.
    BadVersion,
    /// Reserved flag bits (`0xFC`) are set.
    BadFlags,
    /// Sample format is not 0 (f32 LE).
    BadSampleFormat,
    /// Channels is not 1 or 2.
    BadChannels,
    /// Reserved byte is not 0.
    BadReserved,
    /// `frame_count` is 0.
    ZeroFrameCount,
    /// `session_id` is 0.
    ZeroSessionId,
    /// Length does not equal `24 + frame_count * channels * 4`.
    LengthMismatch,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooShort => "datagram shorter than 24 bytes",
            Self::TooLong => "datagram longer than 1400 bytes",
            Self::BadMagic => "bad magic",
            Self::BadVersion => "unsupported version",
            Self::BadFlags => "reserved flag bits set",
            Self::BadSampleFormat => "unsupported sample format",
            Self::BadChannels => "channels not 1 or 2",
            Self::BadReserved => "reserved byte not zero",
            Self::ZeroFrameCount => "frame_count is zero",
            Self::ZeroSessionId => "session_id is zero",
            Self::LengthMismatch => "length does not match frame_count and channels",
        })
    }
}

impl std::error::Error for DecodeError {}

/// Why [`encode`] refused to write a datagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodeError {
    /// Reserved flag bits (`0xFC`) are set.
    BadFlags,
    /// Channels is not 1 or 2.
    BadChannels,
    /// `frame_count` is 0.
    ZeroFrameCount,
    /// `session_id` is 0.
    ZeroSessionId,
    /// The datagram would exceed 1400 bytes.
    TooLong,
    /// `samples.len()` is not `frame_count * channels`.
    SampleCountMismatch,
    /// The output buffer is shorter than the datagram.
    OutputTooShort,
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::BadFlags => "reserved flag bits set",
            Self::BadChannels => "channels not 1 or 2",
            Self::ZeroFrameCount => "frame_count is zero",
            Self::ZeroSessionId => "session_id is zero",
            Self::TooLong => "datagram would exceed 1400 bytes",
            Self::SampleCountMismatch => "sample count does not match frame_count and channels",
            Self::OutputTooShort => "output buffer too short",
        })
    }
}

impl std::error::Error for EncodeError {}

/// Decodes and validates a datagram, returning the header and the payload
/// bytes (`frame_count * channels * 4`, interleaved f32 LE). Never panics.
pub fn decode(buf: &[u8]) -> Result<(Header, &[u8]), DecodeError> {
    if buf.len() < HEADER_LEN {
        return Err(DecodeError::TooShort);
    }
    if buf.len() > MAX_DATAGRAM_LEN {
        return Err(DecodeError::TooLong);
    }
    let raw: &[u8; HEADER_LEN] = buf.first_chunk().ok_or(DecodeError::TooShort)?;
    let [
        m0,
        m1,
        version,
        flags,
        c0,
        c1,
        channels,
        sample_format,
        s0,
        s1,
        s2,
        s3,
        q0,
        q1,
        q2,
        q3,
        f0,
        f1,
        f2,
        f3,
        n0,
        n1,
        stream_epoch,
        reserved,
    ] = *raw;
    if [m0, m1] != MAGIC {
        return Err(DecodeError::BadMagic);
    }
    if version != VERSION {
        return Err(DecodeError::BadVersion);
    }
    if flags & FLAGS_RESERVED_MASK != 0 {
        return Err(DecodeError::BadFlags);
    }
    if sample_format != 0 {
        return Err(DecodeError::BadSampleFormat);
    }
    if !(1..=2).contains(&channels) {
        return Err(DecodeError::BadChannels);
    }
    if reserved != 0 {
        return Err(DecodeError::BadReserved);
    }
    let frame_count = u16::from_le_bytes([n0, n1]);
    if frame_count == 0 {
        return Err(DecodeError::ZeroFrameCount);
    }
    let session_id = u32::from_le_bytes([s0, s1, s2, s3]);
    if session_id == 0 {
        return Err(DecodeError::ZeroSessionId);
    }
    let header = Header {
        flags,
        client_id: u16::from_le_bytes([c0, c1]),
        channels,
        session_id,
        seq: u32::from_le_bytes([q0, q1, q2, q3]),
        frame_index: u32::from_le_bytes([f0, f1, f2, f3]),
        frame_count,
        stream_epoch,
    };
    if buf.len() != header.datagram_len() {
        return Err(DecodeError::LengthMismatch);
    }
    let payload = buf.get(HEADER_LEN..).ok_or(DecodeError::TooShort)?;
    Ok((header, payload))
}

/// Encodes `header` and interleaved `samples` into `out`, returning the
/// datagram length. Enforces the same invariants as [`decode`].
pub fn encode(header: &Header, samples: &[f32], out: &mut [u8]) -> Result<usize, EncodeError> {
    if header.flags & FLAGS_RESERVED_MASK != 0 {
        return Err(EncodeError::BadFlags);
    }
    if !(1..=2).contains(&header.channels) {
        return Err(EncodeError::BadChannels);
    }
    if header.frame_count == 0 {
        return Err(EncodeError::ZeroFrameCount);
    }
    if header.session_id == 0 {
        return Err(EncodeError::ZeroSessionId);
    }
    let total = header.datagram_len();
    if total > MAX_DATAGRAM_LEN {
        return Err(EncodeError::TooLong);
    }
    let n_samples = usize::from(header.frame_count) * usize::from(header.channels);
    if samples.len() != n_samples {
        return Err(EncodeError::SampleCountMismatch);
    }
    let dst = out.get_mut(..total).ok_or(EncodeError::OutputTooShort)?;
    let (head, body) = dst
        .split_first_chunk_mut::<HEADER_LEN>()
        .ok_or(EncodeError::OutputTooShort)?;
    let [c0, c1] = header.client_id.to_le_bytes();
    let [s0, s1, s2, s3] = header.session_id.to_le_bytes();
    let [q0, q1, q2, q3] = header.seq.to_le_bytes();
    let [f0, f1, f2, f3] = header.frame_index.to_le_bytes();
    let [n0, n1] = header.frame_count.to_le_bytes();
    let [m0, m1] = MAGIC;
    let bytes: [u8; HEADER_LEN] = [
        m0,
        m1,
        VERSION,
        header.flags,
        c0,
        c1,
        header.channels,
        0,
        s0,
        s1,
        s2,
        s3,
        q0,
        q1,
        q2,
        q3,
        f0,
        f1,
        f2,
        f3,
        n0,
        n1,
        header.stream_epoch,
        0,
    ];
    *head = bytes;
    for (chunk, s) in body
        .as_chunks_mut::<SAMPLE_BYTES>()
        .0
        .iter_mut()
        .zip(samples)
    {
        *chunk = s.to_le_bytes();
    }
    Ok(total)
}

/// Iterates the f32 samples of a payload returned by [`decode`]. A trailing
/// partial sample (not possible for a decoded payload) is ignored.
pub fn payload_samples(payload: &[u8]) -> impl Iterator<Item = f32> + '_ {
    payload
        .as_chunks::<SAMPLE_BYTES>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
}

/// Wrapping signed comparison of two `seq` or `frame_index` values
/// (SPEC §4.B.4). Positive means `a` is after `b`; `0x8000_0000` is "before".
pub fn delta(a: u32, b: u32) -> i32 {
    a.wrapping_sub(b) as i32
}

/// Why [`Packetizer::new`] rejected its arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketizerError {
    /// Sample rate is not in SPEC §4.C.
    UnsupportedRate,
    /// Channels is not 1 or 2.
    BadChannels,
    /// Packet duration is not 1 or 2 ms.
    BadPacketDuration,
}

impl fmt::Display for PacketizerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnsupportedRate => "unsupported sample rate",
            Self::BadChannels => "channels not 1 or 2",
            Self::BadPacketDuration => "packet duration not 1 or 2 ms",
        })
    }
}

impl std::error::Error for PacketizerError {}

/// Splits capture blocks into evenly sized datagram frame counts (SPEC §4.B.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packetizer {
    /// Largest `frame_count` the sender uses.
    p: u16,
}

impl Packetizer {
    /// Creates a packetizer for `fs_in` Hz, `channels` (1 or 2) and
    /// `packet_duration_ms` (1 or 2).
    pub fn new(fs_in: u32, channels: u8, packet_duration_ms: u8) -> Result<Self, PacketizerError> {
        if !SUPPORTED_RATES.contains(&fs_in) {
            return Err(PacketizerError::UnsupportedRate);
        }
        if !(1..=2).contains(&channels) {
            return Err(PacketizerError::BadChannels);
        }
        if !(1..=2).contains(&packet_duration_ms) {
            return Err(PacketizerError::BadPacketDuration);
        }
        let nominal = (u64::from(fs_in) * u64::from(packet_duration_ms) + 500) / 1000;
        let max_dgram = (MAX_PAYLOAD_LEN / (usize::from(channels) * SAMPLE_BYTES)) as u64;
        let p = nominal.min(max_dgram);
        // P <= MAX_PAYLOAD_LEN / 4 = 344 for mono (1376 B / 4 B), so this fits.
        debug_assert!(p <= u64::from(u16::MAX));
        Ok(Self {
            p: u16::try_from(p).unwrap_or(u16::MAX),
        })
    }

    /// Largest frame count per datagram (`P`).
    pub fn max_frames(&self) -> u16 {
        self.p
    }

    /// Frame counts of the datagrams for a block of `n` frames: the first
    /// `n mod k` carry one more frame. `n = 0` yields nothing. Pure
    /// arithmetic; does not allocate.
    pub fn split(&self, n: usize) -> Split {
        let p = usize::from(self.p).max(1);
        let k = n.div_ceil(p);
        let q = n.checked_div(k).unwrap_or(0);
        let r = n.checked_rem(k).unwrap_or(0);
        Split { k, q, r, i: 0 }
    }
}

/// Iterator over datagram frame counts, from [`Packetizer::split`].
#[derive(Debug, Clone)]
pub struct Split {
    k: usize,
    q: usize,
    r: usize,
    i: usize,
}

impl Iterator for Split {
    type Item = u16;

    fn next(&mut self) -> Option<u16> {
        if self.i >= self.k {
            return None;
        }
        let size = if self.i < self.r { self.q + 1 } else { self.q };
        self.i += 1;
        // size <= P <= 344 (see `Packetizer::new`), so this fits.
        debug_assert!(size <= usize::from(u16::MAX));
        Some(u16::try_from(size).unwrap_or(u16::MAX))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = self.k.saturating_sub(self.i);
        (rem, Some(rem))
    }
}

impl ExactSizeIterator for Split {}
