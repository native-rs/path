use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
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

macro_rules! stroke {
    ($path:literal) => {
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><path fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" d=""##,
            $path,
            r#""/></svg>"#
        ).as_bytes()
    };
}

pub(crate) fn icon(name: IconName, size: Pixels) -> AnyElement {
    if crate::path_assets::has_gravity(&name.path()) {
        return Icon::new(name).size(size).into_any_element();
    }
    use IconName::*;
    let data = match name {
        ArrowLeft => stroke!("M12.5 8h-9m4-4-4 4 4 4"),
        ArrowRight => stroke!("M3.5 8h9m-4-4 4 4-4 4"),
        ArrowUp => stroke!("M8 12.5v-9m-4 4 4-4 4 4"),
        RotateCw | RefreshCw => stroke!("M12.5 6.3a5 5 0 1 0 .4 3.2M12.5 2.8v3.7H9"),
        Plus | CirclePlus => stroke!("M8 3.5v9m-4.5-4.5h9"),
        X => stroke!("m4 4 8 8m0-8-8 8"),
        ChevronDown => stroke!("m4.5 6 3.5 3.5L11.5 6"),
        ChevronRight => stroke!("m6 4.5 3.5 3.5L6 11.5"),
        Search => stroke!("M10.8 7a3.8 3.8 0 1 1-7.6 0 3.8 3.8 0 0 1 7.6 0Zm-.8 2.9 3 3"),
        Folder => stroke!("M2.5 5V4c0-.6.4-1 1-1H6l1.5 1.5H13c.6 0 1 .4 1 1v6c0 .6-.4 1-1 1H3.5c-.6 0-1-.4-1-1V5Zm0 .5H14"),
        House => stroke!("M2.5 7 8 2.5 13.5 7m-1 0v5.5H9.8V9H6.2v3.5H3.5V7"),
        Scissors => stroke!("M6 4.4a1.8 1.8 0 1 1-3.6 0 1.8 1.8 0 0 1 3.6 0Zm0 7.2a1.8 1.8 0 1 1-3.6 0 1.8 1.8 0 0 1 3.6 0ZM5.7 5.4 13 12m-7.3-1.4L13 4"),
        Copy => stroke!("M6.5 6H12c.5 0 1 .5 1 1v5c0 .5-.5 1-1 1H6.5c-.5 0-1-.5-1-1V7c0-.5.5-1 1-1Zm-2.7 4h-.5c-.5 0-1-.5-1-1V4c0-.5.5-1 1-1h5.5c.5 0 1 .5 1 1v.4"),
        ClipboardPaste => stroke!("M6 4H4.4c-.5 0-1 .4-1 1v7c0 .6.5 1 1 1H12c.6 0 1-.4 1-1V5c0-.6-.4-1-1-1h-1.6M6 2.8h4.4v2.7H6zm.3 5.5h3.8m-3.8 2.2h3.8"),
        TextCursorInput => stroke!("M6 3h4m-2 0v10m-2 0h4M5 5H3v6h2m6-6h2v6h-2"),
        Share2 => stroke!("M7.5 9.5V4m-2 2 2-2 2 2m.4 1.5H12v5H3.5v-5H5"),
        Trash => stroke!("M3 4.5h10M6 4.5V3h4v1.5m2 0-.6 8H4.6l-.6-8m3 2.3v3.4m2-3.4v3.4"),
        ArrowUpDown => stroke!("M5 12V4L2.5 6.5M5 4l2.5 2.5M11 4v8l2.5-2.5M11 12 8.5 9.5"),
        LayoutGrid => stroke!("M3 3h3.5v3.5H3zm6.5 0H13v3.5H9.5zM3 9.5h3.5V13H3zm6.5 0H13V13H9.5z"),
        ListFilter => stroke!("M2.5 4h11L9 8.5v3l-2 1v-4z"),
        PanelRight => stroke!("M3 3.5h10c.5 0 .8.4.8.8v7.4c0 .4-.3.8-.8.8H3a.8.8 0 0 1-.8-.8V4.3c0-.4.4-.8.8-.8Zm6.5 0v9m1.8-6h.7m-.7 2.5h.7"),
        PanelLeft => stroke!("M3 3.5h10c.5 0 .8.4.8.8v7.4c0 .4-.3.8-.8.8H3a.8.8 0 0 1-.8-.8V4.3c0-.4.4-.8.8-.8Zm3.5 0v9M4 6.5h.7M4 9h.7"),
        Ellipsis => stroke!("M3.5 8H4m3.75 0h.5m3.75 0h.5"),
        _ => return Icon::new(name).size(size).into_any_element(),
    };
    Icon::default().data(data).size(size).into_any_element()
}
