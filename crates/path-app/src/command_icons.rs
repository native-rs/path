//! Command marks shipped with the app from Gravity UI Icons 2.24.1.

use gpui::{AssetSource, Result, SharedString, Svg, prelude::*, px, svg};
use native_ui::{gpui_kit::NativeTheme, gpui_kit::gpui_rgb};
use std::borrow::Cow;

macro_rules! command_icons {
    ($($name:ident => $asset:literal,)*) => {
        #[derive(Clone, Copy, PartialEq, Eq)]
        pub enum CommandIcon { $($name,)* }

        impl CommandIcon {
            fn path(self) -> &'static str {
                match self { $(Self::$name => concat!("gravity/", $asset, ".svg"),)* }
            }
        }

        impl AssetSource for CommandAssets {
            fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
                Ok(match path {
                    $(concat!("gravity/", $asset, ".svg") => Some(Cow::Borrowed(
                        include_bytes!(concat!("../../../assets/gravity/", $asset, ".svg")),
                    )),)*
                    _ => None,
                })
            }

            fn list(&self, path: &str) -> Result<Vec<SharedString>> {
                Ok(if path == "gravity" {
                    vec![$(SharedString::from(CommandIcon::$name.path()),)*]
                } else {
                    Vec::new()
                })
            }
        }
    };
}

pub struct CommandAssets;

command_icons! {
    Back => "arrow-left",
    Forward => "arrow-right",
    Up => "arrow-up",
    Refresh => "arrow-rotate-right",
    Search => "magnifier",
    Add => "plus",
    Close => "xmark",
    ChevronRight => "chevron-right",
    Preview => "layout-side-content-right",
    Split => "layout-columns",
    Grid => "layout-cells",
    Details => "list-ul",
    Settings => "gear",
    Open => "folder-open",
    Copy => "copy",
    Cut => "scissors",
    Paste => "copy-arrow-right",
    Rename => "pencil",
    Delete => "trash-bin",
    Properties => "circle-info",
    External => "arrow-up-right-from-square",
    NewFolder => "folder-plus",
    Pin => "pin",
    Link => "link",
}

impl CommandIcon {
    pub fn render(self, theme: NativeTheme) -> Svg {
        let size = px(f32::from(theme.tokens.metrics.icon_size));
        svg()
            .path(self.path())
            .size(size)
            .flex_shrink_0()
            .text_color(gpui_rgb(theme.tokens.colors.muted))
    }
}
