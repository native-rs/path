#[path = "../src/shell_icons.rs"]
#[expect(
    dead_code,
    reason = "The tests exercise the shell decoder without the UI cache"
)]
mod shell_icons;

use shell_icons::{IconKey, load};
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
