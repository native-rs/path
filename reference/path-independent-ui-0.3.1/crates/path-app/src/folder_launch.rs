//! Per-user folder and Explorer launch registration adapted from the upstream file manager.

use std::path::Path;
use windows::{
    Win32::System::Registry::{HKEY, RegDeleteKeyW},
    Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify},
    core::{Error, HRESULT, PCWSTR, Result},
};
use windows_registry::{CURRENT_USER, Key, Value};

pub const USER: FolderLaunch<'static> =
    FolderLaunch::new(r"Software\Classes", r"Software\native.\Path\FolderLaunch");

pub fn change_user_handler(exe: &Path, enabled: bool) -> Result<()> {
    if enabled {
        USER.enable(exe)?;
    } else {
        USER.disable(exe)?;
    }
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    Ok(())
}

const DELEGATE: &str = "DelegateExecute";
const OWNER: &str = "Executable";

const ROUTES: [(&str, &str, &str); 3] = [
    (
        "Open",
        r"Folder\shell\open\command",
        r#" --open-folder "%1""#,
    ),
    (
        "Explore",
        r"Folder\shell\explore\command",
        r#" --open-folder "%1""#,
    ),
    (
        "Explorer",
        r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command",
        "",
    ),
];

pub struct FolderLaunch<'a> {
    classes: &'a str,
    backup: &'a str,
}

impl<'a> FolderLaunch<'a> {
    pub const fn new(classes: &'a str, backup: &'a str) -> Self {
        Self { classes, backup }
    }

    pub fn is_enabled(&self, exe: &Path) -> Result<bool> {
        let exe = exe_command(exe)?;
        for (_, route, suffix) in ROUTES {
            let path = self.class_path(route);
            if value(&path, "")? != Some(command(&exe, suffix))
                || value(&path, DELEGATE)? != Some(Value::from(""))
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub fn enable(&self, exe: &Path) -> Result<()> {
        let executable = exe_command(exe)?;
        if self.is_enabled(exe)? {
            return Ok(());
        }
        if let Some(owner) = value(self.backup, OWNER)? {
            let owner = String::try_from(owner)?;
            self.restore(&owner)?;
        }
        ignore_missing(CURRENT_USER.remove_tree(self.backup))?;
        let backup = CURRENT_USER.create(self.backup)?;
        for (name, route, _) in ROUTES {
            let snapshot = backup.create(name)?;
            let path = self.class_path(route);
            for value_name in ["", DELEGATE] {
                if let Some(saved) = value(&path, value_name)? {
                    snapshot.set_value(value_name, &saved)?;
                }
            }
            let mut absent = 0;
            for (index, prefix) in prefixes(route).enumerate() {
                if missing(CURRENT_USER.open(self.class_path(prefix)))?.is_none() {
                    absent |= 1 << index;
                }
            }
            snapshot.set_u32("AbsentKeys", absent)?;
        }
        backup.set_string(OWNER, &executable)?;

        for (_, route, suffix) in ROUTES {
            let result = CURRENT_USER.create(self.class_path(route)).and_then(|key| {
                key.set_value("", &command(&executable, suffix))?;
                key.set_string(DELEGATE, "")
            });
            if let Err(error) = result {
                self.restore(&executable)?;
                return Err(error);
            }
        }
        Ok(())
    }

    pub fn disable(&self, exe: &Path) -> Result<()> {
        let exe = exe_command(exe)?;
        if value(self.backup, OWNER)? == Some(Value::from(exe.as_str())) {
            self.restore(&exe)?;
        }
        Ok(())
    }

    fn restore(&self, executable: &str) -> Result<()> {
        let backup = CURRENT_USER.open(self.backup)?;
        for (name, route, suffix) in ROUTES {
            let path = self.class_path(route);
            if value(&path, "")? == Some(command(executable, suffix)) {
                let key = CURRENT_USER.options().read().write().open(&path)?;
                let snapshot = backup.open(name)?;
                for value_name in [DELEGATE, ""] {
                    if let Some(saved) = missing(snapshot.get_value(value_name))? {
                        key.set_value(value_name, &saved)?;
                    } else {
                        ignore_missing(key.remove_value(value_name))?;
                    }
                }
            }
            let absent = backup.open(name)?.get_u32("AbsentKeys")?;
            let route_prefixes: Vec<_> = prefixes(route).collect();
            for (index, prefix) in route_prefixes.into_iter().enumerate().rev() {
                if absent & (1 << index) != 0 {
                    remove_empty(&self.class_path(prefix))?;
                }
            }
        }
        drop(backup);
        ignore_missing(CURRENT_USER.remove_tree(self.backup))
    }

    fn class_path(&self, route: &str) -> String {
        format!(r"{}\{route}", self.classes)
    }
}

fn exe_command(exe: &Path) -> Result<String> {
    native_bridge::autostart::run_command(&exe.to_string_lossy())
        .map_err(|error| Error::new(HRESULT(0x80070057_u32 as i32), error.to_string()))
}

fn command(exe: &str, suffix: &str) -> Value {
    Value::from(format!("{exe}{suffix}").as_str())
}

fn prefixes(route: &str) -> impl Iterator<Item = &str> {
    route
        .match_indices('\\')
        .map(|(index, _)| &route[..index])
        .chain([route])
}

fn value(path: &str, name: &str) -> Result<Option<Value>> {
    missing(CURRENT_USER.open(path).and_then(|key| key.get_value(name)))
}

fn missing<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if matches!(error.code().0 as u32, 0x80070002 | 0x80070003) => Ok(None),
        Err(error) => Err(error),
    }
}

fn ignore_missing(result: Result<()>) -> Result<()> {
    missing(result).map(|_| ())
}

fn remove_empty(path: &str) -> Result<()> {
    let Some(key): Option<Key> = missing(CURRENT_USER.open(path))? else {
        return Ok(());
    };
    if key.keys()?.next().is_none() && key.values()?.next().is_none() {
        let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
        let result =
            unsafe { RegDeleteKeyW(HKEY(CURRENT_USER.as_raw()), PCWSTR(wide.as_ptr())) }.ok();
        ignore_missing(result)?;
    }
    Ok(())
}
