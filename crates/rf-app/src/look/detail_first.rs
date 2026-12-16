/// A cold, fast path only for modest rasters. Exclude APNG even when named .png,
/// unrelated bytes with a familiar suffix, and truncated or ambiguous headers.
pub(super) fn modest_static(ext: &str, head: &[u8], dims: Option<(u32, u32)>) -> bool {
    if !dims.is_some_and(|(w, h)| w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 1_048_576) {
        return false;
    }
    match ext {
        "jpg" | "jpeg" => head.starts_with(&[0xff, 0xd8, 0xff]),
        "png" => ordinary_png(head),
        _ => false,
    }
}

fn ordinary_png(head: &[u8]) -> bool {
    let Some(mut chunks) = head.strip_prefix(b"\x89PNG\r\n\x1a\n") else {
        return false;
    };
    if chunks.get(..8) != Some(&b"\x00\x00\x00\x0dIHDR"[..]) {
        return false;
    }
    while let Some(header) = chunks.get(..8) {
        let n = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        match &header[4..] {
            b"IDAT" => return true,
            b"acTL" | b"IEND" => return false,
            _ => {}
        }
        let Some(next) = n.checked_add(12).and_then(|off| chunks.get(off..)) else {
            return false;
        };
        chunks = next;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
    #[test]
    fn modest_static_images_only() {
        let mut png = PNG.to_vec();
        png.extend(b"\0\0\0\x01IDAT");
        assert!(modest_static("png", &png, Some((640, 320))));
        assert!(!modest_static("apng", &png, Some((640, 320))));
        assert!(!modest_static(
            "png",
            &png[..png.len() - 1],
            Some((640, 320))
        ));
        assert!(!modest_static("png", &png, Some((1600, 1200))));
        assert!(!modest_static("png", &png, Some((0, 1200))));
        assert!(!modest_static("png", &png, None));
        assert!(modest_static(
            "jpeg",
            &[0xff, 0xd8, 0xff],
            Some((900, 1000))
        ));
        assert!(!modest_static("jpg", &png, Some((900, 1000))));
        assert!(!modest_static(
            "png",
            &[0xff, 0xd8, 0xff],
            Some((900, 1000))
        ));
    }

    #[test]
    fn apng_and_overflowing_chunk_lengths_use_old_path() {
        for chunk in [b"\0\0\0\0acTL\0\0\0\0", b"\xff\xff\xff\xfftEXt\0\0\0\0"] {
            let mut png = PNG.to_vec();
            png.extend(chunk);
            png.extend(b"\0\0\0\x01IDAT");
            assert!(!modest_static("png", &png, Some((640, 320))));
        }
    }
}
