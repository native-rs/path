use super::*;
use chrono::{DateTime, Days, Local};
use native_ui::{Button, Icon, Interaction, Rgb, gpui_kit::gpui_rgb};
use std::cell::Cell;
use std::ops::Range;

#[derive(Clone, Copy)]
enum Pane {
    Sidebar,
    Inspector,
}

struct PaneResize {
    pane: Pane,
    width: Pixels,
    start: Cell<Pixels>,
}

struct InvisibleDrag;

impl Render for InvisibleDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

struct FileTooltip {
    name: String,
    details: String,
}

impl Render for FileTooltip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.global::<NativeTheme>();
        theme
            .popup_surface()
            .flex()
            .flex_col()
            .max_w(px(380.))
            .gap_1()
            .text_size(px(12.))
            .child(self.name.clone())
            .child(
                div()
                    .text_color(gpui_rgb(theme.tokens.colors.muted))
                    .child(self.details.clone()),
            )
    }
}

fn resize_handle(theme: NativeTheme, pane: Pane, width: Pixels) -> Stateful<Div> {
    let rule = theme.tokens.colors.rule;
    let hover = theme.tokens.colors.hover;
    div()
        .id(match pane {
            Pane::Sidebar => "resize-sidebar",
            Pane::Inspector => "resize-inspector",
        })
        .w(px(6.))
        .h_full()
        .flex_shrink_0()
        .cursor(CursorStyle::ResizeLeftRight)
        .border_l_1()
        .border_color(gpui_rgb(rule))
        .hover(move |style| style.bg(gpui_rgb(hover)))
        .on_drag(
            PaneResize {
                pane,
                width,
                start: Cell::new(px(0.)),
            },
            |drag, _, window, cx| {
                drag.start.set(window.mouse_position().x);
                cx.new(|_| InvisibleDrag)
            },
        )
}

fn glyph(theme: NativeTheme, name: &str) -> Div {
    let icon = match name {
        "arrow-left" => Icon::Back,
        "arrow-right" => Icon::Forward,
        "arrow-up" => Icon::Up,
        "refresh-cw" => Icon::Refresh,
        "search" => Icon::Search,
        "plus" => Icon::Add,
        "x" => Icon::Cancel,
        "chevron-right" => Icon::ChevronRight,
        "panel-right" => Icon::View,
        "settings" => Icon::Settings,
        "house" => Icon::Home,
        "folder" => Icon::Folder,
        "download" => Icon::Download,
        _ => Icon::More,
    };
    theme.icon(icon)
}

fn place_icon(name: &str, tone: Rgb) -> Div {
    file_glyph(name, tone, 16.)
}

fn file_glyph(name: &str, tone: Rgb, size: f32) -> Div {
    let mark = match name {
        "folder" => Icon::Folder.code_point(),
        "house" => Icon::Home.code_point(),
        "download" => Icon::Download.code_point(),
        "monitor" => '\u{E7F4}',
        "image" => '\u{E8B9}',
        "music" => '\u{E189}',
        "video" => '\u{E714}',
        "hard-drive" => '\u{EDA2}',
        "table" => '\u{E80A}',
        "archive" => '\u{E7B8}',
        _ => '\u{E8A5}',
    };
    div()
        .flex_shrink_0()
        .font_family(native_ui::ICON_FONT)
        .text_size(px(size))
        .text_color(gpui_rgb(tone))
        .child(mark.to_string())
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

fn button(theme: NativeTheme, id: impl Into<ElementId>) -> Stateful<Div> {
    let hover = theme.tokens.colors.hover;
    let pressed = theme.tokens.colors.pressed;
    theme
        .button(Button::Toolbar, Interaction::default(), "")
        .id(id)
        .bg(transparent_black())
        .gap_1p5()
        .cursor_pointer()
        .hover(move |style| style.bg(gpui_rgb(hover)))
        .active(move |style| style.bg(gpui_rgb(pressed)))
}

fn control(
    theme: NativeTheme,
    id: &'static str,
    icon: &str,
    enabled: bool,
    cx: &Context<PathWindow>,
    activate: impl Fn(&mut PathWindow, &mut Window, &mut Context<PathWindow>) + 'static,
) -> Stateful<Div> {
    button(theme, id)
        .w(px(32.))
        .px_0()
        .child(glyph(theme, icon))
        .when(!enabled, |b| b.opacity(0.42).cursor_default())
        .when(enabled, |b| {
            b.on_click(cx.listener(move |this, _, window, cx| activate(this, window, cx)))
        })
}

impl Render for PathWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let show_preview = self.preview_on && !self.settings;
        let inspector_width = self
            .inspector_width
            .min((window.viewport_size().width - self.sidebar_width - px(280.)).max(px(0.)));
        theme
            .window_surface()
            .id("path-window")
            .relative()
            .key_context("Path")
            .when(!self.mica, |root| {
                root.bg(gpui_rgb(theme.tokens.colors.canvas))
            })
            .on_action(cx.listener(|this, _: &QuickPreview, _, cx| {
                this.tool(
                    "native.peek",
                    native_contracts::manifest::Intent::Preview,
                    cx,
                )
            }))
            .on_action(cx.listener(|this, _: &SearchFolder, _, cx| {
                this.tool(
                    "native.find",
                    native_contracts::manifest::Intent::Search,
                    cx,
                )
            }))
            .on_action(cx.listener(|this, _: &AnalyzeFolder, _, cx| {
                this.tool(
                    "native.disk",
                    native_contracts::manifest::Intent::Analyze,
                    cx,
                )
            }))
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
                this.context_menu = None;
                this.editor = None;
                this.editing_address = false;
                window.focus(&this.rows_focus, cx);
                cx.notify();
            }))
            .child(self.titlebar(cx))
            .child(self.navigation(cx))
            .child(self.toolbar(cx))
            .child(
                div()
                    .flex()
                    .min_h_0()
                    .flex_1()
                    .on_drag_move::<PaneResize>(cx.listener(
                        |this, event: &DragMoveEvent<PaneResize>, _, cx| {
                            let drag = event.drag(cx);
                            let delta = event.event.position.x - drag.start.get();
                            match drag.pane {
                                Pane::Sidebar => {
                                    this.sidebar_width =
                                        (drag.width + delta).clamp(px(170.), px(318.))
                                }
                                Pane::Inspector => {
                                    this.inspector_width =
                                        (drag.width - delta).clamp(px(176.), px(420.))
                                }
                            }
                            cx.notify();
                        },
                    ))
                    .child(
                        div()
                            .w(self.sidebar_width)
                            .h_full()
                            .flex_shrink_0()
                            .child(self.sidebar(cx)),
                    )
                    .child(resize_handle(theme, Pane::Sidebar, self.sidebar_width))
                    .child(div().flex_1().min_w_0().h_full().child(if self.settings {
                        self.settings_view(cx).into_any_element()
                    } else {
                        self.directory(cx).into_any_element()
                    }))
                    .when(show_preview && inspector_width >= px(100.), |layout| {
                        layout
                            .child(resize_handle(theme, Pane::Inspector, inspector_width))
                            .child(
                                div()
                                    .w(inspector_width)
                                    .h_full()
                                    .flex_shrink_0()
                                    .child(self.inspector(cx)),
                            )
                    }),
            )
            .when_some(self.context_menu, |layout, position| {
                layout.child(self.file_menu(position, window, cx))
            })
    }
}

impl PathWindow {
    fn file_menu(
        &self,
        position: Point<Pixels>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.theme;
        let size = window.viewport_size();
        let width = px(225.);
        let count = if self.selection.len() > 0 { 7. } else { 1. };
        let height = px(f32::from(theme.tokens.metrics.button_height) * count + 20.);
        let top = position.y.min((size.height - height).max(px(0.)));
        let left = position.x.min((size.width - width).max(px(0.)));
        let has_selection = self.selection.len() > 0;
        let commands: [(&str, Icon, fn(&mut Self, &mut Window, &mut Context<Self>)); 7] = [
            ("Открыть", Icon::Folder, Self::open_selected),
            ("Копировать", Icon::Copy, |app, window, cx| {
                app.clipboard(file_ops::Operation::Copy, window, cx)
            }),
            ("Вырезать", Icon::Cut, |app, window, cx| {
                app.clipboard(file_ops::Operation::Move, window, cx)
            }),
            ("Вставить", Icon::Paste, Self::paste),
            (
                "Переименовать",
                Icon::Rename,
                |app, window, cx| app.begin_editor(true, window, cx),
            ),
            ("В корзину", Icon::Delete, Self::recycle),
            ("Свойства", Icon::More, Self::properties),
        ];
        div()
            .absolute()
            .inset_0()
            .id("dismiss-file-menu")
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.context_menu = None;
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    this.context_menu = None;
                    cx.notify();
                }),
            )
            .child(
                theme
                    .popup_surface()
                    .absolute()
                    .top(top)
                    .left(left)
                    .w(width)
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(
                        commands
                            .into_iter()
                            .filter(|(_, icon, _)| has_selection || *icon == Icon::Paste)
                            .map(|(label, icon, invoke)| {
                                button(theme, label)
                                    .justify_start()
                                    .child(theme.icon(icon))
                                    .child(label)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.context_menu = None;
                                        invoke(this, window, cx);
                                        cx.notify();
                                    }))
                            }),
                    ),
            )
    }

    fn titlebar(&self, cx: &Context<Self>) -> Div {
        let theme = self.theme;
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
                            .bg(if active {
                                rgb(theme.tokens.colors.paper.hex())
                            } else {
                                rgb(theme.tokens.colors.canvas.hex())
                            })
                            .child(
                                button(theme, ("tab", index))
                                    .h(px(29.))
                                    .justify_start()
                                    .min_w_0()
                                    .flex_1()
                                    .child(place_icon("folder", Rgb::from_hex(0xDC9A32)))
                                    .child(div().truncate().child(title(tab.path())))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.active = index;
                                        this.reload(window, cx);
                                    })),
                            )
                            .when(self.tabs.len() > 1, |tab| {
                                tab.child(
                                    button(theme, ("close-tab", index))
                                        .h(px(24.))
                                        .w(px(24.))
                                        .px_0()
                                        .child(glyph(theme, "x"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.close_tab(index, window, cx)
                                        })),
                                )
                            })
                    })),
            )
            .child(control(
                theme,
                "new-tab",
                "plus",
                true,
                cx,
                |this, window, cx| {
                    this.add_tab(this.path().to_owned(), window, cx);
                },
            ))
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
                    button(theme, id)
                        .w(px(41.))
                        .child(mark)
                        .window_control_area(area)
                }),
            )
    }

    fn navigation(&self, cx: &Context<Self>) -> Div {
        let theme = self.theme;
        let tab = &self.tabs[self.active];
        let mut locations: Vec<_> = self.path().ancestors().map(Path::to_owned).collect();
        locations.reverse();
        let collapsed = locations.len() > 5;
        if collapsed {
            locations.drain(2..locations.len() - 3);
        }
        let route = if self.editing_address {
            div().size_full().child(self.address.clone())
        } else {
            div()
                .flex()
                .items_center()
                .gap_1()
                .size_full()
                .min_w_0()
                .overflow_hidden()
                .children(locations.into_iter().enumerate().map(|(index, path)| {
                    let current = path == self.path();
                    let expand = collapsed && index == 1;
                    let label = if expand {
                        String::from("…")
                    } else {
                        title(&path)
                    };
                    let id = SharedString::from(path.to_string_lossy().into_owned());
                    button(theme, id)
                        .min_w_0()
                        .h(px(27.))
                        .justify_start()
                        .child(div().truncate().child(label))
                        .when(!current, |button| {
                            button.child(glyph(theme, "chevron-right"))
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if current || expand {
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
                theme,
                "back",
                "arrow-left",
                tab.position > 0,
                cx,
                |this, window, cx| this.step(-1, window, cx),
            ))
            .child(control(
                theme,
                "forward",
                "arrow-right",
                tab.position + 1 < tab.history.len(),
                cx,
                |this, window, cx| this.step(1, window, cx),
            ))
            .child(control(
                theme,
                "up",
                "arrow-up",
                self.path().parent().is_some(),
                cx,
                PathWindow::up,
            ))
            .child(control(
                theme,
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
                    .border_color(rgb(if self.editing_address {
                        theme.tokens.colors.focus.hex()
                    } else {
                        theme.tokens.colors.rule.hex()
                    }))
                    .bg(rgb(theme.tokens.colors.paper.hex()))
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
                    .border_color(rgb(theme.tokens.colors.rule.hex()))
                    .bg(rgb(theme.tokens.colors.paper.hex()))
                    .child(glyph(theme, "search"))
                    .child(div().min_w_0().flex_1().child(self.query.clone())),
            )
    }

    fn toolbar(&self, cx: &Context<Self>) -> Div {
        let theme = self.theme;
        theme
            .toolbar()
            .flex_shrink_0()
            .child(
                button(theme, "create-folder")
                    .child(glyph(theme, "plus"))
                    .child("Новая папка")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.begin_editor(false, window, cx)),
                    ),
            )
            .when(self.selected_entry().is_some(), |bar| {
                bar.child(button(theme, "rename").child("Переименовать").on_click(
                    cx.listener(|this, _, window, cx| this.begin_editor(true, window, cx)),
                ))
                .child(
                    button(theme, "copy-path")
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
                button(theme, "preview")
                    .child(glyph(theme, "panel-right"))
                    .child("Просмотр")
                    .when(self.preview_on, |b| {
                        b.bg(rgb(theme.tokens.colors.selected.hex()))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.preview_on = !this.preview_on;
                        this.update_preview(cx);
                        this.save_preferences();
                        cx.notify();
                    })),
            )
    }

    fn sidebar(&self, cx: &Context<Self>) -> Div {
        let theme = self.theme;
        let places = [
            (
                "Главная",
                Some(self.home.clone()),
                "house",
                Rgb::from_hex(0xDC9A32),
            ),
            (
                "Рабочий стол",
                dirs::desktop_dir(),
                "monitor",
                Rgb::from_hex(0x4B8CA0),
            ),
            (
                "Загрузки",
                dirs::download_dir(),
                "download",
                Rgb::from_hex(0x328B76),
            ),
            (
                "Документы",
                dirs::document_dir(),
                "file-text",
                Rgb::from_hex(0x6A81A2),
            ),
            (
                "Изображения",
                dirs::picture_dir(),
                "image",
                Rgb::from_hex(0x4388AA),
            ),
            (
                "Музыка",
                dirs::audio_dir(),
                "music",
                Rgb::from_hex(0x85649A),
            ),
            ("Видео", dirs::video_dir(), "video", Rgb::from_hex(0x7665A9)),
        ];
        let link = |id, label: String, icon, tone, path: PathBuf| {
            let selected = path == self.path() && !self.settings;
            theme
                .nav_item(
                    Interaction {
                        selected,
                        ..Interaction::default()
                    },
                    "",
                )
                .id(id)
                .w_full()
                .h(px(36.))
                .justify_start()
                .gap_2p5()
                .cursor_pointer()
                .when(!selected, |b| {
                    b.hover(move |b| b.bg(gpui_rgb(theme.tokens.colors.hover)))
                })
                .child(place_icon(icon, tone))
                .child(div().truncate().child(label))
                .on_click(cx.listener(move |this, _, window, cx| this.go(path.clone(), window, cx)))
        };
        theme
            .sidebar()
            .w_full()
            .border_r_0()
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
                            .text_color(rgb(theme.tokens.colors.muted.hex()))
                            .child("Места"),
                    )
                    .children(places.into_iter().filter_map(|(name, path, icon, tone)| {
                        path.map(|path| link(name, name.into(), icon, tone, path))
                    }))
                    .child(
                        div().mx_2().mt_3().mb_2().h(px(1.)).bg(rgb(theme
                            .tokens
                            .colors
                            .rule
                            .hex())),
                    )
                    .child(
                        div()
                            .px_2()
                            .pt_1()
                            .pb_1p5()
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.tokens.colors.muted.hex()))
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
                        button(theme, id)
                            .w_full()
                            .h(px(if space.is_some() { 61. } else { 36. }))
                            .items_start()
                            .justify_start()
                            .gap_2p5()
                            .py_2()
                            .child(place_icon("hard-drive", Rgb::from_hex(0x5B6980)))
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
                                            theme.tokens.colors.danger
                                        } else {
                                            theme.tokens.colors.muted
                                        };
                                        body.child(
                                            div()
                                                .w_full()
                                                .h(px(f32::from(
                                                    theme.tokens.metrics.progress_height,
                                                )))
                                                .rounded(px(3.))
                                                .bg(gpui_rgb(theme.tokens.colors.edge))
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
                                                .text_color(rgb(theme.tokens.colors.muted.hex()))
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
                button(theme, "settings")
                    .w_full()
                    .h(px(36.))
                    .justify_start()
                    .gap_2()
                    .child(glyph(theme, "settings"))
                    .child("Настройки")
                    .when(self.settings, |b| {
                        b.bg(rgb(theme.tokens.colors.selected.hex()))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings = !this.settings;
                        cx.notify();
                    })),
            )
    }

    fn directory(&self, cx: &Context<Self>) -> Div {
        let theme = self.theme;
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
            .bg(rgb(theme.tokens.colors.paper.hex()))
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
                    .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
                    .on_action(cx.listener(|this, _: &Copy, window, cx| {
                        this.clipboard(file_ops::Operation::Copy, window, cx)
                    }))
                    .on_action(cx.listener(|this, _: &Cut, window, cx| {
                        this.clipboard(file_ops::Operation::Move, window, cx)
                    }))
                    .on_action(cx.listener(|this, _: &Paste, window, cx| this.paste(window, cx)))
                    .on_action(
                        cx.listener(|this, _: &Recycle, window, cx| this.recycle(window, cx)),
                    )
                    .on_action(
                        cx.listener(|this, _: &Properties, window, cx| this.properties(window, cx)),
                    )
                    .on_action(cx.listener(|this, _: &CopyPath, _, cx| this.copy_paths(cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            this.selection.clear();
                            this.update_preview(cx);
                            this.context_menu = Some(event.position);
                            window.focus(&this.rows_focus, cx);
                            cx.notify();
                        }),
                    )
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
                            .text_color(rgb(theme.tokens.colors.muted.hex()))
                            .border_b_1()
                            .border_color(rgb(theme.tokens.colors.rule.hex()))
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
                                .child(div().flex_1().min_w_0().child(self.edit.clone()))
                                .child(button(theme, "commit").child("Готово").on_click(
                                    cx.listener(|this, _, window, cx| {
                                        let value = this.edit.read(cx).value();
                                        this.commit_editor(value.trim(), window, cx);
                                    }),
                                ))
                                .child(button(theme, "cancel").child("Отмена").on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.editor = None;
                                        window.focus(&this.rows_focus, cx);
                                        cx.notify();
                                    }),
                                )),
                        )
                    })
                    .when(self.visible.is_empty(), |list| {
                        list.child(
                            div()
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(theme.tokens.colors.muted.hex()))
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
                            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                                let delta = event.delta.pixel_delta(px(32.)).y;
                                if event.modifiers.control && delta != px(0.) {
                                    this.set_density(this.density.step(delta > px(0.)), cx);
                                    cx.stop_propagation();
                                }
                            }))
                            .flex_1()
                            .px_2(),
                        )
                    }),
            )
            .child(
                theme
                    .status_bar(
                        self.status
                            .clone()
                            .unwrap_or_else(|| format!("Элементов {}", self.visible.len())),
                        if self.selection.len() == 0 {
                            String::new()
                        } else {
                            format!("Выбрано {}", self.selection.len())
                        },
                    )
                    .when_some(self.flow_badge.as_ref(), |bar, badge| {
                        bar.child(
                            button(theme, "flow-queue")
                                .h(px(23.))
                                .px_2()
                                .flex_shrink_0()
                                .text_size(px(11.))
                                .gap_2()
                                .child("Flow")
                                .when_some(badge.percent, |b, percent| {
                                    b.child(
                                        div()
                                            .w(px(52.))
                                            .child(theme.progress(f32::from(percent) / 100.)),
                                    )
                                })
                                .when(!badge.text.is_empty(), |b| b.child(badge.text.clone()))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.use_flow {
                                        this.open_flow(cx);
                                    }
                                })),
                        )
                    })
                    .flex_shrink_0(),
            )
    }

    fn file_rows(
        &self,
        range: Range<usize>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let theme = self.theme;
        let focused = self.rows_focus.is_focused(window) && window.last_input_was_keyboard();
        range
            .map(|index| {
                let entry = &self.rows[self.visible[index]];
                let selected = self.selection.contains(&entry.name);
                let modified = entry
                    .modified
                    .map(DateTime::<Local>::from)
                    .map(display_date)
                    .unwrap_or_default();
                let (icon, tone, kind) = file_visual(entry);
                let name = entry.display_name().into_owned();
                let details = format!("{kind} · {} · {modified}", file_size(entry));
                theme
                    .list_row(Interaction {
                        selected,
                        keyboard_focus: focused
                            && self.selection.lead() == Some(entry.name.as_os_str()),
                        ..Interaction::default()
                    })
                    .id(("row", index))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .h(px(self.density.row_height()))
                    .border_2()
                    .border_color(
                        if focused && self.selection.lead() == Some(entry.name.as_os_str()) {
                            gpui_rgb(theme.tokens.colors.focus)
                        } else {
                            transparent_black().into()
                        },
                    )
                    .when(!selected, |row| {
                        row.hover(move |style| style.bg(gpui_rgb(theme.tokens.colors.hover)))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .w(px(f32::from(theme.tokens.metrics.indicator_width)))
                                    .h(px(f32::from(theme.tokens.metrics.indicator_height)))
                                    .rounded(px(1.5))
                                    .when(selected, |bar| {
                                        bar.bg(gpui_rgb(theme.tokens.colors.action))
                                    }),
                            )
                            .child(file_glyph(icon, tone, self.density.icon_size()))
                            .child(div().truncate().child(name.clone())),
                    )
                    .child(
                        date_column()
                            .text_size(px(12.))
                            .text_color(rgb(theme.tokens.colors.muted.hex()))
                            .child(modified),
                    )
                    .child(
                        type_column()
                            .text_size(px(12.))
                            .text_color(rgb(theme.tokens.colors.muted.hex()))
                            .child(kind),
                    )
                    .child(
                        size_column()
                            .text_size(px(12.))
                            .text_color(rgb(theme.tokens.colors.muted.hex()))
                            .child(file_size(entry)),
                    )
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        window.focus(&this.rows_focus, cx);
                        if this.visible.get(index).is_some() {
                            let mods = event.modifiers();
                            let mode = match (mods.control, mods.shift) {
                                (true, true) => SelectionMode::ExtendRange,
                                (true, false) => SelectionMode::Toggle,
                                (false, true) => SelectionMode::Range,
                                _ => SelectionMode::Replace,
                            };
                            this.select_mode(index, mode, cx);
                            if event.click_count() == 2 && !mods.control && !mods.shift {
                                this.open_selected(window, cx);
                            }
                        }
                    }))
                    .tooltip(move |_, cx| {
                        cx.new(|_| FileTooltip {
                            name: name.clone(),
                            details: details.clone(),
                        })
                        .into()
                    })
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            if let Some(entry) = this.visible.get(index).map(|&i| &this.rows[i]) {
                                if !this.selection.contains(&entry.name) {
                                    this.select(index, cx);
                                }
                                this.context_menu = Some(event.position);
                                window.focus(&this.rows_focus, cx);
                                cx.stop_propagation();
                                cx.notify();
                            }
                        }),
                    )
            })
            .collect()
    }

    fn inspector(&self, _: &Context<Self>) -> Stateful<Div> {
        let theme = self.theme;
        let panel = div()
            .id("inspector")
            .size_full()
            .bg(rgb(theme.tokens.colors.paper.hex()))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .overflow_y_scroll();
        let Some(entry) = self.selected_entry() else {
            return panel
                .items_center()
                .justify_center()
                .text_color(rgb(theme.tokens.colors.muted.hex()))
                .child(glyph(theme, "panel-right"))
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
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme.tokens.colors.muted.hex()))
                    .child(kind),
            )
            .when_some(entry.size, |panel, size| {
                panel.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(theme.tokens.colors.muted.hex()))
                        .child(format!("Размер  {}", format_size(size))),
                )
            })
            .when_some(
                entry.modified.map(DateTime::<Local>::from),
                |panel, date| {
                    panel.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(theme.tokens.colors.muted.hex()))
                            .child(format!("Изменён  {}", display_date(date))),
                    )
                },
            )
            .when_some(self.preview.clone(), |panel, preview| {
                panel.child(
                    div()
                        .rounded(px(7.))
                        .bg(rgb(theme.tokens.colors.canvas.hex()))
                        .p_3()
                        .text_size(px(12.))
                        .child(match preview {
                            preview::Preview::Text(text) => div().child(text),
                            preview::Preview::Image { image, dimensions } => div()
                                .child(
                                    img(image)
                                        .w_full()
                                        .h(px(208.))
                                        .object_fit(ObjectFit::Contain),
                                )
                                .child(format!("{} × {} px", dimensions.0, dimensions.1)),
                        }),
                )
            })
    }

    fn settings_view(&self, cx: &Context<Self>) -> Stateful<Div> {
        let theme = self.theme;
        let status = match &self.release {
            update::State::Idle => "Проверьте наличие новой версии".into(),
            update::State::Checking => "Проверяем GitHub Releases…".into(),
            update::State::Current => "Установлена актуальная версия".into(),
            update::State::Available(release) => format!("Доступна версия {}", release.version),
            update::State::Downloading => "Скачиваем и проверяем установщик…".into(),
            update::State::Error(message) => message.clone(),
        };
        div()
            .id("path-settings")
            .overflow_y_scroll()
            .size_full()
            .bg(rgb(theme.tokens.colors.paper.hex()))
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
                        button(theme, "material")
                            .bg(rgb(theme.tokens.colors.hover.hex()))
                            .child(if self.mica {
                                "Mica Alt"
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
                button(theme, "flow-setting")
                    .justify_start()
                    .child(if self.use_flow {
                        "Передача файлов · Flow, если доступен"
                    } else {
                        "Передача файлов · Windows"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.use_flow = !this.use_flow;
                        if !this.use_flow {
                            this.flow_badge = None;
                        }
                        let _ = this
                            .flow_events
                            .send(flow_link::Event::Enable(this.use_flow));
                        this.save_preferences();
                        cx.notify();
                    })),
            )
            .child(
                button(theme, "hidden")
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
                    .border_color(rgb(theme.tokens.colors.rule.hex()))
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("О приложении"),
            )
            .child(div().child(format!("Path {} · native.", env!("CARGO_PKG_VERSION"))))
            .child(
                button(theme, "source")
                    .justify_start()
                    .child(glyph(theme, "external-link"))
                    .child("Исходный код Path")
                    .on_click(|_, _, cx| cx.open_url(update::REPOSITORY)),
            )
            .child(
                div()
                    .text_color(rgb(theme.tokens.colors.muted.hex()))
                    .child(status),
            )
            .when(
                !matches!(
                    self.release,
                    update::State::Checking | update::State::Downloading
                ),
                |view| {
                    view.child(
                        button(theme, "update-check")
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
                        button(theme, "update-install")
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
    if entry.is_dir() {
        return ("folder", Rgb::from_hex(0xDC9A32), "Папка".into());
    }
    let ext = Path::new(&entry.name)
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let (icon, tone, label) = match ext.as_str() {
        "csv" | "tsv" | "xlsx" | "xls" | "ods" => ("table", Rgb::from_hex(0x438B65), "Таблица"),
        "md" | "txt" | "rtf" | "doc" | "docx" | "pdf" => {
            ("file-text", Rgb::from_hex(0x6A81A2), "Документ")
        }
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "ico" | "gif" => {
            ("image", Rgb::from_hex(0x4388AA), "Изображение")
        }
        "mp3" | "wav" | "flac" | "m4a" | "ogg" => ("music", Rgb::from_hex(0x85649A), "Аудио"),
        "mp4" | "mkv" | "avi" | "mov" | "webm" => ("video", Rgb::from_hex(0x7665A9), "Видео"),
        "zip" | "7z" | "rar" | "tar" | "gz" => ("archive", Rgb::from_hex(0xA37955), "Архив"),
        "" => ("file", Rgb::from_hex(0x6A81A2), "Файл"),
        _ => ("file", Rgb::from_hex(0x6A81A2), "Файл"),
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
