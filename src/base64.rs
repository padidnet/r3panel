//! Minimal strict base64 for SSH public keys and HTTP Basic credentials.

pub(crate) fn decode(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let chunks = bytes.chunks_exact(4);
    let total = chunks.len();
    for (index, chunk) in chunks.enumerate() {
        let last = index + 1 == total;
        let a = value(chunk[0])?;
        let b = value(chunk[1])?;
        let c = chunk[2];
        let d = chunk[3];
        out.push((a << 2) | (b >> 4));
        if c == b'=' {
            if !last || d != b'=' || b & 0x0f != 0 {
                return None;
            }
            break;
        }
        let c = value(c)?;
        out.push((b << 4) | (c >> 2));
        if d == b'=' {
            if !last || c & 0x03 != 0 {
                return None;
            }
            break;
        }
        let d = value(d)?;
        out.push((c << 6) | d);
    }
    Some(out)
}

pub(crate) fn encode_unpadded(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.get(1).is_some() {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        }
        if chunk.get(2).is_some() {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        }
    }
    out
}

fn value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_without_padding() {
        for bytes in [&b"f"[..], b"fo", b"foo", b"foobar", &[0, 255, 1, 2, 3]] {
            let mut padded = encode_unpadded(bytes);
            while padded.len() % 4 != 0 {
                padded.push('=');
            }
            assert_eq!(decode(&padded).unwrap(), bytes);
        }
        assert_eq!(encode_unpadded(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn rejects_bad_alphabet_padding_and_length() {
        for text in ["", "A", "AAA", "AA=A", "A===", "!!!!", "Zm9v=G=="] {
            assert!(decode(text).is_none(), "{text}");
        }
    }
}
