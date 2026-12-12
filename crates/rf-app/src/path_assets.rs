use gpui_kit::{AssetSource, Result, SharedString, assets::AllAssets};
use std::borrow::Cow;

pub(crate) struct PathAssets;

macro_rules! path_icons {
    ($($family:ident { $($name:literal => $file:literal,)* })+) => {
        impl AssetSource for PathAssets {
            fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
                match path {
                    $($(concat!("icons/", $name, ".svg") => Ok(Some(Cow::Borrowed(
                        include_bytes!(concat!("../assets/", stringify!($family), "/", $file, ".svg"))
                    ))),)*)+
                    _ => AllAssets.load(path),
                }
            }

            fn list(&self, path: &str) -> Result<Vec<SharedString>> {
                AllAssets.list(path)
            }
        }
    };
}

path_icons! {
    gravity {
        "a-large-small" => "font-case",
        "activity" => "pulse",
        "app-window" => "layout-header",
        "archive" => "archive",
        "arrow-down" => "arrow-down",
        "arrow-down-to-line" => "arrow-down-to-line",
        "arrow-down-up" => "arrow-up-arrow-down",
        "arrow-down-wide-narrow" => "list-ol",
        "arrow-left" => "arrow-left",
        "arrow-left-right" => "arrow-right-arrow-left",
        "arrow-right" => "arrow-right",
        "arrow-up" => "arrow-up",
        "arrow-up-down" => "arrow-up-arrow-down",
        "arrow-up-right" => "arrow-up-right",
        "arrow-up-to-line" => "arrow-up-to-line",
        "at-sign" => "at",
        "badge-check" => "circle-check",
        "bell" => "bell",
        "bell-off" => "bell-slash",
        "bookmark" => "bookmark",
        "calendar" => "calendar",
        "calendar-clock" => "calendar",
        "calendar-days" => "calendar",
        "calendar-plus" => "calendar",
        "camera" => "camera",
        "case-sensitive" => "font-case",
        "chart-pie" => "chart-pie",
        "check" => "check",
        "chevron-down" => "chevron-down",
        "chevron-left" => "chevron-left",
        "chevron-right" => "chevron-right",
        "chevron-up" => "chevron-up",
        "chevrons-down-up" => "chevrons-collapse-vertical",
        "chevrons-up" => "chevrons-up",
        "chevrons-up-down" => "chevrons-expand-vertical",
        "circle-alert" => "circle-exclamation",
        "circle-check" => "circle-check",
        "circle-plus" => "circle-plus",
        "circle-slash" => "ban",
        "circle-x" => "circle-xmark",
        "clipboard-copy" => "copy",
        "clock" => "clock",
        "cloud" => "cloud",
        "code" => "code",
        "coffee" => "cup",
        "cog" => "gear",
        "columns-2" => "layout-columns",
        "columns-3" => "layout-columns3",
        "command" => "keyboard",
        "copy" => "copy",
        "copy-check" => "copy-check",
        "copy-plus" => "copy-plus",
        "cpu" => "cpu",
        "crop" => "crop",
        "crosshair" => "target",
        "diff" => "code-compare",
        "disc-3" => "circles-concentric",
        "download" => "arrow-down-to-line",
        "eject" => "arrow-up-from-line",
        "ellipsis" => "ellipsis",
        "eraser" => "eraser",
        "ethernet-port" => "plug-connection",
        "external-link" => "arrow-up-right-from-square",
        "eye" => "eye",
        "eye-off" => "eye-slash",
        "file" => "file",
        "file-archive" => "file-zipper",
        "file-check" => "file-check",
        "file-code" => "file-code",
        "file-diff" => "code-compare",
        "file-down" => "file-arrow-down",
        "file-image" => "picture",
        "file-music" => "music-note",
        "file-pen" => "pencil-to-square",
        "file-plus" => "file-plus",
        "file-search" => "file-magnifier",
        "file-spreadsheet" => "layout-cells",
        "file-text" => "file-text",
        "file-type" => "square-dashed-letter-t",
        "file-video-camera" => "video",
        "files" => "files",
        "folder" => "folder",
        "folder-cog" => "gear",
        "folder-down" => "folder-arrow-down",
        "folder-input" => "folder-arrow-left",
        "folder-open" => "folder-open",
        "folder-output" => "folder-arrow-right",
        "folder-plus" => "folder-plus",
        "folder-plus-2" => "folder-plus",
        "folder-search" => "folder-magnifier",
        "folder-sync" => "folder-flows",
        "folder-tree" => "folder-tree",
        "folder-up" => "folder-arrow-up",
        "folder-x" => "folder-exclamation",
        "gauge" => "speedometer",
        "git-branch" => "code-trunk",
        "git-branch-plus" => "code-pull-request",
        "git-commit-horizontal" => "code-commit-horizontal",
        "git-compare" => "code-compare",
        "git-compare-arrows" => "code-compare",
        "git-fork" => "code-fork",
        "globe" => "globe",
        "hard-drive" => "hard-drive",
        "hash" => "hashtag",
        "headphones" => "headphones",
        "house" => "house",
        "image" => "picture",
        "images" => "copy-picture",
        "inbox" => "tray",
        "info" => "circle-info",
        "keyboard" => "keyboard",
        "languages" => "globe",
        "layers" => "layers",
        "layout-grid" => "layout-cells-large",
        "layout-list" => "layout-list",
        "layout-panel-left" => "layout-side-content-left",
        "library" => "books",
        "link" => "link",
        "list" => "list-ul",
        "list-checks" => "list-check",
        "list-filter" => "funnel",
        "list-plus" => "list-ol",
        "list-tree" => "branches-right",
        "loader-circle" => "circle-dashed",
        "lock" => "lock",
        "log-out" => "arrow-right-from-square",
        "magnet" => "magnet",
        "map-pin" => "map-pin",
        "maximize" => "arrows-expand",
        "maximize-2" => "arrows-expand",
        "menu" => "bars",
        "mic" => "microphone",
        "mic-off" => "microphone-slash",
        "minimize-2" => "chevrons-collapse-up-right",
        "minus" => "minus",
        "monitor" => "display",
        "moon" => "moon",
        "mouse" => "hand-point-up",
        "mouse-pointer" => "arrow-up-left",
        "mouse-pointer-click" => "hand-point-up",
        "move" => "arrows-expand",
        "move-right" => "arrow-right-to-line",
        "move-vertical" => "arrows-expand-vertical",
        "music" => "music-note",
        "network" => "circles3-plus",
        "package" => "box",
        "paintbrush" => "paintbrush",
        "palette" => "palette",
        "panel-bottom" => "layout-footer",
        "panel-left" => "layout-side-content-left",
        "panel-right" => "layout-side-content-right",
        "panel-top" => "layout-header-cells",
        "panels-top-left" => "layout-tabs",
        "pause" => "pause",
        "pencil" => "pencil",
        "pencil-line" => "pencil-to-line",
        "picture-in-picture" => "layout-side-content-right",
        "picture-in-picture-2" => "layout-side-content-right",
        "pin" => "pin",
        "pin-off" => "pin-slash",
        "plane" => "plane",
        "play" => "play",
        "plus" => "plus",
        "power" => "power",
        "printer" => "printer",
        "projector" => "display",
        "puzzle" => "puzzle",
        "quote" => "quote-open",
        "redo-2" => "arrow-shape-turn-up-right",
        "refresh-cw" => "arrow-rotate-right",
        "repeat" => "arrows-rotate-right",
        "replace" => "arrow-right-arrow-left",
        "rotate-ccw" => "arrow-rotate-left",
        "rotate-ccw-square" => "arrow-rotate-left",
        "rotate-cw" => "arrow-rotate-right",
        "rotate-cw-square" => "arrow-rotate-right",
        "rows-2" => "layout-rows",
        "rows-3" => "layout-rows3",
        "ruler" => "arrows-expand-horizontal",
        "save" => "floppy-disk",
        "scan-eye" => "eye-dashed",
        "scissors" => "scissors",
        "scroll-text" => "receipt",
        "search" => "magnifier",
        "search-slash" => "magnifier",
        "send" => "paper-plane",
        "server" => "server",
        "settings" => "gear",
        "settings-2" => "sliders",
        "share" => "arrow-up-from-square",
        "share-2" => "arrow-up-from-square",
        "shield-alert" => "shield-exclamation",
        "shield-check" => "shield-check",
        "skip-back" => "backward-step",
        "skip-forward" => "forward-step",
        "sliders-horizontal" => "sliders",
        "snowflake" => "snowflake",
        "sparkles" => "sparkles",
        "square" => "square",
        "square-arrow-out-up-right" => "arrow-up-right-from-square",
        "square-check" => "square-check",
        "square-chevron-right" => "chevron-right",
        "square-menu" => "square-list-ul",
        "square-plus" => "square-plus",
        "square-split-horizontal" => "layout-split-rows",
        "square-terminal" => "terminal",
        "star" => "star",
        "sun" => "sun",
        "sun-moon" => "moon",
        "tag" => "tag",
        "terminal" => "terminal",
        "text-align-justify" => "text-align-justify",
        "text-cursor-input" => "font-cursor",
        "timer" => "stopwatch",
        "trash" => "trash-bin",
        "trash-2" => "trash-bin",
        "triangle-alert" => "triangle-exclamation",
        "type" => "font",
        "undo-2" => "arrow-shape-turn-up-left",
        "upload" => "arrow-up-from-line",
        "usb" => "plug-wire",
        "user" => "person",
        "users" => "persons",
        "video" => "video",
        "volume" => "volume-off",
        "volume-1" => "volume-low",
        "volume-2" => "volume",
        "volume-off" => "volume-slash",
        "volume-x" => "volume-xmark",
        "wand" => "magic-wand",
        "wand-sparkles" => "magic-wand",
        "wrench" => "wrench",
        "x" => "xmark",
        "zap" => "thunderbolt",
        "zoom-in" => "magnifier-plus",
        "zoom-out" => "magnifier-minus",
    }
    native_symbols {
        "panel-left-open" => "panel-left-open",
        "panel-left-close" => "panel-left-close",
        "panel-right-close" => "panel-right-close",
        "trash-off" => "trash-off",
        "battery" => "battery",
        "battery-charging" => "battery-charging",
        "battery-full" => "battery-full",
        "battery-low" => "battery-low",
        "battery-medium" => "battery-medium",
        "battery-warning" => "battery-warning",
        "bluetooth" => "bluetooth",
        "bluetooth-connected" => "bluetooth-connected",
        "bluetooth-off" => "bluetooth-off",
        "cast" => "cast",
        "clipboard-paste" => "clipboard-paste",
        "cloud-download" => "cloud-download",
        "cloud-drizzle" => "cloud-drizzle",
        "cloud-fog" => "cloud-fog",
        "cloud-hail" => "cloud-hail",
        "cloud-lightning" => "cloud-lightning",
        "cloud-moon" => "cloud-moon",
        "cloud-rain" => "cloud-rain",
        "cloud-snow" => "cloud-snow",
        "cloud-sun" => "cloud-sun",
        "globe-off" => "globe-off",
        "leaf" => "leaf",
        "sunset" => "sunset",
        "wifi" => "wifi",
        "wifi-high" => "wifi-high",
        "wifi-low" => "wifi-low",
        "wifi-off" => "wifi-off",
        "wifi-zero" => "wifi-zero",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_nav::{CATS, SUBS};
    use gpui_kit::assets::IconName as Icon;

    #[test]
    fn referenced_command_icons_do_not_fall_back_to_the_toolkit() {
        let variants: std::collections::HashMap<_, _> = Icon::ALL.iter()
            .map(|&icon| (format!("{icon:?}"), icon))
            .collect();
        let mut dirs = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        let mut seen = std::collections::HashSet::new();
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                if path.extension().is_none_or(|ext| ext != "rs") || path.ends_with("path_assets.rs") {
                    continue;
                }
                let source = std::fs::read_to_string(&path).unwrap();
                let mut aliases = vec!["IconName"];
                aliases.extend(source.split("IconName as ").skip(1).filter_map(|s| s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next()));
                for alias in aliases {
                    for usage in source.split(&format!("{alias}::")).skip(1) {
                        let name = usage.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap();
                        if let Some(icon) = variants.get(name).filter(|&&icon| seen.insert(icon)) {
                            let asset = icon.path();
                            assert_ne!(PathAssets.load(&asset).unwrap(), AllAssets.load(&asset).unwrap(),
                                "{} uses the toolkit fallback for {name}", path.display());
                        }
                    }
                }
            }
        }
        assert!(seen.contains(&Icon::House) && seen.contains(&Icon::BluetoothConnected));
    }

    #[test]
    fn settings_and_primary_commands_use_path_assets() {
        let settings = CATS.iter().map(|(_, icon, _)| *icon).chain(SUBS.iter().map(|sub| sub.icon));
        let commands = [
            Icon::House, Icon::SquareTerminal, Icon::Scissors, Icon::Copy,
            Icon::ClipboardPaste, Icon::TextCursorInput, Icon::Share2, Icon::Trash,
            Icon::ArrowUpDown, Icon::LayoutGrid, Icon::Wrench, Icon::ListFilter,
            Icon::PanelLeft, Icon::PanelRight, Icon::Pin, Icon::Settings,
        ];
        for icon in settings.chain(commands) {
            let path = icon.path();
            assert_ne!(PathAssets.load(&path).unwrap(), AllAssets.load(&path).unwrap(), "{path} fell back to the toolkit asset");
            let data = PathAssets.load(&path).unwrap().expect("bundled asset");
            assert!(data.starts_with(b"<svg"), "{path} is not a vector symbol");
        }
    }

    #[test]
    fn adjacent_settings_and_status_levels_have_distinct_artwork() {
        let groups: &[&[Icon]] = &[
            &[Icon::AppWindow, Icon::PanelTop, Icon::PanelsTopLeft],
            &[Icon::PanelLeft, Icon::PanelLeftOpen, Icon::PanelLeftClose, Icon::PanelRightClose],
            &[Icon::Trash, Icon::TrashOff],
            &[Icon::WifiOff, Icon::WifiZero, Icon::WifiLow, Icon::WifiHigh, Icon::Wifi],
            &[Icon::Battery, Icon::BatteryLow, Icon::BatteryMedium, Icon::BatteryFull, Icon::BatteryWarning, Icon::BatteryCharging],
            &[Icon::Bluetooth, Icon::BluetoothOff, Icon::BluetoothConnected],
            &[Icon::VolumeOff, Icon::VolumeX, Icon::Volume, Icon::Volume1, Icon::Volume2],
            &[Icon::ClipboardPaste, Icon::Copy, Icon::FileDown],
        ];
        for group in groups {
            let mut seen = std::collections::HashSet::new();
            for icon in *group {
                let path = icon.path();
                let asset = PathAssets.load(&path).unwrap().expect("bundled command or status symbol");
                assert_ne!(Some(&asset), AllAssets.load(&path).unwrap().as_ref(), "{path} uses the toolkit fallback");
                assert!(seen.insert(asset), "{path} duplicates another symbol in this group");
            }
        }
    }
}
