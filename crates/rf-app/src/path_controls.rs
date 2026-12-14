use gpui_kit::*;

use crate::theme::Palette;

pub(crate) enum ButtonTone {
    Quiet,
    Selected,
}

pub(crate) fn button(element: Stateful<Div>, palette: &Palette, enabled: bool, tone: ButtonTone) -> Stateful<Div> {
    let element = element.rounded(px(6.)).border_1().border_color(transparent_black());
    if !enabled {
        return element.text_color(palette.text_secondary).opacity(0.55);
    }

    let element = match tone {
        ButtonTone::Quiet => element.hover(|style| style.bg(palette.hover)),
        ButtonTone::Selected => element.bg(palette.selection).hover(|style| style.bg(palette.pressed)),
    }.active(|style| style.bg(palette.pressed));

    keyboard_stop(element.cursor_pointer(), focus_color(palette))
}

thread_local! {
    /// The control Tab on the settings page has just come to, until the key is let go: the control that then hears the key is it.
    static COMING: std::cell::RefCell<Option<FocusHandle>> = const { std::cell::RefCell::new(None) };
    /// The control to bring into view when it is next laid out.
    static REVEAL: std::cell::RefCell<Option<ElementId>> = const { std::cell::RefCell::new(None) };
    /// The settings page's scroll, as last drawn.
    static PAGE: std::cell::RefCell<Option<ScrollHandle>> = const { std::cell::RefCell::new(None) };
}

/// Tab has moved the keyboard to `stop` on the settings page: the page scrolls to it if it lies outside the part on screen (a
/// control below the fold took the keyboard and its frame could not be seen).
pub(crate) fn reveal(stop: FocusHandle, page: &ScrollHandle) {
    COMING.with(|c| *c.borrow_mut() = Some(stop));
    PAGE.with(|p| *p.borrow_mut() = Some(page.clone()));
}

pub(crate) fn keyboard_stop(mut element: Stateful<Div>, ring: Hsla) -> Stateful<Div> {
    let id = element.interactivity().element_id.clone();
    let laid = id.clone();
    element.tab_index(0).focus_visible(move |style| style.border_color(ring))
        .on_key_down(|event: &KeyDownEvent, window, cx| {
            let key = &event.keystroke;
            if key.key == "tab" && !key.modifiers.control && !key.modifiers.alt && !key.modifiers.platform {
                if key.modifiers.shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
                cx.stop_propagation();
            }
        })
        // (the control Tab came to hears the key let go, the innermost first; its place is known only when it is laid out)
        .on_key_up(move |event: &KeyUpEvent, window, cx| {
            if event.keystroke.key != "tab" {
                return;
            }
            let here = COMING.with(|c| c.borrow().clone()).is_some_and(|stop| window.focused(cx).as_ref() == Some(&stop));
            if COMING.with(|c| c.borrow_mut().take()).is_some() && here {
                REVEAL.with(|r| *r.borrow_mut() = id.clone());
                window.refresh();
            }
        })
        .child(
            canvas(
                move |bounds, window, _| {
                    if laid.is_none() || REVEAL.with(|r| *r.borrow() != laid) {
                        return;
                    }
                    REVEAL.with(|r| *r.borrow_mut() = None);
                    let Some(page) = PAGE.with(|p| p.borrow().clone()) else { return };
                    let view = page.bounds();
                    // (a control beside the page, in the list of pages, is not the page's to scroll to)
                    if bounds.left() < view.left() || bounds.right() > view.right() {
                        return;
                    }
                    let mut offset = page.offset();
                    let margin = px(12.);
                    if bounds.bottom() + margin > view.bottom() {
                        offset.y -= bounds.bottom() + margin - view.bottom();
                    } else if bounds.top() - margin < view.top() {
                        offset.y += view.top() - (bounds.top() - margin);
                    } else {
                        return;
                    }
                    offset.y = offset.y.max(-page.max_offset().y).min(px(0.));
                    page.set_offset(offset);
                    window.request_animation_frame();
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
}

/// A fill of the native. design as a colour GPUI can paint: a wash keeps its opacity, so it reads over any surface.
pub(crate) fn fill(fill: native_ui::Fill) -> Hsla {
    match fill {
        native_ui::Fill::Clear => transparent_black(),
        native_ui::Fill::Solid(color) => rgb(color.hex()).into(),
        native_ui::Fill::Wash { tint, opacity } => Hsla { a: opacity, ..rgb(tint.hex()).into() },
    }
}

/// A control painted by the native. design: its fill at rest, under the pointer and pressed, its border, its words' colour and the
/// keyboard's frame all come from `native_ui::Theme::paint`, the same call Hub's controls are painted with. Tab stops on it.
pub(crate) fn painted(element: Stateful<Div>, palette: &Palette, control: native_ui::Control, state: native_ui::Interaction) -> Stateful<Div> {
    let theme = crate::theme::path_theme(palette.dark);
    let rest = theme.paint(control, state);
    let hover = theme.paint(control, native_ui::Interaction { hovered: true, ..state });
    let pressed = theme.paint(control, native_ui::Interaction { pressed: true, ..state });
    let ring = theme.paint(control, native_ui::Interaction { keyboard_focus: true, ..state }).focus;
    let element = element
        // (the words keep the colour of the page they are on: a theme of the user's own sets it, and the washes read over any page)
        .bg(fill(rest.fill))
        .border(px(f32::from(theme.metrics.hairline_width)))
        .border_color(rest.border.map_or(transparent_black(), |c| rgb(c.hex()).into()))
        .opacity(rest.opacity);
    if state.disabled || state.busy {
        return element;
    }
    let element = element.cursor_pointer().hover(move |s| s.bg(fill(hover.fill))).active(move |s| s.bg(fill(pressed.fill)));
    keyboard_stop(element, ring.map_or(focus_color(palette), |c| rgb(c.hex()).into()))
}

pub(crate) fn focus_color(palette: &Palette) -> Hsla {
    rgb(crate::theme::path_tokens(palette.dark).colors.focus.hex()).into()
}

pub(crate) fn focus_frame(palette: &Palette) -> Div {
    div().absolute().top(px(1.)).bottom(px(1.)).left(px(1.)).right(px(1.))
        .rounded(px(5.)).border_1().border_color(focus_color(palette))
}

/// Used capacity in the native design system, shared by Home, the sidebar and Properties.
pub(crate) fn drive_meter(used: f32, palette: &Palette) -> Div {
    div()
        .h(px(f32::from(crate::theme::path_tokens(palette.dark).metrics.progress_height)))
        .w_full()
        .rounded_full()
        .bg(palette.pressed)
        .child(div().h_full().rounded_full().bg(if used > 0.9 { palette.danger } else { palette.accent }).w(relative(used)))
}

/// Keep the endpoints exact even on volumes too large for f32 to distinguish a free byte.
pub(crate) fn drive_percent(space: rf_win::volume::VolumeSpace) -> Option<String> {
    let total = u128::from(space.total_bytes);
    if total == 0 {
        return None;
    }
    let used = total.saturating_sub(u128::from(space.available_bytes));
    let rounded = (used * 100 + total / 2) / total;
    let (bound, value) = match rounded {
        0 if used > 0 => ("<", 1),
        100 if used < total => (">", 99),
        value => ("", value),
    };
    Some(format!("{bound}{}", crate::i18n::pct(value as f32)))
}

#[cfg(test)]
mod drive_capacity_tests {
    use super::drive_percent;
    #[test]
    fn percentages_only_reach_endpoints_when_the_corresponding_byte_count_is_exact() {
        let pct = |total, available| drive_percent(rf_win::volume::VolumeSpace {
            total_bytes: total, available_bytes: available, free_bytes: u64::MAX,
        });
        let label = crate::i18n::pct;
        assert_eq!(pct(0, 0), None);
        assert_eq!(pct(1000, 1000), Some(label(0.)));
        assert_eq!(pct(1000, 999), Some(format!("<{}", label(1.))));
        assert_eq!(pct(1000, 754), Some(label(25.)));
        assert_eq!(pct(u64::MAX, 1), Some(format!(">{}", label(99.))));
        assert_eq!(pct(1000, 0), Some(label(100.)));
        assert_eq!(pct(100, 101), Some(label(0.)));
    }
}

pub(crate) fn drive_space_text(space: rf_win::volume::VolumeSpace, free_of_total: bool) -> String {
    let (total, free) = (space.total_bytes, space.available_bytes);
    if free_of_total {
        // (worded as Home's drive cards word it)
        return format!("{} {} / {}", rf_core::format::size(free), crate::t!("boş"), rf_core::format::size(total));
    }
    format!("{} / {}", rf_core::format::size(total.saturating_sub(free)), rf_core::format::size(total))
}
