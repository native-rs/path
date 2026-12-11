mod progress;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    ffi::OsString,
    io,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            DataExchange::{
                CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard,
                RegisterClipboardFormatW, SetClipboardData,
            },
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Ole::CF_HDROP,
        },
        UI::{
            Shell::{
                DragQueryFileW, FOF_ALLOWUNDO, FOF_RENAMEONCOLLISION, FOFX_EARLYFAILURE,
                FOFX_RECYCLEONDELETE, FileOperation, HDROP, IFileOperation,
                IFileOperationProgressSink, IShellItem, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC,
                SHCreateItemFromParsingName, SHELLEXECUTEINFOW, SHQUERYRBINFO, SHQueryRecycleBinW,
                ShellExecuteExW,
            },
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{PCWSTR, w},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Copy,
    Move,
    Recycle,
}

pub fn window_id(window: &gpui::Window) -> isize {
    HasWindowHandle::window_handle(window)
        .ok()
        .and_then(|handle| match handle.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
            _ => None,
        })
        .unwrap_or(0)
}

fn hwnd(owner: isize) -> HWND {
    HWND(owner as *mut _)
}

pub fn put_clipboard(owner: isize, paths: &[PathBuf], operation: Operation) -> Result<(), String> {
    let data = drop_payload(paths).map_err(|error| error.to_string())?;
    let mut files = GlobalData::new(&data).map_err(|error| error.to_string())?;
    let mode = if operation == Operation::Move {
        2u32
    } else {
        1u32
    };
    let mut effect = GlobalData::new(&mode.to_le_bytes()).map_err(|error| error.to_string())?;
    let _clipboard = Clipboard::open(owner).map_err(|error| error.to_string())?;
    let format = unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) };
    if format == 0 {
        return Err(io::Error::last_os_error().to_string());
    }
    unsafe { EmptyClipboard() }.map_err(|error| error.to_string())?;
    files
        .publish(CF_HDROP.0 as u32)
        .map_err(|error| error.to_string())?;
    effect.publish(format).map_err(|error| error.to_string())?;
    Ok(())
}

pub fn clipboard_files(owner: isize) -> Result<Option<(Vec<PathBuf>, Operation)>, String> {
    let _clipboard = Clipboard::open(owner).map_err(|error| error.to_string())?;
    let Ok(data) = (unsafe { GetClipboardData(CF_HDROP.0 as u32) }) else {
        return Ok(None);
    };
    let drop = HDROP(data.0);
    let count = unsafe { DragQueryFileW(drop, u32::MAX, None) };
    if count > 100_000 {
        return Err("В буфере слишком много файлов".into());
    }
    let mut paths = Vec::new();
    for index in 0..count {
        let length = unsafe { DragQueryFileW(drop, index, None) };
        if !(1..=32767).contains(&length) {
            continue;
        }
        let mut wide = vec![0; length as usize + 1];
        let read = unsafe { DragQueryFileW(drop, index, Some(&mut wide)) } as usize;
        if read > 0 && read < wide.len() {
            let path = PathBuf::from(OsString::from_wide(&wide[..read]));
            if path.is_absolute() {
                paths.push(path);
            }
        }
    }
    let format = unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) };
    let effect = unsafe { read_clipboard_effect(format) }.unwrap_or(1);
    let operation = if effect & 2 != 0 && effect & 1 == 0 {
        Operation::Move
    } else {
        Operation::Copy
    };
    Ok((!paths.is_empty()).then_some((paths, operation)))
}

pub fn run(
    owner: isize,
    operation: Operation,
    paths: &[PathBuf],
    destination: &Path,
) -> Result<String, String> {
    if paths.is_empty() {
        return Ok("Нет выбранных элементов".into());
    }
    let _com = ComThread::enter().map_err(|error| error.to_string())?;
    let operations: IFileOperation =
        unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER) }
            .map_err(|error| error.to_string())?;
    if owner != 0 {
        unsafe { operations.SetOwnerWindow(hwnd(owner)) }.map_err(|error| error.to_string())?;
    }
    let mut flags = FOF_ALLOWUNDO | FOFX_EARLYFAILURE;
    if operation == Operation::Recycle {
        for path in paths {
            let mut root = PathBuf::new();
            for component in path.components() {
                root.push(component.as_os_str());
                if matches!(component, std::path::Component::RootDir) {
                    break;
                }
            }
            let wide = wide(root.as_path());
            let mut info = SHQUERYRBINFO {
                cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
                ..Default::default()
            };
            if unsafe { SHQueryRecycleBinW(PCWSTR(wide.as_ptr()), &mut info) }.is_err() {
                return Err("Для этого расположения корзина недоступна".into());
            }
        }
        flags |= FOFX_RECYCLEONDELETE;
    } else if operation == Operation::Copy
        && paths.iter().all(|path| path.parent() == Some(destination))
    {
        flags |= FOF_RENAMEONCOLLISION;
    }
    unsafe { operations.SetOperationFlags(flags) }.map_err(|error| error.to_string())?;
    let target = (operation != Operation::Recycle)
        .then(|| item(destination))
        .transpose()
        .map_err(|error| error.to_string())?;
    let mut queued = false;
    for path in paths {
        if operation == Operation::Move && path.parent() == Some(destination) {
            continue;
        }
        let entry = item(path).map_err(|error| error.to_string())?;
        if let Some(target) = &target {
            if operation == Operation::Move {
                unsafe { operations.MoveItem(&entry, target, PCWSTR::null(), None) }
                    .map_err(|error| error.to_string())?;
            } else {
                unsafe { operations.CopyItem(&entry, target, PCWSTR::null(), None) }
                    .map_err(|error| error.to_string())?;
            }
        } else {
            unsafe { operations.DeleteItem(&entry, None) }.map_err(|error| error.to_string())?;
        }
        queued = true;
    }
    if !queued {
        return Ok("Элементы уже в этой папке".into());
    }
    let progress = Arc::new(Mutex::new(progress::Progress::default()));
    let sink: IFileOperationProgressSink = progress::ProgressSink(progress.clone()).into();
    let cookie = unsafe { operations.Advise(&sink) }.map_err(|error| error.to_string())?;
    let performed = unsafe { operations.PerformOperations() };
    let aborted = unsafe { operations.GetAnyOperationsAborted() }.map(|value| value.as_bool());
    let _ = unsafe { operations.Unadvise(cookie) };
    let status = progress
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .status(performed, aborted);
    Ok(status)
}

pub fn show_properties(owner: isize, path: &Path) -> windows::core::Result<()> {
    let _com = ComThread::enter()?;
    let file = wide(path);
    let mut request = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST | SEE_MASK_NOASYNC,
        hwnd: hwnd(owner),
        lpVerb: w!("properties"),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut request) }
}

fn item(path: &Path) -> windows::core::Result<IShellItem> {
    let file = wide(path);
    unsafe { SHCreateItemFromParsingName(PCWSTR(file.as_ptr()), None) }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn drop_payload(paths: &[PathBuf]) -> io::Result<Vec<u8>> {
    if paths.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "пустой список файлов",
        ));
    }
    let mut payload = vec![0u8; 20];
    payload[0..4].copy_from_slice(&20u32.to_le_bytes());
    payload[16..20].copy_from_slice(&1u32.to_le_bytes());
    for path in paths {
        if !path.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "требуется абсолютный путь",
            ));
        }
        for unit in path.as_os_str().encode_wide() {
            if unit == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "некорректный путь",
                ));
            }
            payload.extend(unit.to_le_bytes());
        }
        payload.extend([0, 0]);
    }
    payload.extend([0, 0]);
    Ok(payload)
}

struct Clipboard;
impl Clipboard {
    fn open(owner: isize) -> windows::core::Result<Self> {
        unsafe { OpenClipboard((owner != 0).then(|| hwnd(owner))) }?;
        Ok(Self)
    }
}
impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

struct GlobalData(HGLOBAL);
impl GlobalData {
    fn new(data: &[u8]) -> windows::core::Result<Self> {
        let value = Self(unsafe { GlobalAlloc(GMEM_MOVEABLE, data.len()) }?);
        let pointer = unsafe { GlobalLock(value.0) };
        if pointer.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), pointer.cast(), data.len());
            let _ = GlobalUnlock(value.0);
        }
        Ok(value)
    }

    fn publish(&mut self, format: u32) -> windows::core::Result<()> {
        unsafe { SetClipboardData(format, Some(HANDLE(self.0.0))) }?;
        self.0 = HGLOBAL::default();
        Ok(())
    }
}
impl Drop for GlobalData {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = GlobalFree(Some(self.0));
            }
        }
    }
}

unsafe fn read_clipboard_effect(format: u32) -> Option<u32> {
    let handle = HGLOBAL(unsafe { GetClipboardData(format) }.ok()?.0);
    if unsafe { GlobalSize(handle) } < 4 {
        return None;
    }
    let pointer = unsafe { GlobalLock(handle) };
    if pointer.is_null() {
        return None;
    }
    let effect = unsafe { pointer.cast::<u32>().read_unaligned() };
    let _ = unsafe { GlobalUnlock(handle) };
    Some(effect)
}

struct ComThread;
impl ComThread {
    fn enter() -> windows::core::Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
        Ok(Self)
    }
}
impl Drop for ComThread {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_copies_and_moves_a_file_between_folders() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("кадр.txt");
        let copied = root.path().join("Копия");
        let moved = root.path().join("Перенос");
        std::fs::write(&source, b"native").unwrap();
        std::fs::create_dir(&copied).unwrap();
        std::fs::create_dir(&moved).unwrap();
        assert_eq!(
            run(0, Operation::Copy, std::slice::from_ref(&source), &copied).unwrap(),
            "Операция завершена"
        );
        assert_eq!(std::fs::read(copied.join("кадр.txt")).unwrap(), b"native");
        assert!(source.is_file());
        assert_eq!(
            run(0, Operation::Move, std::slice::from_ref(&source), &moved).unwrap(),
            "Операция завершена"
        );
        assert_eq!(std::fs::read(moved.join("кадр.txt")).unwrap(), b"native");
        assert!(!source.exists());
    }

    #[test]
    fn copying_into_the_same_folder_keeps_both_files() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("Отчёт.txt");
        std::fs::write(&source, b"native").unwrap();
        assert_eq!(
            run(
                0,
                Operation::Copy,
                std::slice::from_ref(&source),
                root.path()
            )
            .unwrap(),
            "Операция завершена"
        );
        let files = std::fs::read_dir(root.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect::<Vec<_>>();
        assert_eq!(files.len(), 2);
        assert!(files.contains(&source));
        assert!(
            files
                .iter()
                .all(|path| std::fs::read(path).unwrap() == b"native")
        );
    }

    #[test]
    fn drop_list_keeps_unicode_names_and_double_terminator() {
        let payload = drop_payload(&[
            PathBuf::from(r"C:\Проект\кадр.png"),
            PathBuf::from(r"D:\Тест.txt"),
        ])
        .unwrap();
        assert_eq!(u32::from_le_bytes(payload[..4].try_into().unwrap()), 20);
        let data: Vec<_> = payload[20..]
            .chunks_exact(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .collect();
        assert!(data.ends_with(&[0, 0]));
        let files = data
            .split(|code| *code == 0)
            .filter(|path| !path.is_empty())
            .map(|path| String::from_utf16(path).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(files, [r"C:\Проект\кадр.png", r"D:\Тест.txt"]);
    }
}
