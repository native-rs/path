use native_ui::{ACCENT_CONTRAST, Rgb, Theme};

/// Keep the native hover when its foreground is readable. A custom accent just
/// above AA at rest may lose contrast when its hover mixes toward the label.
pub(super) fn primary_hover(theme: Theme) -> Rgb {
    let c = theme.colors;
    if c.action_hover.contrast(c.action_text) >= ACCENT_CONTRAST {
        c.action_hover
    } else {
        c.action_pressed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_ui::{Accent, Profile};

    #[test]
    fn native_update_toast_preserves_aa_for_content_and_button_states() {
        let custom = [
            0x2050A0, 0xB02275, 0x8EC5FF, 0xF7630C, 0x0078D4, 0x777777, 0x000000, 0xFFFFFF,
            0xFFFF00,
        ];
        for dark in [false, true] {
            for accent in [
                Accent::Graphite,
                Accent::Orange,
                Accent::Green,
                Accent::Rose,
            ]
            .into_iter()
            .chain(custom.map(|c| Accent::Custom(Rgb::from_hex(c))))
            {
                let t = Profile {
                    accent,
                    ..Profile::DEFAULT
                }
                .theme(dark);
                let c = t.colors;
                for fg in [c.ink, c.muted, c.danger] {
                    assert!(
                        fg.contrast(c.raised) >= ACCENT_CONTRAST,
                        "{dark:?}/{accent:?}: {fg:?}"
                    );
                }
                for bg in [c.action, primary_hover(t), c.action_pressed] {
                    assert!(
                        c.action_text.contrast(bg) >= ACCENT_CONTRAST,
                        "{dark:?}/{accent:?}: {bg:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_neutral_toast_surfaces_are_independent_of_accent() {
        for dark in [false, true] {
            let a = Profile::DEFAULT.theme(dark).colors;
            let b = Profile {
                accent: Accent::Custom(Rgb::from_hex(0xB02275)),
                ..Profile::DEFAULT
            }
            .theme(dark)
            .colors;
            assert_eq!(
                (a.raised, a.edge, a.muted, a.ink),
                (b.raised, b.edge, b.muted, b.ink)
            );
            assert_ne!(a.action, b.action);
        }
    }
}
