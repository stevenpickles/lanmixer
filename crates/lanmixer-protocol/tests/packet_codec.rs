//! Codec, delta and packetizer tests (SPEC §4.B, §7 M1 test 1).

use lanmixer_protocol::packet::{
    DecodeError, EncodeError, FLAG_END_OF_STREAM, FLAG_RESET_STREAM, HEADER_LEN, Header,
    MAX_DATAGRAM_LEN, Packetizer, PacketizerError, RECV_BUF_LEN, decode, delta, encode,
    payload_samples,
};

struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

fn max_frames(channels: u8) -> u64 {
    1376 / (u64::from(channels) * 4)
}

fn random_header(rng: &mut SplitMix64) -> Header {
    let channels = 1 + (rng.next() % 2) as u8;
    Header {
        flags: (rng.next() & 0x03) as u8,
        client_id: rng.next() as u16,
        channels,
        session_id: 1 + (rng.next() % 0xFFFF_FFFF) as u32,
        seq: rng.next() as u32,
        frame_index: rng.next() as u32,
        frame_count: (1 + rng.next() % max_frames(channels)) as u16,
        stream_epoch: rng.next() as u8,
    }
}

fn valid_datagram(h: &Header, rng: &mut SplitMix64) -> Vec<u8> {
    let n = usize::from(h.frame_count) * usize::from(h.channels);
    let samples: Vec<f32> = (0..n).map(|_| f32::from_bits(rng.next() as u32)).collect();
    let mut out = vec![0u8; RECV_BUF_LEN];
    let len = encode(h, &samples, &mut out).unwrap();
    out.truncate(len);
    out
}

#[test]
fn byte_vector_matches_spec() {
    let h = Header {
        flags: 0,
        client_id: 3,
        channels: 2,
        session_id: 0x1A2B_3C4D,
        seq: 5,
        frame_index: 240,
        frame_count: 48,
        stream_epoch: 0,
    };
    let samples = [0.5f32; 96];
    let mut out = [0u8; RECV_BUF_LEN];
    let len = encode(&h, &samples, &mut out).unwrap();
    assert_eq!(len, 408);
    let expect = [
        0x4C, 0x4D, 0x01, 0x00, 0x03, 0x00, 0x02, 0x00, 0x4D, 0x3C, 0x2B, 0x1A, 0x05, 0x00, 0x00,
        0x00, 0xF0, 0x00, 0x00, 0x00, 0x30, 0x00, 0x00, 0x00,
    ];
    assert_eq!(&out[..HEADER_LEN], &expect);
    let (dh, payload) = decode(&out[..len]).unwrap();
    assert_eq!(dh, h);
    assert_eq!(payload.len(), 384);
    assert!(payload_samples(payload).all(|s| s == 0.5));
}

#[test]
fn round_trip_random() {
    let mut rng = SplitMix64(0xC0DE_C0DE);
    for _ in 0..20_000 {
        let h = random_header(&mut rng);
        let n = usize::from(h.frame_count) * usize::from(h.channels);
        let samples: Vec<f32> = (0..n).map(|_| f32::from_bits(rng.next() as u32)).collect();
        let mut out = [0u8; RECV_BUF_LEN];
        let len = encode(&h, &samples, &mut out).unwrap();
        assert_eq!(len, h.datagram_len());
        let (dh, payload) = decode(&out[..len]).unwrap();
        assert_eq!(dh, h);
        let back: Vec<u32> = payload_samples(payload).map(f32::to_bits).collect();
        let orig: Vec<u32> = samples.iter().map(|s| s.to_bits()).collect();
        assert_eq!(back, orig);
    }
}

#[test]
fn flag_constants_and_both_flags() {
    assert_eq!(FLAG_RESET_STREAM, 1);
    assert_eq!(FLAG_END_OF_STREAM, 2);
    let mut rng = SplitMix64(1);
    let mut h = random_header(&mut rng);
    h.flags = FLAG_RESET_STREAM | FLAG_END_OF_STREAM;
    let d = valid_datagram(&h, &mut rng);
    assert_eq!(decode(&d).unwrap().0.flags, 3);
}

fn base() -> (Header, Vec<u8>) {
    let mut rng = SplitMix64(7);
    let mut h = random_header(&mut rng);
    h.channels = 2;
    h.frame_count = 10;
    h.flags = 0;
    let d = valid_datagram(&h, &mut rng);
    (h, d)
}

#[test]
fn every_rejection() {
    let (_, good) = base();
    assert!(decode(&good).is_ok());
    assert_eq!(decode(&good[..23]), Err(DecodeError::TooShort));
    assert_eq!(decode(&[]), Err(DecodeError::TooShort));
    let long = vec![0u8; MAX_DATAGRAM_LEN + 1];
    assert_eq!(decode(&long), Err(DecodeError::TooLong));
    let mutate = |f: &dyn Fn(&mut Vec<u8>)| {
        let mut d = good.clone();
        f(&mut d);
        decode(&d).unwrap_err()
    };
    assert_eq!(mutate(&|d| d[0] = b'X'), DecodeError::BadMagic);
    assert_eq!(mutate(&|d| d[1] = b'X'), DecodeError::BadMagic);
    assert_eq!(mutate(&|d| d[2] = 2), DecodeError::BadVersion);
    for bit in 2..8 {
        assert_eq!(mutate(&|d| d[3] = 1 << bit), DecodeError::BadFlags);
    }
    assert_eq!(mutate(&|d| d[7] = 1), DecodeError::BadSampleFormat);
    assert_eq!(mutate(&|d| d[6] = 0), DecodeError::BadChannels);
    assert_eq!(mutate(&|d| d[6] = 3), DecodeError::BadChannels);
    assert_eq!(mutate(&|d| d[23] = 1), DecodeError::BadReserved);
    assert_eq!(
        mutate(&|d| d[20..22].copy_from_slice(&[0, 0])),
        DecodeError::ZeroFrameCount
    );
    assert_eq!(
        mutate(&|d| d[8..12].copy_from_slice(&[0; 4])),
        DecodeError::ZeroSessionId
    );
    assert_eq!(mutate(&|d| d.push(0)), DecodeError::LengthMismatch);
    assert_eq!(
        mutate(&|d| d.truncate(d.len() - 4)),
        DecodeError::LengthMismatch
    );
    // Channels changed to mono without changing the length.
    assert_eq!(mutate(&|d| d[6] = 1), DecodeError::LengthMismatch);
    // frame_count larger than the buffer holds (but within 1400 bytes).
    assert_eq!(mutate(&|d| d[20] = 11), DecodeError::LengthMismatch);
}

/// Builds a header-valid datagram of exactly `len` bytes (payload zeroed).
fn header_valid_datagram(channels: u8, len: usize) -> Vec<u8> {
    let payload = len - HEADER_LEN;
    let frames = payload / (usize::from(channels) * 4);
    assert_eq!(HEADER_LEN + frames * usize::from(channels) * 4, len);
    let h = Header {
        flags: 0,
        client_id: 1,
        channels,
        session_id: 5,
        seq: 0,
        frame_index: 0,
        frame_count: frames as u16,
        stream_epoch: 0,
    };
    let samples = vec![0f32; frames * usize::from(channels)];
    let mut out = vec![0u8; len];
    assert_eq!(encode(&h, &samples, &mut out), Ok(len));
    out
}

#[test]
fn max_size_accepted_oversize_rejected_with_valid_headers() {
    let ok = header_valid_datagram(2, MAX_DATAGRAM_LEN);
    assert_eq!(ok.len(), 1400);
    let (h, payload) = decode(&ok).unwrap();
    assert_eq!(h.frame_count, 172);
    assert_eq!(payload.len(), 1376);
    // Header fields are valid; only the total length is over the limit.
    for (channels, len) in [(1u8, 1404usize), (2, 1408)] {
        let mut d = vec![0u8; len];
        let h = Header {
            flags: 0,
            client_id: 1,
            channels,
            session_id: 5,
            seq: 0,
            frame_index: 0,
            frame_count: ((len - HEADER_LEN) / (usize::from(channels) * 4)) as u16,
            stream_epoch: 0,
        };
        let head = &ok[..HEADER_LEN];
        d[..HEADER_LEN].copy_from_slice(head);
        d[6] = channels;
        d[20..22].copy_from_slice(&h.frame_count.to_le_bytes());
        assert_eq!(h.datagram_len(), len);
        assert_eq!(decode(&d), Err(DecodeError::TooLong));
    }
}

#[test]
fn encode_into_exact_size_out() {
    let (h, _) = base();
    let s = [0.25f32; 20];
    let total = h.datagram_len();
    let mut exact = vec![0u8; total];
    assert_eq!(encode(&h, &s, &mut exact), Ok(total));
    assert_eq!(decode(&exact).unwrap().0, h);
    let mut short = vec![0u8; total - 1];
    assert_eq!(encode(&h, &s, &mut short), Err(EncodeError::OutputTooShort));
}

#[test]
fn encode_enforces_invariants() {
    let (h, _) = base();
    let s = [0f32; 20];
    let mut out = [0u8; RECV_BUF_LEN];
    assert!(encode(&h, &s, &mut out).is_ok());
    let e = |h: Header, s: &[f32], o: &mut [u8]| encode(&h, s, o).unwrap_err();
    assert_eq!(
        e(Header { flags: 4, ..h }, &s, &mut out),
        EncodeError::BadFlags
    );
    assert_eq!(
        e(Header { channels: 3, ..h }, &s, &mut out),
        EncodeError::BadChannels
    );
    assert_eq!(
        e(Header { channels: 0, ..h }, &s, &mut out),
        EncodeError::BadChannels
    );
    assert_eq!(
        e(
            Header {
                frame_count: 0,
                ..h
            },
            &[],
            &mut out
        ),
        EncodeError::ZeroFrameCount
    );
    assert_eq!(
        e(Header { session_id: 0, ..h }, &s, &mut out),
        EncodeError::ZeroSessionId
    );
    let big = vec![0f32; 173 * 2];
    assert_eq!(
        e(
            Header {
                frame_count: 173,
                ..h
            },
            &big,
            &mut out
        ),
        EncodeError::TooLong
    );
    assert_eq!(e(h, &s[..19], &mut out), EncodeError::SampleCountMismatch);
    assert_eq!(e(h, &s, &mut out[..103]), EncodeError::OutputTooShort);
    assert_eq!(e(h, &s, &mut []), EncodeError::OutputTooShort);
}

#[test]
fn decode_never_panics_random_buffers() {
    let mut rng = SplitMix64(0xDEAD_BEEF);
    let mut buf = [0u8; 1500];
    for i in 0..150_000u32 {
        let len = (rng.next() % 1501) as usize;
        for b in buf.iter_mut().take(len) {
            *b = rng.next() as u8;
        }
        // Half the time make the header plausible so deeper checks run.
        if i % 2 == 0 && len >= HEADER_LEN {
            buf[0] = b'L';
            buf[1] = b'M';
            buf[2] = 1;
            buf[3] &= 3;
            buf[6] = 1 + (buf[6] & 1);
            buf[7] = 0;
            buf[23] = 0;
        }
        let _ = decode(&buf[..len]);
    }
}

#[test]
fn single_field_mutations_never_panic() {
    let mut rng = SplitMix64(99);
    for _ in 0..500 {
        let h = random_header(&mut rng);
        let d = valid_datagram(&h, &mut rng);
        assert!(decode(&d).is_ok());
        for pos in 0..HEADER_LEN {
            for val in [0u8, 1, 2, 3, 0x7F, 0x80, 0xFC, 0xFF, rng.next() as u8] {
                let mut m = d.clone();
                m[pos] = val;
                let _ = decode(&m);
            }
        }
        for cut in [0, 1, 23, 24, 25, d.len().saturating_sub(1)] {
            let _ = decode(&d[..cut.min(d.len())]);
        }
    }
}

#[test]
fn delta_wraps() {
    assert_eq!(delta(0, u32::MAX), 1);
    assert_eq!(delta(u32::MAX, 0), -1);
    assert_eq!(delta(0x8000_0000, 0), i32::MIN);
    assert_eq!(delta(0, 0x8000_0000), i32::MIN);
    assert_eq!(delta(0x7FFF_FFFF, 0), i32::MAX);
    assert_eq!(delta(5, 5), 0);
    assert_eq!(delta(10, 3), 7);
    assert_eq!(delta(3, 10), -7);
}

const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

fn sizes(fs: u32, ch: u8, m: u8, n: usize) -> Vec<u16> {
    Packetizer::new(fs, ch, m).unwrap().split(n).collect()
}

#[test]
fn packetizer_rejects_bad_args() {
    assert_eq!(
        Packetizer::new(8000, 1, 1).unwrap_err(),
        PacketizerError::UnsupportedRate
    );
    assert_eq!(
        Packetizer::new(48_000, 0, 1).unwrap_err(),
        PacketizerError::BadChannels
    );
    assert_eq!(
        Packetizer::new(48_000, 3, 1).unwrap_err(),
        PacketizerError::BadChannels
    );
    assert_eq!(
        Packetizer::new(48_000, 1, 0).unwrap_err(),
        PacketizerError::BadPacketDuration
    );
    assert_eq!(
        Packetizer::new(48_000, 1, 3).unwrap_err(),
        PacketizerError::BadPacketDuration
    );
    assert_eq!(sizes(48_000, 2, 1, 0), Vec::<u16>::new());
}

type Row = (u32, u8, usize, &'static [u16], &'static [u16]);

#[test]
fn nominal_table() {
    // (fs, m, nominal, mono sizes, stereo sizes)
    let rows: [Row; 12] = [
        (44100, 1, 44, &[44], &[44]),
        (48000, 1, 48, &[48], &[48]),
        (88200, 1, 88, &[88], &[88]),
        (96000, 1, 96, &[96], &[96]),
        (176400, 1, 176, &[176], &[88, 88]),
        (192000, 1, 192, &[192], &[96, 96]),
        (44100, 2, 88, &[88], &[88]),
        (48000, 2, 96, &[96], &[96]),
        (88200, 2, 176, &[176], &[88, 88]),
        (96000, 2, 192, &[192], &[96, 96]),
        (176400, 2, 353, &[177, 176], &[118, 118, 117]),
        (192000, 2, 384, &[192, 192], &[128, 128, 128]),
    ];
    for (fs, m, nominal, mono, stereo) in rows {
        assert_eq!(sizes(fs, 1, m, nominal), mono, "mono {fs} {m}");
        assert_eq!(sizes(fs, 2, m, nominal), stereo, "stereo {fs} {m}");
    }
    let bytes = |ch: usize, v: &[u16]| {
        v.iter()
            .map(|&f| 24 + usize::from(f) * ch * 4)
            .collect::<Vec<_>>()
    };
    assert_eq!(bytes(1, &[177, 176]), [732, 728]);
    assert_eq!(bytes(2, &[118, 118, 117]), [968, 968, 960]);
}

#[test]
fn capture_block_table() {
    let rep = |a: u16, x: usize, b: u16, y: usize| {
        let mut v = vec![a; x];
        v.extend(std::iter::repeat_n(b, y));
        v
    };
    assert_eq!(sizes(48000, 2, 1, 480), rep(48, 10, 0, 0));
    assert_eq!(sizes(48000, 2, 1, 1024), rep(47, 12, 46, 10));
    assert_eq!(sizes(48000, 2, 1, 128), [43, 43, 42]);
    assert_eq!(sizes(44100, 2, 1, 441), rep(41, 1, 40, 10));
    assert_eq!(sizes(192000, 2, 1, 1920), rep(160, 12, 0, 0));
    let bytes = |v: &[u16]| {
        v.iter()
            .map(|&f| 24 + usize::from(f) * 8)
            .collect::<Vec<_>>()
    };
    assert_eq!(bytes(&[48])[0], 408);
    assert_eq!(bytes(&[47, 46]), [400, 392]);
    assert_eq!(bytes(&[43, 42]), [368, 360]);
    assert_eq!(bytes(&[41, 40]), [352, 344]);
    assert_eq!(bytes(&[160])[0], 1304);
}

#[test]
fn packetizer_exhaustive_properties() {
    for fs in RATES {
        for ch in 1..=2u8 {
            for m in 1..=2u8 {
                let pk = Packetizer::new(fs, ch, m).unwrap();
                let nominal = (u64::from(fs) * u64::from(m) + 500) / 1000;
                let p = nominal.min(max_frames(ch)) as usize;
                assert_eq!(usize::from(pk.max_frames()), p);
                for n in 1..=8192usize {
                    let it = pk.split(n);
                    let k = n.div_ceil(p);
                    assert_eq!(it.len(), k);
                    let v: Vec<u16> = it.collect();
                    assert_eq!(v.len(), k);
                    assert_eq!(v.iter().map(|&x| usize::from(x)).sum::<usize>(), n);
                    let max = usize::from(*v.iter().max().unwrap());
                    let min = usize::from(*v.iter().min().unwrap());
                    assert!(max - min <= 1, "{fs} {ch} {m} {n}");
                    assert!(v.windows(2).all(|w| w[0] >= w[1]), "larger first");
                    assert!(min >= 1);
                    for &f in &v {
                        let len = HEADER_LEN + usize::from(f) * usize::from(ch) * 4;
                        assert!(len <= MAX_DATAGRAM_LEN, "{fs} {ch} {m} {n}");
                    }
                }
            }
        }
    }
}

#[test]
fn spec_192k_stereo_1ms_is_2x96() {
    assert_eq!(sizes(192_000, 2, 1, 192), [96, 96]);
}
