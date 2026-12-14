//! The dialog: a question that must be answered before work goes on.

use super::{Button, Handler, NativeTheme, controls::icon_in, dip, gpui_rgb, handler, sub_id};
use crate::Icon;
use gpui::{
    App, ClickEvent, ElementId, FocusHandle, IntoElement, KeyDownEvent, RenderOnce, SharedString,
    Window, deferred, div, prelude::*,
};

struct DialogState {
    /// The two buttons: cancel, confirm.
    stops: [FocusHandle; 2],
    restore: Option<FocusHandle>,
    taken: bool,
}

/// A confirmation. Give it to [`Frame::dialog`](super::Frame::dialog) while it is open.
///
/// The window under it is dimmed and takes no input. Tab stays inside; Enter presses the
/// button in focus; Esc is "Cancel". Focus starts on the safe button of a destructive
/// action and on the main button otherwise, and returns to where it was on close.
#[derive(IntoElement)]
pub struct Dialog {
    id: ElementId,
    title: SharedString,
    text: Option<SharedString>,
    error: Option<SharedString>,
    confirm: Option<SharedString>,
    cancel: SharedString,
    destructive: bool,
    busy: bool,
    on_confirm: Option<Handler<ClickEvent>>,
    on_cancel: Option<Handler<ClickEvent>>,
}

impl Dialog {
    /// `title` is the question or the name of the action; `confirm` names the result
    /// ("Удалить", "Заменить"), not "OK".
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        confirm: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            text: None,
            error: None,
            confirm: Some(confirm.into()),
            cancel: "Отмена".into(),
            destructive: false,
            busy: false,
            on_confirm: None,
            on_cancel: None,
        }
    }

    /// A message with nothing to decide: one button, `close`, which Enter and Esc press.
    /// Its handler is [`on_cancel`](Self::on_cancel).
    pub fn notice(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        close: impl Into<SharedString>,
    ) -> Self {
        let mut dialog = Self::new(id, title, "");
        dialog.confirm = None;
        dialog.cancel = close.into();
        dialog
    }

    /// What will happen and whether it can be undone.
    pub fn text(mut self, text: impl Into<SharedString>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// The action from the dialog failed: shown above the buttons, the dialog stays open.
    pub fn error(mut self, error: Option<SharedString>) -> Self {
        self.error = error;
        self
    }

    pub fn cancel_label(mut self, label: impl Into<SharedString>) -> Self {
        self.cancel = label.into();
        self
    }

    /// The action removes something or cannot be undone.
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    /// The action is running: the main button waits.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    pub fn on_confirm(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_confirm = Some(handler(f));
        self
    }

    pub fn on_cancel(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_cancel = Some(handler(f));
        self
    }
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = NativeTheme::get(cx).tokens;
        let (m, c) = (t.metrics, t.colors);
        let state =
            window.use_keyed_state(sub_id(&self.id, "dialog"), cx, |window, cx| DialogState {
                stops: [cx.focus_handle(), cx.focus_handle()],
                restore: window.focused(cx),
                taken: false,
            });
        let (stops, taken, restore) = {
            let s = state.read(cx);
            (s.stops.clone(), s.taken, s.restore.clone())
        };
        if !taken {
            window.focus(
                &stops[usize::from(!self.destructive && self.confirm.is_some())],
                cx,
            );
            state.update(cx, |s, _| s.taken = true);
        }
        let ring = window.last_input_was_keyboard();
        let leave = move |action: Option<Handler<ClickEvent>>| {
            let restore = restore.clone();
            move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
                if let Some(action) = &action {
                    action(event, window, cx);
                }
                // The program removes the dialog in its handler; focus goes back.
                if let Some(restore) = &restore {
                    window.focus(restore, cx);
                }
            }
        };
        let cancel = handler(leave(self.on_cancel.clone()));
        let confirm = handler(leave(self.on_confirm.clone()));
        let width = f32::from(window.viewport_size().width);
        let narrow = width < f32::from(m.settings_stack_below);
        let long = self
            .text
            .as_ref()
            .is_some_and(|text| text.chars().count() > 160);

        let button = |at: usize, label: SharedString, action: Handler<ClickEvent>| {
            let focused = stops[at].is_focused(window);
            let mut button = Button::new(("dialog-button", at), label)
                .focus(stops[at].clone(), focused && ring)
                .on_click(move |event, window, cx| action(event, window, cx));
            if at == 1 {
                button = button.busy(self.busy);
                button = if self.destructive {
                    button.destructive()
                } else {
                    button.primary()
                };
            }
            div().when(narrow, |s| s.w_full()).child(button)
        };
        let buttons = div()
            .flex()
            .gap(dip(m.gap_sm))
            .when(narrow, |s| s.flex_col_reverse())
            .when(!narrow, |s| s.justify_end())
            .child(button(0, self.cancel.clone(), cancel.clone()))
            .children(
                self.confirm
                    .clone()
                    .map(|label| button(1, label, confirm.clone())),
            );

        let key_stops = stops.clone();
        let two = self.confirm.is_some();
        let panel = div()
            .id(self.id)
            .occlude()
            .w(dip(if long {
                m.dialog_max_width
            } else {
                m.dialog_width
            }))
            .max_w(window.viewport_size().width - dip(m.gap_xl) * 2.0)
            .p(dip(m.dialog_padding))
            .flex()
            .flex_col()
            .gap(dip(m.gap_md))
            .rounded(dip(m.popup_radius))
            .bg(gpui_rgb(c.raised))
            .border_1()
            .border_color(gpui_rgb(c.rule))
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                cx.stop_propagation();
                match event.keystroke.key.as_str() {
                    "escape" => cancel(&ClickEvent::default(), window, cx),
                    "tab" | "left" | "right" if two => {
                        let at = usize::from(key_stops[0].is_focused(window));
                        window.focus(&key_stops[at], cx);
                    }
                    _ => {}
                }
            })
            .child(
                div()
                    .text_size(dip(t.typography.section_size))
                    .font_weight(gpui::FontWeight(f32::from(t.typography.weight_semibold)))
                    .child(self.title),
            )
            .children(self.text.map(|text| div().child(text)))
            .children(self.error.map(|error| {
                div()
                    .flex()
                    .items_start()
                    .gap(dip(m.gap_sm))
                    .child(icon_in(Icon::Warning, c.danger, cx))
                    .child(div().flex_1().min_w_0().child(error))
            }))
            .child(div().pt(dip(m.gap_sm)).child(buttons));

        deferred(
            div()
                .id("native-dialog-layer")
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::rgba(0x0000004d))
                .child(panel),
        )
    }
}
