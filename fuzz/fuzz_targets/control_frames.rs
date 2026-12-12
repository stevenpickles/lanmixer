//! `FrameDecoder` must give the same messages and error however the byte
//! stream is split. Input layout: byte 0 low nibble `n` = number of chunk-size
//! bytes that follow (0 = feed everything at once); then `n` size bytes
//! (`b % 65`, used cyclically; 0 feeds an empty slice, and a list whose bytes
//! are all 0 modulo 65 feeds the stream in one piece); the rest is the stream.

#![no_main]

use lanmixer_protocol::control::{ControlMessage, FrameDecoder, ProtocolError};
use libfuzzer_sys::fuzz_target;

type Outcome = (Vec<ControlMessage>, Option<ProtocolError>);

/// Feeds `chunk` to `dec`, collecting messages. Stops at the first error.
fn feed(
    dec: &mut FrameDecoder,
    chunk: &[u8],
    msgs: &mut Vec<ControlMessage>,
) -> Option<ProtocolError> {
    let mut input = chunk;
    loop {
        match dec.decode(&mut input) {
            Ok(Some(m)) => msgs.push(m),
            Ok(None) => {
                assert!(input.is_empty(), "decoder returned None with input left");
                return None;
            }
            Err(e) => return Some(e),
        }
    }
}

fn check_poisoned(dec: &mut FrameDecoder) {
    assert!(dec.is_poisoned());
    let mut empty: &[u8] = &[];
    assert_eq!(dec.decode(&mut empty), Err(ProtocolError::Poisoned));
    let mut some: &[u8] = &[0, 0, 0, 1, b'{'];
    assert_eq!(dec.decode(&mut some), Err(ProtocolError::Poisoned));
}

fuzz_target!(|data: &[u8]| {
    let Some((&first, rest)) = data.split_first() else {
        return;
    };
    let n = usize::from(first & 0x0F).min(rest.len());
    let (sizes, stream) = rest.split_at(n);

    let mut whole_dec = FrameDecoder::new();
    let mut whole = Outcome::default();
    whole.1 = feed(&mut whole_dec, stream, &mut whole.0);
    if whole.1.is_some() {
        check_poisoned(&mut whole_dec);
    }

    let mut dec = FrameDecoder::new();
    let mut chunked = Outcome::default();
    let mut pos = 0;
    let mut i = 0;
    // All-zero sizes would never advance: feed in one piece instead.
    let all_zero = sizes.iter().all(|b| b % 65 == 0);
    while pos < stream.len() && chunked.1.is_none() {
        let size = if sizes.is_empty() || all_zero {
            stream.len()
        } else {
            usize::from(sizes[i % sizes.len()]) % 65
        };
        i += 1;
        let end = (pos + size).min(stream.len());
        chunked.1 = feed(&mut dec, &stream[pos..end], &mut chunked.0);
        pos = end;
    }
    if chunked.1.is_some() {
        check_poisoned(&mut dec);
    }

    assert_eq!(chunked, whole);
    assert_eq!(dec.is_mid_frame(), whole_dec.is_mid_frame());
});
