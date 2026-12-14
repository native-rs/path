use gpui_kit::{AssetSource, Result, SharedString, assets::AllAssets};
use std::borrow::Cow;

pub(crate) struct PathAssets;

/// A command icon of native. by its file name in `native-rs/design`: the one set every native. app draws, read from `native-ui`
/// so Path carries no copy of it.
fn fluent(file: &str) -> Option<&'static [u8]> {
    native_ui::Icon::ALL.iter().find(|icon| icon.name() == file)?.svg()
}

macro_rules! path_icons {
    ($($family:ident { $($name:literal => $file:literal,)* })+) => {
        impl AssetSource for PathAssets {
            fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
                match path {
                    $($(concat!("icons/", $name, ".svg") => Ok($family($file).map(Cow::Borrowed)),)*)+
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
    fluent {
        "a-large-small" => "text_case_title",
        "activity" => "pulse",
        "app-window" => "window",
        "archive" => "archive",
        "arrow-down" => "arrow_down",
        "arrow-down-to-line" => "arrow_download",
        "arrow-down-up" => "arrow_sort",
        "arrow-down-wide-narrow" => "text_number_list_ltr",
        "arrow-left" => "arrow_left",
        "arrow-left-right" => "arrow_swap",
        "arrow-right" => "arrow_right",
        "arrow-up" => "arrow_up",
        "arrow-up-down" => "arrow_sort",
        "arrow-up-right" => "arrow_up_right",
        "arrow-up-to-line" => "arrow_upload",
        "at-sign" => "mention",
        "badge-check" => "checkmark_circle",
        "bell" => "alert",
        "bell-off" => "alert_off",
        "bookmark" => "bookmark",
        "calendar" => "calendar_ltr",
        "calendar-clock" => "calendar_ltr",
        "calendar-days" => "calendar_ltr",
        "calendar-plus" => "calendar_ltr",
        "camera" => "camera",
        "case-sensitive" => "text_case_title",
        "chart-pie" => "data_pie",
        "check" => "checkmark",
        "chevron-down" => "chevron_down",
        "chevron-left" => "chevron_left",
        "chevron-right" => "chevron_right",
        "chevron-up" => "chevron_up",
        "chevrons-down-up" => "arrow_minimize_vertical",
        "chevrons-up" => "chevron_double_up",
        "chevrons-up-down" => "chevron_up_down",
        "circle-alert" => "error_circle",
        "circle-check" => "checkmark_circle",
        "circle-plus" => "add_circle",
        "circle-slash" => "prohibited",
        "circle-x" => "dismiss_circle",
        "clipboard-copy" => "copy",
        "clock" => "clock",
        "cloud" => "cloud",
        "code" => "code",
        "coffee" => "drink_coffee",
        "cog" => "settings",
        "columns-2" => "layout_column_two",
        "columns-3" => "layout_column_three",
        "command" => "keyboard",
        "copy" => "copy",
        "copy-check" => "copy_select",
        "copy-plus" => "copy_add",
        "cpu" => "developer_board",
        "crop" => "crop",
        "crosshair" => "target",
        "diff" => "branch_compare",
        "disc-3" => "record",
        "download" => "arrow_download",
        "eject" => "arrow_upload",
        "ellipsis" => "more_horizontal",
        "eraser" => "eraser",
        "ethernet-port" => "plug_connected",
        "external-link" => "open",
        "eye" => "eye",
        "eye-off" => "eye_off",
        "file" => "document",
        "file-archive" => "folder_zip",
        "file-check" => "document_checkmark",
        "file-code" => "document_code",
        "file-diff" => "branch_compare",
        "file-down" => "document_arrow_down",
        "file-image" => "image",
        "file-music" => "music_note_1",
        "file-pen" => "compose",
        "file-plus" => "document_add",
        "file-search" => "document_search",
        "file-spreadsheet" => "grid_dots",
        "file-text" => "document_text",
        "file-type" => "text_t",
        "file-video-camera" => "video",
        "files" => "document_multiple",
        "folder" => "folder",
        "folder-cog" => "settings",
        "folder-down" => "folder_open_down",
        "folder-input" => "folder_arrow_left",
        "folder-open" => "folder_open",
        "folder-output" => "folder_arrow_right",
        "folder-plus" => "folder_add",
        "folder-plus-2" => "folder_add",
        "folder-search" => "folder_search",
        "folder-sync" => "folder_sync",
        "folder-tree" => "text_bullet_list_tree",
        "folder-up" => "folder_arrow_up",
        "folder-x" => "folder_warning",
        "gauge" => "top_speed",
        "git-branch" => "branch",
        "git-branch-plus" => "branch_request",
        "git-commit-horizontal" => "branch_request",
        "git-compare" => "branch_compare",
        "git-compare-arrows" => "branch_compare",
        "git-fork" => "branch_fork",
        "globe" => "globe",
        "hard-drive" => "hard_drive",
        "hash" => "number_symbol",
        "headphones" => "headphones",
        "image" => "image",
        "images" => "image_copy",
        "inbox" => "mail_inbox",
        "info" => "info",
        "keyboard" => "keyboard",
        "languages" => "globe",
        "layers" => "layer",
        "layout-grid" => "grid",
        "layout-list" => "list",
        "layout-panel-left" => "panel_left",
        "library" => "library",
        "link" => "link",
        "list" => "text_bullet_list_ltr",
        "list-checks" => "task_list_ltr",
        "list-filter" => "filter",
        "list-plus" => "text_number_list_ltr",
        "list-tree" => "branch",
        "loader-circle" => "circle_hint",
        "lock" => "lock_closed",
        "log-out" => "sign_out",
        "magnet" => "link",
        "map-pin" => "location",
        "maximize" => "arrow_expand",
        "maximize-2" => "arrow_expand",
        "menu" => "navigation",
        "mic" => "mic",
        "mic-off" => "mic_off",
        "minimize-2" => "arrow_minimize",
        "minus" => "subtract",
        "monitor" => "desktop",
        "moon" => "weather_moon",
        "mouse" => "hand_point",
        "mouse-pointer" => "arrow_up_left",
        "mouse-pointer-click" => "hand_point",
        "move" => "arrow_expand",
        "move-right" => "arrow_export_ltr",
        "move-vertical" => "arrow_bidirectional_up_down",
        "music" => "music_note_1",
        "network" => "apps_add_in",
        "package" => "box",
        "paintbrush" => "paint_brush",
        "palette" => "color",
        "panel-bottom" => "panel_bottom",
        "panel-left" => "panel_left",
        "panel-right" => "panel_right",
        "panel-top" => "table",
        "panels-top-left" => "tabs",
        "pause" => "pause",
        "pencil" => "edit",
        "pencil-line" => "edit_line_horizontal_3",
        "picture-in-picture" => "panel_right",
        "picture-in-picture-2" => "panel_right",
        "pin" => "pin",
        "pin-off" => "pin_off",
        "plane" => "airplane",
        "play" => "play",
        "plus" => "add",
        "power" => "power",
        "printer" => "print",
        "projector" => "desktop",
        "puzzle" => "puzzle_piece",
        "quote" => "text_quote",
        "redo-2" => "arrow_forward",
        "refresh-cw" => "arrow_clockwise",
        "repeat" => "arrow_sync",
        "replace" => "arrow_swap",
        "rotate-ccw" => "arrow_counterclockwise",
        "rotate-ccw-square" => "arrow_counterclockwise",
        "rotate-cw" => "arrow_clockwise",
        "rotate-cw-square" => "arrow_clockwise",
        "rows-2" => "layout_row_two",
        "rows-3" => "layout_row_three",
        "ruler" => "arrow_bidirectional_left_right",
        "save" => "save",
        "scan-eye" => "eye_off",
        "scissors" => "cut",
        "scroll-text" => "receipt",
        "search" => "search",
        "search-slash" => "search",
        "send" => "send",
        "server" => "server",
        "settings" => "settings",
        "settings-2" => "options",
        "share" => "share",
        "share-2" => "share",
        "shield-alert" => "shield_error",
        "shield-check" => "shield_checkmark",
        "skip-back" => "previous",
        "skip-forward" => "next",
        "sliders-horizontal" => "options",
        "snowflake" => "weather_snowflake",
        "sparkles" => "sparkle",
        "square" => "square",
        "square-arrow-out-up-right" => "open",
        "square-check" => "checkbox_checked",
        "square-chevron-right" => "chevron_right",
        "square-menu" => "list",
        "square-plus" => "add_square",
        "square-split-horizontal" => "split_horizontal",
        "square-terminal" => "window_console",
        "star" => "star",
        "sun" => "weather_sunny",
        "sun-moon" => "weather_moon",
        "tag" => "tag",
        "terminal" => "window_console",
        "text-align-justify" => "text_align_justify",
        "text-cursor-input" => "rename",
        "timer" => "timer",
        "trash" => "delete",
        "trash-2" => "delete",
        "triangle-alert" => "warning",
        "type" => "text_font",
        "undo-2" => "arrow_reply",
        "upload" => "arrow_upload",
        "user" => "person",
        "users" => "people",
        "video" => "video",
        "volume" => "speaker_0",
        "volume-1" => "speaker_1",
        "volume-2" => "speaker_2",
        "volume-off" => "speaker_off",
        "volume-x" => "speaker_mute",
        "wand" => "wand",
        "wand-sparkles" => "wand",
        "wrench" => "wrench",
        "x" => "dismiss",
        "zap" => "flash",
        "zoom-in" => "zoom_in",
        "zoom-out" => "zoom_out",
        "house" => "home",
        "usb" => "usb_stick",
        "panel-left-open" => "panel_left_expand",
        "panel-left-close" => "panel_left_contract",
        "panel-right-close" => "panel_right_contract",
        "trash-off" => "delete_off",
        "battery" => "battery_0",
        "battery-charging" => "battery_charge",
        "battery-full" => "battery_10",
        "battery-low" => "battery_2",
        "battery-medium" => "battery_5",
        "battery-warning" => "battery_warning",
        "bluetooth" => "bluetooth",
        "bluetooth-connected" => "bluetooth_connected",
        "bluetooth-off" => "bluetooth_disabled",
        "cast" => "cast",
        "clipboard-paste" => "clipboard_paste",
        "cloud-download" => "cloud_arrow_down",
        "cloud-drizzle" => "weather_drizzle",
        "cloud-fog" => "weather_fog",
        "cloud-hail" => "weather_hail_day",
        "cloud-lightning" => "weather_thunderstorm",
        "cloud-moon" => "weather_partly_cloudy_night",
        "cloud-rain" => "weather_rain",
        "cloud-snow" => "weather_snow",
        "cloud-sun" => "weather_partly_cloudy_day",
        "globe-off" => "globe_off",
        "leaf" => "leaf_one",
        "sunset" => "weather_sunny_low",
        "wifi" => "wifi_1",
        "wifi-high" => "wifi_2",
        "wifi-low" => "wifi_3",
        "wifi-off" => "wifi_off",
        "wifi-zero" => "wifi_4",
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
