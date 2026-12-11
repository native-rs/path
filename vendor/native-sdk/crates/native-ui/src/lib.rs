//! Shared design tokens and control states.

/// Inter static faces with Latin and Cyrillic. See the bundled SIL Open Font License.
#[cfg(feature = "inter")]
pub const INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-400Regular.ttf");
#[cfg(feature = "inter")]
pub const INTER_BOLD: &[u8] = include_bytes!("../assets/fonts/Inter-700Bold.ttf");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const fn from_hex(hex: u32) -> Self {
        Self((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
    }

    pub const fn components(self) -> (u8, u8, u8) {
        (self.0, self.1, self.2)
    }

    pub const fn hex(self) -> u32 {
        ((self.0 as u32) << 16) | ((self.1 as u32) << 8) | self.2 as u32
    }

    pub fn contrast(self, other: Self) -> f64 {
        let a = self.luminance();
        let b = other.luminance();
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn luminance(self) -> f64 {
        let channel = |value: u8| {
            let value = f64::from(value) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(self.0) + 0.7152 * channel(self.1) + 0.0722 * channel(self.2)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub canvas: Rgb,
    pub paper: Rgb,
    pub panel: Rgb,
    pub raised: Rgb,
    pub ink: Rgb,
    pub muted: Rgb,
    pub disabled_text: Rgb,
    pub rule: Rgb,
    pub edge: Rgb,
    pub hover: Rgb,
    pub pressed: Rgb,
    pub selected: Rgb,
    pub focus: Rgb,
    pub disabled: Rgb,
    pub action: Rgb,
    pub action_hover: Rgb,
    pub action_pressed: Rgb,
    pub danger: Rgb,
    pub danger_fill: Rgb,
    pub danger_hover: Rgb,
    pub danger_pressed: Rgb,
    pub warning: Rgb,
    pub warning_fill: Rgb,
}

#[derive(Clone, Copy, Debug)]
pub struct Metrics {
    pub gap_xs: u16,
    pub gap_sm: u16,
    pub gap_md: u16,
    pub gap_lg: u16,
    pub gap_xl: u16,
    pub button_height: u16,
    pub compact_height: u16,
    pub row_height: u16,
    pub roomy_row_height: u16,
    pub icon_size: u16,
    pub control_radius: u16,
    pub popup_radius: u16,
    pub focus_width: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct IconTones {
    pub folder: Rgb,
    pub desktop: Rgb,
    pub download: Rgb,
    pub document: Rgb,
    pub image: Rgb,
    pub audio: Rgb,
    pub video: Rgb,
    pub archive: Rgb,
    pub table: Rgb,
    pub drive: Rgb,
    pub storage: Rgb,
    pub storage_track: Rgb,
}

#[derive(Clone, Copy, Debug)]
pub struct Typography {
    pub family: &'static str,
    pub fallback: &'static str,
    pub secondary_size: u16,
    pub body_size: u16,
    pub section_size: u16,
    pub heading_size: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct Motion {
    pub control_ms: u16,
    pub popup_ms: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub colors: Palette,
    pub icons: IconTones,
    pub metrics: Metrics,
    pub typography: Typography,
    pub motion: Motion,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Button {
    Primary,
    Quiet,
    Destructive,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Interaction {
    pub hovered: bool,
    pub pressed: bool,
    pub selected: bool,
    pub keyboard_focus: bool,
    pub disabled: bool,
    pub busy: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ControlStyle {
    pub fill: Rgb,
    pub text: Rgb,
    pub focus: Option<Rgb>,
}

impl Theme {
    pub const LIGHT: Self = LIGHT;

    pub fn button(self, role: Button, state: Interaction) -> ControlStyle {
        let palette = self.colors;
        if state.disabled || state.busy {
            return ControlStyle {
                fill: palette.disabled,
                text: palette.disabled_text,
                focus: None,
            };
        }
        let (normal, hover, pressed, text) = match role {
            Button::Primary => (
                palette.action,
                palette.action_hover,
                palette.action_pressed,
                palette.ink,
            ),
            Button::Quiet => (palette.paper, palette.hover, palette.pressed, palette.ink),
            Button::Destructive => (
                palette.danger_fill,
                palette.danger_hover,
                palette.danger_pressed,
                palette.danger,
            ),
        };
        let fill = if state.pressed {
            pressed
        } else if state.selected {
            palette.selected
        } else if state.hovered {
            hover
        } else {
            normal
        };
        ControlStyle {
            fill,
            text,
            focus: state.keyboard_focus.then_some(palette.focus),
        }
    }

    pub const fn uses_motion(self, reduced_motion: bool) -> u16 {
        if reduced_motion {
            0
        } else {
            self.motion.control_ms
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/design.rs"));
