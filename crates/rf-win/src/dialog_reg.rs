//! Path registers path_dialog.dll (crates/rf-dialog) as the
//! COM server of Windows' FileOpenDialog and FileSaveDialog classes, per user (HKCU, no admin).
//! Each architecture uses its own COM registry view and a DLL of the same architecture.
//! Apps running as administrator keep Windows' dialog because they ignore per-user COM classes.

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_SAM_FLAGS, RegDeleteKeyExW};
use windows::core::HSTRING;
use windows_registry::{CURRENT_USER, Key, Value};

pub const CLASSES: &str = r"Software\Classes";
pub const DLL_NAME: &str = "path_dialog.dll";
pub const X86_DIRECTORY: &str = "dialog-x86";
const CLSIDS: [&str; 2] = ["{DC1C5A9C-E88A-4dde-A5A1-60F82A20AEF7}", "{C0B4E2F3-BA21-4773-8DBA-335EC946EB8B}"];
const VIEWS: [REG_SAM_FLAGS; 2] = [KEY_WOW64_64KEY, KEY_WOW64_32KEY];

fn server_key(classes_root: &str, clsid: &str) -> String {
    format!(r"{classes_root}\CLSID\{clsid}\InprocServer32")
}

fn registered(classes_root: &str, clsid: &str, view: REG_SAM_FLAGS) -> Option<String> {
    CURRENT_USER.options().read().access(view.0).open(server_key(classes_root, clsid)).and_then(|k| k.get_string("")).ok()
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

fn remove_empty_key(path: &str, key: Key, view: REG_SAM_FLAGS) -> anyhow::Result<()> {
    if key.keys()?.next().is_none() && key.values()?.next().is_none() {
        drop(key);
        if_present(unsafe { RegDeleteKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), view.0, None) }.ok())?;
    }
    Ok(())
}

/// Register both dialogs together in each packaged architecture. A foreign handler takes precedence.
pub fn enable(dll: &str, x86_dll: Option<&str>, classes_root: &str) -> anyhow::Result<()> {
    let libraries = [(KEY_WOW64_64KEY, Some(dll)), (KEY_WOW64_32KEY, x86_dll)];
    let mut paths = Vec::new();
    for (view, library) in libraries.into_iter().filter_map(|(view, dll)| dll.map(|dll| (view, dll))) {
        let path = std::path::Path::new(library);
        anyhow::ensure!(path.is_absolute() && path.is_file() && ours(library), "Path dialog library unavailable: {library}");
        paths.extend(CLSIDS.map(|clsid| (view, library, server_key(classes_root, clsid))));
    }
    let mut previous = Vec::with_capacity(paths.len());
    for (view, _, path) in &paths {
        let Some(key) = if_present(CURRENT_USER.options().read().access(view.0).open(path))? else {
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
    for (index, (view, library, path)) in paths.iter().enumerate() {
        let result = CURRENT_USER.options().read().write().create().access(view.0).open(path).and_then(|key| {
            key.set_string("ThreadingModel", "Apartment")?;
            key.set_string("", *library)
        });
        if let Err(error) = result {
            for ((view, _, path), (server, threading)) in paths.iter().zip(&previous).take(index + 1) {
                if let Err(rollback) = (|| -> anyhow::Result<()> {
                    if let Some(key) = if_present(CURRENT_USER.options().read().write().access(view.0).open(path))? {
                        restore_value(&key, "", server.as_ref())?;
                        restore_value(&key, "ThreadingModel", threading.as_ref())?;
                        remove_empty_key(path, key, *view)?;
                    }
                    Ok(())
                })() {
                    log::error!("file dialogs: could not restore {path}: {rollback:#}");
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
    let native = disable_view(classes_root, KEY_WOW64_64KEY);
    let x86 = disable_view(classes_root, KEY_WOW64_32KEY);
    native.and(x86)
}

fn disable_view(classes_root: &str, view: REG_SAM_FLAGS) -> anyhow::Result<()> {
    for clsid in CLSIDS {
        let path = server_key(classes_root, clsid);
        let Some(key) = if_present(CURRENT_USER.options().read().write().access(view.0).open(&path))? else { continue };
        if key.get_string("").is_ok_and(|value| ours(&value)) {
            if_present(key.remove_value(""))?;
            if key.get_string("ThreadingModel").is_ok_and(|value| value.eq_ignore_ascii_case("Apartment")) {
                if_present(key.remove_value("ThreadingModel"))?;
            }
            remove_empty_key(&path, key, view)?;
            let parent = format!(r"{classes_root}\CLSID\{clsid}");
            if let Some(key) = if_present(CURRENT_USER.options().read().access(view.0).open(&parent))? {
                remove_empty_key(&parent, key, view)?;
            }
        }
    }
    Ok(())
}

/// The DLL paths the two classes are registered with now (ours or someone else's).
pub fn registered_paths(classes_root: &str) -> Vec<String> {
    VIEWS.into_iter().flat_map(|view| CLSIDS.into_iter().filter_map(move |c| registered(classes_root, c, view))).collect()
}

/// Whether either class is registered with our DLL (working or not).
pub fn any_ours(classes_root: &str) -> bool {
    registered_paths(classes_root).iter().any(|p| ours(p))
}

/// Removes a registration of ours whose DLL no longer exists: on it every app's Open/Save dialog fails, and some apps crash
/// (issue 82). Windows' own dialog comes back. True when it removed one.
pub fn drop_dangling(classes_root: &str) -> bool {
    let mut changed = false;
    for view in VIEWS {
        let dangling = CLSIDS.iter().any(|c| registered(classes_root, c, view).is_some_and(|p| ours(&p) && !std::path::Path::new(&p).exists()));
        if dangling && disable_view(classes_root, view).is_ok() {
            changed = true;
        }
    }
    changed
}

pub fn is_enabled(classes_root: &str) -> bool {
    CLSIDS.iter().all(|c| registered(classes_root, c, KEY_WOW64_64KEY).is_some_and(|p| ours(&p)))
}

/// While enabled: registers `dll` if the registration points anywhere else (a newer build, a
/// new install). True when it changed something.
pub fn point_to(dll: &str, x86_dll: Option<&str>, classes_root: &str) -> bool {
    if !is_enabled(classes_root) { return false; }
    let differs = |view, library| CLSIDS.iter().any(|c| registered(classes_root, c, view).is_none_or(|p| !p.eq_ignore_ascii_case(library)));
    let native_differs = differs(KEY_WOW64_64KEY, dll);
    let x86_differs = x86_dll.is_some_and(|x86| differs(KEY_WOW64_32KEY, x86));
    if x86_differs {
        match enable(dll, x86_dll, classes_root) {
            Ok(()) => return true,
            Err(error) => log::warn!("file dialogs: could not update both registry views: {error:#}"),
        }
    }
    native_differs && enable(dll, None, classes_root).is_ok()
}

/// While enabled, a DLL that moved (reinstalled elsewhere, rebuilt) would leave every app's
/// file dialog broken: point the registration at `dll`. True when it changed something.
pub fn heal(dll: &str, classes_root: &str) -> bool {
    let stale = CLSIDS.iter().any(|c| registered(classes_root, c, KEY_WOW64_64KEY).is_some_and(|p| ours(&p) && !p.eq_ignore_ascii_case(dll) && !std::path::Path::new(&p).exists()));
    stale && std::path::Path::new(dll).exists() && enable(dll, None, classes_root).is_ok()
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
        enable(&dll, None, &root).unwrap();
        assert!(is_enabled(&root));
        assert_eq!(CURRENT_USER.open(server_key(&root, CLSIDS[1])).unwrap().get_string("ThreadingModel").unwrap(), "Apartment");
        // the DLL moved: heal points at the new one
        let moved = dir.join("yeni").join(DLL_NAME);
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        std::fs::rename(&dll, &moved).unwrap();
        let moved = moved.to_string_lossy().into_owned();
        assert!(heal(&moved, &root));
        assert_eq!(registered(&root, CLSIDS[0], KEY_WOW64_64KEY).as_deref(), Some(moved.as_str()));
        assert!(!heal(&moved, &root));
        // the DLL vanished (a virus scanner, a broken update): the registration goes rather than breaking every app's dialog
        assert!(!drop_dangling(&root));
        std::fs::remove_file(&moved).unwrap();
        assert!(drop_dangling(&root));
        assert!(!any_ours(&root) && registered_paths(&root).is_empty());
        std::fs::write(&moved, b"x").unwrap();
        enable(&moved, None, &root).unwrap();
        disable(&root).unwrap();
        assert!(!is_enabled(&root));
        // A conflict in the second class leaves the first untouched as well.
        let k = CURRENT_USER.create(server_key(&root, CLSIDS[1])).unwrap();
        let other = r"C:\Other\dialog.dll";
        k.set_string("", other).unwrap();
        assert!(enable(&moved, None, &root).is_err());
        assert!(registered(&root, CLSIDS[0], KEY_WOW64_64KEY).is_none());
        disable(&root).unwrap();
        assert_eq!(registered(&root, CLSIDS[1], KEY_WOW64_64KEY).as_deref(), Some(other));
        let _ = CURRENT_USER.remove_tree(format!(r"Software\rustyfiles-dlg-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
