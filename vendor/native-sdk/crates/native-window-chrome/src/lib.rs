//! Opt-in Windows window-frame preferences. DWM owns the window shape.
//! No application profile, renderer, IPC, or global preferences are changed.

/// Ordinary outer-window role from native./design and Path. DWM's visual
/// result depends on Windows, DPI, compositor, window state, and transparency.
pub const PATH_WINDOW_RADIUS_DIP: u16 = 8;

/// Windows DWM corner preference. This enum includes the generic choices
/// used by Bridge; the opt-in Path frame uses only Round/Default.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum CornerStyle {
    Default = 0,
    Square = 1,
    Round = 2,
    RoundSmall = 3,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum BorderStyle {
    System = 0xFFFF_FFFF,
    None = 0xFFFF_FFFE,
}

/// A failed accessibility query is not permission to hide the system frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Contrast {
    Standard,
    High,
    Unknown,
}

/// The intended DWM requests, not a measured on-screen result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameRequest {
    pub corner: CornerStyle,
    pub border: BorderStyle,
}

pub const fn path_frame(contrast: Contrast) -> FrameRequest {
    match contrast {
        Contrast::Standard => FrameRequest {
            corner: CornerStyle::Round,
            border: BorderStyle::None,
        },
        Contrast::High | Contrast::Unknown => FrameRequest {
            corner: CornerStyle::Default,
            border: BorderStyle::System,
        },
    }
}

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::{
    FrameReport, FrameTargetError, apply_path_window_chrome, request_corner_preference,
    system_contrast,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_outer_window_and_system_accessibility_are_distinct() {
        assert_eq!(PATH_WINDOW_RADIUS_DIP, 8);
        let frame = path_frame(Contrast::Standard);
        assert_eq!((frame.corner as u32, frame.border as u32), (2, 0xFFFF_FFFE));
        for mode in [Contrast::High, Contrast::Unknown] {
            let frame = path_frame(mode);
            assert_eq!((frame.corner as u32, frame.border as u32), (0, 0xFFFF_FFFF));
        }
    }

    #[test]
    fn generic_bridge_corner_values_keep_their_windows_meaning() {
        assert_eq!(
            [
                CornerStyle::Default as u32,
                CornerStyle::Square as u32,
                CornerStyle::Round as u32,
                CornerStyle::RoundSmall as u32
            ],
            [0, 1, 2, 3]
        );
    }
}
