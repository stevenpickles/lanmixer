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
    let ControlMessage::ClientHello(mut h) = dec(HELLO).unwrap() else {
        unreachable!()
    };
    h.sample_format = "a".repeat(5000);
    let m = ControlMessage::ClientHello(h);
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
    let e = ProtocolError::VersionMismatch {
        message: Versioned::ClientHello,
        version: 2,
    };
    assert_eq!(
        dec(r#"{"type":"client_hello","protocol_version":2}"#),
        Err(e.clone())
    );
    assert_eq!(
        dec(r#"{"type":"server_welcome","protocol_version":2,"client_id":"x"}"#),
        Err(ProtocolError::VersionMismatch {
            message: Versioned::ServerWelcome,
            version: 2
        })
    );
    assert_eq!(
        dec(r#"{"type":"client_hello","protocol_version":0}"#),
        Err(ProtocolError::VersionMismatch {
            message: Versioned::ClientHello,
            version: 0
        })
    );
    assert_eq!(e.goodbye_reason(), GoodbyeReason::VersionMismatch);
    assert_eq!(
        e.to_string(),
        "unsupported protocol_version 2 in client_hello"
    );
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
    let mut reframed_ok = 0usize;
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

        // Mutate the payload itself and re-frame it with a correct length
        // prefix, so the mutation reaches payload decoding.
        let mut payload = seeds[(rng.next() % seeds.len() as u64) as usize][4..].to_vec();
        for _ in 0..=(rng.next() % 4) {
            let pos = (rng.next() % payload.len() as u64) as usize;
            match rng.next() % 4 {
                0 => payload[pos] = rng.next() as u8,
                1 => payload[pos] ^= 1 << (rng.next() % 8),
                2 => {
                    payload.remove(pos);
                    if payload.is_empty() {
                        payload.push(b'{');
                    }
                }
                _ => payload.insert(pos, rng.next() as u8),
            }
        }
        let f = frame_of(&payload);
        let mut d = FrameDecoder::new();
        for c in f.chunks(1 + i % 7) {
            let mut inp = c;
            while let Ok(Some(_)) = d.decode(&mut inp) {}
        }
        reframed_ok += usize::from(through_decoder(&payload).is_ok_and(|m| m.is_some()));
    }
    // Enough mutants must survive to exercise the accepting paths too.
    assert!(reframed_ok > 100, "{reframed_ok}");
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

fn frame_of(p: &[u8]) -> Vec<u8> {
    let mut f = (p.len() as u32).to_be_bytes().to_vec();
    f.extend_from_slice(p);
    f
}

fn through_decoder(p: &[u8]) -> Result<Option<ControlMessage>, ProtocolError> {
    let f = frame_of(p);
    let mut inp = f.as_slice();
    FrameDecoder::new().decode(&mut inp)
}

#[test]
fn nesting_limit_inside_unknown_field() {
    let nested = |depth: usize| {
        format!(
            r#"{{"type":"ping","seq":1,"client_monotonic_us":2,"x":{}{}}}"#,
            "[".repeat(depth),
            "]".repeat(depth)
        )
    };
    // serde_json skips `IgnoredAny` values iteratively: no recursion limit
    // applies to unknown values and no stack grows. The 4096 B payload cap
    // bounds the depth, and the maximum balanced depth must decode.
    let max = (MAX_PAYLOAD - nested(0).len()) / 2;
    for depth in [126, 127, 128, max] {
        let p = nested(depth);
        assert!(p.len() <= MAX_PAYLOAD);
        assert!(through_decoder(p.as_bytes()).unwrap().is_some(), "{depth}");
    }
    // Unbalanced nesting is still malformed.
    let p = nested(127).replacen(']', "", 1);
    assert_eq!(
        through_decoder(p.as_bytes()),
        Err(ProtocolError::MalformedJson)
    );
    // Same inside a declared field: skipped, then a type error.
    let declared = format!(
        r#"{{"type":"ping","seq":{}1{},"client_monotonic_us":2}}"#,
        "[".repeat(127),
        "]".repeat(127)
    );
    assert_eq!(
        through_decoder(declared.as_bytes()),
        Err(ProtocolError::WrongType("seq"))
    );
}

#[test]
fn full_frame_of_open_brackets() {
    let p = vec![b'['; MAX_PAYLOAD];
    assert_eq!(p.len(), 4096);
    assert_eq!(through_decoder(&p), Err(ProtocolError::NotAnObject));
    let mut q = br#"{"type":"ping","x":"#.to_vec();
    q.resize(MAX_PAYLOAD, b'[');
    assert_eq!(through_decoder(&q), Err(ProtocolError::MalformedJson));
}

#[test]
fn hostile_frames_allocate_little() {
    use lanmixer_testkit::no_alloc::count_allocs;
    let head = r#"{"type":"ping","seq":1,"client_monotonic_us":2,"x":"#;
    // (a) ~1900-deep nesting in an unknown field.
    let mut deep = head.to_owned();
    deep.push_str(&"[".repeat(1900));
    deep.push_str(&"]".repeat(1900));
    deep.push('}');
    // (b) a 4 KiB array of small values in an unknown field.
    let mut wide = head.to_owned();
    wide.push('[');
    while wide.len() < MAX_PAYLOAD - 4 {
        wide.push_str("1,");
    }
    wide.push_str("1]}");
    // (c) thousands of tiny unknown keys, objects and strings.
    let mut keys = String::from(r#"{"type":"ping","seq":1,"client_monotonic_us":2"#);
    while keys.len() < MAX_PAYLOAD - 16 {
        keys.push_str(r#","k":{"a":[]}"#);
    }
    keys.push('}');
    // (d) a 4 KiB run of a repeated declared-but-irrelevant key, then a ping.
    let mut dupes = String::from("{");
    while dupes.len() < MAX_PAYLOAD - 64 {
        dupes.push_str(r#""os":"a","#);
    }
    dupes.push_str(r#""type":"ping","seq":1,"client_monotonic_us":2}"#);
    // (e) a ping plus one short string value for every distinct declared key
    // the ping does not declare (17 of them), each of which used to cost an
    // allocation.
    let mut foreign = String::from(r#"{"type":"ping","seq":1,"client_monotonic_us":2"#);
    let mut n_foreign = 0;
    for k in KNOWN_FIELDS.iter().filter(|k| !PING_FIELDS.contains(k)) {
        foreign.push_str(&format!(r#","{k}":"v""#));
        n_foreign += 1;
    }
    foreign.push('}');
    assert_eq!(n_foreign, 17);
    // (f) a valid hello (six own strings; two retaining passes plus the
    // version pass) with a deeply nested unknown field.
    let mut hello = HELLO.trim_end_matches('}').to_owned();
    hello.push_str(r#","x":"#);
    hello.push_str(&"[".repeat(1900));
    hello.push_str(&"]".repeat(1900));
    hello.push('}');
    // (g) a valid hello followed by one unknown key of 513 `\n` escapes, a
    // literal run of 512, one more escape and a literal run of 1024. Every
    // pass decodes the key into serde_json's scratch buffer, which doubles
    // from 8 to 4096 bytes (9 reallocs per pass): the worst case for
    // allocation, worse than nesting (8 per pass). Reaching all nine needs
    // the buffer to grow in small steps, hence the escape between the runs.
    let esc_key = format!(
        "{}{}{}{}",
        "\\n".repeat(513),
        "a".repeat(512),
        "\\n",
        "b".repeat(1024)
    );
    let with_key = |m: &str| {
        let mut p = m.trim_end_matches('}').to_owned();
        p.push_str(&format!(r#","{esc_key}":1}}"#));
        p
    };
    let esc = with_key(HELLO);
    let bye_esc = with_key(BYE);
    let ping_esc = with_key(PING);
    let welcome_esc = with_key(WELCOME);
    let format_esc = with_key(FORMAT);
    // (h) a goodbye with both retained strings plus a deeply nested unknown
    // field.
    let mut bye = BYE.trim_end_matches('}').to_owned();
    bye.push_str(r#","x":"#);
    bye.push_str(&"[".repeat(1900));
    bye.push_str(&"]".repeat(1900));
    bye.push('}');
    for (name, p) in [
        ("deep", deep),
        ("wide", wide),
        ("keys", keys),
        ("dupes", dupes),
        ("foreign", foreign),
        ("hello", hello),
        ("hello_esc", esc),
        ("welcome_esc", welcome_esc),
        ("goodbye", bye),
        ("goodbye_esc", bye_esc),
        ("ping_esc", ping_esc),
        ("format_esc", format_esc),
    ] {
        let mut p = p.into_bytes();
        assert!(p.len() <= MAX_PAYLOAD, "{name}");
        // Pad with trailing whitespace to exactly 4096 bytes.
        p.resize(MAX_PAYLOAD, b' ');
        let f = frame_of(&p);
        let mut d = FrameDecoder::new();
        let mut inp = f.as_slice();
        let (r, c) = count_allocs(|| d.decode(&mut inp));
        assert!(matches!(r, Ok(Some(_))), "{name}: {r:?}");
        eprintln!("{name}: {c:?}");
        // Measured (allocs/reallocs): skipped keys and values cost nothing,
        // whether undeclared, declared by another message, or repeated. A
        // non-hello frame costs the two pass vectors and pass 1's `type`
        // `String` (3/0: wide, dupes, foreign), plus serde_json's skip stack
        // where a pass skips deep or many-object values (deep 5/16, keys 5/0).
        // A hello adds the version pass's vector, 4 retained `String`s and 3
        // owned output strings, and skips the deep field in three passes:
        // 14/24; with a long escaped unknown key instead, the scratch buffer
        // grows in each pass (hello_esc 14/27, welcome 7/27, goodbye 8/18,
        // ping and format_update 5/18). A goodbye retains `reason` and
        // `message`; only `message` is owned (`reason` becomes an enum), plus
        // two passes' vectors, `type` and the scratch buffer (8/16 nested).
        // The old `Value` path made thousands of allocations here.
        //
        // The bounds are exact measurements, so they will change on a
        // serde_json or toolchain bump; adjusting them then is expected.
        let (max_allocs, max_reallocs) = match name {
            "hello" => (14, 24),
            "hello_esc" => (14, 27),
            "welcome_esc" => (7, 27),
            "goodbye" => (8, 16),
            "goodbye_esc" => (8, 18),
            "ping_esc" | "format_esc" => (5, 18),
            "foreign" | "dupes" | "wide" => (3, 0),
            "keys" => (5, 0),
            "deep" => (5, 16),
            _ => unreachable!("{name}"),
        };
        assert!(c.allocs <= max_allocs, "{name}: {c:?}");
        assert!(c.reallocs <= max_reallocs, "{name}: {c:?}");
    }
}

#[test]
fn encode_enforces_stateless_rules() {
    let bad = |f| Err(EncodeError::InvalidField(f));
    let hello = |f: &dyn Fn(&mut ClientHello)| {
        let ControlMessage::ClientHello(mut h) = dec(HELLO).unwrap() else {
            unreachable!()
        };
        f(&mut h);
        encode_payload(&ControlMessage::ClientHello(h))
    };
    assert!(hello(&|_| {}).is_ok());
    assert_eq!(hello(&|h| h.protocol_version = 2), bad("protocol_version"));
    assert_eq!(
        hello(&|h| h.client_uuid = UUID.to_uppercase()),
        bad("client_uuid")
    );
    assert_eq!(
        hello(&|h| h.client_uuid.pop().map(drop).unwrap_or(())),
        bad("client_uuid")
    );
    assert_eq!(hello(&|h| h.client_name.clear()), bad("client_name"));
    assert_eq!(hello(&|h| h.client_name = "a b".into()), bad("client_name"));
    assert_eq!(
        hello(&|h| h.client_name = "a".repeat(33)),
        bad("client_name")
    );

    let welcome = |f: &dyn Fn(&mut ServerWelcome)| {
        let ControlMessage::ServerWelcome(mut w) = dec(WELCOME).unwrap() else {
            unreachable!()
        };
        f(&mut w);
        encode_payload(&ControlMessage::ServerWelcome(w))
    };
    assert!(welcome(&|w| w.heartbeat_interval_ms = 100).is_ok());
    assert!(welcome(&|w| w.heartbeat_interval_ms = 10_000).is_ok());
    assert_eq!(
        welcome(&|w| w.heartbeat_interval_ms = 99),
        bad("heartbeat_interval_ms")
    );
    assert_eq!(
        welcome(&|w| w.heartbeat_interval_ms = 10_001),
        bad("heartbeat_interval_ms")
    );
    assert_eq!(welcome(&|w| w.session_id = 0), bad("session_id"));
    assert_eq!(
        welcome(&|w| w.protocol_version = 0),
        bad("protocol_version")
    );

    let fu = ControlMessage::FormatUpdate(FormatUpdate {
        session_id: 0,
        stream_epoch: 1,
        sample_rate: 44100,
        channels: 2,
    });
    assert_eq!(encode_payload(&fu), bad("session_id"));

    let bye = |sid: Option<u32>, msg: Option<String>| {
        encode_payload(&ControlMessage::Goodbye(Goodbye {
            reason: GoodbyeReason::Timeout,
            session_id: sid,
            message: msg,
        }))
    };
    assert!(bye(Some(1), Some("é".repeat(256))).is_ok());
    assert_eq!(bye(Some(0), None), bad("session_id"));
    assert_eq!(bye(None, Some("é".repeat(257))), bad("message"));
    assert_eq!(bye(None, Some("a\nb".into())), bad("message"));
}

#[test]
fn goodbye_message_rejects_c0_controls() {
    let inv = Err(ProtocolError::InvalidField("message"));
    let g = |m: &str| {
        dec(&format!(
            r#"{{"type":"goodbye","reason":"timeout","message":"{m}"}}"#
        ))
    };
    assert!(g("plain \u{7f} \u{e9}").is_ok());
    assert!(g(" ~").is_ok());
    for esc in [
        r"\u0000",
        r"\u0001",
        r"\n",
        r"\t",
        r"\r",
        r"\u001f",
        r"a\u001b[0m",
    ] {
        assert_eq!(g(esc), inv, "{esc}");
    }
    // A raw control byte is already invalid JSON.
    assert_eq!(
        decode_payload(b"{\"type\":\"goodbye\",\"reason\":\"timeout\",\"message\":\"a\nb\"}"),
        Err(ProtocolError::MalformedJson)
    );
}

#[test]
fn duplicate_protocol_version_is_protocol_error() {
    let dup = |ty: &str, a: &str, b: &str| {
        dec(&format!(
            r#"{{"type":"{ty}","protocol_version":{a},"protocol_version":{b}}}"#
        ))
    };
    for ty in ["client_hello", "server_welcome"] {
        // Neither a matching nor a mismatching pair becomes version_mismatch.
        for (a, b) in [("1", "1"), ("1", "2"), ("2", "1"), ("2", "2")] {
            let e = dup(ty, a, b).unwrap_err();
            assert_eq!(e, ProtocolError::DuplicateField("protocol_version"));
            assert_eq!(e.goodbye_reason(), GoodbyeReason::ProtocolError);
        }
    }
}

#[test]
fn repeated_declared_keys_keep_first_and_flag_own_duplicates() {
    // A repeated key declared elsewhere but not by `ping` is ignored.
    let m = dec(r#"{"type":"ping","os":"a","os":"b","seq":7,"client_monotonic_us":1234567}"#);
    assert_eq!(m, dec(PING));
    // Repeats of the message's own declared fields still error, whatever the
    // position or value type, and the first value is the one kept.
    for (p, f) in [
        (
            r#"{"type":"ping","seq":1,"seq":2,"client_monotonic_us":3}"#,
            "seq",
        ),
        (
            r#"{"type":"ping","seq":1,"client_monotonic_us":3,"type":"ping"}"#,
            "type",
        ),
        (
            r#"{"type":"ping","seq":1,"client_monotonic_us":3,"last_rtt_us":1,"last_rtt_us":[]}"#,
            "last_rtt_us",
        ),
    ] {
        assert_eq!(dec(p), Err(ProtocolError::DuplicateField(f)), "{p}");
    }
    // Every declared field of every type is covered by the mask.
    let hello_dup = HELLO.replacen("{", r#"{"os":"linux","#, 1);
    assert_eq!(dec(&hello_dup), Err(ProtocolError::DuplicateField("os")));
}

#[test]
fn unknown_fields_are_syntax_checked_only() {
    let with = |v: &str| {
        dec(&format!(
            r#"{{"type":"ping","seq":7,"client_monotonic_us":1234567,"x":{v}}}"#
        ))
    };
    // Overflowing number and lone surrogate escape both decode.
    assert_eq!(with("1e999"), dec(PING));
    assert_eq!(with(r#""\ud800""#), dec(PING));
    // Syntax errors are still caught.
    assert_eq!(with("1e"), Err(ProtocolError::MalformedJson));
    assert_eq!(with(r#""abc"#), Err(ProtocolError::MalformedJson));
}

#[test]
fn goodbye_reason_matching_is_exact_and_unknown_is_receivable() {
    for r in ["Timeout", "TIMEOUT", "unknown", "from_the_future"] {
        let g = dec(&format!(r#"{{"type":"goodbye","reason":"{r}"}}"#)).unwrap();
        let ControlMessage::Goodbye(g) = g else {
            panic!("{r}")
        };
        assert_eq!(g.reason, GoodbyeReason::Unknown, "{r}");
    }
}

#[test]
fn foreign_declared_keys_are_syntax_only_on_first_occurrence() {
    // `os` is declared by client_hello, not ping: its value is skipped, so an
    // out-of-range number or lone surrogate decodes, first occurrence or not.
    for v in ["1e999", r#""\ud800""#, "[1e999]", "null", "{}"] {
        for body in [
            format!(r#"{{"os":{v},"type":"ping","seq":1,"client_monotonic_us":2}}"#),
            format!(r#"{{"type":"ping","seq":1,"client_monotonic_us":2,"os":{v}}}"#),
            format!(r#"{{"type":"ping","os":{v},"seq":1,"client_monotonic_us":2,"os":{v}}}"#),
        ] {
            assert!(
                matches!(dec(&body), Ok(ControlMessage::Ping(_))),
                "{body}: {:?}",
                dec(&body)
            );
        }
    }
    // The same value in the message type's own field is still rejected.
    assert_eq!(
        dec(r#"{"type":"ping","seq":1e999,"client_monotonic_us":2}"#),
        Err(ProtocolError::MalformedJson)
    );
    assert_eq!(
        dec(r#"{"type":"ping","seq":1,"client_monotonic_us":2,"last_rtt_us":"x","last_rtt_us":1}"#),
        Err(ProtocolError::DuplicateField("last_rtt_us"))
    );
    // Syntax errors in a foreign declared key are still caught.
    assert_eq!(
        dec(r#"{"os":[1,,],"type":"ping","seq":1,"client_monotonic_us":2}"#),
        Err(ProtocolError::MalformedJson)
    );
}

#[test]
fn every_message_field_is_in_known_fields() {
    let lists = [
        HELLO_FIELDS,
        WELCOME_FIELDS,
        FORMAT_FIELDS,
        PING_FIELDS,
        PONG_FIELDS,
        GOODBYE_FIELDS,
    ];
    for f in lists.iter().flat_map(|l| l.iter()) {
        assert!(KNOWN_FIELDS.contains(f), "{f} missing from KNOWN_FIELDS");
    }
    // And every known field belongs to some message.
    for f in KNOWN_FIELDS {
        assert!(lists.iter().any(|l| l.contains(f)), "{f} declared by none");
    }
}

#[test]
fn version_is_checked_before_other_fields() {
    let hello = |version: &str, rest: &str| {
        dec(&format!(
            r#"{{"type":"client_hello","protocol_version":{version}{rest}}}"#
        ))
    };
    let welcome = |version: &str, rest: &str| {
        dec(&format!(
            r#"{{"type":"server_welcome","protocol_version":{version}{rest}}}"#
        ))
    };
    let mismatch = Err(ProtocolError::VersionMismatch {
        message: Versioned::ClientHello,
        version: 2,
    });
    let welcome_mismatch = Err(ProtocolError::VersionMismatch {
        message: Versioned::ServerWelcome,
        version: 2,
    });
    // A value another field could not decode must not mask the mismatch.
    assert_eq!(hello("2", r#","os":1e999"#), mismatch);
    assert_eq!(hello("2", r#","client_name":"a b""#), mismatch);
    assert_eq!(hello("2", r#","client_name":7,"sample_rate":-1"#), mismatch);
    assert_eq!(welcome("2", r#","udp_port":1e999"#), welcome_mismatch);
    assert_eq!(
        welcome("2", r#","heartbeat_interval_ms":5"#),
        welcome_mismatch
    );
    assert_eq!(welcome("2", r#","session_id":0"#), welcome_mismatch);
    // Also when the bad field precedes the version.
    assert_eq!(
        dec(r#"{"os":1e999,"type":"client_hello","protocol_version":2}"#),
        mismatch
    );
    // Syntax errors anywhere are still caught first, as is a repeated version.
    assert_eq!(
        hello("2", r#","os":[1,,]"#),
        Err(ProtocolError::MalformedJson)
    );
    assert_eq!(
        hello("2", r#","protocol_version":2"#),
        Err(ProtocolError::DuplicateField("protocol_version"))
    );
    // Version 1 with a bad other field still reports that field.
    assert_eq!(
        hello("1", r#","os":1e999"#),
        Err(ProtocolError::MalformedJson)
    );
    assert_eq!(
        welcome("1", ""),
        Err(ProtocolError::MissingField("client_id"))
    );
    assert_eq!(
        hello("1", ""),
        Err(ProtocolError::MissingField("client_uuid"))
    );
}

#[test]
fn pass_one_errors_precede_own_field_errors() {
    // Duplicate `type` beats an own-field value error.
    assert_eq!(
        dec(r#"{"type":"ping","seq":1e999,"client_monotonic_us":1,"type":"ping"}"#),
        Err(ProtocolError::DuplicateField("type"))
    );
    assert_eq!(
        dec(r#"{"type":"ping","seq":"x","client_monotonic_us":1,"type":"pong"}"#),
        Err(ProtocolError::DuplicateField("type"))
    );
    // Trailing data beats an own-field value error and a missing field.
    assert_eq!(
        dec(r#"{"type":"ping","seq":"x","client_monotonic_us":1} x"#),
        Err(ProtocolError::TrailingData)
    );
    assert_eq!(
        dec(r#"{"type":"ping"}{}"#),
        Err(ProtocolError::TrailingData)
    );
    // Unknown type beats problems in the other fields, but not syntax errors
    // or a repeated `type`.
    assert_eq!(
        dec(r#"{"type":"nope","seq":"x","os":1e999}"#),
        Err(ProtocolError::UnknownType)
    );
    assert_eq!(
        dec(r#"{"type":"nope","type":"nope"}"#),
        Err(ProtocolError::DuplicateField("type"))
    );
    assert_eq!(
        dec(r#"{"type":"nope","seq":[1,,]}"#),
        Err(ProtocolError::MalformedJson)
    );
}

#[test]
fn own_field_container_with_lone_surrogate() {
    // An own field holding an object has its keys decoded as strings, so a
    // lone surrogate key is a syntax error; the same escape inside an array
    // is skipped, and the array is merely the wrong type.
    assert_eq!(
        dec(r#"{"type":"ping","seq":{"\ud800":1},"client_monotonic_us":1}"#),
        Err(ProtocolError::MalformedJson)
    );
    assert_eq!(
        dec(r#"{"type":"ping","seq":["\ud800"],"client_monotonic_us":1}"#),
        Err(ProtocolError::WrongType("seq"))
    );
}

#[test]
fn masks_exclude_type_and_cover_declared_fields() {
    for (mask, fields) in [
        (HELLO_MASK, HELLO_FIELDS),
        (WELCOME_MASK, WELCOME_FIELDS),
        (FORMAT_MASK, FORMAT_FIELDS),
        (PING_MASK, PING_FIELDS),
        (PONG_MASK, PONG_FIELDS),
        (GOODBYE_MASK, GOODBYE_FIELDS),
    ] {
        assert_eq!(mask & TYPE_MASK, 0);
        assert_eq!(mask.count_ones() as usize, fields.len() - 1);
    }
}
