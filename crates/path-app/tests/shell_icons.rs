#[path = "../src/shell_icons.rs"]
#[expect(
    dead_code,
    reason = "The tests exercise the shell decoder without the UI cache"
)]
mod shell_icons;

use shell_icons::{IconKey, load, load_thumbnail};
use std::path::Path;

#[test]
fn ordinary_extensions_share_an_icon_but_shortcuts_and_places_do_not() {
    let key = |name| IconKey::file(Path::new(name), false);
    assert_eq!(key("Notes.TXT"), key("Readme.txt"));
    assert_ne!(key("Path.lnk"), key("Archive.lnk"));
    assert_ne!(
        IconKey::file(Path::new("One"), true),
        IconKey::file(Path::new("Two"), true)
    );
}

#[test]
fn shell_can_render_a_real_file_and_folder_with_alpha() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Заметки.txt");
    std::fs::write(&file, "Path").unwrap();
    for path in [dir.path(), file.as_path()] {
        let image = load(path).expect("Windows Shell icon");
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
        .save(&path).unwrap();
    let thumbnail = load_thumbnail(&path, 96).expect("picture thumbnail");
    let (width, height) = thumbnail.size(0).into();
    let width: i32 = width;
    let height: i32 = height;
    assert!(width <= 96 && height <= 96);
    let pixels = thumbnail.as_bytes(0).unwrap();
    let center = 4 * (width as usize * (height as usize / 2) + width as usize / 2);
    assert_eq!(&pixels[center..center + 4], &[90, 41, 241, 255]);
}
