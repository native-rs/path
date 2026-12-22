//! Choosing one of several values and ticking an option: `Select` and `Checkbox`.

use super::{
    Handler, Menu, MenuItem, NativeTheme, controls::icon_in, controls::pressable, dip, focus_stop,
    gpui_rgb, handler, kept, sub_id,
};
use crate::{ButtonKind, Control, Icon, Interaction};
use gpui::{
    App, ClickEvent, ElementId, IntoElement, KeyDownEvent, Pixels, RenderOnce, SharedString,
    Window, div, prelude::*,
};

/// A dropdown list: shows the chosen option, opens the others below itself.
///
/// Closed, ↑ and ↓ step through the options, Enter and Space open the list. Open, it is a
/// [`Menu`] with a tick at the chosen option.
#[derive(IntoElement)]
pub struct Select {
    id: ElementId,
    name: SharedString,
    options: Vec<SharedString>,
    selected: usize,
    width: Option<Pixels>,
    disabled: bool,
    on_change: Option<Handler<usize>>,
}

impl Select {
    /// `selected` is an index into `options`; `name` is the stable name of the setting for assistive technology.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        options: impl IntoIterator<Item = impl Into<SharedString>>,
        selected: usize,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            options: options.into_iter().map(Into::into).collect(),
            selected,
            width: None,
            disabled: false,
            on_change: None,
        }
    }

    /// A fixed width, so a column of dropdowns lines up. Without it the chosen label sets it.
    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Called with the index of the newly chosen option. Not called for the current one.
    pub fn on_change(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(handler(f));
        self
    }
}

impl RenderOnce for Select {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = NativeTheme::get(cx).tokens;
        let m = theme.metrics;
        let (open, is_open) = kept(sub_id(&self.id, "open"), window, cx, || false);
        let off = self.disabled || self.options.is_empty() || self.on_change.is_none();
        if off && is_open {
            open.update(cx, |open, _| *open = false);
        }
        let state = Interaction {
            disabled: off,
            ..Default::default()
        };
        let selected = self.selected.min(self.options.len().saturating_sub(1));
        let label = self.options.get(selected).cloned().unwrap_or_default();
        // A press on the button of an open list closes it through the list's "pressed
        // elsewhere"; the click that follows must not open it again.
        let (shut, _) = kept(sub_id(&self.id, "shut"), window, cx, || false);
        let (toggle, was_shut) = (open.clone(), shut.clone());
        let click = handler(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            if !was_shut.update(cx, |s, _| std::mem::take(s)) {
                toggle.update(cx, |o, cx| {
                    *o = true;
                    cx.notify();
                })
            }
        });
        // Where the button was painted last, so the list can open above it when there is no
        // room below: snapped over its own button, a second press there would pick an option.
        let (place, placed) = kept(sub_id(&self.id, "place"), window, cx, || {
            None::<gpui::Bounds<Pixels>>
        });
        let own_focus = focus_stop(sub_id(&self.id, "focus"), window, cx);
        let back = own_focus.0.clone();
        let paint = theme.paint(Control::Button(ButtonKind::Quiet), state);
        let mut button = pressable(
            self.id.clone(),
            Control::Button(ButtonKind::Quiet),
            state,
            Some(click),
            Some(own_focus),
            window,
            cx,
        )
        .h(dip(m.button_height))
        .justify_between()
        .gap(dip(m.gap_sm))
        .pl(dip(m.gap_md))
        .pr(dip(m.gap_sm))
        .when_some(self.width, |s, width| s.w(width))
        .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
            shut.update(cx, |s, _| *s = is_open)
        })
        .role(gpui::Role::ComboBox)
        .accessibility_id(self.id.to_string())
        .aria_label(self.name)
        .aria_value(label.clone())
        .when(!off, |element| {
            element
                .aria_expanded(is_open)
                .on_a11y_action(gpui::AccessibleAction::Expand, {
                    let open = open.clone();
                    move |_, _, cx| {
                        open.update(cx, |o, cx| {
                            *o = true;
                            cx.notify();
                        })
                    }
                })
                .on_a11y_action(gpui::AccessibleAction::Collapse, {
                    let open = open.clone();
                    move |_, window, cx| {
                        // The list held the focus; without this the arrows would go nowhere.
                        window.focus(&back, cx);
                        open.update(cx, |o, cx| {
                            *o = false;
                            cx.notify();
                        })
                    }
                })
        })
        .child(div().min_w_0().truncate().child(label))
        .child(icon_in(Icon::ChevronUpDown, paint.muted, cx))
        .child({
            let place = place.clone();
            gpui::canvas(
                move |bounds, _, cx| place.update(cx, |p, _| *p = Some(bounds)),
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        });
        if let (Some(change), false) = (self.on_change.clone(), off) {
            let last = self.options.len() - 1;
            button = button.on_key_down(move |event: &KeyDownEvent, window, cx| {
                let wanted = match event.keystroke.key.as_str() {
                    "up" => selected.saturating_sub(1),
                    "down" => (selected + 1).min(last),
                    "home" => 0,
                    "end" => last,
                    _ => return,
                };
                cx.stop_propagation();
                if wanted != selected {
                    change(&wanted, window, cx);
                }
            });
        }
        let menu = (is_open && !off).then(|| {
            let items = self
                .options
                .iter()
                .enumerate()
                .map(|(index, option)| {
                    let change = self.on_change.clone();
                    MenuItem::new(option.clone())
                        .checked(index == selected)
                        .on_click(move |_, window, cx| {
                            if let (Some(change), true) = (&change, index != selected) {
                                change(&index, window, cx);
                            }
                        })
                })
                .collect();
            let edge = dip(m.menu_edge);
            let room = window.viewport_size().height - edge;
            let height = (dip(m.menu_row_height) * self.options.len() as f32
                + dip(m.gap_xs) * 2.0
                + gpui::px(2.))
            .min(room - edge);
            let gap = dip(m.popup_gap);
            let mut list = Menu::new(sub_id(&self.id, "list"), items).on_close(move |_, _, cx| {
                open.update(cx, |o, cx| {
                    *o = false;
                    cx.notify();
                })
            });
            if let Some(button) = placed {
                let below = button.bottom() + gap;
                let above = button.top() - gap - height;
                let top = if below + height > room && above >= edge {
                    above
                } else {
                    below
                };
                list = list.at(gpui::point(button.left(), top));
            }
            div()
                .absolute()
                .left_0()
                .top(dip(m.button_height) + gap)
                .child(list)
        });
        div().relative().flex_none().child(button).children(menu)
    }
}

/// A checkbox with its label. The whole line is the target; Space and Enter tick it.
#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    label: SharedString,
    checked: bool,
    disabled: bool,
    on_toggle: Option<Handler<bool>>,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            checked,
            disabled: false,
            on_toggle: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Called with the new state.
    pub fn on_toggle(mut self, f: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(handler(f));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = NativeTheme::get(cx).tokens;
        let (m, c) = (theme.metrics, theme.colors);
        let checked = self.checked;
        let state = Interaction {
            disabled: self.disabled || self.on_toggle.is_none(),
            ..Default::default()
        };
        let click = self.on_toggle.map(|toggle| {
            handler(move |_: &ClickEvent, w: &mut Window, cx: &mut App| toggle(&!checked, w, cx))
        });
        let side = dip(m.switch_height);
        let mut tick = div()
            .flex_none()
            .size(side)
            .rounded(dip(m.menu_item_radius))
            .flex()
            .items_center()
            .justify_center();
        tick = if checked {
            tick.bg(gpui_rgb(c.action))
                .child(icon_in(Icon::Accept, c.action_text, cx))
        } else {
            tick.border_1().border_color(gpui_rgb(c.muted))
        };
        let accessibility_id = self.id.to_string();
        pressable(self.id, Control::Row, state, click, None, window, cx)
            .h(dip(m.button_height))
            .justify_start()
            .gap(dip(m.gap_sm))
            .px(dip(m.gap_sm))
            // The box, not the hover wash, lines up with the text above it.
            .ml(-dip(m.gap_sm))
            .role(gpui::Role::CheckBox)
            .accessibility_id(accessibility_id)
            .aria_label(self.label.clone())
            .aria_toggled(if checked {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .child(tick)
            .child(div().min_w_0().truncate().child(self.label))
    }
}
