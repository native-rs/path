use native_contracts::{
    Action, AppId, Request,
    manifest::{Intent, Manifest},
    runtime::{Catalog, Subscription, activate, request},
};
use std::{fs, io::ErrorKind, path::PathBuf};
struct Fixture(PathBuf, Catalog);
impl Fixture {
    fn new() -> Self {
        let dir =
            std::env::temp_dir().join(request("native.hub", Action::Hello {}).unwrap().request_id);
        Self(dir.clone(), Catalog::new(dir).unwrap())
    }
    fn install(&self, key: &str) -> PathBuf {
        let dir = self.0.join("Programs/native/apps").join(key);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(format!("{key}.exe")), []).unwrap();
        fs::write(dir.join("native.json"),format!(r#"{{"schema":1,"id":"native.{key}","name":"Example","version":"1.0.0","group":"files","help":"Тест","intents":["file.preview"]}}"#)).unwrap();
        dir
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn live_discovery_and_settings_survive_removal() {
    let f = Fixture::new();
    let c = &f.1;
    let mut sub = Subscription::new(c);
    let dir = f.install("example");
    assert_eq!(sub.poll(c).unwrap().len(), 1);
    assert_eq!(c.providers(Intent::Preview)[0].id, "native.example");
    assert!(c.providers(Intent::Analyze).is_empty());
    let file = dir.join("native.json");
    fs::write(
        &file,
        fs::read_to_string(&file).unwrap().replace("1.0.0", "1.0.1"),
    )
    .unwrap();
    assert!(sub.poll(c).is_some());
    assert_eq!(sub.current().manifests[0].version, "1.0.1");
    let before = c.read_core().unwrap();
    let mut keyed = before.clone();
    keyed
        .bind_installed(c, "native.example", Some('V'))
        .unwrap();
    c.write_core(&before, &keyed).unwrap();
    assert!(!f.0.join("native/core/settings.v1.json").exists());
    assert_eq!(c.read_core().unwrap(), keyed);
    c.set_enabled("native.example", false).unwrap();
    assert!(!sub.poll(c).unwrap()[0].enabled);
    assert!(c.providers(Intent::Preview).is_empty());
    assert_eq!(
        c.resolve("native.example", None).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    c.set_enabled("native.example", true).unwrap();
    assert!(c.resolve("native.example", Some("file.preview")).is_ok());
    assert!(
        c.resolve("native.example", Some("clip.history.open"))
            .is_err()
    );
    fs::remove_file(dir.join("example.exe")).unwrap();
    assert!(sub.poll(c).unwrap().is_empty());
    assert!(c.read_core().is_ok());
}
#[test]
fn reject_paths_impersonation_invalid_and_oversize() {
    let f = Fixture::new();
    let dir = f.install("abc");
    let original = fs::read_to_string(dir.join("native.json")).unwrap();
    for bad in [
        original.replace("native.abc", "native.pack"),
        original.replace("native.abc", "native.con"),
        original.replace("native.abc", "native../abc"),
        original.replace("1.0.0", "x"),
        original.replace("file.preview", "open.cmd"),
        original.replace("file.preview", "file.preview\",\"file.preview"),
        original.replace("\"schema\":1", "\"schema\":2"),
        original.replace("\"schema\":1", "\"schema\":1,\"command\":\"anything\""),
        " ".repeat(8193),
    ] {
        assert!(Manifest::parse(bad.as_bytes()).is_err());
    }
    f.install("path");
    fs::write(
        dir.join("native.json"),
        original.replace("native.abc", "native.xyz"),
    )
    .unwrap();
    assert_eq!(f.1.snapshot().rejected, 2);
    assert!(f.1.list().is_empty());
    assert!(!f.1.enabled("native../abc"));
}
#[test]
fn typed_intents_validate_and_round_trip() {
    let req = |path: &str| {
        request(
            "native.path",
            Action::OpenWith {
                app: AppId::parse("native.peek").unwrap(),
                intent: Intent::Preview,
                path: path.into(),
            },
        )
    };
    for bad in ["../bad", "", r"\\.\pipe\foo", "--open", "C:\\a\0b"] {
        assert!(req(bad).is_err())
    }
    let r = req(r"C:\Мои файлы\тест.txt").unwrap();
    assert_eq!(
        Request::decode(&native_contracts::encode_payload(&r).unwrap()).unwrap(),
        r
    );
}
#[test]
fn disabled_sender_cannot_dispatch_from_stale_menu() {
    let f = Fixture::new();
    f.1.set_enabled("native.srez", false).unwrap();
    let req = activate("native.srez", "native.clip").unwrap();
    assert_eq!(
        f.1.dispatch(&req).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
}
#[cfg(unix)]
#[test]
fn reject_redirected_executable() {
    let f = Fixture::new();
    let exe = f.install("abc").join("abc.exe");
    fs::remove_file(&exe).unwrap();
    std::os::unix::fs::symlink(std::env::current_exe().unwrap(), exe).unwrap();
    assert!(f.1.find("native.abc").is_none());
}
#[test]
#[ignore = "local filesystem timing, no machine-independent threshold"]
fn measure_catalog() {
    let f = Fixture::new();
    for i in 0..96 {
        f.install(&format!("demo{i}"));
        if ![0, 9, 49, 95].contains(&i) {
            continue;
        }
        let mut times = vec![];
        for _ in 0..200 {
            let now = std::time::Instant::now();
            let data = std::hint::black_box(f.1.snapshot());
            times.push(now.elapsed().as_micros());
            assert_eq!(data.apps.len(), i + 1);
        }
        times.sort_unstable();
        println!("apps={} p50={}us p95={}us", i + 1, times[99], times[189]);
    }
}

#[test]
fn archive_handoff_is_limited_to_supported_containers() {
    for name in [
        "Проект.ZIP",
        "Данные.tar",
        "папка.TAR.GZ",
        "a.TgZ",
        "Папка.7Z",
        "Отчёт.RaR",
    ] {
        let r = request(
            "native.path",
            Action::OpenArchive {
                archive: format!(r"C:\Мои файлы\{name}"),
            },
        )
        .unwrap();
        assert_eq!(
            Request::decode(&native_contracts::encode_payload(&r).unwrap()).unwrap(),
            r
        );
    }
    for name in [
        ".tar",
        ".tar.gz",
        "notes.gz",
        "a.zip.exe",
        ".rar",
        ".7z",
        "foo.rar.exe",
        "foo.tgz:stream",
        "a.яя",
    ] {
        assert!(
            request(
                "native.path",
                Action::OpenArchive {
                    archive: format!(r"C:\{name}")
                }
            )
            .is_err()
        );
    }
}
