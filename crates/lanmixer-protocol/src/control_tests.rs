use super::*;

const HELLO: &str = r#"{"type":"client_hello","protocol_version":1,"client_uuid":"6f1c2a9e-3b7d-4c55-9a0e-2f4b8d1e7c33","client_name":"win-c","os":"windows","sample_rate":48000,"channels":2,"sample_format":"f32le","packet_duration_ms":1,"capture_block_frames":480}"#;
const WELCOME: &str = r#"{"type":"server_welcome","protocol_version":1,"client_id":2,"session_id":2914052317,"udp_port":55100,"server_sample_rate":48000,"heartbeat_interval_ms":1000}"#;
const FORMAT: &str = r#"{"type":"format_update","session_id":2914052317,"stream_epoch":1,"sample_rate":44100,"channels":2}"#;
const BYE: &str = r#"{"type":"goodbye","reason":"server_full","message":"8 of 8 slots in use"}"#;
const PING: &str = r#"{"type":"ping","seq":7,"client_monotonic_us":1234567}"#;
const UUID: &str = "6f1c2a9e-3b7d-4c55-9a0e-2f4b8d1e7c33";

fn dec(s: &str) -> Result<ControlMessage, ProtocolError> {
    decode_payload(s.as_bytes())
}

fn all_messages() -> Vec<ControlMessage> {
    vec![
        dec(HELLO).unwrap(),
        dec(WELCOME).unwrap(),
        dec(FORMAT).unwrap(),
        dec(PING).unwrap(),
        ControlMessage::Ping(Ping {
            seq: u32::MAX,
            client_monotonic_us: u64::MAX,
            last_rtt_us: Some(u64::MAX),
        }),
        ControlMessage::Pong(Pong {
            seq: 0,
            client_monotonic_us: 0,
        }),
        dec(BYE).unwrap(),
        ControlMessage::Goodbye(Goodbye {
            reason: GoodbyeReason::Shutdown,
            session_id: Some(5),
            message: None,
        }),
        ControlMessage::Goodbye(Goodbye {
            reason: GoodbyeReason::Replaced,
            session_id: None,
            message: None,
        }),
    ]
}

fn stream() -> Vec<u8> {
    all_messages()
        .iter()
        .flat_map(|m| encode_frame(m).unwrap())
        .collect()
}

#[test]
fn examples_byte_exact() {
    for s in [HELLO, WELCOME, FORMAT, BYE, PING] {
        let m = dec(s).unwrap();
        assert_eq!(encode_payload(&m).unwrap(), s.as_bytes());
    }
}

#[test]
fn ping_frame_is_53_byte_payload() {
    assert_eq!(PING.len(), 53);
    let f = encode_frame(&dec(PING).unwrap()).unwrap();
    assert_eq!(&f[..4], &[0, 0, 0, 0x35]);
    assert_eq!(&f[4..], PING.as_bytes());
}

#[test]
fn round_trip_all() {
    for m in all_messages() {
        assert_eq!(decode_payload(&encode_payload(&m).unwrap()).unwrap(), m);
    }
    let pong = ControlMessage::Pong(Pong {
        seq: 7,
        client_monotonic_us: 1234567,
    });
    assert_eq!(
        encode_payload(&pong).unwrap(),
        br#"{"type":"pong","seq":7,"client_monotonic_us":1234567}"#
    );
}

#[test]
fn optional_fields() {
    let with = dec(r#"{"type":"ping","seq":1,"client_monotonic_us":2,"last_rtt_us":3}"#).unwrap();
    assert!(matches!(
        with,
        ControlMessage::Ping(Ping {
            last_rtt_us: Some(3),
            ..
        })
    ));
    assert_eq!(
        decode_payload(&encode_payload(&with).unwrap()).unwrap(),
        with
    );
    let g = dec(r#"{"type":"goodbye","reason":"timeout","session_id":9,"message":"x"}"#).unwrap();
    assert_eq!(decode_payload(&encode_payload(&g).unwrap()).unwrap(), g);
}

#[test]
fn byte_at_a_time() {
    let mut d = FrameDecoder::new();
    let mut out = Vec::new();
    for b in &stream() {
        let mut inp = std::slice::from_ref(b);
        while let Some(m) = d.decode(&mut inp).unwrap() {
            out.push(m);
        }
        assert!(inp.is_empty());
    }
    assert_eq!(out, all_messages());
    assert!(!d.is_mid_frame());
}

#[test]
fn coalesced_frames() {
    let s = stream();
    let mut d = FrameDecoder::new();
    let mut inp = s.as_slice();
    let mut out = Vec::new();
    while let Some(m) = d.decode(&mut inp).unwrap() {
        out.push(m);
    }
    assert_eq!(out, all_messages());
}

#[test]
fn mid_frame_tracking() {
    let f = encode_frame(&dec(PING).unwrap()).unwrap();
    let mut d = FrameDecoder::new();
    assert!(!d.is_mid_frame());
    let mut inp = &f[..1];
    assert!(d.decode(&mut inp).unwrap().is_none());
    assert!(d.is_mid_frame());
    let mut inp = &f[1..10];
    assert!(d.decode(&mut inp).unwrap().is_none());
    assert!(d.is_mid_frame());
    let mut inp = &f[10..];
    assert!(d.decode(&mut inp).unwrap().is_some());
    assert!(!d.is_mid_frame());
}

#[test]
fn bad_length_rejected_at_header() {
    let mut d = FrameDecoder::new();
    let mut inp: &[u8] = &[0, 0, 0, 0];
    assert_eq!(d.decode(&mut inp), Err(ProtocolError::EmptyFrame));
    assert!(d.is_poisoned());
    assert!(!d.is_mid_frame());
    let mut inp: &[u8] = &[0];
    assert_eq!(d.decode(&mut inp), Err(ProtocolError::Poisoned));

    let mut d = FrameDecoder::new();
    let mut inp: &[u8] = &[0, 0, 0x10, 0x01];
    assert_eq!(d.decode(&mut inp), Err(ProtocolError::FrameTooLarge(4097)));
    let mut d = FrameDecoder::new();
    let mut inp: &[u8] = &[0xff, 0xff, 0xff, 0xff];
    assert_eq!(
        d.decode(&mut inp),
        Err(ProtocolError::FrameTooLarge(u32::MAX))
    );
    assert_eq!(
        ProtocolError::FrameTooLarge(5).goodbye_reason(),
        GoodbyeReason::ProtocolError
    );
}

#[test]
fn payload_error_poisons() {
    let mut d = FrameDecoder::new();
    let mut inp: &[u8] = &[0, 0, 0, 2, b'[', b']'];
    assert_eq!(d.decode(&mut inp), Err(ProtocolError::NotAnObject));
    assert!(d.is_poisoned());
    let f = encode_frame(&dec(PING).unwrap()).unwrap();
    let mut inp = f.as_slice();
    assert_eq!(d.decode(&mut inp), Err(ProtocolError::Poisoned));
}

#[test]
fn max_size_frame_ok() {
    let mut p = String::from(r#"{"type":"ping","seq":1,"client_monotonic_us":2,"pad":""#);
    let tail = r#""}"#;
    p.push_str(&"a".repeat(MAX_PAYLOAD - p.len() - tail.len()));
    p.push_str(tail);
    assert_eq!(p.len(), MAX_PAYLOAD);
    let mut f = (p.len() as u32).to_be_bytes().to_vec();
    f.extend_from_slice(p.as_bytes());
    let mut d = FrameDecoder::new();
    let mut inp = f.as_slice();
    assert!(d.decode(&mut inp).unwrap().is_some());
}

#[test]
fn encode_rejects_oversize_and_unknown() {
    let m = ControlMessage::Goodbye(Goodbye {
        reason: GoodbyeReason::Shutdown,
        session_id: None,
        message: Some("a".repeat(5000)),
    });
    assert!(matches!(
        encode_payload(&m),
        Err(EncodeError::PayloadTooLarge(_))
    ));
    assert!(encode_frame(&m).is_err());
    let u = ControlMessage::Goodbye(Goodbye {
        reason: GoodbyeReason::Unknown,
        session_id: None,
        message: None,
    });
    assert_eq!(encode_payload(&u), Err(EncodeError::UnsendableReason));
}

#[test]
fn unknown_type_and_reason() {
    assert_eq!(dec(r#"{"type":"nope"}"#), Err(ProtocolError::UnknownType));
    assert_eq!(
        dec(r#"{"seq":1}"#),
        Err(ProtocolError::MissingField("type"))
    );
    assert_eq!(dec(r#"{"type":5}"#), Err(ProtocolError::WrongType("type")));
    assert_eq!(
        dec(r#"{"type":"ping","type":"ping"}"#),
        Err(ProtocolError::DuplicateField("type"))
    );
    let g = dec(r#"{"type":"goodbye","reason":"from_the_future"}"#).unwrap();
    assert!(matches!(
        g,
        ControlMessage::Goodbye(Goodbye {
            reason: GoodbyeReason::Unknown,
            ..
        })
    ));
    assert_eq!(
        dec(r#"{"type":"goodbye","reason":5}"#),
        Err(ProtocolError::WrongType("reason"))
    );
}

#[test]
fn version_probe() {
    let e = ProtocolError::VersionMismatch(2);
    assert_eq!(
        dec(r#"{"type":"client_hello","protocol_version":2}"#),
        Err(e.clone())
    );
    assert_eq!(
        dec(r#"{"type":"server_welcome","protocol_version":2,"client_id":"x"}"#),
        Err(e.clone())
    );
    assert_eq!(
        dec(r#"{"type":"client_hello","protocol_version":0}"#),
        Err(ProtocolError::VersionMismatch(0))
    );
    assert_eq!(e.goodbye_reason(), GoodbyeReason::VersionMismatch);
    let ph = |v: &str| {
        dec(&format!(
            r#"{{"type":"client_hello","protocol_version":{v}}}"#
        ))
    };
    assert_eq!(
        dec(r#"{"type":"client_hello"}"#),
        Err(ProtocolError::MissingField("protocol_version"))
    );
    assert_eq!(
        ph(r#""1""#),
        Err(ProtocolError::WrongType("protocol_version"))
    );
    assert_eq!(
        ph("1.0"),
        Err(ProtocolError::NotInteger("protocol_version"))
    );
    assert_eq!(ph("-1"), Err(ProtocolError::OutOfRange("protocol_version")));
    // Version 1 with other fields missing is a protocol error, not a mismatch.
    assert_eq!(ph("1"), Err(ProtocolError::MissingField("client_uuid")));
}

#[test]
fn field_errors() {
    let p = |body: &str| dec(&format!(r#"{{"type":"ping",{body}}}"#));
    assert_eq!(
        p(r#""client_monotonic_us":1"#),
        Err(ProtocolError::MissingField("seq"))
    );
    assert_eq!(
        p(r#""seq":"1","client_monotonic_us":1"#),
        Err(ProtocolError::WrongType("seq"))
    );
    for bad in ["1.5", "1e2", "1.0", "1E0"] {
        assert_eq!(
            p(&format!(r#""seq":{bad},"client_monotonic_us":1"#)),
            Err(ProtocolError::NotInteger("seq"))
        );
    }
    assert_eq!(
        p(r#""seq":4294967296,"client_monotonic_us":1"#),
        Err(ProtocolError::OutOfRange("seq"))
    );
    assert_eq!(
        p(r#""seq":-1,"client_monotonic_us":1"#),
        Err(ProtocolError::OutOfRange("seq"))
    );
    assert_eq!(
        p(r#""seq":1,"seq":2,"client_monotonic_us":1"#),
        Err(ProtocolError::DuplicateField("seq"))
    );
    assert_eq!(
        p(r#""seq":1,"client_monotonic_us":1,"last_rtt_us":null"#),
        Err(ProtocolError::WrongType("last_rtt_us"))
    );
    assert!(p(r#""seq":1,"client_monotonic_us":18446744073709551615"#).is_ok());
    assert_eq!(
        p(r#""seq":1,"client_monotonic_us":18446744073709551616"#),
        Err(ProtocolError::NotInteger("client_monotonic_us"))
    );
    // Unknown fields are ignored, even duplicated ones (recorded SPEC gap).
    assert!(p(r#""seq":1,"client_monotonic_us":1,"x":[1,{"a":null}],"x":2"#).is_ok());
}

#[test]
fn payload_shape_errors() {
    assert_eq!(dec("[1]"), Err(ProtocolError::NotAnObject));
    assert_eq!(dec("5"), Err(ProtocolError::NotAnObject));
    assert_eq!(dec("null"), Err(ProtocolError::NotAnObject));
    assert_eq!(dec(r#""x""#), Err(ProtocolError::NotAnObject));
    assert_eq!(
        dec(PING.trim_end_matches('}')),
        Err(ProtocolError::MalformedJson)
    );
    assert_eq!(dec(" "), Err(ProtocolError::MalformedJson));
    assert_eq!(dec(&format!("{PING}x")), Err(ProtocolError::TrailingData));
    assert_eq!(
        dec(&format!("{PING} {PING}")),
        Err(ProtocolError::TrailingData)
    );
    assert!(dec(&format!(" {PING}\n")).is_ok());
    assert_eq!(
        decode_payload(b"{\"type\":\"\xff\"}"),
        Err(ProtocolError::InvalidUtf8)
    );
    assert_eq!(
        decode_payload(&[0xc0, 0x80]),
        Err(ProtocolError::InvalidUtf8)
    );
    assert_eq!(
        dec(&format!("{{\"a\":{}", "[".repeat(1000))),
        Err(ProtocolError::MalformedJson)
    );
}

#[test]
fn stateless_rules() {
    let hello = |uuid: &str, name: &str, os: &str| {
        dec(&HELLO
            .replace(UUID, uuid)
            .replace("\"win-c\"", &format!("\"{name}\""))
            .replace("\"windows\"", &format!("\"{os}\"")))
    };
    assert!(hello(UUID, "a.b_C-1", "linux").is_ok());
    let inv = |f| Err(ProtocolError::InvalidField(f));
    assert_eq!(
        hello(&UUID.to_uppercase(), "x", "macos"),
        inv("client_uuid")
    );
    assert_eq!(
        hello("6f1c2a9e3b7d4c559a0e2f4b8d1e7c33", "x", "macos"),
        inv("client_uuid")
    );
    assert_eq!(hello(UUID, "", "macos"), inv("client_name"));
    assert_eq!(hello(UUID, &"a".repeat(33), "macos"), inv("client_name"));
    assert_eq!(hello(UUID, "a b", "macos"), inv("client_name"));
    assert_eq!(hello(UUID, "x", "beos"), inv("os"));
    assert!(is_valid_client_name(&"a".repeat(32)));
    assert!(!is_valid_client_name("é"));

    let w = |hb: u32, sid: u32| {
        dec(&WELCOME
            .replace("1000", &hb.to_string())
            .replace("2914052317", &sid.to_string()))
    };
    assert!(w(100, 1).is_ok());
    assert!(w(10000, 1).is_ok());
    assert_eq!(w(99, 1), inv("heartbeat_interval_ms"));
    assert_eq!(w(10001, 1), inv("heartbeat_interval_ms"));
    assert_eq!(w(1000, 0), inv("session_id"));
    assert_eq!(dec(&FORMAT.replace("2914052317", "0")), inv("session_id"));
    assert_eq!(
        dec(r#"{"type":"goodbye","reason":"timeout","session_id":0}"#),
        inv("session_id")
    );

    let g = |n: usize| {
        dec(&format!(
            r#"{{"type":"goodbye","reason":"timeout","message":"{}"}}"#,
            "é".repeat(n)
        ))
    };
    assert!(g(256).is_ok());
    assert_eq!(g(257), inv("message"));
}

#[test]
fn out_of_set_formats_decode() {
    let m = dec(&HELLO
        .replace("48000", "12345")
        .replace("\"f32le\"", "\"s16le\"")
        .replace("\"channels\":2", "\"channels\":9"))
    .unwrap();
    let ControlMessage::ClientHello(h) = m else {
        panic!("not a hello")
    };
    assert_eq!(
        (h.sample_rate, h.channels, h.sample_format.as_str()),
        (12345, 9, "s16le")
    );
    assert!(dec(&FORMAT.replace("44100", "12345")).is_ok());
    assert_eq!(
        dec(&HELLO.replace("\"channels\":2", "\"channels\":256")),
        Err(ProtocolError::OutOfRange("channels"))
    );
}

#[test]
fn duplicate_declared_fields() {
    assert_eq!(
        dec(&HELLO.replace("\"channels\":2", "\"channels\":2,\"channels\":1")),
        Err(ProtocolError::DuplicateField("channels"))
    );
    assert_eq!(
        dec(r#"{"type":"goodbye","reason":"timeout","reason":"timeout"}"#),
        Err(ProtocolError::DuplicateField("reason"))
    );
}

#[test]
fn display_and_mapping() {
    assert!(!ProtocolError::UnknownType.to_string().is_empty());
    assert_eq!(
        ProtocolError::InvalidUtf8.goodbye_reason(),
        GoodbyeReason::ProtocolError
    );
    assert!(!EncodeError::Serialize.to_string().is_empty());
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn never_panics_on_mutated_input() {
    let seeds: Vec<Vec<u8>> = all_messages()
        .iter()
        .map(|m| encode_frame(m).unwrap())
        .collect();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for i in 0..20_000usize {
        let mut buf = seeds[(rng.next() % seeds.len() as u64) as usize].clone();
        for _ in 0..=(rng.next() % 4) {
            let pos = (rng.next() % buf.len() as u64) as usize;
            match rng.next() % 4 {
                0 => buf[pos] = rng.next() as u8,
                1 => buf[pos] ^= 1 << (rng.next() % 8),
                2 => {
                    buf.remove(pos);
                    if buf.is_empty() {
                        buf.push(0);
                    }
                }
                _ => buf.insert(pos, rng.next() as u8),
            }
        }
        let mut d = FrameDecoder::new();
        for c in buf.chunks(1 + i % 7) {
            let mut inp = c;
            while let Ok(Some(_)) = d.decode(&mut inp) {}
        }
        let _ = decode_payload(&buf);
        let _ = decode_payload(&buf[buf.len().min(4)..]);
    }
}

#[test]
fn never_panics_on_table() {
    let cases: &[&[u8]] = &[
        b"",
        b"{",
        b"}",
        b"{}",
        b"{\"type\"}",
        b"{\"type\":}",
        b"{\"type\":\"ping\",}",
        b"\xef\xbb\xbf{}",
        b"{\"type\":\"ping\",\"seq\":1e999,\"client_monotonic_us\":1}",
        b"{\"type\":\"client_hello\",\"protocol_version\":1e999}",
        b"{\"\\ud800\":1}",
        b"\0\0\0",
    ];
    for c in cases {
        let _ = decode_payload(c);
        let mut d = FrameDecoder::new();
        let mut inp: &[u8] = c;
        while let Ok(Some(_)) = d.decode(&mut inp) {}
    }
}
