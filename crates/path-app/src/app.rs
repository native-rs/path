mod view;
mod selection;

use crate::update;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use native_config::JsonFile;
use native_fs::{Drive, DriveKind, Entry, ListingError, NameFilter, VolumeSpace};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io::Read;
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
        Back, Forward, Up, Refresh, NewTab, CloseTab, EditPath, Find, Open, Previous, Next, Escape,
        Rename, NewFolder
    ]
);

pub fn bind_keys(cx: &mut App) {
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
        KeyBinding::new("enter", Open, Some("PathRows")),
        KeyBinding::new("up", Previous, Some("PathRows")),
        KeyBinding::new("down", Next, Some("PathRows")),
        KeyBinding::new("f2", Rename, Some("PathRows")),
        KeyBinding::new("ctrl-shift-n", NewFolder, Some("Path")),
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
    acrylic: bool,
    preview_on: bool,
    show_hidden: bool,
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
            acrylic: false,
            preview_on: true,
            show_hidden: false,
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
    selected: Option<OsString>,
    filter: Filter,
    listing: Option<Arc<AtomicBool>>,
    loading: bool,
    status: Option<String>,
    preview_on: bool,
    preview: Option<String>,
    acrylic: bool,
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
        if defaults.acrylic {
            window.set_background_appearance(WindowBackgroundAppearance::Blurred);
        }
        let address = cx.new(|cx| InputState::new(window, cx).placeholder("Путь к папке"));
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Фильтр в папке"));
        let edit = cx.new(|cx| InputState::new(window, cx));
        let subscriptions = vec![
            cx.subscribe_in(
                &address,
                window,
                |this, input, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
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
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        let value = input.read(cx).value();
                        this.commit_editor(value.trim(), window, cx);
                    }
                },
            ),
        ];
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
            selected: None,
            filter: Filter {
                show_hidden: defaults.show_hidden,
                ..Filter::default()
            },
            listing: None,
            loading: false,
            status: None,
            preview_on: defaults.preview_on,
            preview: None,
            acrylic: defaults.acrylic,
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
        self.selected = None;
        self.preview = None;
        self.editor = None;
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
        cx.notify();
    }

    fn selected_entry(&self) -> Option<&Entry> {
        let name = self.selected.as_ref()?;
        self.rows.iter().find(|row| row.name == *name)
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(entry) = self.visible.get(index).map(|i| &self.rows[*i]) else {
            return;
        };
        let name = entry.name.clone();
        let extension = Path::new(&name)
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        let text = self.preview_on
            && !entry.is_cloud_placeholder()
            && matches!(
                extension.as_str(),
                "txt" | "md" | "csv" | "log" | "toml" | "json"
            );
        self.selected = Some(name.clone());
        self.preview = None;
        if text {
            let folder = self.path().to_owned();
            let path = folder.join(&name);
            let task = cx.background_spawn(async move {
                let mut bytes = Vec::new();
                std::fs::File::open(path)
                    .ok()?
                    .take(8192)
                    .read_to_end(&mut bytes)
                    .ok()?;
                let content = String::from_utf8_lossy(&bytes);
                Some(content.chars().take(2400).collect::<String>())
            });
            cx.spawn(async move |entity, cx| {
                let content = task.await;
                let _ = entity.update(cx, |this, cx| {
                    if this.path() == folder && this.selected.as_ref() == Some(&name) {
                        this.preview = content;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.visible.is_empty() {
            return;
        }
        let current = self.selected.as_ref().and_then(|name| {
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
            let task = cx.background_spawn(async move { shell_open(&path) });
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

    fn toggle_material(&mut self, window: &mut Window) {
        self.acrylic = !self.acrylic;
        window.set_background_appearance(if self.acrylic {
            WindowBackgroundAppearance::Blurred
        } else {
            WindowBackgroundAppearance::Opaque
        });
    }

    fn save_preferences(&mut self) {
        let Some(writer) = self.settings_writer.as_ref() else {
            return;
        };
        let data = Preferences {
            acrylic: self.acrylic,
            preview_on: self.preview_on,
            show_hidden: self.filter.show_hidden,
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
