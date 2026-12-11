//! Path registers path_dialog.dll (crates/rf-dialog) as the
//! COM server of Windows' FileOpenDialog and FileSaveDialog classes, per user (HKCU, no admin).
//! Apps running as administrator don't read per-user COM registrations and keep Windows' own
//! dialog; so do 32-bit apps (nothing is registered under WOW6432Node).

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_registry::{CURRENT_USER, Key, Value};

pub const CLASSES: &str = r"Software\Classes";
pub const DLL_NAME: &str = "path_dialog.dll";
const CLSIDS: [&str; 2] = ["{DC1C5A9C-E88A-4dde-A5A1-60F82A20AEF7}", "{C0B4E2F3-BA21-4773-8DBA-335EC946EB8B}"];

fn server_key(classes_root: &str, clsid: &str) -> String {
    format!(r"{classes_root}\CLSID\{clsid}\InprocServer32")
}

fn registered(classes_root: &str, clsid: &str) -> Option<String> {
    CURRENT_USER.open(server_key(classes_root, clsid)).and_then(|k| k.get_string("")).ok()
}

fn ours(path: &str) -> bool {
    std::path::Path::new(path).file_name().and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(DLL_NAME))
}

fn if_present<T>(result: windows::core::Result<T>) -> windows::core::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.code() == ERROR_FILE_NOT_FOUND.to_hresult() => Ok(None),
        Err(error) => Err(error),
    }
}

fn remove_empty_key(path: &str, key: Key) -> anyhow::Result<()> {
    if key.keys()?.next().is_none() && key.values()?.next().is_none() {
        drop(key);
        if_present(CURRENT_USER.remove_tree(path))?;
    }
    Ok(())
}

/// Register both dialogs together. An existing handler from another product takes precedence.
pub fn enable(dll: &str, classes_root: &str) -> anyhow::Result<()> {
    let path = std::path::Path::new(dll);
    anyhow::ensure!(path.is_absolute() && path.is_file() && ours(dll), "Path dialog library unavailable");
    let paths = CLSIDS.map(|clsid| server_key(classes_root, clsid));
    let mut previous = Vec::with_capacity(paths.len());
    for path in &paths {
        let Some(key) = if_present(CURRENT_USER.open(path))? else {
            previous.push((None, None));
            continue;
        };
        let server = if_present(key.get_value(""))?;
        let threading = if_present(key.get_value("ThreadingModel"))?;
        anyhow::ensure!(
            if server.is_some() { key.get_string("").is_ok_and(|value| ours(&value)) } else { threading.is_none() },
            "Another application handles Windows file dialogs"
        );
        previous.push((server, threading));
    }
    for (index, path) in paths.iter().enumerate() {
        let result = CURRENT_USER.create(path).and_then(|key| {
            key.set_string("ThreadingModel", "Apartment")?;
            key.set_string("", dll)
        });
        if let Err(error) = result {
            for (path, (server, threading)) in paths.iter().zip(&previous).take(index + 1) {
                if let Some(key) = if_present(CURRENT_USER.options().read().write().open(path))? {
                    restore_value(&key, "", server.as_ref())?;
                    restore_value(&key, "ThreadingModel", threading.as_ref())?;
                    remove_empty_key(path, key)?;
                }
            }
            return Err(error.into());
        }
    }
    Ok(())
}

fn restore_value(key: &Key, name: &str, value: Option<&Value>) -> anyhow::Result<()> {
    if let Some(value) = value {
        key.set_value(name, value)?;
    } else {
        if_present(key.remove_value(name))?;
    }
    Ok(())
}

/// Return to Windows' handler without touching unrelated data in the same class.
pub fn disable(classes_root: &str) -> anyhow::Result<()> {
    for clsid in CLSIDS {
        let path = server_key(classes_root, clsid);
        let Some(key) = if_present(CURRENT_USER.options().read().write().open(&path))? else { continue };
        if key.get_string("").is_ok_and(|value| ours(&value)) {
            if_present(key.remove_value(""))?;
            if key.get_string("ThreadingModel").is_ok_and(|value| value.eq_ignore_ascii_case("Apartment")) {
                if_present(key.remove_value("ThreadingModel"))?;
            }
            remove_empty_key(&path, key)?;
            let parent = format!(r"{classes_root}\CLSID\{clsid}");
            if let Some(key) = if_present(CURRENT_USER.open(&parent))? {
                remove_empty_key(&parent, key)?;
            }
        }
    }
    Ok(())
}

/// The DLL paths the two classes are registered with now (ours or someone else's).
pub fn registered_paths(classes_root: &str) -> Vec<String> {
    CLSIDS.iter().filter_map(|c| registered(classes_root, c)).collect()
}

/// Whether either class is registered with our DLL (working or not).
pub fn any_ours(classes_root: &str) -> bool {
    CLSIDS.iter().any(|c| registered(classes_root, c).is_some_and(|p| ours(&p)))
}

/// Removes a registration of ours whose DLL no longer exists: on it every app's Open/Save dialog fails, and some apps crash
/// (issue 82). Windows' own dialog comes back. True when it removed one.
pub fn drop_dangling(classes_root: &str) -> bool {
    let dangling = CLSIDS.iter().any(|c| registered(classes_root, c).is_some_and(|p| ours(&p) && !std::path::Path::new(&p).exists()));
    dangling && disable(classes_root).is_ok()
}

pub fn is_enabled(classes_root: &str) -> bool {
    CLSIDS.iter().all(|c| registered(classes_root, c).is_some_and(|p| ours(&p)))
}

/// While enabled: registers `dll` if the registration points anywhere else (a newer build, a
/// new install). True when it changed something.
pub fn point_to(dll: &str, classes_root: &str) -> bool {
    let differs = CLSIDS.iter().any(|c| registered(classes_root, c).is_none_or(|p| !p.eq_ignore_ascii_case(dll)));
    is_enabled(classes_root) && differs && enable(dll, classes_root).is_ok()
}

/// While enabled, a DLL that moved (reinstalled elsewhere, rebuilt) would leave every app's
/// file dialog broken: point the registration at `dll`. True when it changed something.
pub fn heal(dll: &str, classes_root: &str) -> bool {
    let stale = CLSIDS.iter().any(|c| registered(classes_root, c).is_some_and(|p| ours(&p) && !p.eq_ignore_ascii_case(dll) && !std::path::Path::new(&p).exists()));
    stale && std::path::Path::new(dll).exists() && enable(dll, classes_root).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enable_upgrade_and_disable_keep_the_two_registry_views_separate() {
        use windows::Win32::System::Registry::{KEY_WOW64_32KEY, KEY_WOW64_64KEY};
        // Descendants of this private fixture key are redirected just like a real COM class.
        let root = format!(r"{CLASSES}\CLSID\PathDialogTestViews-{}", std::process::id());
        let base = std::env::temp_dir().join(format!("path-dialog-test-views-{}", std::process::id()));
        let make = |arch: &str| {
            let dir = base.join(arch);
            std::fs::create_dir_all(&dir).unwrap();
            let dll = dir.join(DLL_NAME);
            std::fs::write(&dll, b"test fixture").unwrap();
            dll.to_string_lossy().into_owned()
        };
        let native = make("x64");
        let x86 = make("x86");
        let native_update = make("x64-update");
        let read = |clsid: &str, access| {
            CURRENT_USER.options().read().access(access).open(server_key(&root, clsid)).and_then(|key| key.get_string("")).ok()
        };

        enable(&native, None, &root).unwrap();
        assert_eq!(read(CLSIDS[0], KEY_WOW64_64KEY.0), Some(native.clone()));
        assert_eq!(read(CLSIDS[0], KEY_WOW64_32KEY.0), None);
        assert!(point_to(&native_update, Some(&x86), &root));
        for clsid in CLSIDS {
            assert_eq!(read(clsid, KEY_WOW64_64KEY.0).as_deref(), Some(native_update.as_str()));
            assert_eq!(read(clsid, KEY_WOW64_32KEY.0).as_deref(), Some(x86.as_str()));
        }
        assert!(!point_to(&native_update, Some(&x86), &root));
        assert_eq!(registered_paths(&root).len(), 4);
        disable(&root).unwrap();
        assert!(registered_paths(&root).is_empty());

        let other = r"C:\Other\file-dialog.dll";
        let foreign = CURRENT_USER.options().read().write().create().access(KEY_WOW64_32KEY.0).open(server_key(&root, CLSIDS[1])).unwrap();
        foreign.set_string("", other).unwrap();
        assert!(enable(&native, Some(&x86), &root).is_err());
        assert_eq!(read(CLSIDS[0], KEY_WOW64_64KEY.0), None);
        enable(&native, None, &root).unwrap();
        assert!(point_to(&native_update, Some(&x86), &root), "the native handler can update independently");
        assert_eq!(read(CLSIDS[0], KEY_WOW64_64KEY.0).as_deref(), Some(native_update.as_str()));
        assert_eq!(read(CLSIDS[0], KEY_WOW64_32KEY.0), None);
        disable(&root).unwrap();
        assert_eq!(foreign.get_string("").unwrap(), other);
        drop(foreign);

        let (parent, name) = root.rsplit_once('\\').unwrap();
        for access in [KEY_WOW64_64KEY.0, KEY_WOW64_32KEY.0] {
            let key = CURRENT_USER.options().read().write().access(access).open(parent).unwrap();
            key.remove_tree(name).unwrap();
        }
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn enable_disable_heal_in_scratch_key() {
        let root = format!(r"Software\rustyfiles-dlg-test-{}\Classes", std::process::id());
        let dir = std::env::temp_dir().join(format!("rf-dlg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dll = dir.join(DLL_NAME);
        std::fs::write(&dll, b"x").unwrap();
        let dll = dll.to_string_lossy().into_owned();
        assert!(!is_enabled(&root));
        enable(&dll, &root).unwrap();
        assert!(is_enabled(&root));
        assert_eq!(CURRENT_USER.open(server_key(&root, CLSIDS[1])).unwrap().get_string("ThreadingModel").unwrap(), "Apartment");
        // the DLL moved: heal points at the new one
        let moved = dir.join("yeni").join(DLL_NAME);
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        std::fs::rename(&dll, &moved).unwrap();
        let moved = moved.to_string_lossy().into_owned();
        assert!(heal(&moved, &root));
        assert_eq!(registered(&root, CLSIDS[0]).as_deref(), Some(moved.as_str()));
        assert!(!heal(&moved, &root));
        // the DLL vanished (a virus scanner, a broken update): the registration goes rather than breaking every app's dialog
        assert!(!drop_dangling(&root));
        std::fs::remove_file(&moved).unwrap();
        assert!(drop_dangling(&root));
        assert!(!any_ours(&root) && registered_paths(&root).is_empty());
        std::fs::write(&moved, b"x").unwrap();
        enable(&moved, &root).unwrap();
        disable(&root).unwrap();
        assert!(!is_enabled(&root));
        // A conflict in the second class leaves the first untouched as well.
        let k = CURRENT_USER.create(server_key(&root, CLSIDS[1])).unwrap();
        let other = r"C:\Other\dialog.dll";
        k.set_string("", other).unwrap();
        assert!(enable(&moved, &root).is_err());
        assert!(registered(&root, CLSIDS[0]).is_none());
        disable(&root).unwrap();
        assert_eq!(registered(&root, CLSIDS[1]).as_deref(), Some(other));
        let _ = CURRENT_USER.remove_tree(format!(r"Software\rustyfiles-dlg-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
