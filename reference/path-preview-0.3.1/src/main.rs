#![windows_subsystem = "windows"]

mod app;
mod file_ops;
mod install;
mod instance;
mod preview;
mod update;

use gpui::{prelude::*, *};
use install::InstallMode;
use std::path::PathBuf;
use windows::{
    Win32::UI::{
        Shell::SetCurrentProcessExplicitAppUserModelID,
        WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
    },
    core::{PCWSTR, w},
};

fn main() {
    let registration = std::env::args_os().nth(1);
    let preview =
        registration.as_deref() == Some(std::ffi::OsStr::new("--native-register-preview"));
    if preview || registration.as_deref() == Some(std::ffi::OsStr::new("--native-register")) {
        if preview {
            if let Ok(catalog) = native_contracts::runtime::Catalog::current() {
                if let Some(app) = catalog.find("native.path") {
                    let marker =
                        std::fs::read_to_string(app.executable.with_file_name("installed.path"))
                            .ok();
                    if !install::can_replace_from_preview(marker.as_deref()) {
                        return;
                    }
                }
            }
        }
        std::process::exit(i32::from(
            native_contracts::runtime::register_self("native.path").is_err(),
        ));
    }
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

    gpui_platform::application().run(move |cx| {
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
        let opened = cx.open_window(options, move |window, cx| {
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
        cx.spawn(async move |cx| match opened.await {
            Ok(handle) => {
                cx.update(|app| {
                    let _ = handle.update(app, |_, window, _| {
                        window.activate_window();
                        window.refresh();
                    });
                });
            }
            Err(error) => {
                eprintln!("Не удалось открыть окно Path: {error:#}");
                let message = format!("Не удалось открыть окно Path.\n\n{error:#}");
                let wide_message: Vec<_> = message.encode_utf16().chain([0]).collect();
                unsafe {
                    MessageBoxW(
                        None,
                        PCWSTR(wide_message.as_ptr()),
                        w!("Path"),
                        MB_OK | MB_ICONERROR,
                    );
                }
                cx.update(|app| app.quit());
            }
        })
        .detach();
    });
}
