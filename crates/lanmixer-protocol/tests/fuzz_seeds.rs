//! Keeps the committed cargo-fuzz seed corpus (`fuzz/seeds/<target>/`) in sync
//! with the codec. Seeds are generated from `encode` / `encode_frame` /
//! `encode_payload`; this test asserts the committed files are exactly the
//! generated set and that each one decodes (or is rejected) as intended.
//!
//! To regenerate after a codec change:
//! `LANMIXER_REGEN_FUZZ_SEEDS=1 cargo test -p lanmixer-protocol --test fuzz_seeds`

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use lanmixer_protocol::control::{
    ClientHello, ControlMessage, FormatUpdate, FrameDecoder, Goodbye, GoodbyeReason, Os, Ping,
    Pong, ServerWelcome, decode_payload, encode_frame, encode_payload,
};
use lanmixer_protocol::packet::{
    FLAG_END_OF_STREAM, FLAG_RESET_STREAM, HEADER_LEN, Header, MAX_DATAGRAM_LEN, decode, encode,
};

const TARGETS: [&str; 3] = ["udp_decode", "control_payload", "control_frames"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Expect {
    Accept,
    Reject,
}

struct Seed {
    target: &'static str,
    name: &'static str,
    bytes: Vec<u8>,
    expect: Expect,
}

fn seed(target: &'static str, name: &'static str, bytes: Vec<u8>, expect: Expect) -> Seed {
    Seed {
        target,
        name,
        bytes,
        expect,
    }
}

fn datagram(channels: u8, frames: u16, flags: u8) -> Vec<u8> {
    let header = Header {
        flags,
        client_id: 3,
        channels,
        session_id: 0x1234_5678,
        seq: 41,
        frame_index: 96_000,
        frame_count: frames,
        stream_epoch: 2,
    };
    let n = usize::from(frames) * usize::from(channels);
    // Exact in f32, so the bytes are identical on every platform (no libm).
    let samples: Vec<f32> = (0..n).map(|i| (i % 64) as f32 / 64.0 - 0.5).collect();
    let mut out = vec![0u8; MAX_DATAGRAM_LEN];
    let len = encode(&header, &samples, &mut out).expect("encode seed datagram");
    out.truncate(len);
    out
}

fn messages() -> Vec<(&'static str, ControlMessage)> {
    vec![
        (
            "client_hello",
            ControlMessage::ClientHello(ClientHello {
                protocol_version: 1,
                client_uuid: "123e4567-e89b-12d3-a456-426614174000".into(),
                client_name: "studio-pc.1".into(),
                os: Os::Windows,
                sample_rate: 48_000,
                channels: 2,
                sample_format: "f32le".into(),
                packet_duration_ms: 5,
                capture_block_frames: 480,
            }),
        ),
        (
            "server_welcome",
            ControlMessage::ServerWelcome(ServerWelcome {
                protocol_version: 1,
                client_id: 7,
                session_id: 0xDEAD_BEEF,
                udp_port: 41_000,
                server_sample_rate: 48_000,
                heartbeat_interval_ms: 1000,
            }),
        ),
        (
            "format_update",
            ControlMessage::FormatUpdate(FormatUpdate {
                session_id: 99,
                stream_epoch: 3,
                sample_rate: 96_000,
                channels: 1,
            }),
        ),
        (
            "ping",
            ControlMessage::Ping(Ping {
                seq: 12,
                client_monotonic_us: 1_234_567_890,
                last_rtt_us: Some(850),
            }),
        ),
        (
            "ping_no_rtt",
            ControlMessage::Ping(Ping {
                seq: 13,
                client_monotonic_us: u64::MAX,
                last_rtt_us: None,
            }),
        ),
        (
            "pong",
            ControlMessage::Pong(Pong {
                seq: 12,
                client_monotonic_us: 1_234_567_890,
            }),
        ),
        (
            "goodbye",
            ControlMessage::Goodbye(Goodbye {
                reason: GoodbyeReason::ServerFull,
                session_id: Some(5),
                message: Some("server is full".into()),
            }),
        ),
        (
            "goodbye_bare",
            ControlMessage::Goodbye(Goodbye {
                reason: GoodbyeReason::Shutdown,
                session_id: None,
                message: None,
            }),
        ),
    ]
}

fn generate() -> Vec<Seed> {
    use Expect::{Accept, Reject};
    let mut s = Vec::new();

    let t = "udp_decode";
    s.push(seed(t, "mono", datagram(1, 48, 0), Accept));
    s.push(seed(t, "stereo", datagram(2, 48, 0), Accept));
    s.push(seed(
        t,
        "flag_reset",
        datagram(2, 24, FLAG_RESET_STREAM),
        Accept,
    ));
    s.push(seed(
        t,
        "flag_end",
        datagram(2, 24, FLAG_END_OF_STREAM),
        Accept,
    ));
    s.push(seed(
        t,
        "flags_both",
        datagram(1, 24, FLAG_RESET_STREAM | FLAG_END_OF_STREAM),
        Accept,
    ));
    s.push(seed(t, "max_mono", datagram(1, 344, 0), Accept));
    s.push(seed(t, "max_stereo", datagram(2, 172, 0), Accept));
    s.push(seed(t, "min_one_frame", datagram(1, 1, 0), Accept));
    let mut bad_magic = datagram(1, 4, 0);
    bad_magic[0] = b'X';
    s.push(seed(t, "reject_bad_magic", bad_magic, Reject));
    let mut bad_flags = datagram(1, 4, 0);
    bad_flags[3] = 0x04;
    s.push(seed(t, "reject_reserved_flag", bad_flags, Reject));
    let mut zero_session = datagram(1, 4, 0);
    zero_session[8..12].fill(0);
    s.push(seed(t, "reject_zero_session", zero_session, Reject));
    let mut short = datagram(2, 4, 0);
    short.pop();
    s.push(seed(t, "reject_length_mismatch", short, Reject));
    s.push(seed(
        t,
        "reject_too_short",
        datagram(1, 1, 0)[..HEADER_LEN - 1].to_vec(),
        Reject,
    ));

    let t = "control_payload";
    for (name, msg) in messages() {
        s.push(seed(
            t,
            name,
            encode_payload(&msg).expect("encode seed payload"),
            Accept,
        ));
    }
    s.push(seed(
        t,
        "goodbye_unknown_reason",
        br#"{"type":"goodbye","reason":"from_the_future"}"#.to_vec(),
        Accept,
    ));
    s.push(seed(
        t,
        "reject_unknown_type",
        br#"{"type":"nope"}"#.to_vec(),
        Reject,
    ));
    s.push(seed(
        t,
        "reject_version_mismatch",
        br#"{"type":"client_hello","protocol_version":2}"#.to_vec(),
        Reject,
    ));
    s.push(seed(
        t,
        "reject_trailing_data",
        br#"{"type":"pong","seq":1,"client_monotonic_us":2} x"#.to_vec(),
        Reject,
    ));

    // control_frames: byte 0 low nibble = number of chunk-size bytes that
    // follow, then the sizes, then the framed stream.
    let t = "control_frames";
    for (name, msg) in messages() {
        let mut bytes = vec![0x00];
        bytes.extend(encode_frame(&msg).expect("encode seed frame"));
        s.push(seed(t, name, bytes, Accept));
    }
    let mut stream = vec![0x03, 3, 0, 6];
    for (_, msg) in messages().into_iter().take(4) {
        stream.extend(encode_frame(&msg).expect("encode seed frame"));
    }
    s.push(seed(t, "multi_frame_chunked", stream, Accept));
    s.push(seed(
        t,
        "reject_empty_frame",
        vec![0x00, 0, 0, 0, 0],
        Reject,
    ));
    s.push(seed(
        t,
        "reject_frame_too_large",
        vec![0x00, 0, 0, 0x10, 0x01],
        Reject,
    ));
    let mut bad_json = vec![0x01, 2, 0, 0, 0, 4];
    bad_json.extend_from_slice(b"nope");
    s.push(seed(t, "reject_malformed_json", bad_json, Reject));
    s
}

fn seeds_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/seeds")
}

fn check_decodes(s: &Seed) {
    let ok = match s.target {
        "udp_decode" => decode(&s.bytes).is_ok(),
        "control_payload" => decode_payload(&s.bytes).is_ok(),
        "control_frames" => {
            let n = usize::from(s.bytes[0] & 0x0F);
            let mut input = &s.bytes[1 + n..];
            let mut dec = FrameDecoder::new();
            let mut ok = true;
            loop {
                match dec.decode(&mut input) {
                    Ok(Some(_)) => {}
                    Ok(None) => break,
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            ok && !dec.is_mid_frame()
        }
        other => panic!("unknown target {other}"),
    };
    assert_eq!(
        ok,
        s.expect == Expect::Accept,
        "{}/{}: unexpected decode result",
        s.target,
        s.name
    );
}

#[test]
fn committed_seeds_match_generated() {
    let seeds = generate();
    for s in &seeds {
        check_decodes(s);
    }
    let dir = seeds_dir();
    if std::env::var("LANMIXER_REGEN_FUZZ_SEEDS").is_ok_and(|v| v == "1") {
        for t in TARGETS {
            let d = dir.join(t);
            if d.exists() {
                fs::remove_dir_all(&d).expect("clear seed dir");
            }
            fs::create_dir_all(&d).expect("create seed dir");
        }
        for s in &seeds {
            fs::write(dir.join(s.target).join(s.name), &s.bytes).expect("write seed");
        }
    }
    let mut expected = BTreeSet::new();
    for s in &seeds {
        let path = dir.join(s.target).join(s.name);
        let on_disk = fs::read(&path).unwrap_or_else(|e| {
            panic!(
                "{}: {e}; run with LANMIXER_REGEN_FUZZ_SEEDS=1 to regenerate",
                path.display()
            )
        });
        assert_eq!(
            on_disk, s.bytes,
            "{}/{} is stale; run with LANMIXER_REGEN_FUZZ_SEEDS=1",
            s.target, s.name
        );
        expected.insert(format!("{}/{}", s.target, s.name));
    }
    let mut found = BTreeSet::new();
    for t in TARGETS {
        for e in fs::read_dir(dir.join(t)).expect("read seed dir") {
            let e = e.expect("dir entry");
            found.insert(format!("{t}/{}", e.file_name().to_string_lossy()));
        }
    }
    assert_eq!(found, expected, "unexpected extra or missing seed files");
}
