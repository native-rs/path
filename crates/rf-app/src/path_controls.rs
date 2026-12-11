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

pub(crate) fn keyboard_stop(element: Stateful<Div>, ring: Hsla) -> Stateful<Div> {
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
}

pub(crate) fn focus_color(palette: &Palette) -> Hsla {
    rgb(crate::theme::path_tokens(palette.dark).colors.focus.hex()).into()
}

pub(crate) fn focus_frame(palette: &Palette) -> Div {
    div().absolute().top(px(1.)).bottom(px(1.)).left(px(1.)).right(px(1.))
        .rounded(px(5.)).border_1().border_color(focus_color(palette))
}
