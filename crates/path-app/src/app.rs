mod archive;
mod input;
mod layout;
mod order;
mod panes;
mod pins;
mod selection;
mod view;

use crate::{file_ops, folder_launch, preview, shell_icons::ShellIcons, update};
use archive::{ArchiveAction, ArchiveError, ArchivePassword, ArchiveView, PasswordPrompt};
use gpui::{prelude::*, *};
use input::{InputEvent, InputState};
use layout::FileView;
use native_config::JsonFile;
use native_fs::{Drive, DriveKind, Entry, ListingError, VolumeSpace};
use native_ui::{ColorScheme, gpui_kit::NativeTheme};
use order::{Sort, SortColumn, visible_order};
use panes::{PaneSide, Panes, Tab, valid_transfer};
use pins::Pins;
use selection::{Density, Selection, SelectionMode};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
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
        QuickLook,
        Previous,
        Next,
        GridLeft,
        GridRight,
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
        ToggleSplit,
        OtherPane,
        CopyToPane,
        MoveToPane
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
        KeyBinding::new("enter", Open, Some("PathRows")),
        KeyBinding::new("space", QuickLook, Some("PathRows")),
        KeyBinding::new("space", QuickLook, Some("PathQuickLook")),
        KeyBinding::new("enter", Open, Some("PathQuickLook")),
        KeyBinding::new("escape", Escape, Some("PathQuickLook")),
        KeyBinding::new("up", Previous, Some("PathRows")),
        KeyBinding::new("down", Next, Some("PathRows")),
        KeyBinding::new("up", Previous, Some("PathArchive")),
        KeyBinding::new("down", Next, Some("PathArchive")),
        KeyBinding::new("enter", Open, Some("PathArchive")),
        KeyBinding::new("ctrl-a", SelectAll, Some("PathArchive")),
        KeyBinding::new("left", GridLeft, Some("PathGrid")),
        KeyBinding::new("right", GridRight, Some("PathGrid")),
        KeyBinding::new("f2", Rename, Some("PathRows")),
        KeyBinding::new("ctrl-shift-n", NewFolder, Some("Path")),
        KeyBinding::new("ctrl-a", SelectAll, Some("PathRows")),
        KeyBinding::new("ctrl-c", Copy, Some("PathRows")),
        KeyBinding::new("ctrl-x", Cut, Some("PathRows")),
        KeyBinding::new("ctrl-v", Paste, Some("PathRows")),
        KeyBinding::new("delete", Recycle, Some("PathRows")),
        KeyBinding::new("alt-enter", Properties, Some("PathRows")),
        KeyBinding::new("ctrl-shift-c", CopyPath, Some("PathRows")),
        KeyBinding::new("ctrl-shift-2", ToggleSplit, Some("Path")),
        KeyBinding::new("f6", OtherPane, Some("Path")),
        KeyBinding::new("alt-shift-c", CopyToPane, Some("PathRows")),
        KeyBinding::new("alt-shift-m", MoveToPane, Some("PathRows")),
        KeyBinding::new("escape", Escape, Some("Path")),
    ]);
}

enum Load {
    First(Vec<Entry>),
    Done(Result<Vec<Entry>, ListingError>),
}

struct FilePane {
    tabs: Vec<Tab>,
    active: usize,
    entries: Arc<[Entry]>,
    rows: Arc<[Entry]>,
    visible: Vec<usize>,
    sort: Sort,
    view: FileView,
    filter_task: Option<Task<()>>,
    selection: Selection,
    query: String,
    listing: Option<Arc<AtomicBool>>,
    loading: bool,
    listing_error: Option<String>,
    status: Option<String>,
    scroll: UniformListScrollHandle,
    archive: Option<ArchiveView>,
}

impl FilePane {
    fn new(path: PathBuf, sort: Sort, view: FileView) -> Self {
        Self {
            tabs: vec![Tab::new(path)],
            active: 0,
            entries: Arc::default(),
            rows: Arc::default(),
            visible: Vec::new(),
            sort,
            view,
            filter_task: None,
            selection: Selection::default(),
            query: String::new(),
            listing: None,
            loading: false,
            listing_error: None,
            status: None,
            scroll: UniformListScrollHandle::new(),
            archive: None,
        }
    }

    fn path(&self) -> &Path {
        self.tabs[self.active].path()
    }

    fn entry(&self, index: usize) -> Option<&Entry> {
        self.visible.get(index).map(|&index| &self.rows[index])
    }

    fn lead_index(&self) -> Option<usize> {
        let name = self.selection.lead()?;
        self.visible.iter().position(|&i| self.rows[i].name == name)
    }

    fn reset_scroll(&mut self, width: f32, density: Density) {
        self.scroll = UniformListScrollHandle::new();
        if let Some(index) = self.lead_index() {
            let row = self
                .view
                .grid(width, density.tile_width())
                .map_or(index, |grid| grid.row_for(index));
            self.scroll.scroll_to_item(row, ScrollStrategy::Top);
        }
    }

    fn selected_items(&self) -> impl Iterator<Item = &Entry> {
        self.visible.iter().filter_map(|&index| {
            let entry = &self.rows[index];
            self.selection.contains(&entry.name).then_some(entry)
        })
    }

    fn cancel_listing(&mut self) {
        if let Some(cancel) = self.listing.take() {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for FilePane {
    fn drop(&mut self) {
        self.cancel_listing();
    }
}

#[derive(Deserialize, Serialize)]
#[serde(default)]
struct Preferences {
    #[serde(alias = "acrylic")]
    mica: bool,
    preview_on: bool,
    show_hidden: bool,
    density: Density,
    sort: Sort,
    view: FileView,
    pins: Pins,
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
            density: Density::default(),
            sort: Sort::default(),
            view: FileView::Details,
            pins: Pins::default(),
        }
    }
}

enum Editor {
    NewFolder,
    Rename(PathBuf),
}

enum PreviewState {
    Idle,
    Loading,
    Ready(preview::Preview),
    Unavailable,
}

pub struct PathWindow {
    home: PathBuf,
    panes: Panes<FilePane>,
    show_hidden: bool,
    pins: Pins,
    shell_icons: ShellIcons,
    density: Density,
    busy: bool,
    preview_on: bool,
    preview: PreviewState,
    compact_preview_open: bool,
    quick_look: bool,
    preview_task: Option<Task<()>>,
    mica: bool,
    theme: NativeTheme,
    sidebar_width: Pixels,
    inspector_width: Pixels,
    context_menu: Option<Point<Pixels>>,
    installed: bool,
    folder_handler: Option<Result<bool, String>>,
    checking_folder_handler: bool,
    settings_writer: Option<SettingsWriter>,
    drives: Vec<(Drive, Option<VolumeSpace>)>,
    settings: bool,
    release: update::State,
    address: Entity<InputState>,
    query: Entity<InputState>,
    edit: Entity<InputState>,
    archive_password: Entity<InputState>,
    editor: Option<Editor>,
    editing_address: bool,
    rows_focus: FocusHandle,
    quick_look_focus: FocusHandle,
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
                            this.panes.active_mut().status =
                                Some("Не удалось сохранить настройки Path".into());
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
        let archive_password = cx.new(InputState::password);
        let (shell_icons, icon_results) = ShellIcons::new();
        cx.spawn(async move |entity, cx| {
            while let Ok(response) = icon_results.recv().await {
                if entity
                    .update(cx, |this, cx| {
                        this.shell_icons.receive(response);
                        while let Ok(response) = icon_results.try_recv() {
                            this.shell_icons.receive(response);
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
                            this.panes.active_mut().status =
                                Some("Введите полный путь к папке".into());
                            cx.notify();
                        }
                    }
                },
            ),
            cx.subscribe_in(&query, window, |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = input.read(cx).value().trim().to_owned();
                    if query != this.panes.active().query {
                        this.panes.active_mut().query = query;
                        this.refilter(this.panes.active_side(), cx);
                    }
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
            cx.subscribe_in(&archive_password, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Submit) {
                    this.submit_archive_password(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                this.theme = NativeTheme::new(window_scheme(window));
                cx.set_global(this.theme);
                apply_window_material(window, this.theme, this.mica);
                cx.notify();
            }),
        ];
        let mut this = Self {
            panes: Panes::new(FilePane::new(
                initial
                    .filter(|p| p.is_absolute())
                    .unwrap_or_else(|| home.clone()),
                defaults.sort,
                defaults.view,
            )),
            home,
            show_hidden: defaults.show_hidden,
            pins: defaults.pins,
            shell_icons,
            density: defaults.density,
            busy: false,
            preview_on: defaults.preview_on,
            preview: PreviewState::Idle,
            compact_preview_open: false,
            quick_look: false,
            preview_task: None,
            mica: defaults.mica,
            theme,
            sidebar_width: px(f32::from(theme.tokens.metrics.sidebar_width)),
            inspector_width: px(248.),
            context_menu: None,
            installed,
            folder_handler: None,
            checking_folder_handler: false,
            settings_writer,
            drives: Vec::new(),
            settings: false,
            release: update::State::Idle,
            address,
            query,
            edit,
            archive_password,
            editor: None,
            editing_address: false,
            rows_focus: cx.focus_handle(),
            quick_look_focus: cx.focus_handle(),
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
                            if let Some(tab) = this
                                .panes
                                .active()
                                .tabs
                                .iter()
                                .position(|tab| tab.path() == path)
                            {
                                this.panes.active_mut().active = tab;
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
        self.panes.active().path()
    }

    fn go(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.panes.active_mut();
        pane.tabs[pane.active].go(path);
        self.reload(window, cx);
    }

    fn step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        if delta < 0 && self.archive_up(window, cx) {
            return;
        }
        let pane = self.panes.active_mut();
        if pane.tabs[pane.active].step(delta) {
            self.reload(window, cx);
        }
    }

    fn up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.archive_up(window, cx) {
            return;
        }
        if let Some(parent) = self.path().parent().map(Path::to_owned) {
            self.go(parent, window, cx);
        }
    }

    fn add_tab(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.panes.active_mut();
        pane.active = pane.tabs.len();
        pane.tabs.push(Tab::new(path));
        self.reload(window, cx);
    }

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.panes.active_mut();
        if pane.tabs.len() == 1 || index >= pane.tabs.len() {
            return;
        }
        pane.tabs.remove(index);
        if index <= pane.active {
            pane.active = pane.active.saturating_sub(1);
            self.reload(window, cx);
        }
        cx.notify();
    }

    fn toggle_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = false;
        if self.panes.is_split() {
            let was_right = self.panes.active_side() == PaneSide::Right;
            self.panes.unsplit();
            if was_right {
                self.scan(PaneSide::Left, false, cx);
            }
        } else {
            let left = self.panes.active();
            let right = FilePane::new(left.path().to_owned(), left.sort, left.view);
            self.panes.split(right);
            self.scan(PaneSide::Right, true, cx);
        }
        self.sync_pane(window, cx);
    }

    fn activate_pane(&mut self, side: PaneSide, window: &mut Window, cx: &mut Context<Self>) {
        if self.panes.activate(side) {
            self.sync_pane(window, cx);
        }
    }

    fn sync_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.editor = None;
        self.editing_address = false;
        self.compact_preview_open = false;
        self.quick_look = false;
        let query = self.panes.active().query.clone();
        self.query
            .update(cx, |state, cx| state.set_value(query, window, cx));
        window.focus(&self.rows_focus, cx);
        self.focus_archive_password(window, cx);
        self.update_preview(cx);
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shell_icons.refresh();
        self.panes.active_mut().query.clear();
        self.settings = false;
        self.scan(self.panes.active_side(), true, cx);
        self.sync_pane(window, cx);
    }

    fn scan(&mut self, side: PaneSide, reset: bool, cx: &mut Context<Self>) {
        let Some(pane) = self.panes.get_mut(side) else {
            return;
        };
        pane.cancel_listing();
        let cancel = Arc::new(AtomicBool::new(false));
        pane.listing = Some(cancel.clone());
        pane.loading = true;
        pane.listing_error = None;
        pane.status = None;
        pane.filter_task = None;
        if reset {
            pane.archive = None;
            pane.entries = Arc::default();
            pane.rows = Arc::default();
            pane.visible.clear();
            pane.selection.clear();
            pane.scroll = UniformListScrollHandle::new();
        }

        let path = pane.path().to_owned();
        let (send, receive) = async_channel::bounded(2);
        let worker_cancel = cancel.clone();
        std::thread::spawn(move || {
            let mut rows = Vec::new();
            let result = native_fs::scan(
                &path,
                512,
                || worker_cancel.load(Ordering::Relaxed),
                |batch| {
                    if reset
                        && rows.is_empty()
                        && batch.len() == 512
                        && !worker_cancel.load(Ordering::Relaxed)
                    {
                        let mut first = batch.clone();
                        native_fs::sort_by_name(&mut first);
                        let _ = send.try_send(Load::First(first));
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
                if entity
                    .update(cx, |this, cx| {
                        let Some(pane) = this.panes.get_mut(side) else {
                            return;
                        };
                        if !pane
                            .listing
                            .as_ref()
                            .is_some_and(|job| Arc::ptr_eq(job, &cancel))
                        {
                            return;
                        }
                        match update {
                            Load::First(rows) | Load::Done(Ok(rows)) => pane.entries = rows.into(),
                            Load::Done(Err(error)) => {
                                pane.entries = Arc::default();
                                pane.listing_error = Some(listing_error(error));
                            }
                        }
                        pane.loading = !done;
                        this.refilter(side, cx);
                    })
                    .is_err()
                    || done
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn refilter(&mut self, side: PaneSide, cx: &mut Context<Self>) {
        let Some(pane) = self.panes.get_mut(side) else {
            return;
        };
        pane.filter_task = None;
        let entries = pane.entries.clone();
        let query = pane.query.clone();
        let hidden = self.show_hidden;
        let sort = pane.sort;
        if entries.len() < 2048 {
            let visible = visible_order(&entries, &query, hidden, sort);
            self.apply_filter(side, entries, visible, cx);
            return;
        }
        let task = cx.background_spawn(async move {
            let visible = visible_order(&entries, &query, hidden, sort);
            (entries, visible)
        });
        pane.filter_task = Some(cx.spawn(async move |entity, cx| {
            let (entries, visible) = task.await;
            let _ = entity.update(cx, |this, cx| this.apply_filter(side, entries, visible, cx));
        }));
        cx.notify();
    }

    fn apply_filter(
        &mut self,
        side: PaneSide,
        entries: Arc<[Entry]>,
        visible: Vec<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.panes.get_mut(side) else {
            return;
        };
        pane.rows = entries;
        pane.visible = visible;
        let previous_count = pane.selection.len();
        pane.selection
            .retain_visible(pane.visible.iter().map(|&i| pane.rows[i].name.as_os_str()));
        if pane.selection.len() != previous_count && self.panes.active_side() == side {
            self.update_preview(cx);
        } else {
            cx.notify();
        }
    }

    fn sort_by_column(&mut self, column: SortColumn, cx: &mut Context<Self>) {
        let pane = self.panes.active_mut();
        pane.sort = pane.sort.click(column);
        self.refilter(self.panes.active_side(), cx);
        self.save_preferences();
    }

    fn selected_entry(&self) -> Option<&Entry> {
        let pane = self.panes.active();
        let name = pane.selection.lead()?;
        pane.rows.iter().find(|entry| entry.name == name)
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.select_mode(index, SelectionMode::Replace, cx);
    }

    fn select_mode(&mut self, index: usize, mode: SelectionMode, cx: &mut Context<Self>) {
        let pane = self.panes.active_mut();
        pane.selection.choose(
            index,
            pane.visible.iter().map(|&i| pane.rows[i].name.as_os_str()),
            mode,
        );
        self.update_preview(cx);
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        let pane = self.panes.active_mut();
        pane.selection
            .all(pane.visible.iter().map(|&i| &pane.rows[i].name));
        self.update_preview(cx);
    }

    fn preview_path(&self) -> Option<PathBuf> {
        if self.panes.active().selection.len() != 1 {
            return None;
        }
        let entry = self.selected_entry()?;
        if entry.is_dir() || entry.is_cloud_placeholder() {
            return None;
        }
        let path = self.path().join(&entry.name);
        preview::supported(&path).then_some(path)
    }

    fn toggle_quick_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quick_look {
            self.close_quick_look(window, cx);
            return;
        }
        if self.preview_path().is_none() {
            return;
        }
        self.context_menu = None;
        self.quick_look = true;
        window.focus(&self.quick_look_focus, cx);
        if !matches!(self.preview, PreviewState::Ready(_)) {
            self.update_preview(cx);
        }
        cx.notify();
    }

    fn close_quick_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.quick_look = false;
        window.focus(&self.rows_focus, cx);
        if !self.preview_on && !self.compact_preview_open {
            self.update_preview(cx);
        }
        cx.notify();
    }

    fn update_preview(&mut self, cx: &mut Context<Self>) {
        self.preview_task = None;
        self.preview = PreviewState::Idle;
        cx.notify();
        if !(self.preview_on || self.compact_preview_open || self.quick_look) {
            return;
        }
        let Some(path) = self.preview_path() else {
            return;
        };
        self.preview = PreviewState::Loading;
        let executor = cx.background_executor().clone();
        let quick_look = self.quick_look;
        self.preview_task = Some(cx.spawn(async move |entity, cx| {
            if !quick_look {
                executor.timer(Duration::from_millis(70)).await;
            }
            let content = executor.spawn(async move { preview::load(&path) }).await;
            let _ = entity.update(cx, |this, cx| {
                this.preview = content.map_or(PreviewState::Unavailable, PreviewState::Ready);
                cx.notify();
            });
        }));
    }

    fn move_selection(&mut self, delta: isize, columns: usize, cx: &mut Context<Self>) {
        let pane = self.panes.active();
        if pane.visible.is_empty() {
            return;
        }
        let index = pane
            .lead_index()
            .map_or(0, |i| i.saturating_add_signed(delta))
            .min(pane.visible.len() - 1);
        self.select(index, cx);
        self.panes
            .active()
            .scroll
            .scroll_to_item(index / columns, ScrollStrategy::Nearest);
    }

    fn open_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        let path = self.path().join(&entry.name);
        if entry.is_dir() {
            self.go(path, window, cx);
        } else if archive::known_extension(&path) {
            self.open_archive(path, window, cx);
        } else {
            let task = cx.background_spawn(async move { shell_open(&path) });
            cx.spawn(async move |entity, cx| {
                if !task.await {
                    let _ = entity.update(cx, |this, cx| {
                        this.panes.active_mut().status =
                            Some("Windows не удалось открыть файл".into());
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    fn open_archive(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.panes.active_side();
        let pane = self.panes.active_mut();
        pane.status = None;
        pane.archive = Some(ArchiveView::new(path));
        self.context_menu = None;
        self.compact_preview_open = false;
        self.read_archive(side, None, window, cx);
    }

    fn read_archive(
        &mut self,
        side: PaneSide,
        password: Option<ArchivePassword>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self
            .panes
            .get_mut(side)
            .and_then(|pane| pane.archive.as_mut())
        else {
            return;
        };
        let path = view.path.clone();
        let id = view.open_id.clone();
        view.error = None;
        let worker_password = password.clone();
        let task = cx.background_spawn(async move {
            archive::list_archive(&path, worker_password.as_ref().map(|p| p.as_str()))
        });
        cx.spawn_in(window, async move |entity, cx| {
            let result = task.await;
            let _ = entity.update_in(cx, |this, window, cx| {
                if let Some(view) = this
                    .panes
                    .get_mut(side)
                    .and_then(|pane| pane.archive.as_mut())
                    && Arc::ptr_eq(&view.open_id, &id)
                {
                    match result {
                        Ok(index) => {
                            view.index = Some(index);
                            view.password = password;
                        }
                        Err(ArchiveError::Message(error)) => view.error = Some(error),
                        Err(ArchiveError::Password(error)) => {
                            view.password = None;
                            view.prompt = Some(PasswordPrompt {
                                action: ArchiveAction::Read,
                                error,
                            });
                            if this.panes.active_side() == side {
                                this.focus_archive_password(window, cx);
                            }
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn archive_up(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(view) = &mut self.panes.active_mut().archive {
            if !view.up() {
                self.close_archive(self.panes.active_side(), window, cx);
            } else {
                cx.notify();
            }
            return true;
        }
        false
    }

    fn close_archive(&mut self, side: PaneSide, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pane) = self.panes.get_mut(side) {
            pane.archive = None;
            self.activate_pane(side, window, cx);
            window.focus(&self.rows_focus, cx);
            self.focus_archive_password(window, cx);
            cx.notify();
        }
    }

    fn unpack_archive(
        &mut self,
        side: PaneSide,
        only_selected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.panes.get(side).and_then(|pane| pane.archive.as_ref()) else {
            return;
        };
        let selected = if only_selected {
            let paths = view.selected_paths();
            if paths.is_empty() {
                return;
            }
            paths
        } else {
            Vec::new()
        };
        self.extract_archive_selection(side, selected, view.password.clone(), window, cx);
    }

    fn extract_archive_selection(
        &mut self,
        side: PaneSide,
        selected: Vec<String>,
        password: Option<ArchivePassword>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.panes.get_mut(side) else {
            return;
        };
        let destination = pane.path().to_owned();
        let Some(view) = pane.archive.as_mut().filter(|view| {
            view.index.is_some() && view.extraction.is_none() && view.prompt.is_none()
        }) else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        view.extraction = Some(cancel.clone());
        view.error = None;
        pane.status = None;
        let path = view.path.clone();
        let open_id = view.open_id.clone();
        let worker_destination = destination.clone();
        let worker_password = password.clone();
        let worker_selected = selected.clone();
        let task = cx.background_spawn(async move {
            archive::extract_archive(
                &path,
                &worker_destination,
                &worker_selected,
                worker_password.as_ref().map(|p| p.as_str()),
                &cancel,
            )
        });
        cx.spawn_in(window, async move |entity, cx| {
            let result = task.await;
            let _ = entity.update_in(cx, |this, window, cx| {
                if result.is_ok() {
                    this.refresh_folder(&destination, cx);
                }
                let active = this.panes.active_side() == side;
                if let Some(pane) = this.panes.get_mut(side) {
                    if let Some(view) = pane
                        .archive
                        .as_mut()
                        .filter(|view| Arc::ptr_eq(&view.open_id, &open_id))
                    {
                        view.extraction = None;
                        match result {
                            Ok(target) => {
                                view.password = password;
                                pane.status =
                                    Some(format!("Файлы распакованы в «{}»", title(&target)));
                            }
                            Err(ArchiveError::Message(error)) => view.error = Some(error),
                            Err(ArchiveError::Password(error)) => {
                                view.password = None;
                                view.prompt = Some(PasswordPrompt {
                                    action: ArchiveAction::Extract(selected),
                                    error,
                                });
                                if active {
                                    this.focus_archive_password(window, cx);
                                }
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn focus_archive_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let show = self
            .panes
            .active()
            .archive
            .as_ref()
            .is_some_and(|view| view.prompt.is_some());
        self.archive_password.update(cx, |input, cx| {
            input.set_value("", window, cx);
            if show {
                input.focus(window, cx);
            }
        });
    }

    fn submit_archive_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self
            .archive_password
            .update(cx, |input, cx| input.take_password(window, cx));
        if value.is_empty() {
            return;
        }
        let side = self.panes.active_side();
        let Some(prompt) = self
            .panes
            .active_mut()
            .archive
            .as_mut()
            .and_then(|view| view.prompt.take())
        else {
            return;
        };
        window.focus(&self.rows_focus, cx);
        let password = Some(Arc::new(value));
        match prompt.action {
            ArchiveAction::Read => self.read_archive(side, password, window, cx),
            ArchiveAction::Extract(selected) => {
                self.extract_archive_selection(side, selected, password, window, cx)
            }
        }
    }

    fn dismiss_archive_password(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(prompt) = self
            .panes
            .active_mut()
            .archive
            .as_mut()
            .and_then(|view| view.prompt.take())
        else {
            return false;
        };
        if matches!(prompt.action, ArchiveAction::Read) {
            self.close_archive(self.panes.active_side(), window, cx);
        } else {
            self.focus_archive_password(window, cx);
            window.focus(&self.rows_focus, cx);
            cx.notify();
        }
        true
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        self.panes
            .active()
            .selection
            .iter()
            .map(|name| self.path().join(name))
            .collect()
    }

    fn pin_target(&self) -> Option<PathBuf> {
        match self.panes.active().selection.len() {
            0 => Some(self.path().to_owned()),
            1 => self
                .selected_entry()
                .filter(|entry| entry.is_dir())
                .map(|entry| self.path().join(&entry.name)),
            _ => None,
        }
    }

    fn toggle_pin(&mut self, path: &Path, cx: &mut Context<Self>) {
        let pinned = self.pins.toggle(path);
        self.save_preferences();
        self.panes.active_mut().status = Some(
            if pinned {
                "Папка закреплена"
            } else {
                "Папка откреплена"
            }
            .into(),
        );
        cx.notify();
    }

    fn copy_paths(&mut self, cx: &mut Context<Self>) {
        let mut paths = self.selected_paths();
        if paths.is_empty() {
            paths.push(self.path().to_owned());
        }
        let text = paths
            .iter()
            .map(|path| path.to_string_lossy())
            .collect::<Vec<_>>()
            .join("\r\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.panes.active_mut().status = Some(if paths.len() == 1 {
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
        self.panes.active_mut().status = Some(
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
                self.panes.active_mut().status = Some(match other {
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

    fn transfer_to_peer(
        &mut self,
        operation: file_ops::Operation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.transfer_to_side(
            self.panes.active_side().other(),
            operation,
            self.selected_paths(),
            window,
            cx,
        );
    }

    fn transfer_to_side(
        &mut self,
        side: PaneSide,
        operation: file_ops::Operation,
        files: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.panes.get(side) else {
            return;
        };
        let target = pane.path().to_owned();
        if pane.archive.is_none() && valid_transfer(&files, &target) {
            self.file_operation(operation, files, target, window, cx);
        }
    }

    fn drop_files(
        &mut self,
        side: PaneSide,
        operation: file_ops::Operation,
        files: Vec<PathBuf>,
        target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.panes.get(side) else {
            return;
        };
        if pane.archive.is_some()
            || (target != pane.path() && target.parent() != Some(pane.path()))
            || !valid_transfer(&files, &target)
        {
            return;
        }
        self.activate_pane(side, window, cx);
        self.file_operation(operation, files, target, window, cx);
    }

    fn refresh_folder(&mut self, path: &Path, cx: &mut Context<Self>) {
        for side in [PaneSide::Left, PaneSide::Right] {
            if self.panes.get(side).is_some_and(|pane| pane.path() == path) {
                self.scan(side, false, cx);
            }
        }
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
        self.busy = true;
        self.panes.active_mut().status = Some(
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
        std::thread::spawn(move || {
            let mut changed = HashSet::new();
            if operation != file_ops::Operation::Copy {
                changed.extend(
                    paths
                        .iter()
                        .filter_map(|path| path.parent().map(Path::to_owned)),
                );
            }
            let result = file_ops::run(owner, operation, &paths, &destination);
            if operation != file_ops::Operation::Recycle {
                changed.insert(destination);
            }
            let _ = send.send_blocking((changed, result));
        });
        cx.spawn_in(window, async move |entity, cx| {
            let (changed, result) = receive
                .recv()
                .await
                .unwrap_or_else(|_| (HashSet::new(), Ok("Операция прервана".into())));
            let _ = entity.update_in(cx, |this, _, cx| {
                this.busy = false;
                for path in changed {
                    this.refresh_folder(&path, cx);
                }
                this.panes.active_mut().status =
                    Some(result.unwrap_or_else(|error| format!("Операция не выполнена ({error})")));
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
                    this.panes.active_mut().status =
                        Some(format!("Не удалось открыть свойства ({error})"));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn set_density(&mut self, density: Density, width: f32, cx: &mut Context<Self>) {
        if self.density != density {
            self.density = density;
            for side in [PaneSide::Left, PaneSide::Right] {
                if let Some(pane) = self.panes.get_mut(side) {
                    pane.reset_scroll(width, density);
                }
            }
            self.save_preferences();
            cx.notify();
        }
    }

    fn toggle_file_view(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.panes.active_mut();
        pane.view = pane.view.toggled();
        pane.reset_scroll(width, self.density);
        window.focus(&self.rows_focus, cx);
        self.save_preferences();
        cx.notify();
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
        if self.panes.active().archive.is_some() {
            return;
        }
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
            self.panes.active_mut().status = Some("Введите допустимое имя файла или папки".into());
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
                            this.panes.active_mut().status =
                                Some(format!("Операция не выполнена ({error})"));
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

    fn folder_handler(&mut self, enable: Option<bool>, cx: &mut Context<Self>) {
        if !self.installed || self.checking_folder_handler {
            return;
        }
        self.checking_folder_handler = true;
        let task = cx.background_spawn(async move {
            let exe = std::env::current_exe().map_err(|error| error.to_string())?;
            if let Some(enable) = enable {
                folder_launch::change_user_handler(&exe, enable)
                    .map_err(|error| error.to_string())?;
            }
            folder_launch::USER
                .is_enabled(&exe)
                .map_err(|error| error.to_string())
        });
        cx.spawn(async move |entity, cx| {
            let state = task.await;
            let _ = entity.update(cx, |this, cx| {
                this.checking_folder_handler = false;
                this.folder_handler = Some(state);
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
            show_hidden: self.show_hidden,
            density: self.density,
            sort: self.panes.active().sort,
            view: self.panes.active().view,
            pins: self.pins.clone(),
        };
        if writer.send.try_send(data).is_err() {
            self.panes.active_mut().status = Some("Не удалось сохранить настройки Path".into());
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

fn listing_error(error: ListingError) -> String {
    match error {
        ListingError::Cancelled => "Открытие папки отменено".into(),
        ListingError::Io(error) if error.kind() == std::io::ErrorKind::NotFound => {
            "Папка не найдена".into()
        }
        ListingError::Io(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            "Нет доступа к папке".into()
        }
        ListingError::Io(error) => format!("Не удалось открыть папку ({error})"),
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
