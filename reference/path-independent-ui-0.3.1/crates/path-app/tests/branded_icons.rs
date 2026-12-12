#[path = "../src/window_icon.rs"]
#[expect(
    dead_code,
    reason = "The executable installs the live Windows subclass"
)]
mod window_icon;

use window_icon::IconTheme;

#[test]
fn follows_the_system_taskbar_theme_with_light_as_fallback() {
    assert_eq!(IconTheme::from_system_setting(Some(0)), IconTheme::Dark);
    assert_eq!(IconTheme::from_system_setting(Some(1)), IconTheme::Light);
    assert_eq!(IconTheme::from_system_setting(None), IconTheme::Light);
}

#[test]
fn both_ico_variants_have_clear_corners_and_opposing_fills() {
    let light = image::load_from_memory(include_bytes!("../../../assets/path.ico")).unwrap();
    let dark = image::load_from_memory(include_bytes!("../../../assets/path-dark.ico")).unwrap();
    for (decoded, fill) in [(light, [243, 243, 243, 255]), (dark, [32, 32, 32, 255])] {
        let rgba = decoded.into_rgba8();
        let (width, height) = rgba.dimensions();
        assert_eq!(rgba.get_pixel(width / 2, height / 2).0, fill);
        for (x, y) in [
            (0, 0),
            (0, height - 1),
            (width - 1, 0),
            (width - 1, height - 1),
        ] {
            assert_eq!(rgba.get_pixel(x, y).0[3], 0);
        }
    }
}
