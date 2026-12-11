use super::*;
use chrono::{DateTime, Days, Local};
use gpui_kit::base::{h_resizable, resizable_panel};
use gpui_kit::component::{Icon, Sizable, input::Input};
use gpui_kit::prelude::FluentBuilder;
use native_ui::{Button, Interaction, Theme};
use std::ops::Range;

const DESIGN: Theme = Theme::LIGHT;
const INK: u32 = DESIGN.colors.ink.hex();
const MUTED: u32 = DESIGN.colors.muted.hex();
const LINE: u32 = DESIGN.colors.rule.hex();
const PAPER: u32 = DESIGN.colors.paper.hex();
const RAIL: u32 = DESIGN.colors.canvas.hex();
const HOVER: u32 = DESIGN.colors.hover.hex();
const SELECT: u32 = DESIGN.colors.selected.hex();
const FOCUS: u32 = DESIGN.colors.focus.hex();

fn glyph(name: &str) -> Icon {
    Icon::default()
        .path(format!("icons/{name}.svg"))
        .small()
        .text_color(rgb(MUTED))
}

fn place_icon(name: &str, tone: native_ui::Rgb) -> Icon {
    Icon::default()
        .path(format!("icons/{name}.svg"))
        .small()
        .text_color(rgb(tone.hex()))
}

fn date_column() -> Div {
    div()
        .w(relative(0.23))
        .min_w(px(104.))
        .max_w(px(150.))
        .flex_shrink_0()
        .truncate()
}

fn type_column() -> Div {
    div()
        .w(relative(0.21))
        .min_w(px(60.))
        .max_w(px(146.))
        .flex_shrink_0()
        .truncate()
}

fn size_column() -> Div {
    div().w(px(71.)).flex_shrink_0().text_right().truncate()
}

fn button(id: impl Into<ElementId>) -> Stateful<Div> {
    let hover = DESIGN.button(
        Button::Quiet,
        Interaction {
            hovered: true,
            ..Default::default()
        },
    );
    let pressed = DESIGN.button(
        Button::Quiet,
        Interaction {
            pressed: true,
            ..Default::default()
        },
    );
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .gap_1p5()
        .h(px(f32::from(DESIGN.metrics.compact_height)))
        .px_2()
        .rounded(px(f32::from(DESIGN.metrics.control_radius)))
        .cursor_pointer()
        .hover(move |style| style.bg(rgb(hover.fill.hex())))
        .active(move |style| style.bg(rgb(pressed.fill.hex())))
}

fn control(
    id: &'static str,
    icon: &str,
    enabled: bool,
    cx: &Context<PathWindow>,
    activate: impl Fn(&mut PathWindow, &mut Window, &mut Context<PathWindow>) + 'static,
) -> Stateful<Div> {
    button(id)
        .w(px(32.))
        .px_0()
        .child(glyph(icon))
        .when(!enabled, |b| b.opacity(0.42).cursor_default())
        .when(enabled, |b| {
            b.on_click(cx.listener(move |this, _, window, cx| activate(this, window, cx)))
        })
}

impl Render for PathWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let show_preview = self.preview_on && !self.settings;
        div()
            .id("path-window")
            .key_context("Path")
            .size_full()
            .flex()
            .flex_col()
            .font_family(DESIGN.typography.family)
            .text_size(px(13.))
            .text_color(rgb(INK))
            .bg(if self.acrylic {
                rgba((RAIL << 8) | 0xc9)
            } else {
                rgb(RAIL).into()
            })
            .on_action(cx.listener(|this, _: &Back, window, cx| this.step(-1, window, cx)))
            .on_action(cx.listener(|this, _: &Forward, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &Up, window, cx| this.up(window, cx)))
            .on_action(cx.listener(|this, _: &Refresh, window, cx| this.reload(window, cx)))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| {
                this.add_tab(this.path().to_owned(), window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &CloseTab, window, cx| {
                    this.close_tab(this.active, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &EditPath, window, cx| this.edit_address(window, cx)))
            .on_action(cx.listener(|this, _: &Find, window, cx| {
                this.query.update(cx, |input, cx| input.focus(window, cx));
            }))
            .on_action(
                cx.listener(|this, _: &NewFolder, window, cx| this.begin_editor(false, window, cx)),
            )
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                this.editor = None;
                this.editing_address = false;
                window.focus(&this.rows_focus, cx);
                cx.notify();
            }))
            .child(self.titlebar(cx))
            .child(self.navigation(cx))
            .child(self.toolbar(cx))
            .child(
                div().min_h_0().flex_1().child(
                    h_resizable("path-panes")
                        .child(
                            resizable_panel()
                                .size(px(225.))
                                .size_range(px(170.)..px(318.))
                                .child(self.sidebar(cx)),
                        )
                        .child(resizable_panel().size_range(px(310.)..px(2400.)).child(
                            if self.settings {
                                self.settings_view(cx)
                            } else {
                                self.directory(cx)
                            },
                        ))
                        .child(
                            resizable_panel()
                                .size(px(248.))
                                .size_range(px(176.)..px(420.))
                                .visible(show_preview)
                                .child(self.inspector(cx)),
                        ),
                ),
            )
    }
}

impl PathWindow {
    fn titlebar(&self, cx: &Context<Self>) -> Div {
        div()
            .h(px(48.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .pl_3()
            .pr_1()
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .pr_2()
                    .child("Path"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .min_w_0()
                    .overflow_hidden()
                    .children(self.tabs.iter().enumerate().map(|(index, tab)| {
                        let active = index == self.active;
                        div()
                            .flex()
                            .items_center()
                            .h(px(31.))
                            .w(px(157.))
                            .px_1()
                            .rounded(px(8.))
                            .bg(if active { rgb(PAPER) } else { rgb(RAIL) })
                            .child(
                                button(("tab", index))
                                    .h(px(29.))
                                    .justify_start()
                                    .min_w_0()
                                    .flex_1()
                                    .child(place_icon("folder", DESIGN.icons.folder))
                                    .child(div().truncate().child(title(tab.path())))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.active = index;
                                        this.reload(window, cx);
                                    })),
                            )
                            .when(self.tabs.len() > 1, |tab| {
                                tab.child(
                                    button(("close-tab", index))
                                        .h(px(24.))
                                        .w(px(24.))
                                        .px_0()
                                        .child(glyph("x"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.close_tab(index, window, cx)
                                        })),
                                )
                            })
                    })),
            )
            .child(control("new-tab", "plus", true, cx, |this, window, cx| {
                this.add_tab(this.path().to_owned(), window, cx);
            }))
            .child(
                div()
                    .h_full()
                    .flex_1()
                    .window_control_area(WindowControlArea::Drag),
            )
            .children(
                [
                    ("min", "−", WindowControlArea::Min),
                    ("max", "□", WindowControlArea::Max),
                    ("close", "×", WindowControlArea::Close),
                ]
                .map(|(id, mark, area)| {
                    button(id).w(px(41.)).child(mark).window_control_area(area)
                }),
            )
    }

    fn navigation(&self, cx: &Context<Self>) -> Div {
        let tab = &self.tabs[self.active];
        let locations: Vec<_> = self
            .path()
            .ancestors()
            .take(4)
            .map(Path::to_owned)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let route = if self.editing_address {
            div()
                .size_full()
                .child(Input::new(&self.address).appearance(false).bordered(false))
        } else {
            div()
                .flex()
                .items_center()
                .gap_1()
                .size_full()
                .min_w_0()
                .overflow_hidden()
                .children(locations.into_iter().map(|path| {
                    let current = path == self.path();
                    let label = title(&path);
                    let id = SharedString::from(path.to_string_lossy().into_owned());
                    button(id)
                        .min_w_0()
                        .h(px(27.))
                        .justify_start()
                        .child(div().truncate().child(label))
                        .when(!current, |button| button.child(glyph("chevron-right")))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if current {
                                this.edit_address(window, cx);
                            } else {
                                this.go(path.clone(), window, cx);
                            }
                        }))
                }))
                .child(
                    div()
                        .id("address-space")
                        .min_w_4()
                        .h_full()
                        .flex_1()
                        .cursor_text()
                        .on_click(cx.listener(|this, _, window, cx| this.edit_address(window, cx))),
                )
        };
        div()
            .flex()
            .items_center()
            .gap_1()
            .px_3()
            .pb_2()
            .flex_shrink_0()
            .child(control(
                "back",
                "arrow-left",
                tab.position > 0,
                cx,
                |this, window, cx| this.step(-1, window, cx),
            ))
            .child(control(
                "forward",
                "arrow-right",
                tab.position + 1 < tab.history.len(),
                cx,
                |this, window, cx| this.step(1, window, cx),
            ))
            .child(control(
                "up",
                "arrow-up",
                self.path().parent().is_some(),
                cx,
                PathWindow::up,
            ))
            .child(control(
                "reload",
                "refresh-cw",
                true,
                cx,
                |this, window, cx| {
                    this.reload(window, cx);
                    this.refresh_drives(cx);
                },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(32.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(if self.editing_address { FOCUS } else { LINE }))
                    .bg(rgb(PAPER))
                    .child(route),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .pl_2()
                    .h(px(32.))
                    .w(px(176.))
                    .flex_shrink_0()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(PAPER))
                    .child(glyph("search"))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(Input::new(&self.query).appearance(false).bordered(false)),
                    ),
            )
    }

    fn toolbar(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_1()
            .px_3()
            .h(px(40.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                button("create-folder")
                    .child(glyph("plus"))
                    .child("Новая папка")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.begin_editor(false, window, cx)),
                    ),
            )
            .when(self.selected.is_some(), |bar| {
                bar.child(button("rename").child("Переименовать").on_click(
                    cx.listener(|this, _, window, cx| this.begin_editor(true, window, cx)),
                ))
                .child(
                    button("copy-path")
                        .child("Копировать путь")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(entry) = this.selected_entry() {
                                let path = this.path().join(&entry.name);
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    path.to_string_lossy().into_owned(),
                                ));
                            }
                        })),
                )
            })
            .child(div().flex_1())
            .child(
                button("preview")
                    .child(glyph("panel-right"))
                    .child("Просмотр")
                    .when(self.preview_on, |b| b.bg(rgb(SELECT)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.preview_on = !this.preview_on;
                        if this.preview_on {
                            if let Some(index) = this.selected.as_ref().and_then(|name| {
                                this.visible
                                    .iter()
                                    .position(|i| this.rows[*i].name == *name)
                            }) {
                                this.select(index, cx);
                            }
                        }
                        this.save_preferences();
                        cx.notify();
                    })),
            )
    }

    fn sidebar(&self, cx: &Context<Self>) -> Div {
        let places = [
            (
                "Главная",
                Some(self.home.clone()),
                "house",
                DESIGN.icons.folder,
            ),
            (
                "Рабочий стол",
                dirs::desktop_dir(),
                "monitor",
                DESIGN.icons.desktop,
            ),
            (
                "Загрузки",
                dirs::download_dir(),
                "download",
                DESIGN.icons.download,
            ),
            (
                "Документы",
                dirs::document_dir(),
                "file-text",
                DESIGN.icons.document,
            ),
            (
                "Изображения",
                dirs::picture_dir(),
                "image",
                DESIGN.icons.image,
            ),
            ("Музыка", dirs::audio_dir(), "music", DESIGN.icons.audio),
            ("Видео", dirs::video_dir(), "video", DESIGN.icons.video),
        ];
        let link = |id, label: String, icon, tone, path: PathBuf| {
            button(id)
                .w_full()
                .h(px(36.))
                .justify_start()
                .gap_2p5()
                .when(path == self.path() && !self.settings, |b| b.bg(rgb(SELECT)))
                .child(place_icon(icon, tone))
                .child(div().truncate().child(label))
                .on_click(cx.listener(move |this, _, window, cx| this.go(path.clone(), window, cx)))
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .p_2p5()
            .gap_1()
            .child(
                div()
                    .id("locations")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .px_2()
                            .pt_2()
                            .pb_1p5()
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(MUTED))
                            .child("Места"),
                    )
                    .children(places.into_iter().filter_map(|(name, path, icon, tone)| {
                        path.map(|path| link(name, name.into(), icon, tone, path))
                    }))
                    .child(div().mx_2().mt_3().mb_2().h(px(1.)).bg(rgb(LINE)))
                    .child(
                        div()
                            .px_2()
                            .pt_1()
                            .pb_1p5()
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(MUTED))
                            .child("Диски"),
                    )
                    .children(self.drives.iter().map(|(drive, space)| {
                        let label = match drive.kind {
                            DriveKind::Fixed => "Локальный диск",
                            DriveKind::Removable => "Съёмный диск",
                            DriveKind::Network => "Сетевой диск",
                            DriveKind::Optical => "Дисковод",
                            DriveKind::Memory => "Диск в памяти",
                            DriveKind::Unknown => "Диск",
                        };
                        let root = drive.root.clone();
                        let id = SharedString::from(format!("drive-{}", drive.letter));
                        button(id)
                            .w_full()
                            .h(px(if space.is_some() { 61. } else { 36. }))
                            .items_start()
                            .justify_start()
                            .gap_2p5()
                            .py_2()
                            .child(place_icon("hard-drive", DESIGN.icons.drive))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .truncate()
                                            .child(format!("{label} ({}:)", drive.letter)),
                                    )
                                    .when_some(*space, |body, space| {
                                        let used = space.used_fraction();
                                        let color = if used >= 0.9 {
                                            DESIGN.colors.danger
                                        } else {
                                            DESIGN.icons.storage
                                        };
                                        body.child(
                                            div()
                                                .w_full()
                                                .h(px(4.))
                                                .rounded(px(3.))
                                                .bg(rgb(DESIGN.icons.storage_track.hex()))
                                                .child(
                                                    div()
                                                        .w(relative(used))
                                                        .h_full()
                                                        .rounded(px(3.))
                                                        .bg(rgb(color.hex())),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(rgb(MUTED))
                                                .truncate()
                                                .child(format!(
                                                    "{} из {} свободно",
                                                    format_size(space.available_bytes),
                                                    format_size(space.total_bytes)
                                                )),
                                        )
                                    }),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.go(root.clone(), window, cx)
                            }))
                    })),
            )
            .child(
                button("settings")
                    .w_full()
                    .h(px(36.))
                    .justify_start()
                    .gap_2()
                    .child(glyph("settings"))
                    .child("Настройки")
                    .when(self.settings, |b| b.bg(rgb(SELECT)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings = !this.settings;
                        cx.notify();
                    })),
            )
    }

    fn directory(&self, cx: &Context<Self>) -> Div {
        let message = if self.loading {
            "Открываем папку…"
        } else if self.status.is_some() {
            "Проверьте путь или права доступа"
        } else if self.filter.query.is_empty() {
            "Папка пуста"
        } else {
            "Совпадений нет"
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(PAPER))
            .child(
                div()
                    .id("file-list")
                    .key_context("PathRows")
                    .track_focus(&self.rows_focus)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .on_action(
                        cx.listener(|this, _: &Open, window, cx| this.open_selected(window, cx)),
                    )
                    .on_action(cx.listener(|this, _: &Previous, _, cx| this.move_selection(-1, cx)))
                    .on_action(cx.listener(|this, _: &Next, _, cx| this.move_selection(1, cx)))
                    .on_action(cx.listener(|this, _: &Rename, window, cx| {
                        this.begin_editor(true, window, cx)
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .h(px(34.))
                            .flex_shrink_0()
                            .mx_2()
                            .px_2()
                            .text_size(px(11.))
                            .text_color(rgb(MUTED))
                            .border_b_1()
                            .border_color(rgb(LINE))
                            .child(div().flex_1().child("Имя"))
                            .child(date_column().child("Дата изменения"))
                            .child(type_column().child("Тип"))
                            .child(size_column().child("Размер")),
                    )
                    .when(self.editor.is_some(), |list| {
                        list.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .px_3()
                                .py_2()
                                .child(if matches!(self.editor, Some(Editor::NewFolder)) {
                                    "Новая папка"
                                } else {
                                    "Новое имя"
                                })
                                .child(div().flex_1().min_w_0().child(Input::new(&self.edit)))
                                .child(button("commit").child("Готово").on_click(cx.listener(
                                    |this, _, window, cx| {
                                        let value = this.edit.read(cx).value();
                                        this.commit_editor(value.trim(), window, cx);
                                    },
                                )))
                                .child(button("cancel").child("Отмена").on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.editor = None;
                                        window.focus(&this.rows_focus, cx);
                                        cx.notify();
                                    },
                                ))),
                        )
                    })
                    .when(self.visible.is_empty(), |list| {
                        list.child(
                            div()
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(MUTED))
                                .child(message),
                        )
                    })
                    .when(!self.visible.is_empty(), |list| {
                        list.child(
                            uniform_list(
                                "rows",
                                self.visible.len(),
                                cx.processor(|this, range, window, cx| {
                                    this.file_rows(range, window, cx)
                                }),
                            )
                            .track_scroll(&self.scroll)
                            .flex_1()
                            .px_2(),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(28.))
                    .flex_shrink_0()
                    .px_3()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child(self.status.clone().unwrap_or_else(|| {
                        format!(
                            "Элементов {}{}",
                            self.visible.len(),
                            if self.loading {
                                " · загрузка"
                            } else {
                                ""
                            }
                        )
                    })),
            )
    }

    fn file_rows(
        &self,
        range: Range<usize>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let focused = self.rows_focus.is_focused(window);
        range
            .map(|index| {
                let entry = &self.rows[self.visible[index]];
                let selected = self.selected.as_ref() == Some(&entry.name);
                let modified = entry
                    .modified
                    .map(DateTime::<Local>::from)
                    .map(display_date)
                    .unwrap_or_default();
                let (icon, tone, kind) = file_visual(entry);
                div()
                    .id(("row", index))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .h(px(f32::from(DESIGN.metrics.roomy_row_height)))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(transparent_black())
                    .when(selected, |row| {
                        row.bg(rgb(SELECT))
                            .when(focused, |row| row.border_color(rgb(FOCUS)))
                    })
                    .when(!selected, |row| row.hover(|style| style.bg(rgb(HOVER))))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(place_icon(icon, tone))
                            .child(div().truncate().child(entry.display_name().into_owned())),
                    )
                    .child(
                        date_column()
                            .text_size(px(12.))
                            .text_color(rgb(MUTED))
                            .child(modified),
                    )
                    .child(
                        type_column()
                            .text_size(px(12.))
                            .text_color(rgb(MUTED))
                            .child(kind),
                    )
                    .child(
                        size_column()
                            .text_size(px(12.))
                            .text_color(rgb(MUTED))
                            .child(file_size(entry)),
                    )
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        window.focus(&this.rows_focus, cx);
                        if this.visible.get(index).is_some() {
                            this.select(index, cx);
                            if event.click_count() == 2 {
                                this.open_selected(window, cx);
                            }
                        }
                    }))
            })
            .collect()
    }

    fn inspector(&self, _: &Context<Self>) -> Stateful<Div> {
        let panel = div()
            .id("inspector")
            .size_full()
            .bg(rgb(PAPER))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .overflow_y_scroll();
        let Some(entry) = self.selected_entry() else {
            return panel
                .items_center()
                .justify_center()
                .text_color(rgb(MUTED))
                .child(glyph("panel-right"))
                .child("Выберите файл или папку");
        };
        let (icon, tone, kind) = file_visual(entry);
        panel
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(place_icon(icon, tone))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(entry.display_name().into_owned()),
                    ),
            )
            .child(div().text_size(px(12.)).text_color(rgb(MUTED)).child(kind))
            .when_some(entry.size, |panel, size| {
                panel.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(MUTED))
                        .child(format!("Размер  {}", format_size(size))),
                )
            })
            .when_some(
                entry.modified.map(DateTime::<Local>::from),
                |panel, date| {
                    panel.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(MUTED))
                            .child(format!("Изменён  {}", display_date(date))),
                    )
                },
            )
            .when_some(self.preview.clone(), |panel, preview| {
                panel.child(
                    div()
                        .rounded(px(7.))
                        .bg(rgb(RAIL))
                        .p_3()
                        .text_size(px(12.))
                        .child(preview),
                )
            })
    }

    fn settings_view(&self, cx: &Context<Self>) -> Div {
        let status = match &self.release {
            update::State::Idle => "Проверьте наличие новой версии".into(),
            update::State::Checking => "Проверяем GitHub Releases…".into(),
            update::State::Current => "Установлена актуальная версия".into(),
            update::State::Available(release) => format!("Доступна версия {}", release.version),
            update::State::Downloading => "Скачиваем и проверяем установщик…".into(),
            update::State::Error(message) => message.clone(),
        };
        div()
            .size_full()
            .bg(rgb(PAPER))
            .p_6()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_size(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Настройки"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child("Материал окна")
                    .child(
                        button("material")
                            .bg(rgb(HOVER))
                            .child(if self.acrylic {
                                "Акрил"
                            } else {
                                "Сплошной"
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_material(window);
                                this.save_preferences();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                button("hidden")
                    .justify_start()
                    .child(if self.filter.show_hidden {
                        "Скрытые файлы видны"
                    } else {
                        "Показать скрытые файлы"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.filter.show_hidden = !this.filter.show_hidden;
                        this.save_preferences();
                        this.refilter(cx);
                    })),
            )
            .child(
                div()
                    .pt_4()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("О приложении"),
            )
            .child(div().child(format!("Path {} · native.", env!("CARGO_PKG_VERSION"))))
            .child(
                button("source")
                    .justify_start()
                    .child(glyph("external-link"))
                    .child("Исходный код Path")
                    .on_click(|_, _, cx| cx.open_url(update::REPOSITORY)),
            )
            .child(div().text_color(rgb(MUTED)).child(status))
            .when(
                !matches!(
                    self.release,
                    update::State::Checking | update::State::Downloading
                ),
                |view| {
                    view.child(
                        button("update-check")
                            .justify_start()
                            .child("Проверить обновления")
                            .on_click(cx.listener(|this, _, _, cx| this.check_updates(cx))),
                    )
                },
            )
            .when(
                matches!(self.release, update::State::Available(_)),
                |view| {
                    view.child(
                        button("update-install")
                            .justify_start()
                            .child(if self.installed {
                                "Установить обновление"
                            } else {
                                "Открыть выпуски на GitHub"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.installed {
                                    this.install_update(cx);
                                } else {
                                    cx.open_url(update::RELEASES);
                                }
                            })),
                    )
                },
            )
    }
}

fn file_size(entry: &Entry) -> String {
    entry.size.map(format_size).unwrap_or_default()
}

fn format_size(size: u64) -> String {
    match size {
        n if n < 1024 => format!("{n} Б"),
        n if n < 1024 * 1024 => format!("{:.1} КБ", n as f64 / 1024.),
        n if n < 1024 * 1024 * 1024 => format!("{:.1} МБ", n as f64 / 1048576.),
        n => format!("{:.1} ГБ", n as f64 / 1073741824.),
    }
}

fn display_date(date: DateTime<Local>) -> String {
    let today = Local::now().date_naive();
    if date.date_naive() == today {
        return format!("Сегодня, {}", date.format("%H:%M"));
    }
    if today.checked_sub_days(Days::new(1)) == Some(date.date_naive()) {
        return format!("Вчера, {}", date.format("%H:%M"));
    }
    date.format("%d.%m.%Y %H:%M").to_string()
}

fn file_visual(entry: &Entry) -> (&'static str, native_ui::Rgb, String) {
    let tones = DESIGN.icons;
    if entry.is_dir() {
        return ("folder", tones.folder, "Папка".into());
    }
    let ext = Path::new(&entry.name)
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let (icon, tone, label) = match ext.as_str() {
        "csv" | "tsv" | "xlsx" | "xls" | "ods" => ("table", tones.table, "Таблица"),
        "md" | "txt" | "rtf" | "doc" | "docx" | "pdf" => ("file-text", tones.document, "Документ"),
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "ico" | "gif" => {
            ("image", tones.image, "Изображение")
        }
        "mp3" | "wav" | "flac" | "m4a" | "ogg" => ("music", tones.audio, "Аудио"),
        "mp4" | "mkv" | "avi" | "mov" | "webm" => ("video", tones.video, "Видео"),
        "zip" | "7z" | "rar" | "tar" | "gz" => ("archive", tones.archive, "Архив"),
        "" => ("file", tones.document, "Файл"),
        _ => ("file", tones.document, "Файл"),
    };
    (
        icon,
        tone,
        if ext.is_empty() {
            label.into()
        } else {
            format!("{label} {}", ext.to_uppercase())
        },
    )
}
