//! Independent GPUI programs sharing the same theme, input and bounded preview decoder as Path.
#[path = "../app/input.rs"]
mod input;
#[path = "../preview.rs"]
mod preview;
mod keyboard;
mod scan;
use gpui::{prelude::*, *};
use input::{InputEvent, InputState};
use keyboard::{Step, Stop};
use native_contracts::{
    Action, AppId,
    manifest::Intent,
    runtime::{Catalog, acknowledge, request},
};
use native_ui::{
    Button, ColorScheme, Interaction,
    gpui_kit::{NativeTheme, gpui_rgb},
};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Peek,
    Find,
    Disk,
}
impl Tool {
    fn details(self) -> (&'static str, &'static str, Intent) {
        match self {
            Self::Peek => ("native.peek", "Peek", Intent::Preview),
            Self::Find => ("native.find", "Find", Intent::Search),
            Self::Disk => ("native.disk", "Disk", Intent::Analyze),
        }
    }
}
fn start_path(tool: Tool) -> io::Result<Option<PathBuf>> {
    let Some(arg) = std::env::args_os().nth(1) else {
        return Ok(None);
    };
    if arg != "--native-request" {
        return Ok(Some(arg.into()));
    }
    let req = native_contracts::read_frame(&mut io::stdin().lock())
        .map_err(|_| io::ErrorKind::InvalidInput)?;
    let Action::OpenWith { app, intent, path } = &req.action else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let (id, _, expected) = tool.details();
    let c = Catalog::current()?;
    if app.as_str() != id
        || *intent != expected
        || !c.can_signal(req.sender.as_str(), id, intent.name())
        || !intent.accepts(Path::new(path))
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    acknowledge(&req, io::stdout().lock())?;
    Ok(Some(path.into()))
}
pub fn run(tool: Tool) {
    let path = start_path(tool).unwrap_or_else(|_| std::process::exit(2));
    gpui_platform::application().run(move |cx| {
        input::bind_keys(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(820.), px(584.)),
                cx,
            ))),
            window_min_size: Some(size(px(620.), px(365.))),
            titlebar: Some(TitlebarOptions {
                title: Some(tool.details().1.into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let opened = cx.open_window(options, move |w, cx| {
            cx.new(|cx| Panel::new(tool, path, w, cx))
        });
        cx.spawn(async move |cx| match opened.await {
            Ok(handle) => cx.update(|app| {
                let _ = handle.update(app, |_, window, _| window.activate_window());
            }),
            Err(_) => cx.update(|app| app.quit()),
        })
        .detach();
    });
}

fn size_label(n: u64) -> String {
    let mut size = n as f64;
    let mut unit = "Б";
    for next in ["КиБ", "МиБ", "ГиБ", "ТиБ", "ПиБ"] {
        if size < 1024.0 {
            break;
        }
        size /= 1024.0;
        unit = next;
    }
    if unit == "Б" {
        format!("{n} Б")
    } else {
        format!("{size:.1} {unit}")
    }
}
fn theme(tool: Tool, w: &Window) -> NativeTheme {
    let dark = native_contracts::core::preferences(tool.details().0)
        .theme
        .dark(matches!(
            w.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ));
    NativeTheme::new(if dark {
        ColorScheme::Dark
    } else {
        ColorScheme::Light
    })
}
fn button(t: NativeTheme, key: &'static str, label: &'static str) -> Stateful<Div> {
    t.button(Button::Toolbar, Interaction::default(), label)
        .id(key)
        .cursor_pointer()
        .hover(move |s| s.bg(gpui_rgb(t.tokens.colors.hover)))
        .active(move |s| s.bg(gpui_rgb(t.tokens.colors.pressed)))
}
struct ResultControls {
    choose: FocusHandle,
    parent: FocusHandle,
    run: FocusHandle,
    list: FocusHandle,
    scroll: UniformListScrollHandle,
    selected: Option<usize>,
}
impl ResultControls {
    fn new(cx: &App) -> Self {
        Self {
            choose: cx.focus_handle(),
            parent: cx.focus_handle(),
            run: cx.focus_handle(),
            list: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            selected: None,
        }
    }
}

struct Panel {
    tool: Tool,
    root: Option<PathBuf>,
    query: Entity<InputState>,
    focus: FocusHandle,
    stop: Arc<AtomicBool>,
    busy: bool,
    status: String,
    preview: Option<preview::Preview>,
    report: scan::Report,
    result_controls: Option<ResultControls>,
    _subscriptions: Vec<Subscription>,
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl Panel {
    fn new(tool: Tool, path: Option<PathBuf>, w: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.set_global(theme(tool, w));
        let query = cx.new(|cx| InputState::new("Имя файла или часть имени", cx));
        query.update(cx, |v, cx| v.set_value("", w, cx));
        let subscriptions = vec![
            cx.subscribe_in(&query, w, |this, _, e: &InputEvent, _, cx| {
                if matches!(e, InputEvent::Submit) {
                    this.load(cx)
                } else if this.tool == Tool::Find {
                    this.cancel();
                    this.status = "Enter · начать поиск".into();
                    cx.notify()
                }
            }),
            cx.observe_window_appearance(w, |this, w, cx| {
                cx.set_global(theme(this.tool, w));
                cx.notify();
            }),
        ];
        let mut this = Self {
            tool,
            root: path,
            focus: cx.focus_handle(),
            query,
            stop: Arc::default(),
            busy: false,
            status: String::new(),
            preview: None,
            report: Default::default(),
            result_controls: (tool != Tool::Peek).then(|| ResultControls::new(cx)),
            _subscriptions: subscriptions,
        };
        if tool == Tool::Find {
            this.query.update(cx, |v, cx| v.focus(w, cx))
        } else {
            w.focus(&this.focus, cx)
        }
        this.load(cx);
        this
    }
    fn choose(&mut self, cx: &mut Context<Self>) {
        let file = self.tool == Tool::Peek;
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            files: file,
            directories: !file,
            multiple: false,
            prompt: Some(
                if file {
                    "Открыть файл"
                } else {
                    "Выбрать папку"
                }
                .into(),
            ),
        });
        cx.spawn(async move |entity, cx| {
            if let Ok(Ok(Some(paths))) = dialog.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = entity.update(cx, |this, cx| {
                    this.root = Some(path);
                    this.load(cx)
                });
            }
        })
        .detach();
    }
    fn cancel(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.busy = false;
    }
    fn load(&mut self, cx: &mut Context<Self>) {
        self.cancel();
        self.preview = None;
        self.report = Default::default();
        if let Some(controls) = &mut self.result_controls {
            controls.selected = None;
            controls.scroll = UniformListScrollHandle::new();
        }
        cx.notify();
        let Some(root) = self.root.clone() else {
            self.status = if self.tool == Tool::Peek {
                "Выбери текстовый файл или изображение"
            } else {
                "Выбери папку или диск"
            }
            .into();
            return;
        };
        let query =
            (self.tool == Tool::Find).then(|| self.query.read(cx).value().trim().to_owned());
        if query.as_deref() == Some("") {
            self.status = "Введи часть имени и нажми Enter".into();
            return;
        }
        self.stop = Arc::default();
        self.busy = true;
        self.status = "Чтение…".into();
        let stop = self.stop.clone();
        if self.tool == Tool::Peek {
            let task = cx.background_spawn(async move {
                if preview::supported(&root) {
                    preview::load(&root)
                } else {
                    None
                }
            });
            cx.spawn(async move |entity, cx| {
                let result = task.await;
                if !stop.load(Ordering::Relaxed) {
                    let _ =
                        entity.update(cx, |this, cx| {
                            this.busy = false;
                            this.status=match &result{
                 Some(preview::Preview::Text(_))=>"Начало файла · до 2 400 символов".into(),
                 Some(preview::Preview::Image{dimensions:(x,y),..})=>format!("{x} × {y} px"),
                 None=>"Предпросмотр недоступен. Проверь формат, размер и доступ к файлу.".into()
                };
                            this.preview = result;
                            cx.notify()
                        });
                }
            })
            .detach();
            return;
        }
        let (tx, rx) = async_channel::bounded(1);
        let cancel = stop.clone();
        let task = cx.background_spawn(async move {
            let mut last = std::time::Instant::now();
            scan::walk(&root, query.as_deref(), &cancel, |n, bytes| {
                if last.elapsed().as_millis() >= 120 {
                    let _ = tx.try_send((n, bytes));
                    last = std::time::Instant::now()
                }
            })
        });
        cx.spawn(async move |entity, cx| {
            while let Ok((n, bytes)) = rx.recv().await {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let _ = entity.update(cx, |this, cx| {
                    this.status = format!("Проверено {n} объектов");
                    if this.tool == Tool::Disk {
                        this.status.push_str(&format!(" · {}", size_label(bytes)))
                    }
                    cx.notify()
                });
            }
            let result = task.await;
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let _ = entity.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Err(_) => this.status = "Не удалось прочитать папку".into(),
                    Ok(report) => {
                        let mut msg = if this.tool == Tool::Find {
                            format!("Найдено {}", report.matches)
                        } else {
                            format!("{} · {} файлов", size_label(report.total), report.files)
                        };
                        if report.matches > report.rows.len() as u64 {
                            msg.push_str(" · показано 5 000")
                        }
                        if report.skipped > 0 {
                            msg.push_str(&format!(" · пропущено {}", report.skipped))
                        }
                        this.status = msg;
                        this.report = report;
                    }
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn visit(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.report.rows.get(index) else {
            return;
        };
        let path = row.path.clone();
        if row.folder && self.tool == Tool::Disk {
            self.root = Some(path);
            self.load(cx);
            return;
        }
        let sender = self.tool.details().0;
        let folder = row.folder;
        let task = cx.background_spawn(async move {
            let catalog = Catalog::current()?;
            let path = path.to_str().ok_or(io::ErrorKind::InvalidData)?.to_string();
            let action = if folder {
                Action::OpenFolder { folder: path }
            } else {
                Action::OpenWith {
                    app: AppId::parse("native.peek").unwrap(),
                    intent: Intent::Preview,
                    path,
                }
            };
            catalog.dispatch(&request(sender, action)?).map(|_| ())
        });
        cx.spawn(async move |entity, cx| {
            if task.await.is_err() {
                let _ = entity.update(cx, |this, cx| {
                    this.status = if folder {
                        "Path недоступен. Можно скопировать путь."
                    } else {
                        "Peek недоступен. Можно скопировать путь."
                    }
                    .into();
                    cx.notify()
                });
            }
        })
        .detach()
    }
    fn has_parent(&self) -> bool {
        self.tool == Tool::Disk && self.root.as_deref().and_then(Path::parent).is_some()
    }

    fn go_parent(&mut self, cx: &mut Context<Self>) {
        if let Some(parent) = self.root.as_deref().and_then(Path::parent) {
            self.root = Some(parent.to_owned());
            self.load(cx)
        }
    }

    fn run_or_cancel(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            self.cancel();
            self.status = "Остановлено".into();
            cx.notify()
        } else {
            self.load(cx)
        }
    }

    fn pick_result(&mut self, index: usize, reveal: bool, w: &mut Window, cx: &mut Context<Self>) {
        if index >= self.report.rows.len() {
            return;
        }
        let Some(controls) = &mut self.result_controls else { return };
        controls.selected = Some(index);
        if reveal {
            controls.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
        w.focus(&controls.list, cx);
        cx.notify();
    }

    fn copy_result_path(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.report.rows.get(index) else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(row.path.to_string_lossy().into_owned()));
        self.status = "Путь скопирован".into();
        cx.notify();
    }

    fn focus_controls(&self, cx: &App) -> Vec<(Stop, FocusHandle)> {
        let Some(controls) = &self.result_controls else { return Vec::new() };
        keyboard::stops(self.tool == Tool::Find, !self.report.rows.is_empty())
            .into_iter()
            .map(|stop| {
                let handle = match stop {
                    Stop::Commands => controls.choose.clone(),
                    Stop::Query => self.query.read(cx).focus_handle(cx),
                    Stop::Results => controls.list.clone(),
                };
                (stop, handle)
            }).collect()
    }

    fn result_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(controls) = &self.result_controls else { return false };
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        if m.alt || m.platform || m.function {
            return false;
        }
        let commands = controls.choose.is_focused(w) || controls.parent.is_focused(w) || controls.run.is_focused(w);
        if matches!(key, "tab" | "f6") && !m.control {
            let focus = self.focus_controls(cx);
            let order: Vec<_> = focus.iter().map(|(stop, _)| *stop).collect();
            let current = if commands {
                Some(Stop::Commands)
            } else {
                focus.iter().find(|(_, f)| f.is_focused(w)).map(|(stop, _)| *stop)
            };
            let next = keyboard::next_stop(&order, current, m.shift);
            if next == Stop::Results {
                let index = controls.selected.filter(|&index| index < self.report.rows.len()).unwrap_or(0);
                self.pick_result(index, true, w, cx);
            } else if let Some((_, f)) = focus.iter().find(|(stop, _)| *stop == next) {
                w.focus(f, cx);
                cx.notify();
            }
            return true;
        }

        if commands && !m.control && !m.shift {
            let step = match key {
                "left" => Some(Step::Up),
                "right" => Some(Step::Down),
                "home" => Some(Step::First),
                "end" => Some(Step::Last),
                _ => None,
            };
            if let Some(step) = step {
                let mut buttons = vec![&controls.choose];
                if self.has_parent() {
                    buttons.push(&controls.parent);
                }
                buttons.push(&controls.run);
                let current = buttons.iter().position(|f| f.is_focused(w));
                if let Some(index) = keyboard::moved(current, buttons.len(), step) {
                    w.focus(buttons[index], cx);
                    cx.notify();
                }
                return true;
            }
        }

        if controls.list.is_focused(w) {
            let selected = controls.selected.filter(|&index| index < self.report.rows.len());
            if key == "c" && m.control && m.shift {
                if let Some(i) = selected.filter(|_| !event.is_held) {
                    self.copy_result_path(i, cx);
                }
                return true;
            }
            if !m.control && !m.shift {
                match key {
                    "escape" if selected.is_some() && !self.busy => {
                        self.result_controls.as_mut().unwrap().selected = None;
                        cx.notify();
                        return true;
                    }
                    "enter" => {
                        if let Some(i) = selected.filter(|_| !event.is_held) {
                            self.visit(i, cx);
                        }
                        return true;
                    }
                    "space" if selected.is_none() => {
                        self.pick_result(0, true, w, cx);
                        return true;
                    }
                    _ => {}
                }
                let step = match key {
                    "up" => Some(Step::Up),
                    "down" => Some(Step::Down),
                    "home" => Some(Step::First),
                    "end" => Some(Step::Last),
                    _ => None,
                };
                if let Some(step) = step {
                    if let Some(index) = keyboard::moved(selected, self.report.rows.len(), step) {
                        self.pick_result(index, true, w, cx);
                    }
                    return true;
                }
            }
        }

        if !m.control && !m.shift && !event.is_held && matches!(key, "enter" | "space") {
            if controls.choose.is_focused(w) {
                self.choose(cx);
                return true;
            }
            if self.has_parent() && controls.parent.is_focused(w) {
                self.go_parent(cx);
                return true;
            }
            if controls.run.is_focused(w) {
                self.run_or_cancel(cx);
                return true;
            }
        }
        false
    }

    fn rows(
        &self,
        range: std::ops::Range<usize>,
        t: NativeTheme,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let c = t.tokens.colors;
        range
            .map(|i| {
                let row = &self.report.rows[i];
                let path = row.path.clone();
                let title = if self.tool == Tool::Disk {
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                } else {
                    path.strip_prefix(self.root.as_ref().unwrap())
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .into_owned()
                };
                let selected = self.result_controls.as_ref().is_some_and(|controls| controls.selected == Some(i));
                let keyboard_focus = selected && self.result_controls.as_ref()
                    .is_some_and(|controls| controls.list.is_focused(w)) && w.last_input_was_keyboard();
                let mut line = t.list_row(Interaction { selected, keyboard_focus, ..Default::default() })
                    .id(("row", i))
                    .role(Role::ListItem)
                    .aria_label(title.clone())
                    .aria_selected(selected)
                    .w_full()
                    .gap_3()
                    .px_3()
                    // Reserve the focus border in both states: text must not shift on Tab.
                    .border_2()
                    .border_color(if keyboard_focus { gpui_rgb(c.focus) } else { rgba(0) })
                    .when(!selected, |row| row.hover(move |s| s.bg(gpui_rgb(c.hover))))
                    .child(
                        div()
                            .w(px(52.))
                            .text_color(gpui_rgb(c.muted))
                            .child(if row.folder { "Папка" } else { "Файл" }),
                    )
                    .child(
                        div().flex_1().min_w_0().truncate().child(title),
                    )
                    .on_click(cx.listener(move |this, event: &ClickEvent, w, cx| {
                        this.pick_result(i, false, w, cx);
                        if event.click_count() == 2 && !event.modifiers().modified() {
                            this.visit(i, cx);
                        }
                    }));
                if self.tool == Tool::Disk {
                    let ratio = row.bytes as f32 / self.report.total.max(1) as f32;
                    line = line.child(
                        div()
                            .w(px(108.))
                            .h(px(f32::from(t.tokens.metrics.progress_height)))
                            .rounded_sm()
                            .bg(gpui_rgb(c.pressed))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(ratio))
                                    .rounded_sm()
                                    .bg(gpui_rgb(c.action)),
                            ),
                    )
                }
                line.child(div().w(px(90.)).text_right().child(
                    if self.tool == Tool::Find && row.folder {
                        String::new()
                    } else {
                        size_label(row.bytes)
                    },
                ))
                .child(button(t, "copy", "Копировать путь")
                    .role(Role::Button)
                    .aria_label("Копировать путь")
                    .on_click(cx.listener(move |this, _, w, cx| {
                        cx.stop_propagation();
                        this.pick_result(i, false, w, cx);
                        this.copy_result_path(i, cx);
                    })))
            })
            .collect()
    }
}
impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.global::<NativeTheme>();
        let c = t.tokens.colors;
        let peek = self.tool == Tool::Peek;
        let toolbar_button = |key, label, focus: Option<&FocusHandle>| {
            if let Some(focus) = focus {
                let keyboard_focus = focus.is_focused(w) && w.last_input_was_keyboard();
                t.button(Button::Toolbar, Interaction { keyboard_focus, ..Default::default() }, label)
                    .id(key).role(Role::Button).aria_label(label)
                    .border_2().border_color(if keyboard_focus { gpui_rgb(c.focus) } else { rgba(0) })
                    .track_focus(focus).cursor_pointer()
                    .hover(move |s| s.bg(gpui_rgb(c.hover)))
                    .active(move |s| s.bg(gpui_rgb(c.pressed)))
            } else {
                button(t, key, label)
            }
        };
        let toolbar_focus = self.result_controls.as_ref();
        let mut bar = t.toolbar().flex_shrink_0().child(
            toolbar_button(
                "choose",
                if peek {
                    "Выбрать файл"
                } else {
                    "Выбрать папку"
                },
                toolbar_focus.map(|c| &c.choose),
            )
            .on_click(cx.listener(|this, _, w, cx| {
                if let Some(c) = &this.result_controls { w.focus(&c.choose, cx); }
                this.choose(cx)
            })),
        );
        if self.tool == Tool::Find {
            let query_focused = self.query.read(cx).focus_handle(cx).is_focused(w)
                && w.last_input_was_keyboard();
            bar = bar.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px_2()
                    .py_1()
                    .bg(gpui_rgb(c.canvas))
                    .rounded_md()
                    .border_2()
                    .border_color(if query_focused { gpui_rgb(c.focus) } else { rgba(0) })
                    .child(self.query.clone()),
            );
        }
        if self.tool == Tool::Disk {
            let up_focus = toolbar_focus.map(|c| &c.parent);
            bar = bar.child(if self.has_parent() {
                toolbar_button("up", "Вверх", up_focus).on_click(cx.listener(|this, _, w, cx| {
                    if let Some(c) = &this.result_controls { w.focus(&c.parent, cx); }
                    this.go_parent(cx)
                }))
            } else {
                t.button(Button::Toolbar, Interaction { disabled: true, ..Default::default() }, "Вверх")
                    .id("up").aria_label("Вверх").aria_description("Нет родительской папки")
            });
        }
        let run = if self.busy {
            "Остановить"
        } else if self.tool == Tool::Find {
            "Найти"
        } else {
            "Обновить"
        };
        bar = bar.child(
            toolbar_button("start", run, toolbar_focus.map(|c| &c.run))
                .on_click(cx.listener(|this, _, w, cx| {
                    if let Some(c) = &this.result_controls { w.focus(&c.run, cx); }
                    this.run_or_cancel(cx)
                })),
        );
        let mut content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .bg(gpui_rgb(c.paper));
        if let Some(preview) = self.preview.clone() {
            content = match preview {
                preview::Preview::Text(text) => content.child(
                    div()
                        .id("text")
                        .size_full()
                        .overflow_y_scroll()
                        .p_5()
                        .child(text),
                ),
                preview::Preview::Image { image, .. } => {
                    content.child(img(image).size_full().object_fit(ObjectFit::Contain))
                }
            }
        } else if let Some(controls) = &self.result_controls {
            // Keep the focus node through an asynchronous refresh or a Disk drill-down.
            let mut list = div().id("results").role(Role::List).aria_label("Результаты")
                .aria_keyshortcuts("Up Down Home End Enter Ctrl+Shift+C")
                .track_focus(&controls.list).flex().flex_col().size_full().min_h_0();
            if self.report.rows.is_empty() {
                list = list.items_center().justify_center().text_color(gpui_rgb(c.muted))
                    .child(self.status.clone());
            } else {
                list = list.child(
                    uniform_list(
                        "matches",
                        self.report.rows.len(),
                        cx.processor(move |this, range, w, cx| this.rows(range, t, w, cx)),
                    ).track_scroll(&controls.scroll).w_full().flex_1()
                );
            }
            content = content.child(list);
        } else {
            content = content
                .justify_center()
                .items_center()
                .gap_3()
                .child(div().text_size(px(24.)).child(self.tool.details().1))
                .child(
                    div()
                        .text_color(gpui_rgb(c.muted))
                        .child(self.status.clone()),
                );
        }
        let path = self
            .root
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Этот компьютер".into());
        let status = t.status_bar(
            self.status.clone(),
            if peek { "Esc · закрыть" }
            else { "↑↓ · выбор    Enter · открыть    Ctrl+Shift+C · путь" },
        );
        let status = if peek {
            status.into_any_element()
        } else {
            status.id("status").role(Role::Status).aria_label(self.status.clone()).into_any_element()
        };
        t.window_surface()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(
                |this, e: &KeyDownEvent, w, cx| {
                    if this.result_key(e, w, cx) {
                        cx.stop_propagation();
                        return;
                    }
                    match e.keystroke.key.as_str() {
                        "escape" if this.busy => {
                            this.cancel();
                            this.status = "Остановлено".into();
                            cx.notify()
                        }
                        "escape" => w.remove_window(),
                        "o" if e.keystroke.modifiers.control => this.choose(cx),
                        "f5" => this.load(cx),
                        _ => {}
                    }
                },
            ))
            .child(bar)
            .child(div().px_3().py_2().truncate().child(path))
            .child(content)
            .child(status)
    }
}
