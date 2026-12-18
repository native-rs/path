//! Shell icon overlays: the marks sync and version-control programs put on icons in Explorer (Google Drive's tick, OneDrive's
//! cloud, TortoiseGit's states, Dropbox, ...). A user on Discord, 2026-11-20: "Enable overlay/status icons (from Google Drive,
//! TortoiseGit, etc.) so they appear as in Windows Explorer."
//!
//! Each program registers an overlay handler (`IShellIconOverlayIdentifier`) under
//! `HKLM\...\Explorer\ShellIconOverlayIdentifiers`. Explorer asks the folder (`IShellIconOverlay` of its `IShellFolder`), which asks the
//! shell's overlay manager: it loads the handlers, keeps Windows' limit of 15 in the registry's order, and answers with the index of
//! the overlay's picture in the system image list. That picture is icon-sized with the mark in its corner: it is drawn over the item's
//! icon at the same size. The folder's answer has the shortcut arrow too, which rustyfiles draws itself (the caller skips links).
//!
//! The handlers are the programs' own DLLs, loaded into this process as Explorer loads them into its own. They are asked on one
//! thread of their own (an STA, as in Explorer), never the UI thread: a handler that asks its service over a pipe can take a while,
//! and one folder's questions wait for the previous folder's to stop (`cancel`).

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    IShellFolder, IShellIconOverlay, OI_DEFAULT, SHBindToObject, SHGetImageList, SHIL_EXTRALARGE, SHIL_JUMBO, SHIL_LARGE, SHIL_SMALL,
    SHParseDisplayName,
};
use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;
use windows::core::{Interface, PCWSTR};

use crate::thumbs::Bgra;

type Job = Box<dyn FnOnce() + Send>;

fn worker() -> &'static Mutex<mpsc::Sender<Job>> {
    static WORKER: OnceLock<Mutex<mpsc::Sender<Job>>> = OnceLock::new();
    WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        let _ = std::thread::Builder::new().name("overlays".into()).spawn(move || {
            // SAFETY: COM is set up once for this thread, which lives as long as the process.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            for job in rx {
                job();
            }
        });
        Mutex::new(tx)
    })
}

/// Runs `f` on the overlay thread and waits for its answer (`None` when the thread is gone).
fn on_worker<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    let (tx, rx) = mpsc::sync_channel(1);
    worker()
        .lock()
        .send(Box::new(move || {
            let _ = tx.send(f());
        }))
        .ok()?;
    rx.recv().ok()
}

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// A shell item id list from the shell's allocator, freed on drop.
struct Pidl(*mut ITEMIDLIST);

impl Drop for Pidl {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the list came from the shell's task allocator and is freed once.
            unsafe { CoTaskMemFree(Some(self.0 as *const _)) }
        }
    }
}

/// The folder `dir` and its overlay interface (`None` for a folder that has none, like a phone's).
fn overlay_folder(dir: &Path) -> Option<(IShellFolder, IShellIconOverlay)> {
    let w = wide(dir.as_os_str());
    let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
    // SAFETY: `w` is NUL-terminated; the list is owned by `Pidl` from here.
    unsafe { SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut pidl, 0, None).ok()? };
    let pidl = Pidl(pidl);
    // SAFETY: `pidl` is a valid absolute list for the call.
    let folder: IShellFolder = unsafe { SHBindToObject(None, pidl.0, None).ok()? };
    let overlay = folder.cast::<IShellIconOverlay>().ok()?;
    Some((folder, overlay))
}

/// One result per requested name, in order (a cancellation may truncate the list).
/// Ok(None) is a real no-icon reply; an invalid PIDL/item lookup/failed provider is
/// Err and cannot enter the negative cache. None outside the list means the batch
/// could not bind or its worker failed. Blocking: never call on the UI thread.
pub fn probe(dir: &Path, names: Vec<String>, cancel: Arc<AtomicBool>) -> Option<Vec<Result<Option<i32>, ()>>> {
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let dir = dir.to_path_buf();
    on_worker(move || {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let (folder, overlay) = overlay_folder(&dir)?;
        let mut out = Vec::with_capacity(names.len());
        for name in names {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let mut w = wide(std::ffi::OsStr::new(&name));
            let mut child: *mut ITEMIDLIST = std::ptr::null_mut();
            // SAFETY: name is NUL-terminated, writable and alive until the call returns.
            let parsed = unsafe { folder.ParseDisplayName(windows::Win32::Foundation::HWND::default(), None, windows::core::PWSTR(w.as_mut_ptr()), None, &mut child, std::ptr::null_mut()) };
            let child = Pidl(child);
            if parsed.is_err() || child.0.is_null() {
                out.push(Err(()));
                continue;
            }
            let mut index = OI_DEFAULT as i32;
            // SAFETY: child list is relative to folder and index is writable.
            // Windows presents S_FALSE as Ok(()) and leaves the default no-icon index.
            let result = unsafe { overlay.GetOverlayIconIndex(child.0, &mut index) };
            out.push(result.map(|()| (index > 0).then_some(index)).map_err(|_| ()));
        }
        Some(out)
    }).flatten()
}

/// Compatibility: return only positively identified overlays.
pub fn indexes(dir: &Path, names: Vec<String>, cancel: Arc<AtomicBool>) -> Vec<(String, i32)> {
    let found = probe(dir, names.clone(), cancel).unwrap_or_default();
    names.into_iter().zip(found).filter_map(|(name, icon)| icon.ok().flatten().map(|index| (name, index))).collect()
}

/// The overlay picture `index` (from [`indexes`]) at about `px` pixels: the system image list's size at or above it.
pub fn picture(index: i32, px: u32) -> Option<Bgra> {
    on_worker(move || system_image(index, px)).flatten()
}

/// Reads an icon from the system image list on the caller's COM worker.
pub(crate) fn system_image(index: i32, px: u32) -> Option<Bgra> {
    let list = match px {
        0..=16 => SHIL_SMALL,
        17..=32 => SHIL_LARGE,
        33..=48 => SHIL_EXTRALARGE,
        _ => SHIL_JUMBO,
    };
    // SAFETY: the image list is the process's system one; the icon it hands out is ours to destroy.
    unsafe {
        let il: IImageList = SHGetImageList(list as i32).ok()?;
        let icon = il.GetIcon(index, ILD_TRANSPARENT.0).ok()?;
        let b = crate::dock::icons::hicon_to_bgra(icon);
        let _ = DestroyIcon(icon);
        b
    }
}
