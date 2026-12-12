#[path = "../src/shell_icons.rs"]
#[expect(
    dead_code,
    reason = "The tests exercise the shell decoder without the UI cache"
)]
mod shell_icons;

use shell_icons::{IconKey, load_folder_thumbnail, load_icon, load_thumbnail};
use std::path::Path;

fn list(directory: &Path) -> Vec<native_fs::Entry> {
    let mut entries = Vec::new();
    native_fs::scan(directory, 512, || false, |batch| entries.extend(batch)).unwrap();
    entries
}

#[test]
fn ordinary_extensions_share_an_icon_but_shortcuts_and_places_do_not() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["Notes.TXT", "Readme.txt", "Path.lnk", "Archive.lnk"] {
        std::fs::write(dir.path().join(name), []).unwrap();
    }
    for name in ["One", "Two", "Personalized", "OtherStyle"] {
        std::fs::create_dir(dir.path().join(name)).unwrap();
    }
    for name in ["Personalized", "OtherStyle"] {
        let path = dir.path().join(name);
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(path, permissions).unwrap();
    }
    let entries = list(dir.path());
    let key = |name| {
        let entry = entries.iter().find(|entry| entry.name == name).unwrap();
        IconKey::file(&dir.path().join(name), entry, 16)
    };
    assert_eq!(key("Notes.TXT"), key("Readme.txt"));
    assert_ne!(key("Path.lnk"), key("Archive.lnk"));
    assert_eq!(key("One"), key("Two"));
    assert_ne!(key("One"), key("Personalized"));
    assert_ne!(key("Personalized"), key("OtherStyle"));
}

#[test]
fn list_icons_follow_the_requested_size_instead_of_sharing_a_blurred_raster() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Заметки.txt");
    std::fs::write(&file, "Path").unwrap();
    let entries = list(dir.path());
    let entry = &entries[0];
    assert_ne!(
        IconKey::file(&file, entry, 16),
        IconKey::file(&file, entry, 24)
    );
    for pixels in [16, 20, 24, 32] {
        let icon = load_icon(&file, pixels).expect("native icon for the list");
        let size = icon.size(0);
        assert_eq!(size.width.0.max(size.height.0), pixels as i32);
    }
}

#[test]
fn shell_can_render_a_real_file_and_folder_with_alpha() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Заметки.txt");
    std::fs::write(&file, "Path").unwrap();
    for path in [dir.path(), file.as_path()] {
        let image =
            load_icon(path, 48).unwrap_or_else(|| panic!("Windows Shell icon for {path:?}"));
        let bytes = image.as_bytes(0).expect("decoded icon data");
        assert!(bytes.chunks_exact(4).any(|pixel| pixel[3] > 0));
        assert!(bytes.chunks_exact(4).any(|pixel| pixel[3] == 0));
    }
}

#[test]
fn a_picture_thumbnail_contains_the_actual_image_instead_of_its_type_icon() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Пример.png");
    image::ImageBuffer::from_pixel(120, 80, image::Rgba([241u8, 41, 90, 255]))
        .save(&path)
        .unwrap();
    let thumbnail = load_thumbnail(&path, 96).expect("picture thumbnail");
    let size = thumbnail.size(0);
    let (width, height) = (size.width.0, size.height.0);
    assert!(width <= 96 && height <= 96);
    let pixels = thumbnail.as_bytes(0).unwrap();
    let center = 4 * (width as usize * (height as usize / 2) + width as usize / 2);
    assert_eq!(&pixels[center..center + 4], &[90, 41, 241, 255]);
}

#[test]
fn large_tiles_are_backed_by_large_windows_icons() {
    let dir = tempfile::tempdir().unwrap();
    let document = dir.path().join("Заметки.txt");
    std::fs::write(&document, "Path").unwrap();
    for path in [dir.path(), document.as_path()] {
        let small = load_icon(path, 48).expect("list icon");
        let large = load_icon(path, 96).expect("large Windows icon");
        assert!(large.size(0).width.0 > small.size(0).width.0);
        assert!(large.size(0).height.0 > small.size(0).height.0);
        assert!(
            large
                .as_bytes(0)
                .unwrap()
                .chunks_exact(4)
                .any(|p| p[3] == 0)
        );
    }
}

#[test]
fn shell_folder_uses_its_contents_as_a_preview() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Фотография.png");
    image::ImageBuffer::from_pixel(800, 600, image::Rgba([25u8, 90, 190, 255]))
        .save(&file)
        .unwrap();
    // Explorer's setting to show icons only can disable folder thumbnails.
    let Some(artwork) = load_folder_thumbnail(dir.path(), 112) else {
        assert!(load_icon(dir.path(), 112).is_some());
        return;
    };
    let bytes = artwork.as_bytes(0).expect("folder preview data");
    assert!(artwork.size(0).width.0 <= 112);
    assert!(bytes.chunks_exact(4).any(|p| p[3] == 0));
    assert!(
        bytes
            .chunks_exact(4)
            .any(|p| p[0] > 145 && p[1] < 140 && p[2] < 100 && p[3] == 255)
    );
}
