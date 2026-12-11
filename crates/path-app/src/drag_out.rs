//! Windows Shell file drag, adapted from RustyFiles' `rf-win/src/dnd.rs`.

use std::{ffi::OsStr, os::windows::ffi::OsStrExt, path::PathBuf, ptr};
use windows::{
    Win32::{
        Foundation::{E_FAIL, E_INVALIDARG, HWND},
        System::{
            Com::{CoTaskMemFree, IDataObject},
            Ole::{
                DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, OleInitialize, OleUninitialize,
            },
            Threading::{AttachThreadInput, GetCurrentThreadId},
        },
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, GetCapture, GetKeyboardState, SetKeyboardState, VK_CONTROL,
                VK_LBUTTON, VK_MENU, VK_RBUTTON, VK_SHIFT,
            },
            Shell::{
                Common::ITEMIDLIST, ILFindLastID, IShellFolder, SHCreateDataObject, SHDoDragDrop,
                SHGetDesktopFolder, SHParseDisplayName,
            },
            WindowsAndMessaging::{
                GetSystemMetrics, GetWindowThreadProcessId, MSG, PM_NOREMOVE, PeekMessageW,
                SM_SWAPBUTTON,
            },
        },
    },
    core::{PCWSTR, Result},
};

struct OleThread;

impl OleThread {
    fn enter() -> Result<Self> {
        unsafe { OleInitialize(None) }?;
        Ok(Self)
    }
}

impl Drop for OleThread {
    fn drop(&mut self) {
        unsafe { OleUninitialize() };
    }
}

struct AttachedInput(u32, u32);

impl AttachedInput {
    fn enter(owner: HWND) -> Result<Self> {
        // AttachThreadInput requires a message queue in both threads.
        let _ = unsafe { PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE) };
        let worker = unsafe { GetCurrentThreadId() };
        let ui = unsafe { GetWindowThreadProcessId(owner, None) };
        if ui == 0 || !unsafe { AttachThreadInput(worker, ui, true) }.as_bool() {
            return Err(E_FAIL.into());
        }
        Ok(Self(worker, ui))
    }
}

impl Drop for AttachedInput {
    fn drop(&mut self) {
        let _ = unsafe { AttachThreadInput(self.0, self.1, false) };
    }
}

struct Pidl(*mut ITEMIDLIST);

impl Drop for Pidl {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.cast())) };
    }
}

fn wide(name: &OsStr) -> Vec<u16> {
    name.encode_wide().chain([0]).collect()
}

fn absolute_item(name: &OsStr) -> Result<Pidl> {
    let name = wide(name);
    let mut item = Pidl(ptr::null_mut());
    unsafe { SHParseDisplayName(PCWSTR(name.as_ptr()), None, &mut item.0, 0, None) }?;
    if item.0.is_null() {
        return Err(E_FAIL.into());
    }
    Ok(item)
}

fn relative_item(folder: &IShellFolder, name: &OsStr) -> Option<Pidl> {
    let name = wide(name);
    let mut item = Pidl(ptr::null_mut());
    unsafe {
        folder.ParseDisplayName(
            HWND::default(),
            None,
            PCWSTR(name.as_ptr()),
            None,
            &mut item.0,
            ptr::null_mut(),
        )
    }
    .ok()?;
    (!item.0.is_null()).then_some(item)
}

fn data_object(paths: &[PathBuf]) -> Result<IDataObject> {
    let parent = paths
        .first()
        .and_then(|path| path.parent())
        .ok_or(E_INVALIDARG)?;
    let parent_id = absolute_item(parent.as_os_str())?;
    let folder: Option<IShellFolder> =
        unsafe { SHGetDesktopFolder().and_then(|desktop| desktop.BindToObject(parent_id.0, None)) }
            .ok();
    let mut owned = Vec::with_capacity(paths.len());
    let mut children = Vec::with_capacity(paths.len());
    for path in paths {
        if path.parent() != Some(parent) {
            return Err(E_INVALIDARG.into());
        }
        if let Some(item) = folder
            .as_ref()
            .zip(path.file_name())
            .and_then(|(folder, name)| relative_item(folder, name))
        {
            children.push(item.0.cast_const());
            owned.push(item);
        } else {
            let item = absolute_item(path.as_os_str())?;
            children.push(unsafe { ILFindLastID(item.0) }.cast_const());
            owned.push(item);
        }
    }
    unsafe { SHCreateDataObject(Some(parent_id.0), Some(&children), None) }
}

fn pressed(key: u16) -> bool {
    unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
}

pub fn run(owner: isize, paths: &[PathBuf]) -> Result<bool> {
    let owner = HWND(owner as *mut _);
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) != 0 };
    let (primary, secondary) = if swapped {
        (VK_RBUTTON.0, VK_LBUTTON.0)
    } else {
        (VK_LBUTTON.0, VK_RBUTTON.0)
    };
    if !pressed(primary) {
        return Ok(false);
    }
    let _ole = OleThread::enter()?;
    let data = data_object(paths)?;
    let _input = AttachedInput::enter(owner)?;
    unsafe {
        if !pressed(primary) || GetCapture() != owner {
            return Ok(false);
        }

        // Joining input queues clears their key state. Restore what OLE reads at startup.
        let mut keys = [0; 256];
        GetKeyboardState(&mut keys)?;
        for (logical, physical) in [
            (VK_LBUTTON.0, primary),
            (VK_RBUTTON.0, secondary),
            (VK_CONTROL.0, VK_CONTROL.0),
            (VK_SHIFT.0, VK_SHIFT.0),
            (VK_MENU.0, VK_MENU.0),
        ] {
            let held = u8::from(pressed(physical)) << 7;
            let key = &mut keys[usize::from(logical)];
            *key = (*key & 0x7f) | held;
        }
        SetKeyboardState(&keys)?;
        let effect = SHDoDragDrop(
            Some(owner),
            &data,
            None,
            DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
        )?;
        Ok(effect.0 & DROPEFFECT_MOVE.0 != 0)
    }
}
