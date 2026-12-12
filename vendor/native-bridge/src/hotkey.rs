//! Global hotkey descriptors and RAII Win32 `RegisterHotKey` support.

use thiserror::Error;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Modifiers {
    pub alt: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub win: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Hotkey {
    pub id: i32,
    pub modifiers: Modifiers,
    /// Win32 Virtual-Key code (e.g. `0x56` for `'V'`).
    pub vk: u32,
}

#[derive(Debug, Error)]
pub enum HotkeyError {
    #[error("failed to register global hotkey (id={id}): {source}")]
    RegisterFailed {
        id: i32,
        #[source]
        source: std::io::Error,
    },
}

impl Modifiers {
    /// Converts modifiers into Win32 `MOD_*` bitflags with `MOD_NOREPEAT` enabled.
    pub const fn to_win32(self) -> u32 {
        const MOD_ALT: u32 = 0x0001;
        const MOD_CONTROL: u32 = 0x0002;
        const MOD_SHIFT: u32 = 0x0004;
        const MOD_WIN: u32 = 0x0008;
        const MOD_NOREPEAT: u32 = 0x4000;

        let mut flags = MOD_NOREPEAT;
        if self.alt {
            flags |= MOD_ALT;
        }
        if self.ctrl {
            flags |= MOD_CONTROL;
        }
        if self.shift {
            flags |= MOD_SHIFT;
        }
        if self.win {
            flags |= MOD_WIN;
        }
        flags
    }
}

#[cfg(windows)]
mod win {
    use super::{Hotkey, HotkeyError};
    use std::io;
    use windows_sys::Win32::{
        Foundation::HWND,
        UI::{
            Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey},
            WindowsAndMessaging::{MSG, PM_REMOVE, PeekMessageW, WM_HOTKEY},
        },
    };

    /// RAII registration of a Win32 global hotkey. Unregisters automatically on drop.
    pub struct RegisteredHotkey {
        hwnd: HWND,
        id: i32,
    }

    impl RegisteredHotkey {
        pub fn register(hwnd: isize, hotkey: Hotkey) -> Result<Self, HotkeyError> {
            let hwnd = hwnd as HWND;
            let ok =
                unsafe { RegisterHotKey(hwnd, hotkey.id, hotkey.modifiers.to_win32(), hotkey.vk) };
            if ok == 0 {
                return Err(HotkeyError::RegisterFailed {
                    id: hotkey.id,
                    source: io::Error::last_os_error(),
                });
            }
            Ok(Self {
                hwnd,
                id: hotkey.id,
            })
        }

        pub fn id(&self) -> i32 {
            self.id
        }
    }

    impl Drop for RegisteredHotkey {
        fn drop(&mut self) {
            unsafe {
                UnregisterHotKey(self.hwnd, self.id);
            }
        }
    }

    /// Non-blocking poll for a queued `WM_HOTKEY` message; returns the hotkey ID if present.
    pub fn poll_hotkey_message(hwnd: isize) -> Option<i32> {
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        let has = unsafe { PeekMessageW(&mut msg, hwnd as HWND, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) };
        (has != 0).then_some(msg.wParam as i32)
    }
}

#[cfg(windows)]
pub use win::{RegisteredHotkey, poll_hotkey_message};
