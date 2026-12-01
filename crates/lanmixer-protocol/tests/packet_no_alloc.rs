//! Proves the codec hot paths do not allocate (SPEC §5.1, §7 M1 test 7).

use lanmixer_protocol::packet::{
    Header, Packetizer, RECV_BUF_LEN, decode, encode, payload_samples,
};
use std::hint::black_box;

use lanmixer_testkit::no_alloc::assert_no_alloc;

fn header(channels: u8, frame_count: u16) -> Header {
    Header {
        flags: 0,
        client_id: 1,
        channels,
        session_id: 77,
        seq: 9,
        frame_index: 1234,
        frame_count,
        stream_epoch: 2,
    }
}

#[test]
fn encode_decode_iterate_do_not_allocate() {
    let h = header(2, 48);
    let samples: Vec<f32> = (0..96).map(|i| i as f32 * 0.01).collect();
    let mut out = vec![0u8; RECV_BUF_LEN];

    let len = assert_no_alloc(|| encode(black_box(&h), black_box(&samples), &mut out).unwrap());
    let (dh, sum, count) = assert_no_alloc(|| {
        let (dh, payload) = decode(black_box(&out[..len])).unwrap();
        let mut sum = 0.0f32;
        let mut count = 0usize;
        for s in payload_samples(payload) {
            sum += s;
            count += 1;
        }
        (dh, sum, count)
    });
    assert_eq!(dh, h);
    assert_eq!(count, 96);
    assert!(sum > 0.0);

    // Error paths too.
    let r = assert_no_alloc(|| decode(black_box(&out[..10])));
    assert!(r.is_err());
    let r = assert_no_alloc(|| encode(black_box(&h), black_box(&samples[..5]), &mut out));
    assert!(r.is_err());
}

#[test]
fn max_size_datagram_does_not_allocate() {
    let h = header(2, 172);
    let samples: Vec<f32> = (0..344).map(|i| i as f32 * 0.5).collect();
    let mut out = vec![0u8; RECV_BUF_LEN];

    let len = assert_no_alloc(|| encode(black_box(&h), black_box(&samples), &mut out).unwrap());
    assert_eq!(len, 1400);
    let (dh, count) = assert_no_alloc(|| {
        let (dh, payload) = decode(black_box(&out[..len])).unwrap();
        (dh, payload_samples(payload).count())
    });
    assert_eq!(dh, h);
    assert_eq!(count, 344);
}

#[test]
fn packetizer_split_does_not_allocate() {
    let (total, count) = assert_no_alloc(|| {
        let pk = Packetizer::new(192_000, 2, 1).unwrap();
        let mut total = 0usize;
        let mut count = 0usize;
        for n in [1usize, 192, 1920, 8192] {
            for f in pk.split(n) {
                total += usize::from(f);
                count += 1;
            }
        }
        (total, count)
    });
    assert_eq!(total, 1 + 192 + 1920 + 8192);
    assert!(count > 4);
}
