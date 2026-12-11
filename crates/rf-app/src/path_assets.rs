use gpui_kit::{AssetSource, Result, SharedString, assets::AllAssets};
use std::borrow::Cow;

pub(crate) struct PathAssets;

macro_rules! path_icons {
    ($($legacy:literal => $gravity:literal,)*) => {
        pub(crate) fn has_gravity(path: &str) -> bool {
            matches!(path, $(concat!("icons/", $legacy, ".svg"))|*)
        }

        impl AssetSource for PathAssets {
            fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
                Ok(match path {
                    $(concat!("icons/", $legacy, ".svg") => Some(Cow::Borrowed(
                        include_bytes!(concat!("../assets/gravity/", $gravity, ".svg")),
                    )),)*
                    _ => return AllAssets.load(path),
                })
            }

            fn list(&self, path: &str) -> Result<Vec<SharedString>> {
                AllAssets.list(path)
            }
        }
    };
}

path_icons! {
    "arrow-left" => "arrow-left",
    "arrow-right" => "arrow-right",
    "arrow-up" => "arrow-up",
    "rotate-cw" => "arrow-rotate-right",
    "search" => "magnifier",
    "x" => "xmark",
    "plus" => "plus",
    "circle-plus" => "circle-plus",
    "chevron-down" => "chevron-down",
    "chevron-right" => "chevron-right",
    "chevron-left" => "chevron-left",
    "chevron-up" => "chevron-up",
    "panel-right" => "layout-side-content-right",
    "panel-left" => "layout-side-content-left",
    "panel-top" => "layout-header",
    "panel-bottom" => "layout-footer",
    "layout-grid" => "layout-cells",
    "list" => "list-ul",
    "settings" => "gear",
    "folder" => "folder",
    "folder-open" => "folder-open",
    "folder-plus" => "folder-plus",
    "folder-plus-2" => "folder-plus",
    "copy" => "copy",
    "clipboard-copy" => "copy",
    "clipboard-paste" => "copy-arrow-right",
    "scissors" => "scissors",
    "trash-2" => "trash-bin",
    "trash" => "trash-bin",
    "info" => "circle-info",
    "square-arrow-out-up-right" => "arrow-up-right-from-square",
    "house" => "house",
    "pencil" => "pencil",
    "globe" => "globe",
    "link" => "link",
    "palette" => "palette",
    "menu" => "bars",
    "keyboard" => "keyboard",
    "package" => "box",
    "wrench" => "wrench",
    "pin" => "pin",
    "eye" => "eye",
    "eye-off" => "eye-slash",
    "check" => "check",
    "ellipsis" => "ellipsis",
}
