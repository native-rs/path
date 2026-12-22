use native_ui::{Accent, Profile, Rgb, edit_look_in, look_in};
use std::fs;

fn folder(name: &str) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("native-look-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    root
}

#[test]
fn each_application_keeps_its_accent_in_one_file() {
    let root = folder("edit");
    assert_eq!(look_in(&root), "");
    assert!(!root.exists(), "reading creates nothing");
    let blue = Accent::Custom(Rgb(0x33, 0x66, 0xCC));
    edit_look_in(&root, |text| {
        Profile::with_app_accent(text, "pack", Some(blue))
    })
    .unwrap();
    edit_look_in(&root, |text| {
        Profile::with_app_accent(text, "hub", Some(Accent::Teal))
    })
    .unwrap();
    let look = look_in(&root);
    assert_eq!(Profile::from_stored_for(&look, "pack").accent, blue);
    assert_eq!(Profile::from_stored_for(&look, "hub").accent, Accent::Teal);
    assert_eq!(
        Profile::from_stored_for(&look, "flow").accent,
        Accent::of_app("flow")
    );
    edit_look_in(&root, |text| Profile::with_app_accent(text, "pack", None)).unwrap();
    let look = look_in(&root);
    assert_eq!(
        Profile::from_stored_for(&look, "pack").accent,
        Accent::of_app("pack")
    );
    assert_eq!(Profile::from_stored_for(&look, "hub").accent, Accent::Teal);
    let files = fs::read_dir(root.join("native").join("core")).unwrap();
    assert_eq!(files.count(), 1, "no temporary file is left");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_look_that_cannot_be_read_is_not_replaced() {
    let root = folder("broken");
    let path = root.join("native").join("core").join("look.v1.txt");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    for broken in [vec![b'a'; 32 * 1024 + 1], vec![0xFF, 0xFE]] {
        fs::write(&path, &broken).unwrap();
        assert_eq!(look_in(&root), "");
        assert!(edit_look_in(&root, |_| "accent.pack=teal\n".into()).is_err());
        assert_eq!(fs::read(&path).unwrap(), broken);
    }
    fs::write(&path, "accent.pack=teal\n").unwrap();
    assert!(edit_look_in(&root, |_| "x".repeat(32 * 1024 + 1)).is_err());
    assert_eq!(look_in(&root), "accent.pack=teal\n");
    fs::remove_dir_all(root).unwrap();
}
