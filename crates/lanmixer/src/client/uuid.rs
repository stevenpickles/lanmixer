//! Random (version 4) UUIDs in the 36-character lowercase hyphenated form
//! that `client_hello.client_uuid` requires (SPEC §4.A.3), formatted by
//! hand from OS CSPRNG bytes (Gate 1 decision 12: no `uuid` crate).

/// Generates a random v4 UUID from the OS CSPRNG.
///
/// # Errors
///
/// The OS random source failed.
pub fn new_v4() -> Result<String, getrandom::Error> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)?;
    Ok(format_v4(bytes))
}

/// Sets the RFC 4122 version (4) and variant (`10xx`) bits on `bytes` and
/// formats them as `xxxxxxxx-xxxx-4xxx-[89ab]xxx-xxxxxxxxxxxx`.
pub fn format_v4(mut bytes: [u8; 16]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let mut s = String::with_capacity(36);
    for (i, b) in bytes.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            s.push('-');
        }
        s.push(char::from(HEX[usize::from(b >> 4)]));
        s.push(char::from(HEX[usize::from(b & 0x0f)]));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_bytes_format() {
        let u = format_v4([
            0x6f, 0x1c, 0x2a, 0x9e, 0x3b, 0x7d, 0xfc, 0x55, 0x1a, 0x0e, 0x2f, 0x4b, 0x8d, 0x1e,
            0x7c, 0x33,
        ]);
        assert_eq!(u, "6f1c2a9e-3b7d-4c55-9a0e-2f4b8d1e7c33");
    }

    #[test]
    fn all_ones_and_zeros_get_version_and_variant() {
        assert_eq!(format_v4([0; 16]), "00000000-0000-4000-8000-000000000000");
        assert_eq!(
            format_v4([0xff; 16]),
            "ffffffff-ffff-4fff-bfff-ffffffffffff"
        );
    }

    #[test]
    fn random_uuids_are_valid_and_distinct() {
        let a = new_v4().expect("getrandom");
        let b = new_v4().expect("getrandom");
        assert_ne!(a, b);
        for u in [&a, &b] {
            assert_eq!(u.len(), 36);
            let bytes = u.as_bytes();
            assert_eq!(bytes[14], b'4');
            assert!(matches!(bytes[19], b'8' | b'9' | b'a' | b'b'));
            assert!(
                u.chars()
                    .all(|c| c == '-' || c.is_ascii_digit() || ('a'..='f').contains(&c))
            );
        }
    }
}
