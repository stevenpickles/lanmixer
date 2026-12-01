//! `control::decode_payload` must never panic; an accepted message must
//! survive `encode_payload` -> `decode_payload` unchanged.
//!
//! Legitimate encode rejection: `goodbye` with reason `Unknown` is receive-only
//! (`EncodeError::UnsendableReason`). Any other encode failure is a bug.

#![no_main]

use lanmixer_protocol::control::{
    ControlMessage, EncodeError, GoodbyeReason, MAX_PAYLOAD, decode_payload, encode_payload,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Longer inputs (manual `-max_len`) can decode yet hit `PayloadTooLarge` on
    // re-encode; that is not a bug.
    if data.len() > MAX_PAYLOAD {
        return;
    }
    let Ok(msg) = decode_payload(data) else {
        return;
    };
    match encode_payload(&msg) {
        Ok(bytes) => {
            let again = decode_payload(&bytes).expect("encoded payload decodes");
            assert_eq!(again, msg);
        }
        Err(EncodeError::UnsendableReason) => {
            assert!(matches!(
                &msg,
                ControlMessage::Goodbye(g) if g.reason == GoodbyeReason::Unknown
            ));
        }
        Err(e) => panic!("decoded message failed to encode: {e:?}"),
    }
});
