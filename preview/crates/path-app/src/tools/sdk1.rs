use super::{Panel, Tool, preview, results, size_label, start_path};
use gpui::{prelude::*, *};
use native_ui::{
    Control, Interaction, Profile, ThemeMode,
    gpui_kit::{
        Button, Empty, Frame, NativeTheme, Progress, TextField, WindowSpec, dip, gpui_rgb, init,
        open_window, painted,
    },
};
use std::{path::Path, sync::Arc};

/// Use the same appearance on a direct launch and a Path handoff. Old Core may
/// store only the theme; it must not discard density, material or this app's accent.
fn appearance(tool: Tool, stored: &str, legacy_mode: ThemeMode) -> Profile {
    let (id, _, _) = tool.details();
    let mut profile = Profile::from_stored_for(stored, id.trim_start_matches("native."));
    let has_theme = stored.trim().parse::<ThemeMode>().is_ok()
        || stored.lines().any(|line| {
            line.split_once('=').is_some_and(|(key, value)| {
                key.trim() == "theme" && value.trim().parse::<ThemeMode>().is_ok()
            })
        });
    if !has_theme {
        profile.mode = legacy_mode;
    }
    profile
}

pub fn run(tool: Tool) {
    let path = start_path(tool).unwrap_or_else(|_| std::process::exit(2));
    gpui_platform::application().run(move |cx| {
        use native_contracts::core::Theme;
        let theme = match native_contracts::core::preferences(tool.details().0).theme {
            Theme::System => ThemeMode::System,
            Theme::Light => ThemeMode::Light,
            Theme::Dark => ThemeMode::Dark,
        };
        init(appearance(tool, &native_ui::look(), theme), cx);
        open_window(
            WindowSpec::new(tool.details().1, 820., 584.).min_size(620., 365.),
            cx,
            move |w, cx| Panel::new(tool, path, w, cx),
        );
    });
}

fn visible_rows(
    p: &Panel,
    range: std::ops::Range<usize>,
    cx: &mut Context<Panel>,
) -> Vec<Stateful<Div>> {
    let t = NativeTheme::get(cx).tokens;
    let (m, c) = (t.metrics, t.colors);
    range
        .map(|i| {
            let row = &p.report.rows[i];
            let path: Arc<Path> = Arc::from(row.path.as_path());
            let open = path.clone();
            let title = if p.tool == Tool::Disk {
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            } else {
                p.root
                    .as_ref()
                    .and_then(|root| path.strip_prefix(root).ok())
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .into_owned()
            };
            // This is a virtual table of up to 5,000 results, not a fully materialised
            // ListRow Vec on each frame. Render only the visible rows using SDK row paint.
            let mut line = painted(
                div()
                    .id(("result", i))
                    .w_full()
                    .h(dip(m.row_height))
                    .px(dip(m.gap_sm))
                    .rounded(dip(m.control_radius))
                    .flex()
                    .items_center()
                    .gap(dip(m.gap_sm)),
                t.paint(Control::Row, Interaction::default()),
                &t,
            )
            .hover(move |el| el.bg(gpui_rgb(c.hover)))
            .child(
                div()
                    .w(px(52.))
                    .text_color(gpui_rgb(c.muted))
                    .child(if row.folder { "Папка" } else { "Файл" }),
            )
            .child(
                div()
                    .id(("name", i))
                    .cursor_pointer()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(title)
                    .on_click(cx.listener(move |panel, _, _, cx| panel.visit(i, &open, cx))),
            );
            if p.tool == Tool::Disk {
                let mut rail = div().flex_none().w(px(108.));
                if !p.busy {
                    let ratio = row.bytes as f32 / p.report.total.max(1) as f32;
                    rail = rail.child(Progress::new(Some(ratio)));
                }
                line = line.child(rail);
            }
            let bytes = if p.tool == Tool::Find && row.folder {
                String::new()
            } else {
                size_label(row.bytes)
            };
            line.child(div().w(px(90.)).text_right().child(bytes))
                .child(
                    Button::new(("copy", i), "Копировать путь").on_click(cx.listener(
                        move |panel, _, _, cx| {
                            if results::current_row(&panel.report, i, &path).is_none() {
                                return;
                            }
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                path.to_string_lossy().into_owned(),
                            ));
                            panel.status = "Путь скопирован".into();
                            cx.notify()
                        },
                    )),
                )
        })
        .collect()
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = NativeTheme::get(cx).tokens;
        let m = t.metrics;
        let peek = self.tool == Tool::Peek;
        let start = if peek {
            "Выбрать файл"
        } else {
            "Выбрать папку"
        };
        let run = if self.busy {
            "Остановить"
        } else if self.tool == Tool::Find {
            "Найти"
        } else {
            "Обновить"
        };
        let mut controls = div()
            .w_full()
            .flex()
            .gap(dip(m.gap_sm))
            .items_center()
            .child(Button::new("choose", start).on_click(cx.listener(|p, _, _, cx| p.choose(cx))));
        if self.tool == Tool::Find {
            controls = controls.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(TextField::new(&self.query).clearable("Очистить запрос")),
            );
        }
        if self.tool == Tool::Disk {
            controls = controls.child(
                Button::new("up", "Вверх")
                    .disabled(self.root.as_deref().and_then(Path::parent).is_none())
                    .on_click(cx.listener(|p, _, _, cx| {
                        if let Some(parent) = p.root.as_deref().and_then(Path::parent) {
                            p.root = Some(parent.to_owned());
                            p.load(cx);
                        }
                    })),
            );
        }
        controls = controls.child(Button::new("run", run).on_click(cx.listener(|p, _, _, cx| {
            if p.busy {
                p.cancel();
                p.status = "Остановлено".into();
                cx.notify()
            } else {
                p.load(cx)
            }
        })));
        let path = self
            .root
            .as_deref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let content = match self.preview.as_ref() {
            Some(preview::Preview::Text(text)) => div()
                .id("text")
                .size_full()
                .overflow_y_scroll()
                .p(dip(m.gap_xl))
                .child(text.clone())
                .into_any_element(),
            Some(preview::Preview::Image { image, .. }) => img(image.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            None if !self.report.rows.is_empty() => uniform_list(
                "matches",
                self.report.rows.len(),
                cx.processor(|p, range, _, cx| visible_rows(p, range, cx)),
            )
            .w_full()
            .flex_1()
            .into_any_element(),
            None => Empty::new(self.status.clone()).into_any_element(),
        };
        Frame::new(self.tool.details().1)
            .address(controls)
            .content(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .bg(gpui_rgb(t.colors.paper))
                    .when(!path.is_empty(), |d| {
                        d.child(
                            div()
                                .w_full()
                                .px(dip(m.gap_md))
                                .py(dip(m.gap_xs))
                                .truncate()
                                .text_color(gpui_rgb(t.colors.muted))
                                .child(path),
                        )
                    })
                    .child(div().flex().flex_1().min_h_0().child(content)),
            )
            .status(self.status.clone(), "Ctrl+O · открыть")
            .on_key(cx.listener(
                |p, e: &KeyDownEvent, w, cx| match e.keystroke.key.as_str() {
                    "escape" if p.busy => {
                        p.cancel();
                        p.status = "Остановлено".into();
                        cx.notify()
                    }
                    "escape" => w.remove_window(),
                    "o" if e.keystroke.modifiers.control => p.choose(cx),
                    "f5" => p.load(cx),
                    _ => {}
                },
            ))
    }
}

#[cfg(test)]
mod profile_tests {
    use super::{appearance, Tool};
    use native_ui::{Accent, Density, Material, ThemeMode};

    #[test]
    fn one_shared_look_resolves_each_app_independently() {
        let saved = "theme=dark\naccent.peek=green\naccent.find=orange\naccent.disk=rose\ndensity=compact\nmaterial=solid";
        for (tool, accent) in [(Tool::Peek, Accent::Green), (Tool::Find, Accent::Orange), (Tool::Disk, Accent::Rose)] {
            let profile = appearance(tool, saved, ThemeMode::Light);
            assert_eq!(profile.mode, ThemeMode::Dark);
            assert_eq!(profile.accent, accent);
            assert_eq!(profile.density, Density::Compact);
            assert_eq!(profile.material, Material::Solid);
        }
    }

    #[test]
    fn old_theme_survives_without_overwriting_other_shared_choices() {
        let legacy = appearance(Tool::Disk, "accent.disk=teal", ThemeMode::Dark);
        assert_eq!(legacy.mode, ThemeMode::Dark);
        assert_eq!(legacy.accent, Accent::Teal);
        assert_eq!(appearance(Tool::Peek, "system", ThemeMode::Light).mode, ThemeMode::System);
        assert_eq!(appearance(Tool::Find, "", ThemeMode::Dark).accent, Accent::of_app("find"));
    }
}
