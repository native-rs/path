use super::*;
use crate::command_icons::CommandIcon;
use crate::shell_icons::IconKey;
use chrono::{DateTime, Days, Local};
use layout::{FileColumns, FileLayout, GridLayout, popup_origin};
use native_ui::{Button, Icon, Interaction, Rgb, gpui_kit::gpui_rgb};
use std::cell::{Cell, RefCell};
use std::ops::Range;

fn selection_mode(modifiers: Modifiers) -> SelectionMode {
    match (modifiers.control, modifiers.shift) {
        (true, true) => SelectionMode::ExtendRange,
        (true, false) => SelectionMode::Toggle,
        (false, true) => SelectionMode::Range,
        (false, false) => SelectionMode::Replace,
    }
}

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

struct DraggedFiles {
    folder: PathBuf,
    entries: RefCell<FileDragPaths>,
    handed_off: Cell<bool>,
}

fn file_selection_row(
    theme: NativeTheme,
    selected: bool,
    focused: bool,
    joins_above: bool,
    joins_below: bool,
) -> Div {
    theme
        .list_row(Interaction {
            selected,
            ..Interaction::default()
        })
        .relative()
        .when(joins_above, |row| row.rounded_t_none())
        .when(joins_below, |row| row.rounded_b_none())
        .when(focused, |row| {
            row.child(
                div()
                    .absolute()
                    .inset(px(2.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(gpui_rgb(theme.tokens.colors.muted)),
            )
        })
}

struct DragLabel {
    text: String,
    theme: NativeTheme,
    offset: Point<Pixels>,
}

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.theme
            .popup_surface()
            .ml(self.offset.x + px(12.))
            .mt(self.offset.y + px(12.))
            .py_1()
            .text_size(px(12.))
            .child(self.text.clone())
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

fn artwork(image: Option<Arc<RenderImage>>, glyph: &str, color: Rgb, size: f32) -> Div {
    div()
        .size(px(size))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .child(match image {
            Some(image) => img(image)
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            None => file_glyph(glyph, color, size).into_any_element(),
        })
}

fn folder_drop_cue(theme: NativeTheme, group: SharedString) -> Div {
    let fill = gpui_rgb(theme.tokens.colors.pressed).opacity(0.7);
    div()
        .absolute()
        .inset(px(-4.))
        .rounded(px(5.))
        .cursor_default()
        .group_drag_over::<DraggedFiles>(group.clone(), move |style| style.bg(fill))
        .group_drag_over::<ExternalPaths>(group, move |style| style.bg(fill))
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
    icon: CommandIcon,
    enabled: bool,
    cx: &Context<PathWindow>,
    activate: impl Fn(&mut PathWindow, &mut Window, &mut Context<PathWindow>) + 'static,
) -> Stateful<Div> {
    button(theme, id)
        .w(px(32.))
        .px_0()
        .child(icon.render(theme))
        .when(!enabled, |b| b.opacity(0.42).cursor_default())
        .when(enabled, |b| {
            b.on_click(cx.listener(move |this, _, window, cx| activate(this, window, cx)))
        })
}

impl Render for PathWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let viewport = f32::from(window.viewport_size().width);
        let sidebar = f32::from(self.sidebar_width);
        let split = self.panes.is_split() && !self.settings;
        let archive_open = self.panes.active().archive.is_some();
        let with_inspector = FileLayout::new(
            viewport,
            sidebar,
            (!self.settings && !split && !archive_open).then(|| f32::from(self.inspector_width)),
        );
        let compact_preview = !self.settings && !archive_open && with_inspector.inspector.is_none();
        let layout = if self.preview_on {
            with_inspector
        } else {
            FileLayout::new(viewport, sidebar, None)
        };
        let sidebar_width = px(layout.sidebar);
        let pane_width = if split {
            (layout.list_width - 1.) / 2.
        } else {
            layout.list_width
        };
        theme
            .window_surface()
            .id("path-window")
            .relative()
            .on_drag_move::<DraggedFiles>(cx.listener(Self::start_shell_drag))
            .when(!self.quick_look, |root| root.key_context("Path"))
            .when(!self.mica, |root| {
                root.bg(gpui_rgb(theme.tokens.colors.canvas))
            })
            .on_action(cx.listener(|this, _: &Back, window, cx| this.step(-1, window, cx)))
            .on_action(cx.listener(|this, _: &Forward, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &Up, window, cx| this.up(window, cx)))
            .on_action(cx.listener(|this, _: &Refresh, window, cx| this.reload(window, cx)))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| {
                this.add_tab(this.path().to_owned(), window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                this.close_tab(this.panes.active().active, window, cx)
            }))
            .on_action(cx.listener(|this, _: &EditPath, window, cx| this.edit_address(window, cx)))
            .on_action(cx.listener(|this, _: &Find, window, cx| {
                if this.panes.active().archive.is_none() {
                    this.query.update(cx, |input, cx| input.focus(window, cx));
                }
            }))
            .on_action(
                cx.listener(|this, _: &NewFolder, window, cx| this.begin_editor(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleSplit, window, cx| this.toggle_split(window, cx)),
            )
            .on_action(cx.listener(|this, _: &OtherPane, window, cx| {
                this.activate_pane(this.panes.active_side().other(), window, cx);
            }))
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                if this.quick_look {
                    this.close_quick_look(window, cx);
                    return;
                }
                if this.panes.active().archive.is_some() {
                    if this.dismiss_archive_password(window, cx) {
                        return;
                    }
                    if let Some(archive) = this.panes.active_mut().archive.as_mut()
                        && archive.selection.len() > 0
                    {
                        archive.selection.clear();
                        cx.notify();
                        return;
                    }
                    this.close_archive(this.panes.active_side(), window, cx);
                    return;
                }
                this.context_menu = None;
                this.compact_preview_open = false;
                this.editor = None;
                this.editing_address = false;
                window.focus(&this.rows_focus, cx);
                cx.notify();
            }))
            .child(self.titlebar(window, cx))
            .child(self.navigation(window, cx))
            .child(self.toolbar(compact_preview, viewport < 830., pane_width, cx))
            .child(
                div()
                    .relative()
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
                            .w(sidebar_width)
                            .h_full()
                            .flex_shrink_0()
                            .child(self.sidebar(cx)),
                    )
                    .child(resize_handle(theme, Pane::Sidebar, sidebar_width))
                    .child(div().flex_1().min_w_0().h_full().child(if self.settings {
                        self.settings_view(cx).into_any_element()
                    } else {
                        div()
                            .size_full()
                            .flex()
                            .min_w_0()
                            .child(
                                div()
                                    .id("left-working-pane")
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .child(self.directory(PaneSide::Left, pane_width, split, cx)),
                            )
                            .when(split, |body| {
                                body.child(
                                    div()
                                        .w(px(1.))
                                        .h_full()
                                        .flex_shrink_0()
                                        .bg(gpui_rgb(theme.tokens.colors.rule)),
                                )
                                .child(
                                    div()
                                        .id("right-working-pane")
                                        .flex_1()
                                        .min_w_0()
                                        .h_full()
                                        .child(self.directory(
                                            PaneSide::Right,
                                            pane_width,
                                            true,
                                            cx,
                                        )),
                                )
                            })
                            .into_any_element()
                    }))
                    .when_some(layout.inspector.map(px), |layout, inspector_width| {
                        layout
                            .child(resize_handle(theme, Pane::Inspector, inspector_width))
                            .child(
                                div()
                                    .w(inspector_width)
                                    .h_full()
                                    .flex_shrink_0()
                                    .child(self.inspector(window, cx)),
                            )
                    })
                    .when(compact_preview && self.compact_preview_open, |layout| {
                        layout
                            .child(
                                div()
                                    .id("dismiss-compact-preview")
                                    .absolute()
                                    .inset_0()
                                    .occlude()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.compact_preview_open = false;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("compact-preview")
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .right_0()
                                    .w(px(250.))
                                    .border_l_1()
                                    .border_color(gpui_rgb(theme.tokens.colors.rule))
                                    .child(self.inspector(window, cx)),
                            )
                    }),
            )
            .when_some(self.context_menu, |layout, position| {
                layout.child(self.file_menu(position, window, cx))
            })
            .when(self.quick_look, |layout| {
                layout.child(self.quick_look_overlay(window, cx))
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
        type Command = (
            &'static str,
            CommandIcon,
            fn(&mut PathWindow, &mut Window, &mut Context<PathWindow>),
        );
        let selection = self.panes.active().selection.len();
        let mut commands: Vec<Command> = Vec::new();
        if selection == 1 {
            commands.push(("Открыть", CommandIcon::Open, Self::open_selected));
        } else if selection == 0 {
            commands.push((
                "Создать папку",
                CommandIcon::NewFolder,
                |app, window, cx| {
                    app.begin_editor(false, window, cx);
                },
            ));
            commands.push(("Обновить", CommandIcon::Refresh, Self::reload));
        }
        if selection > 0 {
            commands.push((
                "Копировать",
                CommandIcon::Copy,
                |app, window, cx| {
                    app.clipboard(file_ops::Operation::Copy, window, cx);
                },
            ));
            commands.push(("Вырезать", CommandIcon::Cut, |app, window, cx| {
                app.clipboard(file_ops::Operation::Move, window, cx);
            }));
        }
        commands.push(("Вставить", CommandIcon::Paste, Self::paste));
        if selection == 1 {
            commands.push((
                "Переименовать",
                CommandIcon::Rename,
                |app, window, cx| {
                    app.begin_editor(true, window, cx);
                },
            ));
        }
        commands.push((
            "Копировать путь",
            CommandIcon::Link,
            |app, _, cx| app.copy_paths(cx),
        ));
        if selection > 0
            && self
                .panes
                .get(self.panes.active_side().other())
                .is_some_and(|peer| peer.path() != self.path())
        {
            commands.push((
                "Копировать в другую панель",
                CommandIcon::Copy,
                |app, window, cx| app.transfer_to_peer(file_ops::Operation::Copy, window, cx),
            ));
            commands.push((
                "Переместить в другую панель",
                CommandIcon::Cut,
                |app, window, cx| app.transfer_to_peer(file_ops::Operation::Move, window, cx),
            ));
        }
        if let Some(folder) = self.pin_target() {
            let label = if self.pins.contains(&folder) {
                "Открепить папку"
            } else {
                "Закрепить папку"
            };
            commands.push((label, CommandIcon::Pin, |app, _, cx| {
                if let Some(folder) = app.pin_target() {
                    app.toggle_pin(&folder, cx);
                }
            }));
        }
        if selection > 0 {
            commands.push(("В корзину", CommandIcon::Delete, Self::recycle));
        }
        if selection == 1 {
            commands.push(("Свойства", CommandIcon::Properties, Self::properties));
            if self.preview_path().is_some() {
                commands.push((
                    "Быстрый просмотр",
                    CommandIcon::Preview,
                    Self::toggle_quick_look,
                ));
            }
        }
        let width = if self.panes.is_split() { 278. } else { 242. };
        let height = f32::from(theme.tokens.metrics.button_height) * commands.len() as f32
            + f32::from(theme.tokens.metrics.gap_sm) * 2.
            + 2.;
        let (left, top) = popup_origin(
            (f32::from(position.x), f32::from(position.y)),
            (width, height),
            (f32::from(size.width), f32::from(size.height)),
        );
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
                    .top(px(top))
                    .left(px(left))
                    .w(px(width))
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(commands.into_iter().map(|(label, icon, invoke)| {
                        button(theme, label)
                            .justify_start()
                            .child(icon.render(theme))
                            .child(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.context_menu = None;
                                invoke(this, window, cx);
                                cx.notify();
                            }))
                    })),
            )
    }

    fn titlebar(&self, window: &Window, cx: &Context<Self>) -> Div {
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
                    .children(
                        self.panes
                            .active()
                            .tabs
                            .iter()
                            .enumerate()
                            .map(|(index, tab)| {
                                let active = index == self.panes.active().active;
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
                                                this.panes.active_mut().active = index;
                                                this.reload(window, cx);
                                            })),
                                    )
                                    .when(self.panes.active().tabs.len() > 1, |tab| {
                                        tab.child(
                                            button(theme, ("close-tab", index))
                                                .h(px(24.))
                                                .w(px(24.))
                                                .px_0()
                                                .child(CommandIcon::Close.render(theme))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.close_tab(index, window, cx)
                                                    },
                                                )),
                                        )
                                    })
                            }),
                    ),
            )
            .child(control(
                theme,
                "new-tab",
                CommandIcon::Add,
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
                    ("min", Icon::WindowMinimize, WindowControlArea::Min),
                    (
                        "max",
                        if window.is_maximized() {
                            Icon::WindowRestore
                        } else {
                            Icon::WindowMaximize
                        },
                        WindowControlArea::Max,
                    ),
                    ("close", Icon::WindowClose, WindowControlArea::Close),
                ]
                .map(|(id, icon, area)| {
                    button(theme, id)
                        .w(px(45.))
                        .flex_shrink_0()
                        .child(theme.icon(icon).text_size(px(12.)))
                        .window_control_area(area)
                }),
            )
    }

    fn navigation(&self, window: &Window, cx: &Context<Self>) -> Div {
        let theme = self.theme;
        let tab = &self.panes.active().tabs[self.panes.active().active];
        let compact = window.viewport_size().width < px(820.);
        let locations: Vec<_> = self
            .path()
            .ancestors()
            .take(if compact { 2 } else { 4 })
            .map(Path::to_owned)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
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
                .children(locations.into_iter().map(|path| {
                    let current = path == self.path();
                    let label = title(&path);
                    let id = SharedString::from(path.to_string_lossy().into_owned());
                    button(theme, id)
                        .min_w_0()
                        .h(px(27.))
                        .justify_start()
                        .when(current, |button| {
                            button
                                .font_weight(FontWeight::SEMIBOLD)
                                .flex_shrink_0()
                                .max_w(relative(0.55))
                        })
                        .child(div().truncate().child(label))
                        .when(!current, |button| {
                            button.child(CommandIcon::ChevronRight.render(theme))
                        })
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
                theme,
                "back",
                CommandIcon::Back,
                tab.can_step(-1),
                cx,
                |this, window, cx| this.step(-1, window, cx),
            ))
            .child(control(
                theme,
                "forward",
                CommandIcon::Forward,
                tab.can_step(1),
                cx,
                |this, window, cx| this.step(1, window, cx),
            ))
            .child(control(
                theme,
                "up",
                CommandIcon::Up,
                self.path().parent().is_some(),
                cx,
                PathWindow::up,
            ))
            .child(control(
                theme,
                "reload",
                CommandIcon::Refresh,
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
            .when(self.panes.active().archive.is_none(), |row| {
                row.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .pl_2()
                        .h(px(32.))
                        .w(px(if compact { 144. } else { 176. }))
                        .flex_shrink_0()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(theme.tokens.colors.rule.hex()))
                        .bg(rgb(theme.tokens.colors.paper.hex()))
                        .child(CommandIcon::Search.render(theme))
                        .child(div().min_w_0().flex_1().child(self.query.clone())),
                )
            })
    }

    fn toolbar(
        &self,
        compact_preview: bool,
        compact_commands: bool,
        pane_width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = self.theme;
        let folder_view = self.panes.active().archive.is_none();
        theme
            .toolbar()
            .flex_shrink_0()
            .when(folder_view, |bar| {
                bar.child(
                    button(theme, "create-folder")
                        .child(CommandIcon::NewFolder.render(theme))
                        .child("Новая папка")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.begin_editor(false, window, cx)),
                        ),
                )
            })
            .when(
                folder_view && !compact_commands && self.selected_entry().is_some(),
                |bar| {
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
                },
            )
            .child(div().flex_1())
            .when(!self.settings && folder_view, |bar| {
                let grid = self.panes.active().view == FileView::Grid;
                let (icon, label) = if grid {
                    (CommandIcon::Details, "Список")
                } else {
                    (CommandIcon::Grid, "Сетка")
                };
                bar.child(
                    button(theme, "file-view")
                        .child(icon.render(theme))
                        .child(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.toggle_file_view(pane_width, window, cx)
                        })),
                )
            })
            .child(
                button(theme, "split-panes")
                    .child(CommandIcon::Split.render(theme))
                    .child("Две панели")
                    .when(self.panes.is_split(), |button| {
                        button.bg(gpui_rgb(theme.tokens.colors.selected))
                    })
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_split(window, cx))),
            )
            .when(!self.settings && folder_view, |bar| {
                bar.child(
                    button(theme, "preview")
                        .child(CommandIcon::Preview.render(theme))
                        .child("Просмотр")
                        .when(
                            if compact_preview {
                                self.compact_preview_open
                            } else {
                                self.preview_on
                            },
                            |b| b.bg(rgb(theme.tokens.colors.selected.hex())),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if compact_preview {
                                this.compact_preview_open = !this.compact_preview_open;
                            } else {
                                this.preview_on = !this.preview_on;
                                this.save_preferences();
                            }
                            this.update_preview(cx);
                            cx.notify();
                        })),
                )
            })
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
        let link = |id: SharedString, label: String, icon, tone, path: PathBuf, pinned: bool| {
            let selected =
                path == self.path() && !self.settings && (pinned || !self.pins.contains(&path));
            let pin_path = path.clone();
            let image = self
                .shell_icons
                .image(IconKey::location(path.clone()), &path);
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
                .child(artwork(image, icon, tone, 18.))
                .child(div().min_w_0().flex_1().truncate().child(label))
                .when(pinned, |item| {
                    item.child(
                        button(theme, "unpin")
                            .h(px(26.))
                            .w(px(26.))
                            .px_0()
                            .child(CommandIcon::Close.render(theme))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle_pin(&pin_path, cx);
                            })),
                    )
                })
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
                        path.map(|path| link(name.into(), name.into(), icon, tone, path, false))
                    }))
                    .when(self.pins.paths().next().is_some(), |list| {
                        list.child(
                            div()
                                .px_2()
                                .pt_3()
                                .pb_1p5()
                                .text_size(px(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(gpui_rgb(theme.tokens.colors.muted))
                                .child("Закреплённые"),
                        )
                        .children(self.pins.paths().map(|path| {
                            link(
                                SharedString::from(path.to_string_lossy().into_owned()),
                                title(path),
                                "folder",
                                Rgb::from_hex(0xDC9A32),
                                path.to_owned(),
                                true,
                            )
                        }))
                    })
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
                        let image = (drive.kind == DriveKind::Fixed)
                            .then(|| {
                                self.shell_icons
                                    .image(IconKey::location(root.clone()), &root)
                            })
                            .flatten();
                        button(theme, id)
                            .w_full()
                            .h(px(if space.is_some() { 61. } else { 36. }))
                            .items_start()
                            .justify_start()
                            .gap_2p5()
                            .py_2()
                            .child(artwork(image, "hard-drive", Rgb::from_hex(0x5B6980), 18.))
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
                                            Rgb::from_hex(0x777777)
                                        };
                                        body.child(
                                            div()
                                                .w_full()
                                                .h(px(4.))
                                                .rounded(px(3.))
                                                .bg(rgb(Rgb::from_hex(0xD9D9D9).hex()))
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
                    .child(CommandIcon::Settings.render(theme))
                    .child("Настройки")
                    .when(self.settings, |b| {
                        b.bg(rgb(theme.tokens.colors.selected.hex()))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings = !this.settings;
                        if this.settings {
                            this.folder_handler(None, cx);
                        }
                        cx.notify();
                    })),
            )
    }

    fn directory(&self, side: PaneSide, width: f32, split: bool, cx: &Context<Self>) -> Div {
        let pane = self.panes.get(side).expect("only open panes are rendered");
        if let Some(archive) = &pane.archive {
            return self.archive_view(side, pane, archive, cx);
        }
        let active = side == self.panes.active_side();
        let columns = FileColumns::for_width(width);
        let grid = pane.view.grid(width, self.density.tile_width());
        let keys_per_row = grid.map_or(1, |grid| grid.columns);

        let theme = self.theme;
        let drop_destination = pane.path().to_owned();
        let status = pane.status.as_ref().or(pane.listing_error.as_ref());
        let status_text = status
            .cloned()
            .unwrap_or_else(|| format!("Элементов {}", pane.visible.len()));
        let message = if pane.loading {
            "Открываем папку…"
        } else if pane.listing_error.is_some() {
            "Проверьте путь или права доступа"
        } else if pane.query.is_empty() {
            "Папка пуста"
        } else {
            "Совпадений нет"
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme.tokens.colors.paper.hex()))
            .when(split, |surface| {
                let name = title(pane.path());
                let parent = pane.path().parent().map(title);
                let full_path = pane.path().to_string_lossy().into_owned();
                surface.child(
                    div()
                        .id(("pane-path", side as usize))
                        .h(px(38.))
                        .px_3()
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(gpui_rgb(theme.tokens.colors.rule))
                        .when(active, |header| {
                            header
                                .bg(gpui_rgb(theme.tokens.colors.canvas))
                                .font_weight(FontWeight::SEMIBOLD)
                        })
                        .child(
                            div()
                                .min_w_0()
                                .max_w(relative(0.7))
                                .truncate()
                                .child(name.clone()),
                        )
                        .when_some(parent, |header, parent| {
                            header.child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(gpui_rgb(theme.tokens.colors.muted))
                                    .child(parent),
                            )
                        })
                        .tooltip(move |_, cx| {
                            cx.new(|_| FileTooltip {
                                name: name.clone(),
                                details: full_path.clone(),
                            })
                            .into()
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.activate_pane(side, window, cx)
                        })),
                )
            })
            .child(
                div()
                    .id(("file-list", side as usize))
                    .key_context(if grid.is_some() {
                        "PathRows PathGrid"
                    } else {
                        "PathRows"
                    })
                    .when(active, |list| list.track_focus(&self.rows_focus))
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .on_action(
                        cx.listener(|this, _: &Open, window, cx| this.open_selected(window, cx)),
                    )
                    .on_action(cx.listener(|this, _: &QuickLook, window, cx| {
                        this.toggle_quick_look(window, cx);
                    }))
                    .on_action(cx.listener(move |this, _: &Previous, _, cx| {
                        this.move_selection(-(keys_per_row as isize), keys_per_row, cx);
                    }))
                    .on_action(cx.listener(move |this, _: &Next, _, cx| {
                        this.move_selection(keys_per_row as isize, keys_per_row, cx);
                    }))
                    .on_action(cx.listener(move |this, _: &GridLeft, _, cx| {
                        this.move_selection(-1, keys_per_row, cx);
                    }))
                    .on_action(cx.listener(move |this, _: &GridRight, _, cx| {
                        this.move_selection(1, keys_per_row, cx);
                    }))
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
                    .on_action(cx.listener(|this, _: &CopyToPane, window, cx| {
                        this.transfer_to_peer(file_ops::Operation::Copy, window, cx)
                    }))
                    .on_action(cx.listener(|this, _: &MoveToPane, window, cx| {
                        this.transfer_to_peer(file_ops::Operation::Move, window, cx)
                    }))
                    .on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.activate_pane(side, window, cx)
                        }),
                    )
                    .when(!self.busy, |list| {
                        self.file_drop_target(list, side, drop_destination, cx)
                    })
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            this.activate_pane(side, window, cx);
                            this.panes.active_mut().selection.clear();
                            this.update_preview(cx);
                            this.context_menu = Some(event.position);
                            window.focus(&this.rows_focus, cx);
                            cx.notify();
                        }),
                    )
                    .when(grid.is_none(), |list| {
                        list.child(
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
                                .child(self.column(
                                    side,
                                    pane.sort,
                                    div().flex_1().min_w_0(),
                                    "Имя",
                                    SortColumn::Name,
                                    cx,
                                ))
                                .when(columns.modified, |row| {
                                    row.child(self.column(
                                        side,
                                        pane.sort,
                                        date_column(),
                                        "Дата изменения",
                                        SortColumn::Modified,
                                        cx,
                                    ))
                                })
                                .when(columns.kind, |row| {
                                    row.child(self.column(
                                        side,
                                        pane.sort,
                                        type_column(),
                                        "Тип",
                                        SortColumn::Kind,
                                        cx,
                                    ))
                                })
                                .when(columns.size, |row| {
                                    row.child(self.column(
                                        side,
                                        pane.sort,
                                        size_column(),
                                        "Размер",
                                        SortColumn::Size,
                                        cx,
                                    ))
                                }),
                        )
                    })
                    .when(active && self.editor.is_some(), |list| {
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
                    .when(pane.visible.is_empty(), |list| {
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
                    .when(!pane.visible.is_empty(), |list| {
                        list.child(
                            uniform_list(
                                ("rows", side as usize),
                                grid.map_or(pane.visible.len(), |grid| {
                                    grid.rows(pane.visible.len())
                                }),
                                cx.processor(move |this, range, window, cx| {
                                    this.display_rows(side, range, columns, grid, window, cx)
                                }),
                            )
                            .track_scroll(&pane.scroll)
                            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                                let delta = event.delta.pixel_delta(px(32.)).y;
                                if event.modifiers.control && delta != px(0.) {
                                    this.set_density(this.density.step(delta > px(0.)), width, cx);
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
                        status_text.clone(),
                        if pane.selection.len() == 0 {
                            String::new()
                        } else {
                            format!("Выбрано {}", pane.selection.len())
                        },
                    )
                    .id(("file-status", side as usize))
                    .accessibility_id(format!("path-status-{}", side as usize))
                    .role(Role::Status)
                    .aria_label(status_text)
                    .min_w_0()
                    .flex_shrink_0(),
            )
    }

    fn archive_view(
        &self,
        side: PaneSide,
        pane: &FilePane,
        archive: &ArchiveView,
        cx: &Context<Self>,
    ) -> Div {
        let theme = self.theme;
        let title = title(&archive.path);
        let caption = if archive.folder.is_empty() {
            title
        } else {
            format!("{title} / {}", archive.folder)
        };
        let items = archive.children();
        let selected = archive.selection.len();
        let only_selected = selected > 0;
        let asking_password = archive.prompt.is_some();
        let active = side == self.panes.active_side();
        let message = archive
            .error
            .as_deref()
            .or(pane.status.as_deref())
            .unwrap_or_else(|| {
                if asking_password {
                    ""
                } else if archive.extraction.is_some() {
                    "Распаковываем архив…"
                } else if archive.index.is_none() {
                    "Читаем архив…"
                } else if items.is_empty() {
                    "В этой папке архива нет файлов"
                } else {
                    ""
                }
            });
        div()
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(gpui_rgb(theme.tokens.colors.paper))
            .child(
                div()
                    .id(("archive", side as usize))
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .when(active, |body| {
                        body.track_focus(&self.rows_focus)
                            .key_context("PathArchive")
                    })
                    .on_action(cx.listener(|this, _: &Previous, _, cx| {
                        if let Some(archive) = this.panes.active_mut().archive.as_mut() {
                            archive.move_selection(-1);
                            cx.notify();
                        }
                    }))
                    .on_action(cx.listener(|this, _: &Next, _, cx| {
                        if let Some(archive) = this.panes.active_mut().archive.as_mut() {
                            archive.move_selection(1);
                            cx.notify();
                        }
                    }))
                    .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                        if let Some(archive) = this.panes.active_mut().archive.as_mut() {
                            archive.select_all();
                            cx.notify();
                        }
                    }))
                    .on_action(cx.listener(|this, _: &Open, _, cx| {
                        if let Some(archive) = this.panes.active_mut().archive.as_mut() {
                            archive.open_selected_folder();
                            cx.notify();
                        }
                    }))
                    .on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.activate_pane(side, window, cx)
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .h(px(42.))
                            .px_2()
                            .gap_1()
                            .flex_shrink_0()
                            .border_b_1()
                            .border_color(gpui_rgb(theme.tokens.colors.rule))
                            .child(control(
                                theme,
                                "archive-back",
                                CommandIcon::Back,
                                true,
                                cx,
                                move |this, window, cx| {
                                    this.activate_pane(side, window, cx);
                                    this.archive_up(window, cx);
                                },
                            ))
                            .child(div().min_w_0().flex_1().truncate().child(caption))
                            .when(archive.extraction.is_some(), |header| {
                                header.child(
                                    button(theme, "archive-cancel").child("Отменить").on_click(
                                        cx.listener(move |this, _, _, _| {
                                            if let Some(cancel) = this
                                                .panes
                                                .get(side)
                                                .and_then(|pane| pane.archive.as_ref())
                                                .and_then(|archive| archive.extraction.as_ref())
                                            {
                                                cancel.store(true, Ordering::Relaxed);
                                            }
                                        }),
                                    ),
                                )
                            })
                            .when(
                                !asking_password
                                    && archive.extraction.is_none()
                                    && archive.index.is_some(),
                                |header| {
                                    header.child(
                                        button(theme, "archive-unpack")
                                            .child(if only_selected {
                                                "Распаковать выбранное"
                                            } else {
                                                "Распаковать всё"
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.activate_pane(side, window, cx);
                                                this.unpack_archive(
                                                    side,
                                                    only_selected,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                },
                            ),
                    )
                    .when_some(archive.prompt.as_ref(), |body, prompt| {
                        body.child(self.archive_password_form(prompt, active, side, cx))
                    })
                    .when(!asking_password && items.is_empty(), |body| {
                        body.child(div().flex_1())
                    })
                    .when(!asking_password && !items.is_empty(), |body| {
                        body.child(
                            uniform_list(
                                (
                                    ElementId::from("archive-rows"),
                                    SharedString::from(archive.folder.clone()),
                                ),
                                items.len(),
                                cx.processor(move |this, range: Range<usize>, window, cx| {
                                    this.archive_rows(side, range, window, cx)
                                }),
                            )
                            .track_scroll(&archive.scroll)
                            .flex_1()
                            .px_2(),
                        )
                    })
                    .child(theme.status_bar(
                        message.to_owned(),
                        if only_selected {
                            format!("Элементов {} · Выбрано {selected}", items.len())
                        } else {
                            format!("Элементов {}", items.len())
                        },
                    )),
            )
    }

    fn archive_password_form(
        &self,
        prompt: &PasswordPrompt,
        active: bool,
        side: PaneSide,
        cx: &Context<Self>,
    ) -> Div {
        let theme = self.theme;
        div()
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .px_3()
            .child(
                div()
                    .w_full()
                    .max_w(px(344.))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(prompt.message()),
                    )
                    .when(active, |form| {
                        form.child(
                            div()
                                .h(px(36.))
                                .rounded(px(7.))
                                .border_1()
                                .border_color(gpui_rgb(theme.tokens.colors.focus))
                                .bg(gpui_rgb(theme.tokens.colors.canvas))
                                .child(self.archive_password.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_1()
                                .child(
                                    button(theme, "archive-password-cancel")
                                        .child("Отмена")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.dismiss_archive_password(window, cx);
                                        })),
                                )
                                .child(
                                    button(theme, "archive-password-submit")
                                        .bg(gpui_rgb(theme.tokens.colors.selected))
                                        .child("Продолжить")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.submit_archive_password(window, cx);
                                        })),
                                ),
                        )
                    })
                    .when(!active, |form| {
                        form.child(
                            button(theme, "activate-archive-password")
                                .child("Ввести пароль")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.activate_pane(side, window, cx);
                                })),
                        )
                    }),
            )
    }

    fn archive_rows(
        &self,
        side: PaneSide,
        range: Range<usize>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let theme = self.theme;
        let Some(archive) = self.panes.get(side).and_then(|pane| pane.archive.as_ref()) else {
            return Vec::new();
        };
        let items = archive.children();
        let keyboard = side == self.panes.active_side()
            && self.rows_focus.is_focused(window)
            && window.last_input_was_keyboard();
        (range.start..range.end.min(items.len()))
            .map(|i| {
                let item = &items[i];
                let path = item.path.clone();
                let directory = item.directory;
                let name = std::ffi::OsStr::new(&path);
                let selected = archive.selection.contains(name);
                let selected_at = |index: usize| {
                    items.get(index).is_some_and(|item| {
                        archive.selection.contains(std::ffi::OsStr::new(&item.path))
                    })
                };
                let row = file_selection_row(
                    theme,
                    selected,
                    keyboard && archive.selection.lead() == Some(name),
                    selected && i.checked_sub(1).is_some_and(selected_at),
                    selected && selected_at(i + 1),
                );
                row.id(("archive-row", i))
                    .w_full()
                    .h(px(self.density.row_height()))
                    .px_2()
                    .gap_2()
                    .flex()
                    .items_center()
                    .when(!selected && !cx.has_active_drag(), |row| {
                        row.hover(move |style| {
                            style.bg(gpui_rgb(theme.tokens.colors.hover).opacity(0.45))
                        })
                    })
                    .child(if directory {
                        file_glyph("folder", Rgb::from_hex(0xDC9A32), self.density.icon_size())
                    } else {
                        file_glyph("file", theme.tokens.colors.muted, self.density.icon_size())
                    })
                    .child(div().flex_1().min_w_0().truncate().child(item.name.clone()))
                    .when(!directory, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(12.))
                                .child(format_size(item.size)),
                        )
                    })
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.activate_pane(side, window, cx);
                        window.focus(&this.rows_focus, cx);
                        if let Some(view) = this.panes.active_mut().archive.as_mut()
                            && view.children().get(i).is_some_and(|item| item.path == path)
                        {
                            let mods = event.modifiers();
                            if directory && event.click_count() == 2 && !mods.shift && !mods.control
                            {
                                view.go(path.clone());
                            } else {
                                view.choose(i, selection_mode(mods));
                            }
                            cx.notify();
                        }
                    }))
            })
            .collect()
    }

    fn column(
        &self,
        side: PaneSide,
        sort: Sort,
        cell: Div,
        label: &'static str,
        column: SortColumn,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        cell.id(label)
            .cursor_pointer()
            .child(if sort.column == column {
                format!("{label} {}", if sort.descending { "↓" } else { "↑" })
            } else {
                label.into()
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.activate_pane(side, window, cx);
                this.sort_by_column(column, cx);
                cx.stop_propagation();
            }))
    }

    fn display_rows(
        &self,
        side: PaneSide,
        range: Range<usize>,
        columns: FileColumns,
        grid: Option<GridLayout>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(grid) = grid else {
            return self
                .file_rows(side, range, columns, None, window, cx)
                .into_iter()
                .map(IntoElement::into_any_element)
                .collect();
        };
        let Some(pane) = self.panes.get(side) else {
            return Vec::new();
        };
        range
            .map(|row| {
                div()
                    .flex()
                    .gap(px(GridLayout::GAP))
                    .children(self.file_rows(
                        side,
                        grid.entries(row, pane.visible.len()),
                        columns,
                        Some(grid),
                        window,
                        cx,
                    ))
                    .into_any_element()
            })
            .collect()
    }

    fn start_shell_drag(
        &mut self,
        event: &DragMoveEvent<DraggedFiles>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.event.pressed_button != Some(MouseButton::Left)
            || Bounds::new(Point::default(), window.viewport_size()).contains(&event.event.position)
        {
            return;
        }
        let owner = file_ops::window_id(window);
        let drag = event.drag(cx);
        if owner == 0 || drag.handed_off.replace(true) {
            return;
        }
        let paths: Vec<_> = drag
            .entries
            .borrow()
            .entries()
            .iter()
            .map(|(path, _)| path.clone())
            .collect();
        let origin = drag.folder.clone();
        cx.defer_in(window, move |_, window, cx| {
            cx.stop_active_drag(window);
            let (send, receive) = async_channel::bounded(1);
            std::thread::spawn(move || {
                let _ = send.send_blocking(crate::drag_out::run(owner, &paths));
            });
            cx.spawn_in(window, async move |entity, cx| {
                if let Ok(result) = receive.recv().await {
                    let _ = entity.update_in(cx, |this, _, cx| match result {
                        Ok(true) => this.refresh_folder(&origin, cx),
                        Ok(false) => {}
                        Err(error) => {
                            this.panes.active_mut().status =
                                Some(format!("Не удалось перетащить файлы ({error})"));
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
        });
    }

    fn file_drop_target(
        &self,
        element: Stateful<Div>,
        side: PaneSide,
        destination: PathBuf,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let internal_target = destination.clone();
        element
            .on_drop(cx.listener(move |this, drag: &DraggedFiles, window, cx| {
                let files = drag
                    .entries
                    .borrow()
                    .entries()
                    .iter()
                    .map(|(path, _)| path.clone())
                    .collect();
                let mods = window.modifiers();
                let operation = if mods.shift && !mods.control {
                    file_ops::Operation::Move
                } else {
                    file_ops::Operation::Copy
                };
                this.drop_files(side, operation, files, internal_target.clone(), window, cx);
            }))
            .on_drop(cx.listener(move |this, drag: &ExternalPaths, window, cx| {
                this.drop_files(
                    side,
                    file_ops::Operation::Copy,
                    drag.paths().to_vec(),
                    destination.clone(),
                    window,
                    cx,
                );
            }))
    }

    fn file_rows(
        &self,
        side: PaneSide,
        range: Range<usize>,
        columns: FileColumns,
        grid: Option<GridLayout>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let theme = self.theme;
        let Some(pane) = self.panes.get(side) else {
            return Vec::new();
        };
        let focused = side == self.panes.active_side()
            && self.rows_focus.is_focused(window)
            && window.last_input_was_keyboard();
        let entity = cx.weak_entity();
        (range.start..range.end.min(pane.visible.len()))
            .map(|index| {
                let entry = &pane.rows[pane.visible[index]];
                let selected = pane.selection.contains(&entry.name);
                let selected_at = |index| {
                    pane.entry(index)
                        .is_some_and(|entry| pane.selection.contains(&entry.name))
                };
                let join_selection = selected && grid.is_none();
                let modified = entry
                    .modified
                    .map(DateTime::<Local>::from)
                    .map(display_date)
                    .unwrap_or_default();
                let (icon, tone, kind) = file_visual(entry);
                let path = pane.path().join(&entry.name);
                let local = !entry.is_cloud_placeholder();
                let is_directory = entry.is_dir();
                let drop_group = (is_directory && !self.busy && cx.has_active_drag())
                    .then(|| SharedString::from(format!("folder-drop-{}-{index}", side as usize)));
                let grid_pixels =
                    grid.map(|grid| (grid.artwork_size() * window.scale_factor()).ceil() as u32);
                let thumbnail = grid_pixels
                    .filter(|_| local && !entry.may_have_custom_folder_icon())
                    .and_then(|pixels| {
                        self.shell_icons.thumbnail(
                            &path,
                            entry.modified,
                            entry.size,
                            pixels,
                            is_directory,
                        )
                    });
                let grid_icon = grid_pixels
                    .filter(|_| local && thumbnail.is_none())
                    .and_then(|pixels| self.shell_icons.grid_icon(&path, entry, pixels));
                let image = if local && thumbnail.is_none() && grid_icon.is_none() {
                    let size = if grid.is_some() {
                        48.
                    } else {
                        self.density.icon_size()
                    };
                    let pixels = (size * window.scale_factor()).ceil() as u32;
                    self.shell_icons
                        .image(IconKey::file(&path, entry, pixels), &path)
                } else {
                    None
                };
                let name = entry.display_name().into_owned();
                let click_name = entry.name.clone();
                let menu_name = entry.name.clone();
                let drag_name = entry.name.clone();
                let drag_label = name.clone();
                let drag_path = path.clone();
                let drag_entity = entity.clone();
                let details = format!("{kind} · {} · {modified}", file_size(entry));
                let row = file_selection_row(
                    theme,
                    selected,
                    focused && pane.selection.lead() == Some(entry.name.as_os_str()),
                    join_selection && index.checked_sub(1).is_some_and(selected_at),
                    join_selection && selected_at(index + 1),
                );
                row.id(("row", index))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .h(px(self.density.row_height()))
                    .when(!selected && !cx.has_active_drag(), |row| {
                        row.hover(move |style| {
                            style.bg(gpui_rgb(theme.tokens.colors.hover).opacity(0.45))
                        })
                    })
                    .when(is_directory && !self.busy, |row| {
                        self.file_drop_target(row, side, path.clone(), cx)
                    })
                    .when_some(drop_group.clone(), |row, group| row.group(group))
                    .when_some(grid, |tile, grid| {
                        let size = grid.artwork_size();
                        tile.w(px(grid.tile_width))
                            .h(px(grid.row_height()))
                            .flex_shrink_0()
                            .flex_col()
                            .justify_start()
                            .pt(px(12.))
                            .gap(px(6.))
                            .px_1()
                            .child(
                                div()
                                    .relative()
                                    .size(px(size))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when_some(drop_group.clone(), |icon, group| {
                                        icon.child(folder_drop_cue(theme, group))
                                    })
                                    .child(if let Some(thumbnail) = thumbnail {
                                        let dimensions = thumbnail.size(0);
                                        let longest =
                                            dimensions.width.0.max(dimensions.height.0).max(1)
                                                as f32;
                                        img(thumbnail)
                                            .w(px(size * dimensions.width.0 as f32 / longest))
                                            .h(px(size * dimensions.height.0 as f32 / longest))
                                            .when(!is_directory, |picture| picture.rounded(px(4.)))
                                            .object_fit(ObjectFit::Contain)
                                            .into_any_element()
                                    } else if let Some(icon_image) = grid_icon {
                                        artwork(Some(icon_image), icon, tone, size)
                                            .into_any_element()
                                    } else {
                                        artwork(image.clone(), icon, tone, size.min(50.))
                                            .into_any_element()
                                    }),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .h(px(30.))
                                    .flex_shrink_0()
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .text_center()
                                    .text_size(px(12.))
                                    .line_height(px(15.))
                                    .child(name.clone()),
                            )
                    })
                    .when(grid.is_none(), |row| {
                        row.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .relative()
                                        .flex_shrink_0()
                                        .when_some(drop_group, |icon, group| {
                                            icon.child(folder_drop_cue(theme, group))
                                        })
                                        .child(artwork(
                                            image,
                                            icon,
                                            tone,
                                            self.density.icon_size(),
                                        )),
                                )
                                .child(div().truncate().child(name.clone())),
                        )
                    })
                    .when(grid.is_none() && columns.modified, |row| {
                        row.child(
                            date_column()
                                .text_size(px(12.))
                                .text_color(rgb(theme.tokens.colors.muted.hex()))
                                .child(modified),
                        )
                    })
                    .when(grid.is_none() && columns.kind, |row| {
                        row.child(
                            type_column()
                                .text_size(px(12.))
                                .text_color(rgb(theme.tokens.colors.muted.hex()))
                                .child(kind),
                        )
                    })
                    .when(grid.is_none() && columns.size, |row| {
                        row.child(
                            size_column()
                                .text_size(px(12.))
                                .text_color(rgb(theme.tokens.colors.muted.hex()))
                                .child(file_size(entry)),
                        )
                    })
                    .on_drag(
                        DraggedFiles {
                            folder: pane.path().to_owned(),
                            entries: RefCell::default(),
                            handed_off: Cell::new(false),
                        },
                        move |drag, offset, _, cx| {
                            let selection = drag_entity.upgrade().and_then(|entity| {
                                let pane = entity.read(cx).panes.get(side)?;
                                (pane.path() == drag.folder && pane.selection.contains(&drag_name))
                                    .then(|| {
                                        FileDragPaths::new(pane.selected_items().map(|entry| {
                                            (pane.path().join(&entry.name), entry.is_dir())
                                        }))
                                    })
                            });
                            let entries = selection.unwrap_or_else(|| {
                                FileDragPaths::new([(drag_path.clone(), is_directory)])
                            });
                            let count = entries.entries().len();
                            drag.entries.replace(entries);
                            cx.new(|_| DragLabel {
                                text: if count > 1 {
                                    format!("Элементов {count}")
                                } else {
                                    drag_label.clone()
                                },
                                theme,
                                offset,
                            })
                        },
                    )
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.activate_pane(side, window, cx);
                        window.focus(&this.rows_focus, cx);
                        if this
                            .panes
                            .active()
                            .entry(index)
                            .is_some_and(|entry| entry.name == click_name)
                        {
                            let mods = event.modifiers();
                            this.select_mode(index, selection_mode(mods), cx);
                            if event.click_count() == 2 && !mods.control && !mods.shift {
                                this.open_selected(window, cx);
                            }
                        }
                    }))
                    .when(!cx.has_active_drag(), |row| {
                        row.tooltip(move |_, cx| {
                            cx.new(|_| FileTooltip {
                                name: name.clone(),
                                details: details.clone(),
                            })
                            .into()
                        })
                    })
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            this.activate_pane(side, window, cx);
                            if this
                                .panes
                                .active()
                                .entry(index)
                                .is_some_and(|entry| entry.name == menu_name)
                            {
                                if !this.panes.active().selection.contains(&menu_name) {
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

    fn quick_look_overlay(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let theme = self.theme;
        let viewport = window.viewport_size();
        let name = self
            .selected_entry()
            .map(|entry| entry.display_name().into_owned())
            .unwrap_or_default();
        let hint = match &self.preview {
            PreviewState::Ready(preview::Preview::Image { dimensions, .. }) => {
                format!("{} × {} px", dimensions.0, dimensions.1)
            }
            _ => "Esc · Закрыть".to_string(),
        };
        let body = div()
            .id("quick-look-content")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .rounded(px(7.))
            .bg(gpui_rgb(theme.tokens.colors.paper));
        let body = match &self.preview {
            PreviewState::Ready(preview::Preview::Text(text)) => body
                .p_4()
                .overflow_y_scroll()
                .line_height(px(20.))
                .child(text.clone()),
            PreviewState::Ready(preview::Preview::Image { image, .. }) => body.child(
                img(image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            ),
            state => body.items_center().justify_center().child(
                div().text_color(gpui_rgb(theme.tokens.colors.muted)).child(
                    if matches!(state, PreviewState::Loading) {
                        "Загружаем предпросмотр…"
                    } else {
                        "Предпросмотр недоступен"
                    },
                ),
            ),
        };
        div()
            .id("quick-look-overlay")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .key_context("PathQuickLook")
            .track_focus(&self.quick_look_focus)
            .on_action(cx.listener(|this, _: &QuickLook, window, cx| {
                this.close_quick_look(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Open, window, cx| {
                this.close_quick_look(window, cx);
                this.open_selected(window, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close_quick_look(window, cx)),
            )
            .child(
                theme
                    .popup_surface()
                    .w((viewport.width - px(64.)).min(px(850.)))
                    .h((viewport.height - px(96.)).min(px(620.)))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .pl_2()
                            .child(div().min_w_0().flex_1().truncate().child(name))
                            .child(control(
                                theme,
                                "Закрыть быстрый просмотр",
                                CommandIcon::Close,
                                true,
                                cx,
                                Self::close_quick_look,
                            )),
                    )
                    .child(body)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pl_2()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(gpui_rgb(theme.tokens.colors.muted))
                                    .child(hint),
                            )
                            .child(
                                button(theme, "quick-look-open")
                                    .child(CommandIcon::Open.render(theme))
                                    .child("Открыть файл")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.close_quick_look(window, cx);
                                        this.open_selected(window, cx);
                                    })),
                            ),
                    ),
            )
    }

    fn inspector(&self, window: &Window, _: &Context<Self>) -> Stateful<Div> {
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
                .child(CommandIcon::Preview.render(theme))
                .child("Выберите файл или папку");
        };
        let (icon, tone, kind) = file_visual(entry);
        let path = self.path().join(&entry.name);
        let pixels = (20. * window.scale_factor()).ceil() as u32;
        let image = (!entry.is_cloud_placeholder())
            .then(|| {
                self.shell_icons
                    .image(IconKey::file(&path, entry, pixels), &path)
            })
            .flatten();
        panel
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(artwork(image, icon, tone, 20.))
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
            .when_some(
                if let PreviewState::Ready(preview) = &self.preview {
                    Some(preview.clone())
                } else {
                    None
                },
                |panel, preview| {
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
                },
            )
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
            .size_full()
            .overflow_y_scroll()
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
                button(theme, "hidden")
                    .justify_start()
                    .child(if self.show_hidden {
                        "Скрытые файлы видны"
                    } else {
                        "Показать скрытые файлы"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_hidden = !this.show_hidden;
                        this.save_preferences();
                        this.refilter(PaneSide::Left, cx);
                        this.refilter(PaneSide::Right, cx);
                    })),
            )
            .when(self.installed, |view| {
                let active = matches!(self.folder_handler, Some(Ok(true)));
                view.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child("Запуск папок и Win+E")
                        .child(div().text_color(gpui_rgb(theme.tokens.colors.muted)).child(
                            if active {
                                "Папки и Win+E открываются в Path."
                            } else {
                                "Path может открывать папки и запускаться по Win+E."
                            },
                        ))
                        .when_some(
                            self.folder_handler
                                .as_ref()
                                .and_then(|state| state.as_ref().err()),
                            |view, error| {
                                view.child(div().child(format!("Ошибка регистрации: {error}")))
                            },
                        )
                        .when(self.checking_folder_handler, |view| {
                            view.child(div().child("Проверяем настройки Windows…"))
                        })
                        .when(!self.checking_folder_handler, |view| {
                            view.child(
                                button(theme, "folder-handler")
                                    .justify_start()
                                    .child(if active {
                                        "Вернуть прежний обработчик папок"
                                    } else {
                                        "Открывать папки в Path"
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.folder_handler(Some(!active), cx);
                                    })),
                            )
                        }),
                )
            })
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
                    .child(CommandIcon::External.render(theme))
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
