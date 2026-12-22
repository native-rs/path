//! Isolated contract transport test. This small receiver is not Clip or Srez and
//! does not claim their system shortcuts. Actual product acceptance is separate.
#![cfg(windows)]
use native_bridge::integration_binding::{Binding, Message, Outcome, Owner, synchronize};
use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    process::{Child, Command},
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassW,
            WNDCLASSW,
        },
    },
    w,
};
thread_local! {static RECEIVER:RefCell<Option<(Message,PathBuf,String)>>=const{RefCell::new(None)};}
unsafe extern "system" fn proc(h: HWND, id: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let value = RECEIVER.with(|slot| {
        let owner = slot.borrow();
        let (msg, dir, mode) = owner.as_ref()?;
        if mode == "old" {
            return None;
        }
        msg.handle(
            id,
            wp,
            lp,
            || {
                if mode == "slow" {
                    thread::sleep(Duration::from_secs(2));
                }
                match fs::read_to_string(dir.join("desired")).ok()?.as_str() {
                    "1" => Some(true),
                    "0" => Some(false),
                    _ => None,
                }
            },
            |enabled| {
                let effect = if enabled && mode != "stock" {
                    Binding::Owned
                } else {
                    Binding::NotOwned
                };
                fs::write(
                    dir.join("applied"),
                    if effect == Binding::Owned {
                        "held"
                    } else {
                        "free"
                    },
                )
                .ok()?;
                Some(effect)
            },
        )
    });
    value.unwrap_or_else(|| unsafe { DefWindowProcW(h, id, wp, lp) })
}
#[test]
#[ignore = "fixture entry invoked by isolated_controller below"]
fn receiver_only() {
    let dir = PathBuf::from(std::env::var_os("NATIVE_BINDING_TEST_DIR").expect("test only"));
    let mode = std::env::var("NATIVE_BINDING_TEST_MODE").unwrap();
    let owner = if std::env::current_exe().unwrap().file_name().unwrap() == "Buffer.exe" {
        Owner::Clip
    } else {
        Owner::Srez
    };
    let (class, title) = match owner {
        Owner::Clip => (w!("Buffer.Clipboard.Panel"), w!("owner test")),
        Owner::Srez => (w!("SrezWindow"), w!("SrezService")),
    };
    let instance = unsafe { GetModuleHandleW(null()) };
    let descriptor = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: instance,
        lpszClassName: class,
        ..unsafe { std::mem::zeroed() }
    };
    assert_ne!(unsafe { RegisterClassW(&descriptor) }, 0);
    RECEIVER.with(|s| {
        *s.borrow_mut() = Some((Message::register(owner).unwrap(), dir.clone(), mode.clone()))
    });
    for _ in 0..if mode == "two" { 2 } else { 1 } {
        assert!(
            !unsafe {
                CreateWindowExW(
                    0,
                    class,
                    title,
                    0,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    instance,
                    null(),
                )
            }
            .is_null()
        );
    }
    fs::write(dir.join("ready"), "1").unwrap();
    let mut m: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut m, null_mut(), 0, 0) } > 0 {
        unsafe { DispatchMessageW(&m) };
    }
}
struct Fixture(Child);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn launch(exe: &Path, dir: &Path, mode: &str) -> Fixture {
    let ready = dir.join("ready");
    if ready.is_file() {
        fs::remove_file(&ready).unwrap();
    }
    let mut p = Fixture(
        Command::new(exe)
            .args(["--ignored", "--exact", "receiver_only"])
            .env("NATIVE_BINDING_TEST_DIR", dir)
            .env("NATIVE_BINDING_TEST_MODE", mode)
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(8);
    while !ready.exists() {
        assert!(
            p.0.try_wait().unwrap().is_none() && Instant::now() < deadline,
            "Fixture failed"
        );
        thread::sleep(Duration::from_millis(15));
    }
    p
}
#[test]
#[ignore = "run only on the hosted disposable Windows desktop"]
fn isolated_controller() {
    assert_eq!(
        std::env::var("RUNNER_ENVIRONMENT").as_deref(),
        Ok("github-hosted")
    );
    let root = std::env::temp_dir().join(format!(
        "native-binding-test-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    for (owner, file) in [(Owner::Clip, "Buffer.exe"), (Owner::Srez, "Srez.exe")] {
        let dir = root.join(file);
        fs::create_dir(&dir).unwrap();
        let exe = dir.join(file);
        fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        let other = dir.join("other");
        fs::create_dir(&other).unwrap();
        let foreign = other.join(file);
        fs::copy(&exe, &foreign).unwrap();
        let desired = dir.join("desired");
        let applied = dir.join("applied");
        fs::write(&desired, "0").unwrap();
        assert_eq!(synchronize(owner, &exe, false), Outcome::Deferred);
        {
            let _f = launch(&foreign, &dir, "normal");
            assert_eq!(synchronize(owner, &exe, false), Outcome::Unconfirmed);
            assert!(!applied.exists());
        }
        {
            let _f = launch(&exe, &dir, "normal");
            assert_eq!(synchronize(owner, &exe, true), Outcome::Conflict);
            assert!(!applied.exists());
            assert_eq!(
                synchronize(owner, &exe, false),
                Outcome::Applied(Binding::NotOwned)
            );
            assert_eq!(fs::read_to_string(&applied).unwrap(), "free");
            fs::write(&desired, "1").unwrap();
            assert_eq!(
                synchronize(owner, &exe, true),
                Outcome::Applied(Binding::Owned)
            );
            assert_eq!(fs::read_to_string(&applied).unwrap(), "held");
        }
        {
            let _f = launch(&exe, &dir, "stock");
            assert_eq!(
                synchronize(owner, &exe, true),
                Outcome::Applied(Binding::NotOwned)
            );
        }
        fs::remove_file(&applied).unwrap();
        for (mode, expected) in [
            ("two", Outcome::Unconfirmed),
            ("old", Outcome::Unsupported),
            ("slow", Outcome::Unconfirmed),
        ] {
            let _f = launch(&exe, &dir, mode);
            let begin = Instant::now();
            assert_eq!(synchronize(owner, &exe, true), expected);
            assert!(
                begin.elapsed() < Duration::from_millis(1500),
                "synchronous controller blocked"
            );
            assert!(
                !applied.exists(),
                "unexpected side effect in refused fixture {mode}"
            );
        }
    }
    fs::remove_dir_all(root).unwrap();
}
