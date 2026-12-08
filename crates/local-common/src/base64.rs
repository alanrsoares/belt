//! Pure, dependency-free Base64 and `Base64URL` encoder and decoder (RFC 4648).

/// Decode a Base64 or `Base64URL` string (with or without `=` padding) into bytes.
pub fn decode(input: &str) -> Result<Vec<u8>, &'static str> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(Vec::new());
    }

    // Single pass: each accepted character is one table lookup and each
    // complete group of four writes its three bytes straight out, so no
    // intermediate buffer is built.
    let mut out = Vec::with_capacity(input.len() / 4 * 3 + 3);
    let mut group = [0u8; 4];
    let mut filled = 0usize;
    let mut seen_padding = false;

    for &byte in input.as_bytes() {
        match byte {
            b'\r' | b'\n' => {}
            b'=' => seen_padding = true,
            _ if seen_padding => return Err("invalid character after base64 padding"),
            _ => {
                let value = DECODE_TABLE[byte as usize];
                if value == 0xFF {
                    return Err("invalid character in base64 string");
                }
                group[filled] = value;
                filled += 1;
                if filled == 4 {
                    out.push((group[0] << 2) | (group[1] >> 4));
                    out.push((group[1] << 4) | (group[2] >> 2));
                    out.push((group[2] << 6) | group[3]);
                    filled = 0;
                }
            }
        }
    }

    match filled {
        0 => {}
        1 => return Err("truncated base64 sequence"),
        2 => out.push((group[0] << 2) | (group[1] >> 4)),
        _ => {
            out.push((group[0] << 2) | (group[1] >> 4));
            out.push((group[1] << 4) | (group[2] >> 2));
        }
    }

    Ok(out)
}

/// 6-bit value of every Base64/Base64URL character; `0xFF` marks the rest.
const DECODE_TABLE: [u8; 256] = build_decode_table();

#[expect(clippy::cast_possible_truncation, reason = "indices stay below 64")]
const fn build_decode_table() -> [u8; 256] {
    let mut table = [0xFFu8; 256];
    let mut i = 0;
    while i < 26 {
        table[b'A' as usize + i] = i as u8;
        table[b'a' as usize + i] = (i + 26) as u8;
        i += 1;
    }
    let mut d = 0;
    while d < 10 {
        table[b'0' as usize + d] = (d + 52) as u8;
        d += 1;
    }
    table[b'+' as usize] = 62;
    table[b'-' as usize] = 62;
    table[b'/' as usize] = 63;
    table[b'_' as usize] = 63;
    table
}

/// Decode Base64/Base64URL into a UTF-8 String.
pub fn decode_to_string(input: &str) -> Result<String, String> {
    let bytes = decode(input).map_err(ToString::to_string)?;
    String::from_utf8(bytes).map_err(|e| format!("invalid UTF-8 sequence: {e}"))
}

/// Encode bytes into a Base64 string with standard `=` padding.
pub fn encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    if data.is_empty() {
        return String::new();
    }

    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    let (chunks, remainder) = data.as_chunks::<3>();

    for chunk in chunks {
        let b0 = chunk[0];
        let b1 = chunk[1];
        let b2 = chunk[2];

        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        out.push(TABLE[(b2 & 0x3f) as usize] as char);
    }

    match remainder.len() {
        0 => {}
        1 => {
            let b0 = remainder[0];
            out.push(TABLE[(b0 >> 2) as usize] as char);
            out.push(TABLE[((b0 & 0x03) << 4) as usize] as char);
            out.push('=');
            out.push('=');
        }
        2 => {
            let b0 = remainder[0];
            let b1 = remainder[1];
            out.push(TABLE[(b0 >> 2) as usize] as char);
            out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
            out.push(TABLE[((b1 & 0x0f) << 2) as usize] as char);
            out.push('=');
        }
        _ => unreachable!(),
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let cases = [
            "",
            "f",
            "fo",
            "foo",
            "foob",
            "fooba",
            "foobar",
            "Hello, World! 🚀",
        ];
        for c in cases {
            let enc = encode(c.as_bytes());
            let dec = decode(&enc).expect("decode failed");
            assert_eq!(String::from_utf8(dec).unwrap(), c);
        }
    }

    #[test]
    fn decode_base64url_and_reject_mid_padding_or_spaces() {
        let header = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9";
        assert_eq!(
            decode_to_string(header).unwrap(),
            r#"{"alg":"HS256","typ":"JWT"}"#
        );
        assert!(decode("-_--").is_ok());
        assert!(decode("a=GVsbG8=").is_err());
        assert!(decode("Bearer eyJ").is_err());
        assert!(decode("a").is_err());
    }
}
