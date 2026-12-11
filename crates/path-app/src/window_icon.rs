use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, PROPERTYKEY, WPARAM},
        System::{Com::StructuredStorage::PROPVARIANT, LibraryLoader::GetModuleHandleW},
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            Shell::{
                DefSubclassProc,
                PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow},
                RemoveWindowSubclass, SetWindowSubclass,
            },
            WindowsAndMessaging::{
                DestroyIcon, HICON, ICON_BIG, ICON_SMALL, IMAGE_FLAGS, IMAGE_ICON, LoadImageW,
                SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, SendMessageW, WM_DPICHANGED,
                WM_NCDESTROY, WM_SETICON, WM_SETTINGCHANGE,
            },
        },
    },
    core::{GUID, PCWSTR},
};
use windows_registry::CURRENT_USER;

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const SUBCLASS_ID: usize = 1;
const APP_MODEL: GUID = GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IconTheme {
    Light,
    Dark,
}

impl IconTheme {
    pub fn from_system_setting(setting: Option<u32>) -> Self {
        if setting == Some(0) {
            Self::Dark
        } else {
            Self::Light
        }
    }

    fn current() -> Self {
        let value = CURRENT_USER
            .open(PERSONALIZE)
            .and_then(|key| key.get_u32("SystemUsesLightTheme"))
            .ok();
        Self::from_system_setting(value)
    }

    fn resource(self) -> u16 {
        match self {
            Self::Light => 1,
            Self::Dark => 2,
        }
    }
}

struct Icon(HICON);

impl Drop for Icon {
    fn drop(&mut self) {
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

struct WindowIcons {
    app_id: &'static str,
    applied: Cell<Option<(IconTheme, u32)>>,
    icons: RefCell<Option<(Icon, Icon)>>,
}

pub fn install(owner: isize, app_id: &'static str) {
    if owner == 0 {
        return;
    }
    let hwnd = HWND(owner as *mut _);
    let state = Rc::new(WindowIcons {
        app_id,
        applied: Cell::new(None),
        icons: RefCell::new(None),
    });
    let reference = Rc::into_raw(state.clone());
    if unsafe { SetWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID, reference as usize) }.as_bool()
    {
        state.refresh(hwnd);
    } else {
        drop(unsafe { Rc::from_raw(reference) });
    }
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    state: usize,
) -> LRESULT {
    let state = state as *const WindowIcons;
    if message == WM_NCDESTROY {
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(subclass), id) };
        let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
        drop(unsafe { Rc::from_raw(state) });
        return result;
    }
    if matches!(message, WM_SETTINGCHANGE | WM_DPICHANGED) {
        // The downstream window procedure can dispatch another message before it returns.
        unsafe { Rc::increment_strong_count(state) };
        let state = unsafe { Rc::from_raw(state) };
        let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
        state.refresh(hwnd);
        result
    } else {
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }
}

impl WindowIcons {
    fn refresh(&self, hwnd: HWND) {
        let theme = IconTheme::current();
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        if self.applied.get() == Some((theme, dpi)) {
            return;
        }
        let (Ok(big), Ok(small)) = (load(theme, dpi, false), load(theme, dpi, true)) else {
            return;
        };
        let previous = self.applied.replace(Some((theme, dpi)));
        for (size, icon) in [(ICON_BIG, &big), (ICON_SMALL, &small)] {
            unsafe {
                SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(size as usize)),
                    Some(LPARAM(icon.0.0 as isize)),
                );
            }
        }
        self.icons.replace(Some((big, small)));
        if previous.is_none_or(|(last, _)| last != theme) {
            let _ = set_taskbar_icon(hwnd, self.app_id, theme);
        }
    }
}

fn load(theme: IconTheme, dpi: u32, small: bool) -> windows::core::Result<Icon> {
    let module = unsafe { GetModuleHandleW(None) }?;
    let (x, y) = if small {
        (SM_CXSMICON, SM_CYSMICON)
    } else {
        (SM_CXICON, SM_CYICON)
    };
    let resource = PCWSTR(usize::from(theme.resource()) as *const u16);
    let icon = unsafe {
        LoadImageW(
            Some(HINSTANCE(module.0)),
            resource,
            IMAGE_ICON,
            GetSystemMetricsForDpi(x, dpi),
            GetSystemMetricsForDpi(y, dpi),
            IMAGE_FLAGS(0),
        )
    }?;
    Ok(Icon(HICON(icon.0)))
}

fn set_taskbar_icon(hwnd: HWND, app_id: &str, theme: IconTheme) -> windows::core::Result<()> {
    let exe = std::env::current_exe()?;
    let exe = exe.to_string_lossy();
    let command = format!("\"{exe}\"");
    let resource = format!("{exe},-{}", theme.resource());
    let name = format!("@{exe},-101");
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd) }?;
    // Set the relaunch properties before publishing the explicit window AppUserModelID.
    for (pid, value) in [
        (2, command.as_str()),
        (3, resource.as_str()),
        (4, name.as_str()),
        (5, app_id),
    ] {
        unsafe {
            store.SetValue(
                &PROPERTYKEY {
                    fmtid: APP_MODEL,
                    pid,
                },
                &PROPVARIANT::from(value),
            )
        }?;
    }
    Ok(())
}
