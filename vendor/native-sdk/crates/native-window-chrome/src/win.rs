use crate::{BorderStyle, Contrast, CornerStyle, FrameRequest, path_frame};
use windows_sys::{
    Win32::{
        Foundation::{E_ACCESSDENIED, E_HANDLE, HWND},
        Graphics::Dwm::{
            DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute,
        },
        System::Threading::{GetCurrentProcessId, GetCurrentThreadId},
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{
                GA_ROOT, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetWindowLongW,
                GetWindowThreadProcessId, SPI_GETHIGHCONTRAST, SystemParametersInfoW, WS_CHILD,
                WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
            },
        },
    },
    core::HRESULT,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameTargetError {
    NotOwnUiThread,
    UnsupportedWindowKind,
}

/// HRESULTs are exposed separately; DWM may accept a preference even when it
/// cannot draw the effect (VM, snapped/maximized window, or remote session).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameReport {
    pub contrast: Contrast,
    pub requested: FrameRequest,
    pub corner_result: HRESULT,
    /// None means custom border suppression was skipped after a failed ROUND.
    pub border_result: Option<HRESULT>,
}

pub fn system_contrast() -> Contrast {
    let mut value = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    if unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            value.cbSize,
            (&raw mut value).cast(),
            0,
        )
    } == 0
    {
        Contrast::Unknown
    } else if value.dwFlags & HCF_HIGHCONTRASTON != 0 {
        Contrast::High
    } else {
        Contrast::Standard
    }
}

fn set(hwnd: HWND, attribute: u32, value: u32) -> HRESULT {
    unsafe { DwmSetWindowAttribute(hwnd, attribute, (&raw const value).cast(), 4) }
}

fn set_corner(hwnd: HWND, corner: CornerStyle) -> HRESULT {
    set(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE as u32, corner as u32)
}

/// Generic SDK primitive for callers such as Bridge that own their backdrop
/// and theme policy. Pass the opaque HWND value from your window. An invalid
/// or foreign window returns an HRESULT and is not modified. No separate
/// border or accessibility policy is applied by this low-level operation.
pub fn request_corner_preference(window: isize, corner: CornerStyle) -> HRESULT {
    let hwnd = window as HWND;
    let mut owner = 0;
    if unsafe { GetWindowThreadProcessId(hwnd, &raw mut owner) } == 0 {
        return E_HANDLE;
    }
    if owner != unsafe { GetCurrentProcessId() } {
        return E_ACCESSDENIED;
    }
    set_corner(hwnd, corner)
}

/// Explicit opt-in for an ordinary opaque top-level window. Call on the
/// owning thread after creation and when Windows theme/contrast changes.
/// Do not use for menus, capture overlays, active tooltip windows, or
/// per-pixel alpha surfaces. This does not clip the window or affect focus,
/// window chrome styles, shadow, hit testing, or dark/backdrop attributes.
///
/// # Safety
/// Caller must pass a live HWND from its own UI thread and only opt in for a
/// regular app/settings/setup window. No stale HWND may be reused.
pub unsafe fn apply_path_window_chrome(hwnd: HWND) -> Result<FrameReport, FrameTargetError> {
    let mut owner = 0;
    let thread = unsafe { GetWindowThreadProcessId(hwnd, &raw mut owner) };
    if thread == 0
        || owner != unsafe { GetCurrentProcessId() }
        || thread != unsafe { GetCurrentThreadId() }
    {
        return Err(FrameTargetError::NotOwnUiThread);
    }
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    if unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd
        || style & WS_CHILD != 0
        || ex_style & (WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0
    {
        return Err(FrameTargetError::UnsupportedWindowKind);
    }

    let contrast = system_contrast();
    let requested = path_frame(contrast);
    let corner_result = set_corner(hwnd, requested.corner);
    // If ROUND is unsupported, leave the system border alone rather than
    // stripping it from a window whose frame could not be configured.
    // Always try to restore the default border for HC/unknown, independently.
    let border_result = (corner_result >= 0 || requested.border == BorderStyle::System)
        .then(|| set(hwnd, DWMWA_BORDER_COLOR as u32, requested.border as u32));
    Ok(FrameReport {
        contrast,
        requested,
        corner_result,
        border_result,
    })
}
