//! DNS TXT answer parsing for domain verification.
//!
//! The input is whatever `dig +short TXT` (or a configured equivalent) prints.
//! A TXT record is a sequence of character-strings; `dig` prints each as a
//! quoted string, so several quoted chunks on one line concatenate into one
//! record. Presentation escapes (`\"`, `\\`, `\DDD`) must be decoded.
//!
//! The parser is bounded and exact: oversized input, unterminated strings and
//! invalid UTF-8 are rejected, and a record only matches when it equals the
//! expected value exactly.

/// Maximum accepted output size in bytes.
pub const MAX_OUTPUT: usize = 64 * 1024;
/// Maximum accepted line length in bytes.
pub const MAX_LINE: usize = 2048;
/// Maximum number of records inspected.
pub const MAX_RECORDS: usize = 64;
/// Maximum decoded record length in bytes.
pub const MAX_RECORD: usize = 1024;

/// Return true when any TXT record equals `expected` exactly.
pub fn txt_matches(output: &str, expected: &str) -> bool {
    if expected.is_empty() {
        return false;
    }
    parse_txt_records(output)
        .iter()
        .any(|record| record == expected)
}

/// Decode the TXT records in `output`.
pub fn parse_txt_records(output: &str) -> Vec<String> {
    let mut records = Vec::new();
    if output.len() > MAX_OUTPUT {
        return records;
    }
    for line in output.lines().take(MAX_RECORDS) {
        if line.len() > MAX_LINE {
            continue;
        }
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if let Some(record) = parse_line(line) {
            if record.len() <= MAX_RECORD {
                records.push(record);
            }
        }
    }
    records
}

fn parse_line(line: &str) -> Option<String> {
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    let mut chunks = 0;

    while index < bytes.len() {
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() {
            break;
        }

        if bytes[index] == b'"' {
            index += 1;
            loop {
                if index >= bytes.len() {
                    return None;
                }
                match bytes[index] {
                    b'"' => {
                        index += 1;
                        break;
                    }
                    b'\\' => {
                        index += 1;
                        if index >= bytes.len() {
                            return None;
                        }
                        if bytes[index].is_ascii_digit() {
                            let mut value: u32 = 0;
                            let mut digits = 0;
                            while index < bytes.len() && bytes[index].is_ascii_digit() && digits < 3
                            {
                                value = value * 10 + u32::from(bytes[index] - b'0');
                                index += 1;
                                digits += 1;
                            }
                            if value > 255 {
                                return None;
                            }
                            out.push(value as u8);
                        } else {
                            out.push(bytes[index]);
                            index += 1;
                        }
                    }
                    byte => {
                        out.push(byte);
                        index += 1;
                    }
                }
            }
        } else {
            let start = index;
            while index < bytes.len() && !bytes[index].is_ascii_whitespace() {
                index += 1;
            }
            out.extend_from_slice(&bytes[start..index]);
        }

        chunks += 1;
        if out.len() > MAX_RECORD {
            return None;
        }
    }

    if chunks == 0 {
        return None;
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_simple_quoted_record() {
        assert!(txt_matches(
            "\"r3panel-verify=abc\"\n",
            "r3panel-verify=abc"
        ));
    }

    #[test]
    fn concatenates_quoted_chunks() {
        assert!(txt_matches(
            "\"r3panel-verify=\" \"abc\"\n",
            "r3panel-verify=abc"
        ));
    }

    #[test]
    fn decodes_escapes() {
        assert!(txt_matches(
            "\"r3panel-verify=\\097bc\"",
            "r3panel-verify=abc"
        ));
        assert!(txt_matches(
            "\"r3panel-verify=\\\"x\\\"\"",
            "r3panel-verify=\"x\""
        ));
    }

    #[test]
    fn accepts_unquoted_tokens_and_multiple_lines() {
        assert!(txt_matches(
            "other.example\nr3panel-verify=abc\n",
            "r3panel-verify=abc"
        ));
        assert!(txt_matches("r3panel-verify=abc", "r3panel-verify=abc"));
    }

    #[test]
    fn requires_an_exact_match() {
        assert!(!txt_matches(
            "\"xr3panel-verify=abc\"",
            "r3panel-verify=abc"
        ));
        assert!(!txt_matches(
            "\"r3panel-verify=abcx\"",
            "r3panel-verify=abc"
        ));
        assert!(!txt_matches("\"\"", "r3panel-verify=abc"));
        assert!(!txt_matches("", "r3panel-verify=abc"));
    }

    #[test]
    fn rejects_malformed_and_oversized_input() {
        assert!(!txt_matches("\"unterminated", "r3panel-verify=abc"));
        assert!(!txt_matches("\"\\999\"", "x"));
        let huge = "a".repeat(MAX_OUTPUT + 1);
        assert!(parse_txt_records(&huge).is_empty());
        let long_line = "a".repeat(MAX_LINE + 1);
        assert!(parse_txt_records(&long_line).is_empty());
    }

    #[test]
    fn ignores_comments() {
        assert!(!txt_matches("; r3panel-verify=abc\n", "r3panel-verify=abc"));
    }
}
