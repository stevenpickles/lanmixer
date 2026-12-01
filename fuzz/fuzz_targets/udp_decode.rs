//! `packet::decode` must never panic; an accepted datagram must be
//! self-consistent and re-encode to the identical bytes (decode validates
//! every fixed byte: magic, version, reserved flags, sample format, reserved).

#![no_main]

use lanmixer_protocol::packet::{self, MAX_DATAGRAM_LEN};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok((header, payload)) = packet::decode(data) else {
        return;
    };
    assert_eq!(
        payload.len(),
        usize::from(header.frame_count) * usize::from(header.channels) * 4
    );
    assert_eq!(header.datagram_len(), data.len());

    let samples: Vec<f32> = packet::payload_samples(payload).collect();
    assert_eq!(samples.len(), payload.len() / 4);
    let mut out = [0u8; MAX_DATAGRAM_LEN];
    let n = packet::encode(&header, &samples, &mut out).expect("decoded datagram re-encodes");
    assert_eq!(&out[..n], data);
});
