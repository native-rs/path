//! Decode the bounded text sample only when its byte order is explicit.
//! Untagged UTF-8 keeps the existing lossy behaviour; do not guess an ANSI code page.
pub(super) const READ_LIMIT: usize = 8192;
const CHAR_LIMIT: usize = 2400;

pub(super) fn decode(bytes: &[u8]) -> Option<String> {
    let (body, little) = if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
        (rest, true)
    } else if let Some(rest) = bytes.strip_prefix(&[0xfe, 0xff]) {
        (rest, false)
    } else {
        let body = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
        if body.contains(&0) {
            return None;
        }
        return Some(
            String::from_utf8_lossy(body)
                .chars()
                .take(CHAR_LIMIT)
                .collect(),
        );
    };
    if body.len() % 2 != 0 {
        return None;
    }
    let unit = |pair: &[u8]| {
        let pair = [pair[0], pair[1]];
        if little {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        }
    };
    // A sample capped in the middle of a supplementary character is still valid text.
    let split_pair = bytes.len() == READ_LIMIT
        && body
            .last_chunk::<2>()
            .is_some_and(|pair| matches!(unit(pair), 0xd800..=0xdbff));
    let end = body.len() - if split_pair { 2 } else { 0 };
    let mut output = String::new();
    for (i, ch) in char::decode_utf16(body[..end].chunks_exact(2).map(unit)).enumerate() {
        let ch = ch.ok()?;
        if ch == '\0' {
            return None;
        }
        if i < CHAR_LIMIT {
            output.push(ch);
        }
    }
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn encoded(text: &str, little: bool) -> Vec<u8> {
        let mut bytes = if little {
            vec![0xff, 0xfe]
        } else {
            vec![0xfe, 0xff]
        };
        for u in text.encode_utf16() {
            bytes.extend(if little {
                u.to_le_bytes()
            } else {
                u.to_be_bytes()
            });
        }
        bytes
    }
    #[test]
    fn utf16_notepad_text_in_both_byte_orders_matches_utf8() {
        let sample = "Смета\r\nОстатки 👌";
        for little in [true, false] {
            assert_eq!(decode(&encoded(sample, little)).as_deref(), Some(sample));
        }
        let mut bom = vec![0xef, 0xbb, 0xbf];
        bom.extend(sample.as_bytes());
        assert_eq!(decode(&bom).as_deref(), Some(sample));
        assert_eq!(decode(sample.as_bytes()).as_deref(), Some(sample));
        assert_eq!(decode(&[0xff, 0xfe]).as_deref(), Some(""));
    }
    #[test]
    fn binary_and_invalid_utf16_stay_unavailable() {
        for little in [true, false] {
            assert!(decode(&encoded("a\0b", little)).is_none());
        }
        for bytes in [
            &[0xff, 0xfe, 0x12][..],
            &[0xff, 0xfe, 0x00, 0xd8],
            &[0xfe, 0xff, 0xdc, 0x00],
            &[0xff, 0xfe, 0, 0],
            &[0, 0, 0xfe, 0xff],
            b"a\0b",
        ] {
            assert!(decode(bytes).is_none());
        }
    }
    #[test]
    fn sample_is_bounded_in_scalars_and_may_end_inside_one_surrogate_pair() {
        for little in [true, false] {
            let text = format!("{}🚀", "ю".repeat((READ_LIMIT - 2) / 2 - 1));
            let bytes = encoded(&text, little);
            assert_eq!(bytes.len(), READ_LIMIT + 2);
            let visible = decode(&bytes[..READ_LIMIT]).unwrap();
            assert_eq!(visible, "ю".repeat(CHAR_LIMIT));
            let emoji = decode(&encoded(&"🚀".repeat(600), little)).unwrap();
            assert_eq!(emoji.chars().count(), 600);
        }
    }
}
