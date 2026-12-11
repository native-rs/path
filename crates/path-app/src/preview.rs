use gpui::{RenderImage, SharedString};
use std::{fs::File, io::Read, path::Path, sync::Arc};

#[derive(Clone)]
pub enum Preview {
    Text(SharedString),
    Image {
        image: Arc<RenderImage>,
        dimensions: (u32, u32),
    },
}

pub fn supported(path: &Path) -> bool {
    let extension = extension(path);
    is_text(&extension) || is_image(&extension)
}

pub fn load(path: &Path) -> Option<Preview> {
    let extension = extension(path);
    if is_text(&extension) {
        return preview_text(path).map(Preview::Text);
    }
    if !is_image(&extension) || std::fs::metadata(path).ok()?.len() > 32 * 1024 * 1024 {
        return None;
    }
    let mut reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    let dimensions = (decoded.width(), decoded.height());
    let mut image = if dimensions.0 > 960 || dimensions.1 > 960 {
        decoded.thumbnail(960, 960).into_rgba8()
    } else {
        decoded.into_rgba8()
    };
    for pixel in image.as_mut().chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let image = Arc::new(RenderImage::new([image::Frame::new(image)]));
    Some(Preview::Image { image, dimensions })
}

fn preview_text(path: &Path) -> Option<SharedString> {
    const BYTE_LIMIT: usize = 8192;
    const TEXT_LIMIT: usize = 2400;
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take((BYTE_LIMIT + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    let truncated = bytes.len() > BYTE_LIMIT;
    bytes.truncate(BYTE_LIMIT);
    let decoded = match bytes.as_slice() {
        [0xff, 0xfe, rest @ ..] | [0xfe, 0xff, rest @ ..] => {
            let decode = if bytes[0] == 0xff {
                u16::from_le_bytes
            } else {
                u16::from_be_bytes
            };
            let units = rest.chunks_exact(2).map(|p| decode([p[0], p[1]]));
            char::decode_utf16(units)
                .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        }
        utf8 if !utf8.contains(&0) => {
            String::from_utf8_lossy(utf8.strip_prefix(b"\xef\xbb\xbf").unwrap_or(utf8)).into_owned()
        }
        _ => return None,
    };
    if decoded.contains('\0') {
        return None;
    }
    let mut chars = decoded.chars();
    let mut text: String = chars.by_ref().take(TEXT_LIMIT).collect();
    if truncated || chars.next().is_some() {
        text.push_str("\n…");
    }
    Some(text.into())
}

fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}

fn is_text(ext: &str) -> bool {
    matches!(
        ext,
        "txt" | "md" | "csv" | "log" | "toml" | "json" | "ini" | "xml" | "yaml" | "yml" | "rs"
    )
}

fn is_image(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "ico")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_a_small_image_and_retains_dimensions() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("Полосы.png");
        image::ImageBuffer::from_pixel(19, 11, image::Rgba([4u8, 33, 72, 255]))
            .save(&file)
            .unwrap();
        let Preview::Image { image, dimensions } = load(&file).unwrap() else {
            panic!("expected an image");
        };
        assert_eq!(dimensions, (19, 11));
        assert_eq!(&image.as_bytes(0).unwrap()[..4], &[72, 33, 4, 255]);
    }

    #[test]
    fn reads_windows_utf16_notes_and_marks_truncated_text() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("Заметки.txt");
        let encoded = [0xff, 0xfe]
            .into_iter()
            .chain("Текст с диска".encode_utf16().flat_map(u16::to_le_bytes))
            .collect::<Vec<_>>();
        std::fs::write(&file, encoded).unwrap();
        let Preview::Text(text) = load(&file).expect("UTF-16 text") else {
            panic!("expected text");
        };
        assert_eq!(&*text, "Текст с диска");

        std::fs::write(&file, "С".repeat(9000)).unwrap();
        let Preview::Text(text) = load(&file).expect("text excerpt") else {
            panic!("expected text");
        };
        assert!(text.ends_with('…'));
    }
}
