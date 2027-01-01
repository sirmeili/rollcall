//! Hexadecimal text, read as Python's `bytes.fromhex` reads it: in any case, with spaces allowed
//! between bytes.

/// The bytes, or where the first mistake is.
pub fn from_hex(text: &str) -> Result<Vec<u8>, usize> {
    let mut bytes = Vec::new();
    let mut characters = text.chars().enumerate();
    while let Some((at, high)) = characters.next() {
        if high.is_ascii_whitespace() || high == '\x0b' {
            continue;
        }
        let high = high.to_digit(16).ok_or(at)?;
        let low = characters.next().and_then(|(_, low)| low.to_digit(16));
        let byte = high * 16 + low.ok_or(at + 1)?;
        bytes.push(byte.try_into().map_err(|_| at)?);
    }
    Ok(bytes)
}

/// The tag key constant, as it is set: at most 64 bytes, and nothing between them.
pub fn read_salt(text: &str) -> Option<Vec<u8>> {
    let is_plain = text.len() <= 128 && text.bytes().all(|byte| byte.is_ascii_hexdigit());
    from_hex(text).ok().filter(|_| is_plain)
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02X}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Python 3.12 makes of the same text.
    #[test]
    fn it_reads_what_python_reads() {
        assert_eq!(from_hex("0aFF \t10\n"), Ok(vec![10, 255, 16]));
        assert_eq!(from_hex(""), Ok(vec![]));
        for (text, mistake) in [("zz", 0), ("0", 1), ("00 0", 4), ("0 0", 1), ("00é0", 2)] {
            assert_eq!(from_hex(text), Err(mistake), "{text}");
        }
    }
}
