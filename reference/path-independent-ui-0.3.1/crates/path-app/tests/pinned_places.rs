#[path = "../src/app/pins.rs"]
mod pins;

use pins::Pins;
use std::path::Path;

#[test]
fn persists_custom_places_in_order_and_toggles_without_duplicates() {
    let a = Path::new(r"C:\Проекты");
    let b = Path::new(r"\\server\share\Дизайн");
    let mut pins = Pins::default();
    assert!(pins.toggle(a));
    assert!(pins.toggle(b));
    let data = serde_json::to_string(&pins).unwrap();
    let mut restored: Pins = serde_json::from_str(&data).unwrap();
    assert!(restored.contains(a));
    assert_eq!(restored.paths().collect::<Vec<_>>(), [a, b]);
    assert!(!restored.toggle(a));
    assert_eq!(restored.paths().collect::<Vec<_>>(), [b]);
}

#[test]
fn a_relative_path_in_old_settings_cannot_be_a_sidebar_place() {
    let pins: Pins = serde_json::from_str(r#"["relative","C:\\Projects","c:\\projects"]"#).unwrap();
    assert_eq!(
        pins.paths().collect::<Vec<_>>(),
        [Path::new(r"C:\Projects")]
    );
}
