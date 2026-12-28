use std::fmt::Write as _;

pub fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len() * 3);
    for &byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

pub fn human_duration(seconds: u64) -> String {
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

pub fn to_sec(value: &str) -> u64 {
    let value = value.trim();
    if value.is_empty() {
        return 0;
    }
    if value.contains(':') {
        return value.split(':').fold(0_u64, |total, part| {
            total
                .saturating_mul(60)
                .saturating_add(part.trim().parse::<f64>().unwrap_or(0.0) as u64)
        });
    }
    value.parse::<f64>().unwrap_or(0.0).max(0.0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(hex_lower(&[0, 255, 16]), "00ff10");
        assert_eq!(percent_encode("a b/c.mp3"), "a%20b%2Fc.mp3");
        assert_eq!(to_sec("4:30"), 270);
        assert_eq!(to_sec("1:02:03"), 3723);
        assert_eq!(to_sec("270"), 270);
        assert_eq!(human_duration(270), "4:30");
        assert_eq!(human_duration(3723), "1:02:03");
    }
}
