//! Windows 11 DWM backdrop (Mica / Mica Alt / Acrylic), dark titlebar, and rounded corners.

use thiserror::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Backdrop {
    None,
    Mica,
    Acrylic,
    MicaAlt,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CornerStyle {
    Default,
    Square,
    Round,
    RoundSmall,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowChrome {
    pub backdrop: Backdrop,
    pub corners: CornerStyle,
    pub dark_mode: bool,
}

#[derive(Debug, Error)]
pub enum WindowError {
    #[error("DwmSetWindowAttribute(attr={attribute}) failed with HRESULT 0x{hresult:08X}")]
    DwmFailed { attribute: u32, hresult: i32 },
}

impl Default for WindowChrome {
    fn default() -> Self {
        Self {
            backdrop: Backdrop::MicaAlt,
            corners: CornerStyle::Round,
            dark_mode: false,
        }
    }
}

#[cfg(windows)]
mod win {
    use super::{Backdrop, CornerStyle, WindowChrome, WindowError};
    use std::ffi::c_void;
    use windows_sys::Win32::{
        Foundation::HWND,
        Graphics::Dwm::{
            DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
            DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute,
        },
    };

    fn set_attr(hwnd: HWND, attribute: u32, value: u32) -> Result<(), WindowError> {
        let hr = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute,
                (&value as *const u32).cast::<c_void>(),
                std::mem::size_of::<u32>() as u32,
            )
        };
        if hr < 0 {
            return Err(WindowError::DwmFailed {
                attribute,
                hresult: hr,
            });
        }
        Ok(())
    }

    /// Applies dark mode, corner preference and backdrop to an `HWND`.
    ///
    /// All three are attempted; the first failure, if any, is returned.
    pub fn apply_chrome(hwnd: isize, chrome: WindowChrome) -> Result<(), WindowError> {
        let hwnd = hwnd as HWND;
        let dark: u32 = u32::from(chrome.dark_mode);
        let corner: u32 = match chrome.corners {
            CornerStyle::Default => 0,
            CornerStyle::Square => 1,
            CornerStyle::Round => 2,
            CornerStyle::RoundSmall => 3,
        };
        let backdrop: u32 = match chrome.backdrop {
            Backdrop::None => 1,
            Backdrop::Mica => 2,
            Backdrop::Acrylic => 3,
            Backdrop::MicaAlt => 4,
        };

        // Each attribute is independent: an older build may reject one and accept the rest.
        let results = [
            set_attr(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, dark),
            set_attr(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE as u32, corner),
            set_attr(hwnd, DWMWA_SYSTEMBACKDROP_TYPE as u32, backdrop),
        ];
        results.into_iter().collect()
    }
}

#[cfg(windows)]
pub use win::apply_chrome;

impl WindowChrome {
    /// Resolve appearance for the current system settings. A caller that
    /// follows Windows should call this again on a theme or contrast change.
    /// Keep the requested style separately so effects can be restored.
    pub fn resolved(self, dark: bool, high_contrast: bool, transparency: bool) -> Self {
        Self {
            dark_mode: dark,
            backdrop: if high_contrast || !transparency {
                Backdrop::None
            } else {
                self.backdrop
            },
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabling_effects_keeps_the_requested_chrome_available() {
        let requested = WindowChrome::default();
        for (contrast, effects) in [(true, true), (true, false), (false, false)] {
            let solid = requested.resolved(true, contrast, effects);
            assert_eq!(solid.backdrop, Backdrop::None);
            assert!(solid.dark_mode);
            assert_eq!(solid.corners, requested.corners);
        }
        assert_eq!(requested.resolved(false, false, true), requested);
    }
}
