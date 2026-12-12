use gpui::RenderImage;
use std::{fs::File, io::Read, path::Path, sync::Arc};

#[derive(Clone)]
pub enum Preview {
    Text(String),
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
        let mut bytes = Vec::new();
        File::open(path)
            .ok()?
            .take(8192)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.contains(&0) {
            return None;
        }
        let text = String::from_utf8_lossy(&bytes);
        return Some(Preview::Text(text.chars().take(2400).collect()));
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
}
