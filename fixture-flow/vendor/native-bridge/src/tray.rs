//! Windows notification area (system tray) icon wrapper.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum TrayError {
    #[error("failed to register Windows tray icon")]
    CreateFailed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TrayConfig {
    pub id: u32,
    pub tooltip: String,
    pub callback_message: u32,
    /// Optional Win32 `HICON` handle; falls back to `IDI_APPLICATION` when `None`.
    pub icon_handle: Option<isize>,
}

#[cfg(windows)]
mod win {
    use super::{TrayConfig, TrayError, write_tooltip};
    use windows_sys::Win32::{
        Foundation::HWND,
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::{HICON, IDI_APPLICATION, LoadIconW},
        },
    };

    /// RAII Windows system tray icon; removes itself cleanly on drop.
    pub struct TrayIcon {
        hwnd: HWND,
        id: u32,
    }

    impl TrayIcon {
        pub fn create(hwnd: isize, config: &TrayConfig) -> Result<Self, TrayError> {
            let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
            data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            data.hWnd = hwnd as HWND;
            data.uID = config.id;
            data.uFlags = NIF_MESSAGE | NIF_TIP | NIF_ICON;
            data.uCallbackMessage = config.callback_message;
            data.hIcon = match config.icon_handle {
                Some(h) if h != 0 => h as HICON,
                _ => unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) },
            };
            write_tooltip(&mut data.szTip, &config.tooltip);
            let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &data) };
            if ok == 0 {
                return Err(TrayError::CreateFailed);
            }
            Ok(Self {
                hwnd: hwnd as HWND,
                id: config.id,
            })
        }
    }

    impl Drop for TrayIcon {
        fn drop(&mut self) {
            let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
            data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            data.hWnd = self.hwnd;
            data.uID = self.id;
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &data);
            }
        }
    }
}

#[cfg(windows)]
pub use win::TrayIcon;

#[cfg(any(windows, test))]
fn write_tooltip(output: &mut [u16], text: &str) {
    output.fill(0);
    let mut used = 0;
    for ch in text.chars() {
        let end = used + ch.len_utf16();
        if ch == '\0' || end >= output.len() {
            break;
        }
        ch.encode_utf16(&mut output[used..end]);
        used = end;
    }
}

#[cfg(test)]
mod tests {
    use super::write_tooltip;

    #[test]
    fn tray_text_keeps_whole_characters_and_a_terminator() {
        let mut output = [0; 5];
        write_tooltip(&mut output, "Я📁АБ");
        assert_eq!(String::from_utf16(&output[..4]).unwrap(), "Я📁А");
        assert_eq!(output[4], 0);
        write_tooltip(&mut output, "АБВ📁");
        assert_eq!(String::from_utf16(&output[..3]).unwrap(), "АБВ");
        assert_eq!(output[3..], [0, 0]);
        write_tooltip(&mut output, "Я\0Б");
        assert_eq!(output[1..], [0; 4]);
    }
}
