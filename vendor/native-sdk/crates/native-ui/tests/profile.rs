//! The part of native-ui that needs no GPUI: profile, paint and icons. Path and Srez draw
//! with their own code from exactly these values.

use native_ui::{
    ACCENT_CONTRAST, Accent, ButtonKind, ColorScheme, Control, DESIGN_RELEASE, Density, Fill, Icon,
    Interaction, Material, Profile, Rgb, Theme, ThemeMode,
};

const SCHEMES: [ColorScheme; 2] = [ColorScheme::Light, ColorScheme::Dark];

#[test]
fn sdk_is_built_from_design_v1() {
    assert_eq!(DESIGN_RELEASE, "1.0.0");
}

/// `tokens/SOURCE` names the Design commit the tokens were copied from.
#[test]
fn source_names_the_revision_of_the_tokens() {
    let source = include_str!("../tokens/SOURCE");
    let field = |name: &str| {
        source
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
            .unwrap_or_else(|| panic!("no {name} in tokens/SOURCE"))
    };
    assert_eq!(field("revision"), native_ui::DESIGN_REVISION);
    assert_eq!(field("release"), DESIGN_RELEASE);
    assert_eq!(field("commit").len(), 40);
}

#[test]
fn default_profile_is_the_plain_theme() {
    for dark in [false, true] {
        let theme = Profile::DEFAULT.theme(dark);
        let scheme = if dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        };
        assert_eq!(theme, Theme::for_scheme(scheme));
    }
}

#[test]
fn mode_follows_windows_only_when_asked() {
    let profile = |mode| Profile {
        mode,
        ..Profile::DEFAULT
    };
    assert_eq!(
        profile(ThemeMode::System).theme(true).scheme,
        ColorScheme::Dark
    );
    assert_eq!(
        profile(ThemeMode::System).theme(false).scheme,
        ColorScheme::Light
    );
    assert_eq!(
        profile(ThemeMode::Light).theme(true).scheme,
        ColorScheme::Light
    );
    assert_eq!(
        profile(ThemeMode::Dark).theme(false).scheme,
        ColorScheme::Dark
    );
}

#[test]
fn every_accent_reads_in_both_themes() {
    let custom = [
        0xff0000, 0xffff00, 0x00ff00, 0x0000ff, 0xffffff, 0x000000, 0x808080, 0xe91e63,
    ]
    .map(|hex| Accent::Custom(Rgb::from_hex(hex)));
    for accent in Accent::ALL.iter().copied().chain(custom) {
        for scheme in SCHEMES {
            let colors = accent.colors(scheme);
            let base = Theme::for_scheme(scheme).colors;
            for (what, a, b) in [
                ("text on the accent", colors.action_text, colors.action),
                ("text on hover", colors.action_text, colors.action_hover),
                ("text on press", colors.action_text, colors.action_pressed),
                ("accent on paper", colors.action, base.paper),
                ("accent on canvas", colors.action, base.canvas),
            ] {
                assert!(
                    a.contrast(b) >= ACCENT_CONTRAST,
                    "{accent:?} in {scheme:?}: {what} is {:.2}",
                    a.contrast(b)
                );
            }
        }
    }
}

#[test]
fn compact_density_shrinks_rows_and_keeps_type() {
    let roomy = Profile::DEFAULT.theme(false);
    let compact = Profile {
        density: Density::Compact,
        ..Profile::DEFAULT
    }
    .theme(false);
    assert!(compact.metrics.row_height < roomy.metrics.row_height);
    assert!(compact.metrics.menu_row_height < roomy.metrics.menu_row_height);
    assert!(compact.metrics.command_bar_height < roomy.metrics.command_bar_height);
    assert_eq!(compact.typography, roomy.typography);
    assert_eq!(compact.metrics.icon_size, roomy.metrics.icon_size);
    assert_eq!(compact.colors, roomy.colors);
}

#[test]
fn solid_material_makes_the_frame_opaque() {
    for dark in [false, true] {
        let on = |material| {
            Profile {
                material,
                ..Profile::DEFAULT
            }
            .theme(dark)
        };
        let (tint, opacity) = on(Material::Solid).frame();
        assert_eq!((tint, opacity), (on(Material::Solid).colors.canvas, 1.0));
        for material in [Material::Mica, Material::MicaAlt] {
            assert!(on(material).frame().1 < 1.0);
        }
    }
}

#[test]
fn stored_profile_round_trips_and_tolerates_old_files() {
    for mode in ThemeMode::ALL.iter().copied() {
        for accent in Accent::ALL
            .iter()
            .copied()
            .chain([Accent::Custom(Rgb::from_hex(0x3a7d44))])
        {
            for density in Density::ALL.iter().copied() {
                for material in Material::ALL.iter().copied() {
                    let profile = Profile {
                        mode,
                        accent,
                        density,
                        material,
                    };
                    assert_eq!(Profile::parse(&profile.stored()), Ok(profile));
                }
            }
        }
    }
    // A file from before accents existed, with a key from a later release.
    let old = Profile::parse("theme=dark\nfuture=1\n").unwrap();
    assert_eq!(
        old,
        Profile {
            mode: ThemeMode::Dark,
            ..Profile::DEFAULT
        }
    );
    assert!(Profile::parse("accent=blue").is_err());
    assert!(Profile::parse("material=acrylic").is_err());
}

#[test]
fn paint_states_are_distinct_and_selection_is_fill_only() {
    for scheme in SCHEMES {
        let theme = Theme::for_scheme(scheme);
        let state = |f: fn(&mut Interaction)| {
            let mut state = Interaction::default();
            f(&mut state);
            state
        };
        for control in [Control::Row, Control::NavItem, Control::MenuItem] {
            let rest = theme.paint(control, Interaction::default());
            let hover = theme.paint(control, state(|s| s.hovered = true));
            let selected = theme.paint(control, state(|s| s.selected = true));
            assert_eq!(rest.fill, Fill::Clear);
            assert!(matches!(hover.fill, Fill::Wash { .. }));
            assert_eq!(selected.fill, Fill::Solid(theme.colors.selected));
            // Selection is the fill alone: no border and no marker colour.
            assert_eq!(selected.border, None);
            assert_eq!(selected.text, theme.colors.ink);
            assert_ne!(hover.fill, selected.fill);
        }
        let focus = theme.paint(Control::Row, state(|s| s.keyboard_focus = true));
        assert_eq!(focus.focus, Some(theme.colors.focus));
        let off = theme.paint(
            Control::Button(ButtonKind::Primary),
            state(|s| {
                s.disabled = true;
                s.hovered = true;
                s.keyboard_focus = true;
            }),
        );
        assert_eq!(off.fill, Fill::Solid(theme.colors.action));
        assert_eq!(off.focus, None);
        assert!(off.opacity < 1.0);
    }
}

#[test]
fn icons_are_the_design_set() {
    assert_eq!(Icon::ALL.len(), 221 + 4);
    assert_eq!(Icon::Back, Icon::ArrowLeft);
    assert_eq!(Icon::Settings.name(), "settings");
    for icon in [
        Icon::Warning,
        Icon::Info,
        Icon::Search,
        Icon::Dismiss,
        Icon::Checkmark,
    ] {
        assert!(icon.svg().is_some());
    }
}

#[test]
fn desktop_sizes_fit_controls_in_both_themes() {
    use native_ui::desktop::*;
    for scheme in SCHEMES {
        let m = Theme::for_scheme(scheme).metrics;
        assert_eq!(SREZ_BAR_HEIGHT, m.button_height + 2 * SREZ_INSET);
        assert!(CLIP_THUMBNAIL < m.two_line_row_height);
        assert_eq!(FLOW_PADDING, m.gap_xl);
    }
}

#[test]
fn stored_profiles_recover_only_unsupported_values() {
    let source = "theme=dark\naccent=future\ndensity=compact\nmaterial=solid\nother=1";
    assert!(Profile::parse(source).is_err());
    let saved = Profile::from_stored(source);
    assert_eq!(saved.mode, ThemeMode::Dark);
    assert_eq!(saved.accent, Accent::Graphite);
    assert_eq!(saved.density, Density::Compact);
    assert_eq!(saved.material, Material::Solid);
    assert_eq!(Profile::from_stored("dark\n").mode, ThemeMode::Dark);
    assert_eq!(Profile::from_stored(&saved.stored()), saved);
}

#[test]
fn file_kind_follows_the_extension() {
    use native_ui::FileKind::{self, *};
    for (name, folder, kind) in [
        ("Отчёт.PDF", false, Pdf),
        ("C:\\Docs.v2\\table.csv", false, Sheet),
        ("a/b.docx", false, Word),
        ("archive.tar.gz", false, Text),
        ("dir.pdf/readme", false, Text),
        ("Папка.xlsx", true, Folder),
    ] {
        assert_eq!(FileKind::of(name, folder), kind, "{name}");
    }
    for kind in FileKind::ALL {
        assert!(kind.svg().starts_with(b"<svg"));
    }
}

#[test]
fn every_program_has_its_own_accent() {
    let apps = [
        "hub", "path", "pack", "flow", "clip", "run", "srez", "shell", "ctrl", "shift",
    ];
    let accents: std::collections::HashSet<_> =
        apps.iter().map(|app| Accent::of_app(app)).collect();
    assert_eq!(accents.len(), apps.len());
    assert_eq!(Accent::of_app("hub"), Accent::Graphite);
    assert_eq!(Accent::of_app("pack"), Accent::Orange);
    assert_eq!(Accent::of_app("unknown"), Accent::Graphite);
    assert_eq!(Profile::of_app("flow").accent, Accent::Green);
}

/// The selected row takes the hue of the accent and stays a row: text reads on it and it
/// is not mistaken for a hovered one.
#[test]
fn selected_row_is_tinted_and_reads() {
    let custom = [0xff0000, 0xffff00, 0x0000ff, 0xffffff, 0x000000]
        .map(|hex| Accent::Custom(Rgb::from_hex(hex)));
    for accent in Accent::ALL.iter().copied().chain(custom) {
        for dark in [false, true] {
            let theme = Profile {
                accent,
                ..Profile::DEFAULT
            }
            .theme(dark);
            let colors = theme.colors;
            assert!(
                colors.ink.contrast(colors.selected) >= 7.0,
                "{accent:?}, dark {dark}: text on the selected row"
            );
            assert!(
                colors.selected.contrast(colors.hover) >= 1.2,
                "{accent:?}, dark {dark}: the selected row reads as hovered"
            );
            assert_eq!(
                accent == Accent::Graphite,
                colors.selected == Theme::for_scheme(theme.scheme).colors.selected
            );
        }
    }
}

#[test]
fn each_program_keeps_its_own_accent_in_the_shared_profile() {
    let shared = "theme=dark\naccent=rose\ndensity=compact\n";
    // Nothing chosen: the program's own colour, the rest is common.
    let pack = Profile::from_stored_for(shared, "pack");
    assert_eq!(
        (pack.mode, pack.accent, pack.density),
        (ThemeMode::Dark, Accent::Orange, Density::Compact)
    );
    let custom = Accent::Custom(Rgb::from_hex(0x3a7d44));
    let chosen = Profile::with_app_accent(shared, "pack", Some(custom));
    assert_eq!(Profile::from_stored_for(&chosen, "pack").accent, custom);
    assert_eq!(
        Profile::from_stored_for(&chosen, "flow").accent,
        Accent::Green
    );
    assert_eq!(Profile::app_accent(&chosen, "pack"), Some(custom));
    // Choosing again replaces the line; the common lines stay.
    let again = Profile::with_app_accent(&chosen, "pack", Some(Accent::Teal));
    assert_eq!(again.matches("accent.pack=").count(), 1);
    assert_eq!(
        Profile::from_stored_for(&again, "pack").accent,
        Accent::Teal
    );
    assert_eq!(Profile::with_app_accent(&again, "pack", None), shared);
    // A value from a newer release falls back to the program's own colour.
    assert_eq!(
        Profile::from_stored_for("accent.pack=neon\n", "pack").accent,
        Accent::Orange
    );
}

#[test]
fn colour_wheel_maps_hue_and_saturation_both_ways() {
    for (hue, saturation, hex) in [
        (0.0, 1.0, 0xff0000),
        (120.0, 1.0, 0x00ff00),
        (240.0, 1.0, 0x0000ff),
        (60.0, 1.0, 0xffff00),
        (0.0, 0.0, 0xffffff),
        (360.0, 1.0, 0xff0000),
        (-120.0, 1.0, 0x0000ff),
    ] {
        assert_eq!(Rgb::from_wheel(hue, saturation), Rgb::from_hex(hex));
    }
    for hue in (0..360).step_by(5) {
        for saturation in [0.25, 0.5, 0.75, 1.0] {
            let (h, s) = Rgb::from_wheel(hue as f32, saturation).wheel();
            assert!((h - hue as f32).abs() < 1.5, "hue {hue} came back as {h}");
            assert!((s - saturation).abs() < 0.01);
        }
    }
    // Brightness is not on the wheel: a dark colour sits where its bright form does.
    let (h, s) = Rgb::from_hex(0x7f0000).wheel();
    assert_eq!((h, s), (0.0, 1.0));
}
