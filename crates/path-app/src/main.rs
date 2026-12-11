#![windows_subsystem = "windows"]

mod app;
mod install;
mod instance;
mod file_ops;
mod preview;
mod update;

use gpui_kit::*;
use install::InstallMode;
use std::path::PathBuf;
use windows::{Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID, core::PCWSTR};

fn main() {
    let exe = std::env::current_exe().unwrap_or_default();
    let marker = std::fs::read_to_string(exe.with_file_name("installed.path")).ok();
    let mode = InstallMode::from_marker(marker.as_deref());
    let preferences = mode.preferences_path(&exe, dirs::config_local_dir().as_deref());
    let instance_id = mode.instance_name(&exe);
    let app_id: Vec<_> = mode.app_id().encode_utf16().chain([0]).collect();
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(PCWSTR(app_id.as_ptr()));
    }

    let initial = std::env::args_os().nth(1).map(PathBuf::from);
    let message = initial
        .as_ref()
        .and_then(|path| serde_json::to_string(path).ok())
        .unwrap_or_default();
    let instance::Role::Primary(_guard) = instance::acquire_app(&instance_id, &message) else {
        return;
    };
    let (send, receive) = async_channel::bounded(32);
    instance::serve_app(&instance_id, move |message| {
        let path = serde_json::from_str::<PathBuf>(&message).ok();
        let _ = send.try_send(path);
    });

    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            use std::borrow::Cow;
            let _ = cx.text_system().add_fonts(vec![
                Cow::Borrowed(native_ui::INTER_REGULAR),
                Cow::Borrowed(native_ui::INTER_BOLD),
            ]);
            app::bind_keys(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1120.), px(720.)),
                    cx,
                ))),
                window_min_size: Some(size(px(680.), px(440.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Path".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_background: WindowBackgroundAppearance::Opaque,
                ..Default::default()
            };
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let _ = cx.open_window(options, move |window, cx| {
                cx.new(|cx| {
                    app::PathWindow::new(
                        initial,
                        mode.installs_updates(),
                        preferences,
                        receive,
                        window,
                        cx,
                    )
                })
            });
            cx.activate(true);
        });
}
