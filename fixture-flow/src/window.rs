use super::*;
use native_bridge::{
    instance::SingleInstance,
    window::{WindowChrome, apply_chrome},
};
use raw_window_handle::{
    HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
};
use std::{
    cell::RefCell,
    mem::zeroed,
    num::NonZeroIsize,
    ptr::{null, null_mut},
    sync::mpsc,
    time::Duration,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    w,
};
use wry::{WebView, WebViewBuilder, WebViewBuilderExtWindows};
struct Host(NonZeroIsize);
impl HasWindowHandle for Host {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        Ok(unsafe {
            WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(self.0)))
        })
    }
}
thread_local! {static VIEW:RefCell<Option<WebView>>=const{RefCell::new(None)};}
const COMPACT: u32 = WM_APP + 29;
const UPDATE: u32 = WM_APP + 28;
const CLASS: *const u16 = w!("native.flow.window");
fn resize(hwnd: HWND) {
    VIEW.with_borrow(|slot| {
        if let Some(view) = slot {
            let mut rect = RECT::default();
            unsafe {
                GetClientRect(hwnd, &mut rect);
            }
            let _ = view.set_bounds(wry::Rect {
                position: wry::dpi::PhysicalPosition::new(0, 0).into(),
                size: wry::dpi::PhysicalSize::new(
                    rect.right.max(1) as u32,
                    rect.bottom.max(1) as u32,
                )
                .into(),
            });
        }
    });
}
fn chrome(hwnd: HWND) {
    let _ = apply_chrome(
        hwnd as isize,
        WindowChrome {
            dark_mode: native_bridge::theme::detect_system_theme()
                == native_bridge::theme::SystemTheme::Dark,
            ..Default::default()
        },
    );
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            COMPACT => {
                let small = wp != 0;
                let scale = GetDpiForWindow(hwnd) as i32;
                let (w, h) = if small { (426, 212) } else { (704, 524) };
                SetWindowPos(
                    hwnd,
                    if small { HWND_TOPMOST } else { HWND_NOTOPMOST },
                    0,
                    0,
                    w * scale / 96,
                    h * scale / 96,
                    SWP_NOMOVE | SWP_NOACTIVATE,
                );
                0
            }
            WM_SIZE => {
                resize(hwnd);
                0
            }
            WM_DPICHANGED => {
                let r = &*(lp as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                0
            }
            WM_SETTINGCHANGE => {
                chrome(hwnd);
                0
            }
            WM_GETMINMAXINFO => {
                let info = &mut *(lp as *mut MINMAXINFO);
                info.ptMinTrackSize = POINT { x: 380, y: 186 };
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
pub fn run(queue: Queue) -> Result<(), Box<dyn std::error::Error>> {
    let _guard = match SingleInstance::acquire(&ID[7..]) {
        Ok(g) => g,
        Err(native_bridge::instance::InstanceError::AlreadyRunning) => {
            unsafe {
                let old = FindWindowW(CLASS, null());
                if !old.is_null() {
                    ShowWindow(old, SW_RESTORE);
                    SetForegroundWindow(old);
                }
            }
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    };
    let runner = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(queue.0.join("worker.lock"))?;
    runner.try_lock()?;
    queue.recover()?;
    let hwnd = unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let module = GetModuleHandleW(null());
        let spec = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: module,
            hIcon: LoadIconW(module, 1usize as _),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: CLASS,
            ..zeroed()
        };
        if RegisterClassW(&spec) == 0 {
            return Err(io::Error::last_os_error().into());
        }
        let dpi = GetDpiForSystem() as i32;
        let (width, height) = (704, 524);
        CreateWindowExW(
            0,
            CLASS,
            w!("native. / Flow"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            width * dpi / 96,
            height * dpi / 96,
            null_mut(),
            null_mut(),
            module,
            null(),
        )
    };
    let host = Host(NonZeroIsize::new(hwnd as isize).ok_or_else(io::Error::last_os_error)?);
    chrome(hwnd);
    let (send, events) = mpsc::sync_channel::<Command>(16);
    let (publish, updates) = mpsc::sync_channel::<String>(8);
    let target = hwnd as usize;
    let mut ctx = wry::WebContext::new(Some(
        std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
            .join("native")
            .join(ID)
            .join("webview"),
    ));
    let html = include_str!("../ui/index.html")
        .replace("__TOKENS__", include_str!("../ui/native-ui.v2.css"))
        .replace("__STYLE__", include_str!("../ui/style.css"))
        .replace("__SCRIPT__", include_str!("../ui/script.js"))
        .replace("__ID__", ID);
    let drops = queue.clone();
    let errors = send.clone();
    let view = WebViewBuilder::new_with_web_context(&mut ctx)
        .with_html(html)
        .with_browser_accelerator_keys(false)
        .with_default_context_menus(false)
        .with_devtools(false)
        .with_navigation_handler(|s| s == "about:blank" || s.starts_with("data:text/html"))
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_drag_drop_handler(move |event| {
            if let wry::DragDropEvent::Drop { paths, .. } = event
                && drops.offer(paths, None).is_err()
            {
                let _ = errors.try_send(Command::InvalidDrop);
            }
            true
        })
        .with_ipc_handler(move |req| {
            if req.body().len() < 1024
                && let Ok(cmd) = serde_json::from_str(req.body())
            {
                let _ = send.try_send(cmd);
            }
        })
        .build_as_child(&host)?;
    VIEW.with_borrow_mut(|slot| *slot = Some(view));
    resize(hwnd);
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
    }
    let stop = Arc::new(AtomicBool::new(false));
    let end = stop.clone();
    let worker_queue = queue.clone();
    let worker = std::thread::spawn(move || {
        let _lock = runner;
        while !end.load(Ordering::Relaxed) {
            match worker_queue.step(&end) {
                Ok(true) => continue,
                Ok(false) => std::thread::sleep(Duration::from_millis(220)),
                Err(_) => std::thread::sleep(Duration::from_secs(1)),
            }
        }
    });
    let closed = stop.clone();
    std::thread::spawn(move || {
        let mut draft = Draft::default();
        let mut last = String::new();
        let mut current = None;
        let mut awaiting_reset = false;
        let mut message = String::new();
        while !closed.load(Ordering::Relaxed) {
            let mut changed = false;
            match events.recv_timeout(Duration::from_millis(270)) {
                Ok(cmd) => {
                    changed = true;
                    if matches!(&cmd, Command::Reset) {
                        awaiting_reset = false;
                    }
                    let submitted = matches!(&cmd, Command::Submit { .. });
                    message = draft
                        .perform(&queue, cmd, target)
                        .unwrap_or_else(|e| e.to_string());
                    if submitted && draft.sources.is_empty() {
                        awaiting_reset = true;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if draft.offer.is_none()
                && draft.sources.is_empty()
                && draft.destination.is_none()
                && !awaiting_reset
            {
                match queue.next_offer() {
                    Ok(Some(offer)) => {
                        message.clear();
                        draft = Draft {
                            offer: Some(offer.id),
                            sources: offer.sources,
                            destination: offer.destination,
                        };
                        changed = true;
                    }
                    Ok(None) => {}
                    Err(e) => message = e.to_string(),
                }
            }
            let jobs = match queue.list() {
                Ok(j) => j,
                Err(e) => {
                    message = e.to_string();
                    vec![]
                }
            };
            let _ = queue.publish_current(&jobs, &mut current);
            let path_enabled = native_contracts::runtime::Catalog::current().is_ok_and(|c| {
                c.enabled(ID) && c.resolve("native.path", Some("path.folder.open")).is_ok()
            });
            let views=jobs.iter().filter(|j|!j.terminal()).chain(jobs.iter().rev().filter(|j|j.terminal()).take(100))
                .map(|j|serde_json::json!({"id":j.id,"mode":j.spec.mode,"source":j.spec.sources.first(),"count":j.spec.sources.len(),"destination":j.spec.destination,
                "sender":j.spec.sender,"canMerge":j.can_merge,"review":j.review,"archived":j.archived,"progress":j.progress(),"current":j.current,"error":j.message,"created":j.created,"speed":j.speed,"files":j.files}))
                .collect::<Vec<_>>();
            let payload=serde_json::json!({"apps":views,"path":path_enabled,"draft":draft,"limit":queue.limit(),"message":message}).to_string();
            if !changed && last == payload {
                continue;
            }
            if publish.send(format!("window.render({payload})")).is_err() {
                break;
            }
            last = payload;
            unsafe {
                PostMessageW(target as HWND, UPDATE, 0, 0);
            }
        }
    });
    unsafe {
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.hwnd == hwnd && msg.message == UPDATE {
                while let Ok(js) = updates.try_recv() {
                    VIEW.with_borrow(|slot| {
                        if let Some(v) = slot {
                            let _ = v.evaluate_script(&js);
                        }
                    });
                }
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    stop.store(true, Ordering::Relaxed);
    let _ = worker.join();
    VIEW.with_borrow_mut(Option::take);
    Ok(())
}

use native_contracts::{ConflictPolicy, TransferMode};
use native_flow::{Spec, uid};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    Refresh,
    InvalidDrop,
    Files,
    Folder,
    Paste,
    Destination,
    Reset,
    Compact {
        enabled: bool,
    },
    Clear,
    Open {
        id: String,
    },
    Limit {
        value: u64,
    },
    Update {
        id: String,
        action: String,
    },
    Submit {
        mode: TransferMode,
        conflict: ConflictPolicy,
    },
}

#[derive(Default, Serialize)]
struct Draft {
    offer: Option<String>,
    sources: Vec<PathBuf>,
    destination: Option<PathBuf>,
}
impl Draft {
    fn perform(&mut self, q: &Queue, cmd: Command, target: usize) -> io::Result<String> {
        match cmd {
            Command::Refresh => {}
            Command::InvalidDrop => {
                return Err(io::Error::other("Не удалось добавить выделенные объекты"));
            }
            Command::Reset => *self = Self::default(),
            Command::Clear => q.clear_history()?,
            Command::Compact { enabled } => unsafe {
                PostMessageW(target as HWND, COMPACT, enabled as usize, 0);
            },
            Command::Open { id } => {
                let folder = q.read(&id)?.spec.destination;
                if !folder.is_dir() {
                    return Err(io::ErrorKind::NotFound.into());
                }
                use native_contracts::{
                    Action,
                    runtime::{Catalog, request},
                };
                if let Ok(c) = Catalog::current()
                    && c.enabled(ID)
                    && let Ok(req) = request(
                        ID,
                        Action::OpenFolder {
                            folder: folder.to_string_lossy().into_owned(),
                        },
                    )
                    && c.dispatch(&req).is_ok()
                {
                    return Ok(String::new());
                }
                let root = std::env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?;
                let _child = std::process::Command::new(PathBuf::from(root).join("explorer.exe"))
                    .arg(folder)
                    .spawn()?;
            }
            Command::Files => {
                if let Some(files) = rfd::FileDialog::new()
                    .set_title("Выберите файлы")
                    .pick_files()
                {
                    self.sources = files
                }
            }
            Command::Folder => {
                if let Some(files) = rfd::FileDialog::new()
                    .set_title("Что передать")
                    .pick_folders()
                {
                    self.sources = files
                }
            }
            Command::Paste => self.sources = clipboard_files()?,
            Command::Destination => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Папка назначения")
                    .pick_folder()
                {
                    self.destination = Some(path)
                }
            }
            Command::Limit { value } => q.set_limit(value)?,
            Command::Update { id, action } => q.control(&id, &action)?,
            Command::Submit { mode, conflict } => {
                let spec = Spec {
                    mode,
                    conflict,
                    sources: self.sources.clone(),
                    destination: self
                        .destination
                        .clone()
                        .ok_or_else(|| io::Error::other("Выберите папку назначения"))?,
                    sender: ID.into(),
                };
                q.submit(uid(), spec)?;
                *self = Self::default();
                return Ok("Задание добавлено в очередь".into());
            }
        }
        Ok(String::new())
    }
}

pub(super) fn clipboard_files() -> io::Result<Vec<PathBuf>> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::{
        System::{
            DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard},
            Ole::CF_HDROP,
        },
        UI::Shell::DragQueryFileW,
    };
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
            }
        }
    }
    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return Err(io::Error::last_os_error());
        }
        let _guard = Guard;
        let h = GetClipboardData(CF_HDROP as u32);
        if h.is_null() {
            return Err(io::Error::other(
                "Скопируйте файлы или папки в буфер обмена",
            ));
        }
        let count = DragQueryFileW(h, u32::MAX, null_mut(), 0);
        if !(1..=4096).contains(&count) {
            return Err(io::Error::other("Выберите от 1 до 4096 объектов"));
        }
        let mut paths = Vec::new();
        for index in 0..count {
            let size = DragQueryFileW(h, index, null_mut(), 0);
            if !(1..=32767).contains(&size) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mut data = vec![0; size as usize + 1];
            if DragQueryFileW(h, index, data.as_mut_ptr(), size + 1) != size {
                return Err(io::ErrorKind::InvalidData.into());
            }
            paths.push(PathBuf::from(OsString::from_wide(&data[..size as usize])));
        }
        Ok(paths)
    }
}
