use super::{Binding, Outcome, Owner, decode, reply};
use std::{
    ffi::OsString,
    fs, io,
    os::windows::{
        ffi::OsStringExt,
        fs::MetadataExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{HWND, WAIT_TIMEOUT},
    Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
    System::Threading::{
        GetCurrentProcess, GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject,
    },
    UI::WindowsAndMessaging::{
        FindWindowExW, GetWindowThreadProcessId, RegisterWindowMessageW, SMTO_ABORTIFHUNG,
        SMTO_BLOCK, SMTO_ERRORONEXIT, SendMessageTimeoutW,
    },
};
use windows_sys::w;

impl Owner {
    fn class(self) -> *const u16 {
        match self {
            Self::Clip => w!("Buffer.Clipboard.Panel"),
            Self::Srez => w!("SrezWindow"),
        }
    }
    fn title(self) -> *const u16 {
        match self {
            Self::Clip => null(),
            Self::Srez => w!("SrezService"),
        }
    }
    fn filename(self) -> &'static str {
        match self {
            Self::Clip => "Buffer.exe",
            Self::Srez => "Srez.exe",
        }
    }
    fn message(self) -> *const u16 {
        match self {
            Self::Clip => w!("native.clip.binding.refresh.1"),
            Self::Srez => w!("native.srez.binding.refresh.1"),
        }
    }
}

/// The receiver registers one fixed message once. No payload pointers or external commands.
pub struct Message(u32);
impl Message {
    pub fn register(owner: Owner) -> io::Result<Self> {
        let id = unsafe { RegisterWindowMessageW(owner.message()) };
        if id == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(id))
        }
    }
    /// Handle this at the actual owner of the shortcut, not by posting a message and
    /// immediately returning success. It must compare the real stored desire, and report
    /// only an effect already applied; `None` from either closure means failure.
    pub fn handle(
        &self,
        id: u32,
        wp: usize,
        lp: isize,
        read: impl FnOnce() -> Option<bool>,
        apply: impl FnOnce(bool) -> Option<Binding>,
    ) -> Option<isize> {
        if id != self.0 {
            return None;
        }
        if wp > 1 || lp != 0 {
            return Some(0);
        }
        Some(reply(wp == 1, read(), apply))
    }
}
fn local(owner: Owner, path: &Path) -> Option<PathBuf> {
    if !path.is_absolute()
        || !path
            .file_name()?
            .to_str()?
            .eq_ignore_ascii_case(owner.filename())
    {
        return None;
    }
    if !matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)))
        || path.components().any(|c| matches!(c, Component::ParentDir))
    {
        return None;
    }
    // No junction/symlink between the validated installation and its executable.
    for p in path.ancestors() {
        if fs::symlink_metadata(p).ok()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return None;
        }
    }
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    fs::canonicalize(path).ok()
}
fn pid(window: HWND) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(window, &mut p) };
    p
}
fn process_image(handle: &OwnedHandle) -> Option<PathBuf> {
    let mut buf = vec![0u16; 32768];
    let mut len = buf.len() as u32;
    if unsafe { QueryFullProcessImageNameW(handle.as_raw_handle(), 0, buf.as_mut_ptr(), &mut len) }
        == 0
    {
        return None;
    }
    Some(OsString::from_wide(buf.get(..len as usize)?).into())
}
/// Apply the preference already persisted by the caller. Never touches the registry, changes
/// local preferences, starts/terminates a process, or broadcasts a Windows message. Pass only
/// a path obtained independently from the known supported installation, never a command or URL.
pub fn synchronize(owner: Owner, verified_installed_exe: &Path, desired: bool) -> Outcome {
    let Some(expected) = local(owner, verified_installed_exe) else {
        return Outcome::Unconfirmed;
    };
    let Ok(sid) = crate::ipc::process_logon_sid(unsafe { GetCurrentProcess() }) else {
        return Outcome::Unconfirmed;
    };
    let mut window = null_mut();
    let mut found = None;
    let mut any = false;
    // Both released owner windows are top-level (hidden is normal), not HWND_MESSAGE.
    for _ in 0..32 {
        window = unsafe { FindWindowExW(null_mut(), window, owner.class(), owner.title()) };
        if window.is_null() {
            break;
        }
        any = true;
        let p = pid(window);
        if p == 0 || p == unsafe { GetCurrentProcessId() } {
            continue;
        }
        let h = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                p,
            )
        };
        if h.is_null() {
            continue;
        }
        let handle = unsafe { OwnedHandle::from_raw_handle(h) };
        if crate::ipc::process_logon_sid(handle.as_raw_handle())
            .ok()
            .as_ref()
            != Some(&sid)
            || process_image(&handle)
                .and_then(|path| local(owner, &path))
                .as_ref()
                != Some(&expected)
        {
            continue;
        }
        if found.is_some() {
            return Outcome::Unconfirmed;
        }
        found = Some((window, p, handle));
    }
    if !window.is_null() {
        return Outcome::Unconfirmed;
    }
    let Some((window, p, process)) = found else {
        return if any {
            Outcome::Unconfirmed
        } else {
            Outcome::Deferred
        };
    };
    let Ok(message) = Message::register(owner) else {
        return Outcome::Unconfirmed;
    };
    let alive = || {
        pid(window) == p
            && unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } == WAIT_TIMEOUT
    };
    if !alive() {
        return Outcome::Unconfirmed;
    }
    let mut value = 0;
    let sent = unsafe {
        SendMessageTimeoutW(
            window,
            message.0,
            desired as usize,
            0,
            SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
            350,
            &mut value,
        )
    };
    if sent == 0 || !alive() {
        return Outcome::Unconfirmed;
    }
    decode(desired, value)
}
