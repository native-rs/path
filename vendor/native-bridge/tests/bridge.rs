use native_bridge::{
    autostart::{AutostartError, run_command, validate_entry_name},
    hotkey::{Hotkey, Modifiers},
    instance::{InstanceError, mutex_name},
    ipc::{IpcError, MAX_FRAME, pipe_path, read_frame, write_frame},
    message_window::{WM_APP, WM_HOTKEY, is_forwarded},
    theme::SystemTheme,
    tray::TrayConfig,
    window::{Backdrop, CornerStyle, WindowChrome},
};
use std::io::Cursor;

#[test]
fn pipe_mutex_and_autostart_names_reject_invalid_ids() {
    assert_eq!(pipe_path("host", 1).unwrap(), r"\\.\pipe\native.host.1");
    assert_eq!(mutex_name("clip").unwrap(), "Local\\native.clip.instance");
    assert!(validate_entry_name("native.clip").is_ok());
    assert!(matches!(
        pipe_path("../evil", 1),
        Err(IpcError::InvalidEndpoint)
    ));
    assert!(matches!(
        mutex_name("BadName"),
        Err(InstanceError::InvalidAppId)
    ));
    assert!(matches!(
        validate_entry_name("bad/name"),
        Err(AutostartError::InvalidName)
    ));
}

#[test]
fn ipc_frame_round_trip_and_limits() {
    let mut buf = Cursor::new(Vec::new());
    write_frame(&mut buf, b"hello native.").unwrap();
    buf.set_position(0);
    assert_eq!(read_frame(&mut buf).unwrap(), b"hello native.");

    let mut empty = Cursor::new(Vec::new());
    assert!(matches!(
        write_frame(&mut empty, b""),
        Err(IpcError::EmptyFrame)
    ));

    let big = vec![0u8; MAX_FRAME + 1];
    assert!(matches!(
        write_frame(&mut empty, &big),
        Err(IpcError::FrameTooLarge(_))
    ));
}

#[test]
fn hotkey_tray_theme_and_chrome_defaults() {
    let hk = Hotkey {
        id: 1,
        modifiers: Modifiers {
            win: true,
            shift: true,
            ..Default::default()
        },
        vk: 0x56,
    };
    assert_eq!(hk.modifiers.to_win32(), 0x4000 | 0x0008 | 0x0004);
    let chrome = WindowChrome::default();
    assert_eq!(chrome.backdrop, Backdrop::MicaAlt);
    assert_eq!(chrome.corners, CornerStyle::Round);
    assert_ne!(SystemTheme::Light, SystemTheme::Dark);
    let tray = TrayConfig {
        id: 1,
        tooltip: "native. Clip".to_string(),
        callback_message: 0x8001,
        icon_handle: None,
    };
    assert_eq!(tray.id, 1);
}

#[test]
fn read_frame_rejects_oversized_and_empty_headers_before_allocating() {
    let oversized = ((MAX_FRAME + 1) as u32).to_le_bytes();
    assert!(matches!(
        read_frame(&mut Cursor::new(oversized.to_vec())),
        Err(IpcError::FrameTooLarge(_))
    ));
    assert!(matches!(
        read_frame(&mut Cursor::new(vec![0u8; 4])),
        Err(IpcError::EmptyFrame)
    ));
    assert!(matches!(
        read_frame(&mut Cursor::new(vec![5, 0, 0, 0, b'a'])),
        Err(IpcError::Io(_))
    ));
}

#[test]
fn autostart_command_is_quoted_and_rejects_unsafe_paths() {
    assert_eq!(
        run_command(r"C:\Program Files\native\clip.exe").unwrap(),
        r#""C:\Program Files\native\clip.exe""#
    );
    assert!(run_command(r"\\server\share\clip.exe").is_ok());
    for bad in ["clip.exe", r#"C:\a" --evil"#, "C:\\a\nb.exe", ""] {
        assert!(matches!(run_command(bad), Err(AutostartError::InvalidPath)));
    }
}

#[test]
fn message_window_forwards_hotkeys_and_app_messages_only() {
    assert!(is_forwarded(WM_HOTKEY));
    assert!(is_forwarded(WM_APP));
    assert!(is_forwarded(0xC123));
    assert!(!is_forwarded(0x0010));
    assert!(!is_forwarded(0x0400));
}

#[cfg(windows)]
mod windows {
    use native_bridge::{
        autostart::{is_autostart_enabled, set_autostart},
        instance::{InstanceError, SingleInstance, current_session_id},
        ipc::{IpcError, PipeListener, connect_pipe, read_frame, write_frame},
        message_window::{Message, MessageWindow, WM_APP, post_message},
    };
    use std::{ops::ControlFlow, thread, time::Duration};

    fn unique(prefix: &str) -> String {
        format!("{prefix}-{}", std::process::id())
    }

    #[test]
    fn pipe_serves_consecutive_clients_and_owns_its_name() {
        let session = current_session_id().unwrap();
        let endpoint = unique("test-pipe");
        let mut listener = PipeListener::bind(&endpoint, session).unwrap();
        assert!(matches!(
            PipeListener::bind(&endpoint, session),
            Err(IpcError::Io(_))
        ));

        // A client that leaves before `accept` must not block the ones after it.
        drop(connect_pipe(&endpoint, session, Duration::from_secs(5)).unwrap());

        let server = thread::spawn(move || {
            let mut gone = listener.accept().unwrap();
            assert!(read_frame(&mut gone).is_err());
            for _ in 0..2 {
                let mut stream = listener.accept().unwrap();
                let mut request = read_frame(&mut stream).unwrap();
                request.reverse();
                write_frame(&mut stream, &request).unwrap();
            }
        });
        for payload in [b"abc".as_slice(), b"native".as_slice()] {
            let mut client = connect_pipe(&endpoint, session, Duration::from_secs(5)).unwrap();
            write_frame(&mut client, payload).unwrap();
            let mut expected = payload.to_vec();
            expected.reverse();
            assert_eq!(read_frame(&mut client).unwrap(), expected);
        }
        server.join().unwrap();
        assert!(connect_pipe(&endpoint, session, Duration::from_millis(50)).is_err());
    }

    #[test]
    fn second_instance_is_refused_until_the_first_exits() {
        let app = unique("test-app");
        let first = SingleInstance::acquire(&app).unwrap();
        assert!(matches!(
            SingleInstance::acquire(&app),
            Err(InstanceError::AlreadyRunning)
        ));
        drop(first);
        SingleInstance::acquire(&app).unwrap();
    }

    #[test]
    fn autostart_entry_round_trips_in_hkcu() {
        let name = unique("native.test");
        let exe = std::env::current_exe().unwrap();
        set_autostart(&name, exe.to_str().unwrap(), true).unwrap();
        assert!(is_autostart_enabled(&name));
        set_autostart(&name, "", false).unwrap();
        assert!(!is_autostart_enabled(&name));
        set_autostart(&name, "", false).unwrap();
    }

    #[test]
    fn message_window_delivers_posts_from_another_thread() {
        let window = MessageWindow::create().unwrap();
        let hwnd = window.hwnd();
        let sender = thread::spawn(move || {
            for value in 1..=3 {
                let message = Message {
                    id: WM_APP + 1,
                    wparam: value,
                    lparam: 0,
                };
                post_message(hwnd, message).unwrap();
            }
        });
        let mut seen = Vec::new();
        window
            .run(|message| {
                seen.push(message.wparam);
                if seen.len() == 3 {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            })
            .unwrap();
        sender.join().unwrap();
        assert_eq!(seen, [1, 2, 3]);
    }
}

#[test]
fn full_length_sdk_ids_fit_every_windows_name() {
    for size in [32, 33, 48, 49] {
        let id = "a".repeat(size);
        let full = format!("native.{id}");
        let valid = size <= 48;
        assert_eq!(pipe_path(&id, 1).is_ok(), valid);
        assert_eq!(mutex_name(&id).is_ok(), valid);
        assert_eq!(validate_entry_name(&full).is_ok(), valid);
    }
}

#[cfg(windows)]
#[test]
fn desktop_hotkey_can_be_registered_again_after_drop() {
    use native_bridge::{hotkey::RegisteredHotkey, message_window::MessageWindow};
    let window = MessageWindow::create().unwrap();
    let hotkey = Hotkey {
        id: 17,
        modifiers: Modifiers {
            alt: true,
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        vk: 0x87, // F24
    };
    let first = RegisteredHotkey::register(window.hwnd(), hotkey).unwrap();
    assert_eq!(first.id(), hotkey.id);
    drop(first);
    let _second = RegisteredHotkey::register(window.hwnd(), hotkey).unwrap();
}

#[cfg(windows)]
#[test]
fn tray_icon_can_be_removed_and_recreated() {
    use native_bridge::{message_window::MessageWindow, tray::TrayIcon};
    let window = MessageWindow::create().unwrap();
    let config = TrayConfig {
        id: 1,
        tooltip: "native. Проверка трея".into(),
        callback_message: WM_APP + 3,
        icon_handle: None,
    };
    let first = TrayIcon::create(window.hwnd(), &config).unwrap();
    drop(first);
    let _second = TrayIcon::create(window.hwnd(), &config).unwrap();
}
