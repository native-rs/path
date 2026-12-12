mod flow_link;
mod input;
mod selection;
mod view;

use crate::{file_ops, preview, update};
use gpui::{prelude::*, *};
use input::{InputEvent, InputState};
use native_config::JsonFile;
use native_fs::{Drive, DriveKind, Entry, ListingError, NameFilter, VolumeSpace};
use native_ui::{ColorScheme, gpui_kit::NativeTheme};
use selection::{Density, Selection, SelectionMode};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use windows::{
    Win32::UI::Shell::ShellExecuteW,
    Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
    core::{PCWSTR, w},
};

actions!(
    path,
    [
        Back,
        Forward,
        Up,
        Refresh,
        NewTab,
        CloseTab,
        EditPath,
        Find,
        Open,
        Previous,
        Next,
        Escape,
        Rename,
        NewFolder,
        SelectAll,
        Copy,
        Cut,
        Paste,
        Recycle,
        Properties,
        CopyPath,
        QuickPreview,
        SearchFolder,
        AnalyzeFolder
    ]
);

pub fn bind_keys(cx: &mut App) {
    input::bind_keys(cx);
    cx.bind_keys([
        KeyBinding::new("alt-left", Back, Some("Path")),
        KeyBinding::new("alt-right", Forward, Some("Path")),
        KeyBinding::new("alt-up", Up, Some("Path")),
        KeyBinding::new("ctrl-r", Refresh, Some("Path")),
        KeyBinding::new("f5", Refresh, Some("Path")),
        KeyBinding::new("ctrl-t", NewTab, Some("Path")),
        KeyBinding::new("ctrl-w", CloseTab, Some("Path")),
        KeyBinding::new("ctrl-l", EditPath, Some("Path")),
        KeyBinding::new("ctrl-f", Find, Some("Path")),
        KeyBinding::new("space", QuickPreview, Some("PathRows")),
        KeyBinding::new("ctrl-shift-f", SearchFolder, Some("Path")),
        KeyBinding::new("ctrl-shift-d", AnalyzeFolder, Some("Path")),
        KeyBinding::new("enter", Open, Some("PathRows")),
        KeyBinding::new("up", Previous, Some("PathRows")),
        KeyBinding::new("down", Next, Some("PathRows")),
        KeyBinding::new("f2", Rename, Some("PathRows")),
        KeyBinding::new("ctrl-shift-n", NewFolder, Some("Path")),
        KeyBinding::new("ctrl-a", SelectAll, Some("PathRows")),
        KeyBinding::new("ctrl-c", Copy, Some("PathRows")),
        KeyBinding::new("ctrl-x", Cut, Some("PathRows")),
        KeyBinding::new("ctrl-v", Paste, Some("PathRows")),
        KeyBinding::new("delete", Recycle, Some("PathRows")),
        KeyBinding::new("alt-enter", Properties, Some("PathRows")),
        KeyBinding::new("ctrl-shift-c", CopyPath, Some("PathRows")),
        KeyBinding::new("escape", Escape, Some("Path")),
    ]);
}

#[derive(Clone)]
struct Tab {
    history: Vec<PathBuf>,
    position: usize,
}

impl Tab {
    fn new(path: PathBuf) -> Self {
        Self {
            history: vec![path],
            position: 0,
        }
    }

    fn path(&self) -> &Path {
        &self.history[self.position]
    }
}

enum Load {
    First(Vec<Entry>),
    Done(Result<Vec<Entry>, ListingError>),
}

#[derive(Default)]
struct Filter {
    show_hidden: bool,
    query: String,
}

#[derive(Deserialize, Serialize)]
#[serde(default)]
struct Preferences {
    #[serde(alias = "acrylic")]
    mica: bool,
    preview_on: bool,
    show_hidden: bool,
    use_flow: bool,
    density: Density,
}

struct SettingsWriter {
    send: async_channel::Sender<Preferences>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Drop for SettingsWriter {
    fn drop(&mut self) {
        self.send.close();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            mica: true,
            preview_on: true,
            show_hidden: false,
            use_flow: true,
            density: Density::default(),
        }
    }
}

enum Editor {
    NewFolder,
    Rename(PathBuf),
}

pub struct PathWindow {
    home: PathBuf,
    tabs: Vec<Tab>,
    active: usize,
    rows: Vec<Entry>,
    visible: Vec<usize>,
    selection: Selection,
    density: Density,
    busy: bool,
    use_flow: bool,
    flow_events: std::sync::mpsc::Sender<flow_link::Event>,
    flow_badge: Option<flow_link::Badge>,
    filter: Filter,
    listing: Option<Arc<AtomicBool>>,
    loading: bool,
    status: Option<String>,
    preview_on: bool,
    preview: Option<preview::Preview>,
    preview_generation: u64,
    mica: bool,
    theme: NativeTheme,
    sidebar_width: Pixels,
    inspector_width: Pixels,
    context_menu: Option<Point<Pixels>>,
    installed: bool,
    settings_writer: Option<SettingsWriter>,
    drives: Vec<(Drive, Option<VolumeSpace>)>,
    settings: bool,
    release: update::State,
    address: Entity<InputState>,
    query: Entity<InputState>,
    edit: Entity<InputState>,
    editor: Option<Editor>,
    editing_address: bool,
    rows_focus: FocusHandle,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl PathWindow {
    pub fn new(
        initial: Option<PathBuf>,
        installed: bool,
        preferences: Option<PathBuf>,
        incoming: async_channel::Receiver<Option<PathBuf>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from(r"C:\"));
        let defaults: Preferences = preferences
            .as_ref()
            .and_then(|path| JsonFile::new(path).load().ok().flatten())
            .unwrap_or_default();
        let settings_writer = preferences.map(|path| {
            let (send, receive) = async_channel::unbounded();
            let (failures, errors) = async_channel::bounded(1);
            let worker = std::thread::spawn(move || {
                let file = JsonFile::new(path);
                while let Ok(mut settings) = receive.recv_blocking() {
                    while let Ok(newer) = receive.try_recv() {
                        settings = newer;
                    }
                    if file.save(&settings).is_err() {
                        let _ = failures.try_send(());
                    }
                }
            });
            cx.spawn(async move |entity, cx| {
                while errors.recv().await.is_ok() {
                    if entity
                        .update(cx, |this, cx| {
                            this.status = Some("Не удалось сохранить настройки Path".into());
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            SettingsWriter {
                send,
                worker: Some(worker),
            }
        });
        let theme = NativeTheme::new(window_scheme(window));
        cx.set_global(theme);
        apply_window_material(window, theme, defaults.mica);
        let address = cx.new(|cx| InputState::new("Путь к папке", cx));
        let query = cx.new(|cx| InputState::new("Фильтр в папке", cx));
        let edit = cx.new(|cx| InputState::new("", cx));
        let subscriptions = vec![
            cx.subscribe_in(
                &address,
                window,
                |this, input, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Submit) {
                        let text = input.read(cx).value();
                        let path = PathBuf::from(text.trim().trim_matches('"'));
                        if path.is_absolute() {
                            this.go(path, window, cx);
                        } else {
                            this.status = Some("Введите полный путь к папке".into());
                            cx.notify();
                        }
                    }
                },
            ),
            cx.subscribe_in(&query, window, |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.filter.query = input.read(cx).value().trim().to_owned();
                    this.refilter(cx);
                }
            }),
            cx.subscribe_in(
                &edit,
                window,
                |this, input, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Submit) {
                        let value = input.read(cx).value();
                        this.commit_editor(value.trim(), window, cx);
                    }
                },
            ),
            cx.observe_window_appearance(window, |this, window, cx| {
                this.theme = NativeTheme::new(window_scheme(window));
                cx.set_global(this.theme);
                apply_window_material(window, this.theme, this.mica);
                cx.notify();
            }),
        ];
        let (flow_events, flow_updates) = flow_link::observe(defaults.use_flow);
        let mut this = Self {
            tabs: vec![Tab::new(
                initial
                    .filter(|p| p.is_absolute())
                    .unwrap_or_else(|| home.clone()),
            )],
            home,
            active: 0,
            rows: Vec::new(),
            visible: Vec::new(),
            selection: Selection::default(),
            density: defaults.density,
            busy: false,
            use_flow: defaults.use_flow,
            flow_events,
            flow_badge: None,
            filter: Filter {
                show_hidden: defaults.show_hidden,
                ..Filter::default()
            },
            listing: None,
            loading: false,
            status: None,
            preview_on: defaults.preview_on,
            preview: None,
            preview_generation: 0,
            mica: defaults.mica,
            theme,
            sidebar_width: px(f32::from(theme.tokens.metrics.sidebar_width)),
            inspector_width: px(248.),
            context_menu: None,
            installed,
            settings_writer,
            drives: Vec::new(),
            settings: false,
            release: update::State::Idle,
            address,
            query,
            edit,
            editor: None,
            editing_address: false,
            rows_focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.reload(window, cx);
        this.refresh_drives(cx);
        cx.spawn_in(window, async move |entity, cx| {
            while let Ok(update) = flow_updates.recv().await {
                if entity
                    .update_in(cx, |this, window, cx| {
                        if !this.use_flow {
                            return;
                        }
                        this.flow_badge = update.badge;
                        if let Some((_, _, message)) = update
                            .completed
                            .iter()
                            .rev()
                            .find(|(from, to, _)| this.path() == from || this.path() == to)
                        {
                            this.reload(window, cx);
                            this.status = Some((*message).into());
                        }
                        if !update.completed.is_empty() {
                            this.refresh_drives(cx);
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(path) = incoming.recv().await {
                if this
                    .update_in(cx, |this, window, cx| {
                        window.activate_window();
                        if let Some(path) = path.filter(|path| path.is_absolute()) {
                            if let Some(tab) = this.tabs.iter().position(|tab| tab.path() == path) {
                                this.active = tab;
                                this.reload(window, cx);
                            } else {
                                this.add_tab(path, window, cx);
                            }
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        if installed {
            this.check_updates(cx);
        }
        this
    }

    fn path(&self) -> &Path {
        self.tabs[self.active].path()
    }

    fn go(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[self.active];
        if tab.path() != path {
            tab.history.truncate(tab.position + 1);
            tab.history.push(path);
            tab.position += 1;
        }
        self.reload(window, cx);
    }

    fn step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[self.active];
        if let Some(index) = tab
            .position
            .checked_add_signed(delta)
            .filter(|i| *i < tab.history.len())
        {
            tab.position = index;
            self.reload(window, cx);
        }
    }

    fn up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(parent) = self.path().parent().map(Path::to_owned) {
            self.go(parent, window, cx);
        }
    }

    fn add_tab(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.active = self.tabs.len();
        self.tabs.push(Tab::new(path));
        self.reload(window, cx);
    }

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() == 1 {
            return;
        }
        self.tabs.remove(index);
        if index <= self.active {
            self.active = self.active.saturating_sub(1);
            self.reload(window, cx);
        }
        cx.notify();
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(old) = &self.listing {
            old.store(true, Ordering::Relaxed);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.listing = Some(cancel.clone());
        self.loading = true;
        self.settings = false;
        self.status = None;
        self.rows.clear();
        self.visible.clear();
        self.selection.clear();
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.preview = None;
        self.editor = None;
        self.context_menu = None;
        self.editing_address = false;
        self.scroll = UniformListScrollHandle::new();
        self.filter.query.clear();
        let path = self.path().to_owned();
        self.query
            .update(cx, |state, cx| state.set_value("", window, cx));
        window.focus(&self.rows_focus, cx);
        let (send, receive) = async_channel::bounded(2);
        let worker_cancel = cancel.clone();
        std::thread::spawn(move || {
            let mut rows = Vec::new();
            let result = native_fs::scan(
                &path,
                512,
                || worker_cancel.load(Ordering::Relaxed),
                |batch| {
                    if rows.is_empty()
                        && batch.len() == 512
                        && !worker_cancel.load(Ordering::Relaxed)
                    {
                        let _ = send.try_send(Load::First(batch.clone()));
                    }
                    rows.extend(batch);
                },
            );
            if worker_cancel.load(Ordering::Relaxed) {
                return;
            }
            let result = result.map(|_| {
                native_fs::sort_by_name(&mut rows);
                rows
            });
            let _ = send.try_send(Load::Done(result));
        });
        cx.spawn(async move |entity, cx| {
            while let Ok(update) = receive.recv().await {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let done = matches!(update, Load::Done(_));
                let _ = entity.update(cx, |this, cx| {
                    match update {
                        Load::First(rows) | Load::Done(Ok(rows)) => this.rows = rows,
                        Load::Done(Err(error)) => {
                            this.rows.clear();
                            this.status = Some(match error {
                                ListingError::Cancelled => "Открытие папки отменено".into(),
                                ListingError::Io(error)
                                    if error.kind() == std::io::ErrorKind::NotFound =>
                                {
                                    "Папка не найдена".into()
                                }
                                ListingError::Io(error)
                                    if error.kind() == std::io::ErrorKind::PermissionDenied =>
                                {
                                    "Нет доступа к папке".into()
                                }
                                ListingError::Io(error) => {
                                    format!("Не удалось открыть папку ({error})")
                                }
                            });
                        }
                    }
                    this.loading = !done;
                    this.refilter(cx);
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let filter = NameFilter::new(&self.filter.query, self.filter.show_hidden);
        self.visible.clear();
        self.visible.extend(
            self.rows
                .iter()
                .enumerate()
                .filter_map(|(i, entry)| filter.accepts(entry).then_some(i)),
        );
        let previous_count = self.selection.len();
        self.selection
            .retain_visible(self.visible.iter().map(|&i| self.rows[i].name.as_os_str()));
        if self.selection.len() != previous_count {
            self.update_preview(cx);
        } else {
            cx.notify();
        }
    }

    fn selected_entry(&self) -> Option<&Entry> {
        let name = self.selection.lead()?;
        self.rows.iter().find(|row| row.name == *name)
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.select_mode(index, SelectionMode::Replace, cx);
    }

    fn select_mode(&mut self, index: usize, mode: SelectionMode, cx: &mut Context<Self>) {
        self.selection.choose(
            index,
            self.visible.iter().map(|&i| self.rows[i].name.as_os_str()),
            mode,
        );
        self.update_preview(cx);
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selection
            .all(self.visible.iter().map(|&i| &self.rows[i].name));
        self.update_preview(cx);
    }

    fn update_preview(&mut self, cx: &mut Context<Self>) {
        self.preview = None;
        self.preview_generation = self.preview_generation.wrapping_add(1);
        let generation = self.preview_generation;
        cx.notify();
        if !self.preview_on || self.selection.len() != 1 {
            return;
        }
        let Some(entry) = self.selected_entry() else {
            return;
        };
        if entry.is_dir() || entry.is_cloud_placeholder() {
            return;
        }
        let path = self.path().join(&entry.name);
        if !preview::supported(&path) {
            return;
        }
        let task = cx.background_spawn(async move { preview::load(&path) });
        cx.spawn(async move |entity, cx| {
            let content = task.await;
            let _ = entity.update(cx, |this, cx| {
                if this.preview_generation == generation {
                    this.preview = content;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.visible.is_empty() {
            return;
        }
        let current = self.selection.lead().and_then(|name| {
            self.visible
                .iter()
                .position(|i| self.rows[*i].name == *name)
        });
        let index = current
            .map_or(0, |i| i.saturating_add_signed(delta))
            .min(self.visible.len() - 1);
        self.select(index, cx);
        self.scroll.scroll_to_item(index, ScrollStrategy::Top);
    }

    fn open_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        let path = self.path().join(&entry.name);
        if entry.is_dir() {
            self.go(path, window, cx);
        } else {
            let task = cx.background_spawn(async move { open_with_native(&path) });
            cx.spawn(async move |entity, cx| {
                if !task.await {
                    let _ = entity.update(cx, |this, cx| {
                        this.status = Some("Windows не удалось открыть файл".into());
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        self.selection
            .iter()
            .map(|name| self.path().join(name))
            .collect()
    }

    fn copy_paths(&mut self, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let text = paths
            .iter()
            .map(|path| path.to_string_lossy())
            .collect::<Vec<_>>()
            .join("\r\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.status = Some(if paths.len() == 1 {
            "Путь скопирован".into()
        } else {
            format!("Скопировано путей: {}", paths.len())
        });
        cx.notify();
    }

    fn clipboard(
        &mut self,
        operation: file_ops::Operation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        self.status = Some(
            match file_ops::put_clipboard(file_ops::window_id(window), &paths, operation) {
                Ok(()) if operation == file_ops::Operation::Move => {
                    format!("Готово к переносу: {}", paths.len())
                }
                Ok(()) => format!("Скопировано в буфер: {}", paths.len()),
                Err(error) => format!("Не удалось записать в буфер ({error})"),
            },
        );
        cx.notify();
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match file_ops::clipboard_files(file_ops::window_id(window)) {
            Ok(Some((paths, operation))) => {
                self.file_operation(operation, paths, self.path().to_owned(), window, cx)
            }
            other => {
                self.status = Some(match other {
                    Err(error) => format!("Не удалось прочитать буфер ({error})"),
                    _ => "В буфере обмена нет файлов".into(),
                });
                cx.notify();
            }
        }
    }

    fn recycle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        self.file_operation(
            file_ops::Operation::Recycle,
            paths,
            self.path().to_owned(),
            window,
            cx,
        );
    }

    fn file_operation(
        &mut self,
        operation: file_ops::Operation,
        paths: Vec<PathBuf>,
        destination: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || paths.is_empty() {
            return;
        }
        let origin = self.path().to_owned();
        self.busy = true;
        self.status = Some(
            match operation {
                file_ops::Operation::Copy => "Копирование…",
                file_ops::Operation::Move => "Перенос…",
                file_ops::Operation::Recycle => "Перемещение в корзину…",
            }
            .into(),
        );
        cx.notify();
        let owner = file_ops::window_id(window);
        let (send, receive) = async_channel::bounded(1);
        let target = destination.clone();
        let use_flow = self.use_flow;
        std::thread::spawn(move || {
            let result = match submit_to_flow(use_flow, operation, &paths, &target) {
                Ok(Some(id)) => Ok(TransferResult::Queued(id)),
                Ok(None) => {
                    file_ops::run(owner, operation, &paths, &target).map(TransferResult::Local)
                }
                Err(message) => Err(message),
            };
            let _ = send.send_blocking(result);
        });
        cx.spawn_in(window, async move |entity, cx| {
            let result = receive
                .recv()
                .await
                .unwrap_or_else(|_| Err("Операция прервана".into()));
            if let Ok(TransferResult::Queued(id)) = &result {
                let _ = entity.update_in(cx, |this, _, cx| {
                    this.busy = false;
                    this.status = None;
                    if this
                        .flow_events
                        .send(flow_link::Event::Track {
                            id: id.clone(),
                            origin,
                            destination,
                        })
                        .is_err()
                    {
                        this.status = Some("Задание принято. Проверьте очередь Flow".into());
                    }
                    cx.notify();
                });
                return;
            }
            let _ = entity.update_in(cx, |this, window, cx| {
                this.busy = false;
                if this.path() == destination || this.path() == origin {
                    this.reload(window, cx);
                }
                this.status = Some(match result {
                    Ok(TransferResult::Local(true)) => "Операция завершена".into(),
                    Ok(TransferResult::Local(false)) => "Операция отменена".into(),
                    Ok(TransferResult::Queued(_)) => unreachable!(),
                    Err(error) => error,
                });
                this.refresh_drives(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn properties(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        let path = self.path().join(&entry.name);
        let owner = file_ops::window_id(window);
        let (send, receive) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let result = file_ops::show_properties(owner, &path).map_err(|error| error.to_string());
            let _ = send.send_blocking(result);
        });
        cx.spawn(async move |entity, cx| {
            if let Ok(Err(error)) = receive.recv().await {
                let _ = entity.update(cx, |this, cx| {
                    this.status = Some(format!("Не удалось открыть свойства ({error})"));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn set_density(&mut self, density: Density, cx: &mut Context<Self>) {
        if self.density != density {
            self.density = density;
            self.scroll = UniformListScrollHandle::new();
            if let Some(name) = self.selection.lead() {
                if let Some(index) = self.visible.iter().position(|&i| self.rows[i].name == name) {
                    self.scroll.scroll_to_item(index, ScrollStrategy::Top);
                }
            }
            self.save_preferences();
            cx.notify();
        }
    }

    fn edit_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_address = true;
        let path = self.path().to_string_lossy().into_owned();
        self.address.update(cx, |input, cx| {
            input.set_value(path, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    fn begin_editor(&mut self, rename: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (editor, value) = if rename {
            let Some(entry) = self.selected_entry() else {
                return;
            };
            (
                Editor::Rename(self.path().join(&entry.name)),
                entry.display_name().into_owned(),
            )
        } else {
            (Editor::NewFolder, String::new())
        };
        self.editor = Some(editor);
        self.edit.update(cx, |input, cx| {
            input.set_value(value, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    fn commit_editor(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !valid_file_name(value) {
            self.status = Some("Введите допустимое имя файла или папки".into());
            cx.notify();
            return;
        }
        let Some(editor) = self.editor.take() else {
            return;
        };
        let folder = self.path().to_owned();
        let dest = folder.join(value);
        let task = cx.background_spawn(async move {
            match editor {
                Editor::NewFolder => std::fs::create_dir(dest),
                Editor::Rename(source) => native_fs::rename_no_replace(&source, &dest),
            }
        });
        cx.spawn_in(window, async move |entity, cx| {
            let result = task.await;
            let _ = entity.update_in(cx, |this, window, cx| {
                if this.path() == folder {
                    match result {
                        Ok(()) => this.reload(window, cx),
                        Err(error) => {
                            this.status = Some(format!("Операция не выполнена ({error})"));
                            cx.notify();
                        }
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn check_updates(&mut self, cx: &mut Context<Self>) {
        self.release = update::State::Checking;
        let task = cx.background_spawn(async move { update::check() });
        cx.spawn(async move |entity, cx| {
            let result = task.await;
            let _ = entity.update(cx, |this, cx| {
                this.release = result.unwrap_or_else(update::State::Error);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn install_update(&mut self, cx: &mut Context<Self>) {
        let update::State::Available(release) = &self.release else {
            return;
        };
        let release = release.clone();
        self.release = update::State::Downloading;
        let task = cx.background_spawn(async move { update::download_and_run(&release) });
        cx.spawn(async move |entity, cx| {
            let result = task.await;
            let _ = entity.update(cx, |this, cx| match result {
                Ok(()) => cx.quit(),
                Err(error) => {
                    this.release = update::State::Error(error);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn tool(
        &mut self,
        id: &'static str,
        intent: native_contracts::manifest::Intent,
        cx: &mut Context<Self>,
    ) {
        use native_contracts::{
            Action, AppId,
            runtime::{Catalog, request},
        };
        let preview = intent == native_contracts::manifest::Intent::Preview;
        let path = if preview {
            let Some(item) = self.selected_entry().filter(|e| !e.is_dir()) else {
                self.status = Some("Выбери файл для просмотра".into());
                cx.notify();
                return;
            };
            self.path().join(&item.name)
        } else {
            self.path().to_owned()
        };
        let task = cx.background_spawn(async move {
            let catalog = Catalog::current()?;
            let path = path
                .to_str()
                .ok_or(std::io::ErrorKind::InvalidInput)?
                .to_owned();
            let req = request(
                "native.path",
                Action::OpenWith {
                    app: AppId::parse(id).unwrap(),
                    intent,
                    path,
                },
            )?;
            catalog.dispatch(&req).map(|_| ())
        });
        cx.spawn(async move |entity, cx| {
            if task.await.is_err() {
                let _ = entity.update(cx, |this, cx| {
                    if preview {
                        this.preview_on = true;
                        this.update_preview(cx);
                        this.status =
                            Some("Peek недоступен. Включена панель просмотра Path".into());
                    } else {
                        this.status = Some(
                            if id == "native.find" {
                                "Find недоступен. Ctrl F открывает фильтр в текущей папке."
                            } else {
                                "Disk недоступен. Проверь установку и связь в Hub."
                            }
                            .into(),
                        );
                    }
                    cx.notify()
                });
            }
        })
        .detach()
    }

    fn open_flow(&mut self, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async { flow_link::open() });
        cx.spawn(async move |entity, cx| {
            if task.await.is_err() {
                let _ = entity.update(cx, |this, cx| {
                    this.flow_badge = None;
                    this.status =
                        Some("Не удалось открыть Flow. Проверьте установку и связь.".into());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn toggle_material(&mut self, window: &mut Window) {
        self.mica = !self.mica;
        apply_window_material(window, self.theme, self.mica);
    }

    fn save_preferences(&mut self) {
        let Some(writer) = self.settings_writer.as_ref() else {
            return;
        };
        let data = Preferences {
            mica: self.mica,
            preview_on: self.preview_on,
            show_hidden: self.filter.show_hidden,
            use_flow: self.use_flow,
            density: self.density,
        };
        if writer.send.try_send(data).is_err() {
            self.status = Some("Не удалось сохранить настройки Path".into());
        }
    }

    fn refresh_drives(&self, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async move {
            native_fs::windows_drives()
                .unwrap_or_default()
                .into_iter()
                .map(|drive| {
                    let space = matches!(drive.kind, DriveKind::Fixed | DriveKind::Memory)
                        .then(|| native_fs::volume_space(&drive.root).ok())
                        .flatten();
                    (drive, space)
                })
                .collect()
        });
        cx.spawn(async move |entity, cx| {
            let drives = task.await;
            let _ = entity.update(cx, |this, cx| {
                this.drives = drives;
                cx.notify();
            });
        })
        .detach();
    }
}

fn apply_window_material(window: &mut Window, theme: NativeTheme, mica: bool) {
    use native_bridge::window::{Backdrop, WindowChrome, apply_chrome};
    window.set_background_appearance(if mica {
        WindowBackgroundAppearance::MicaAltBackdrop
    } else {
        WindowBackgroundAppearance::Opaque
    });
    let owner = file_ops::window_id(window);
    if owner != 0
        && apply_chrome(
            owner,
            WindowChrome {
                backdrop: if mica {
                    Backdrop::MicaAlt
                } else {
                    Backdrop::None
                },
                dark_mode: theme.scheme == ColorScheme::Dark,
                ..Default::default()
            },
        )
        .is_err()
        && mica
    {
        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
    }
}

fn window_scheme(window: &Window) -> ColorScheme {
    use native_contracts::core::{Theme, preferences};
    match preferences("native.path").theme {
        Theme::Dark => return ColorScheme::Dark,
        Theme::Light => return ColorScheme::Light,
        Theme::System => {}
    }
    match window.appearance() {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => ColorScheme::Dark,
        WindowAppearance::Light | WindowAppearance::VibrantLight => ColorScheme::Light,
    }
}

fn valid_file_name(value: &str) -> bool {
    !value.is_empty()
        && !value.ends_with(['.', ' '])
        && !value
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        && !matches!(
            value
                .split('.')
                .next()
                .unwrap_or("")
                .to_ascii_uppercase()
                .as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "CONIN$"
                | "CONOUT$"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        )
}

fn open_with_native(path: &Path) -> bool {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
        && open_archive(path).is_ok()
    {
        return true;
    }
    shell_open(path)
}
fn open_archive(path: &Path) -> std::io::Result<()> {
    use native_contracts::{
        Action,
        runtime::{Catalog, request},
    };
    let catalog = Catalog::current()?;
    if !catalog.enabled("native.path") {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    let archive = path
        .to_str()
        .ok_or(std::io::ErrorKind::InvalidInput)?
        .to_string();
    let req = request("native.path", Action::OpenArchive { archive })?;
    let _process = catalog.dispatch(&req)?;
    Ok(())
}
fn shell_open(path: &Path) -> bool {
    let name = wide(path);
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(name.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
        .0 as isize
            > 32
    }
}

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn title(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

enum TransferResult {
    Local(bool),
    Queued(String),
}

/// Only fall back before submission. A lost acknowledgement must not cause a second copy.
fn submit_to_flow(
    use_flow: bool,
    operation: file_ops::Operation,
    paths: &[PathBuf],
    target: &Path,
) -> Result<Option<String>, String> {
    use native_contracts::{
        Action, ConflictPolicy, Status, TransferMode, flow,
        runtime::{Catalog, request},
    };
    if !use_flow {
        return Ok(None);
    }
    let mode = match operation {
        file_ops::Operation::Copy => TransferMode::Copy,
        file_ops::Operation::Move => TransferMode::Move,
        file_ops::Operation::Recycle => return Ok(None),
    };
    let Ok(catalog) = Catalog::current() else {
        return Ok(None);
    };
    if !flow_link::available(&catalog) {
        return Ok(None);
    }
    let Some(sources) = paths
        .iter()
        .map(|p| p.to_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(None);
    };
    let Some(dest) = target.to_str() else {
        return Ok(None);
    };
    let id = request("native.path", Action::Hello {})
        .map_err(|e| e.to_string())?
        .request_id;
    let Ok(req) = request(
        "native.path",
        Action::TransferSubmit {
            operation_id: id.clone(),
            mode,
            sources,
            destination: dest.to_owned(),
            conflict: ConflictPolicy::Ask,
        },
    ) else {
        return Ok(None);
    };
    if native_contracts::encode_frame(&req).is_err() {
        return Ok(None);
    }
    match flow::call(&catalog, &req) {
        Ok(r) if r.status == Status::Accepted => Ok(Some(id)),
        // An explicit refusal or an absent binary cannot have queued this job.
        Ok(r) if matches!(r.status, Status::Denied | Status::Unsupported) => Ok(None),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
            ) =>
        {
            Ok(None)
        }
        Ok(_) => Err("Flow не принял задание. Проверьте очередь".into()),
        Err(_) => Err("Нет подтверждения от Flow. Проверьте очередь перед повтором".into()),
    }
}
