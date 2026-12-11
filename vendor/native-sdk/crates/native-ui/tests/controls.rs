use native_ui::{Button, Interaction, Theme};

#[test]
fn normal_pressed_and_disabled_actions_share_one_neutral_language() {
    let theme = Theme::LIGHT;
    let regular = theme.button(Button::Primary, Interaction::default());
    let pressed = theme.button(
        Button::Primary,
        Interaction {
            pressed: true,
            ..Default::default()
        },
    );
    let disabled = theme.button(
        Button::Primary,
        Interaction {
            disabled: true,
            pressed: true,
            ..Default::default()
        },
    );
    assert!(regular.fill.contrast(regular.text) >= 4.5);
    assert!(pressed.fill.contrast(pressed.text) >= 4.5);
    assert_ne!(pressed.fill, regular.fill);
    assert_eq!(disabled.fill, theme.colors.disabled);
    assert_ne!(theme.colors.action, theme.colors.ink);
    assert!(
        theme.colors.action.0 >= 185,
        "primary controls use a soft fill"
    );
}

#[test]
fn focus_is_visible_independently_of_selection_and_hover() {
    let theme = Theme::LIGHT;
    let selected = theme.button(
        Button::Quiet,
        Interaction {
            selected: true,
            ..Default::default()
        },
    );
    let focused = theme.button(
        Button::Quiet,
        Interaction {
            selected: true,
            keyboard_focus: true,
            ..Default::default()
        },
    );
    assert!(selected.focus.is_none());
    assert_eq!(selected.fill, focused.fill);
    assert!(focused.focus.unwrap().contrast(focused.fill) >= 3.0);
    assert_eq!(theme.uses_motion(false), theme.motion.control_ms);
    assert_eq!(theme.uses_motion(true), 0);
}
