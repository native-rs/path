#[path = "../src/folder_launch.rs"]
mod folder_launch;

use folder_launch::FolderLaunch;
use std::path::Path;
use windows_registry::CURRENT_USER;

const OPEN: &str = r"Folder\shell\open\command";
const EXPLORE: &str = r"Folder\shell\explore\command";
const WIN_E: &str = r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command";
const PATH: &str = r"C:\Program Files\native Path\Path.exe";

struct Scratch(String);

impl Scratch {
    fn new() -> Self {
        let name = tempfile::tempdir().unwrap();
        let root = format!(
            r"Software\native.\Path tests\{}",
            name.path().file_name().unwrap().to_string_lossy()
        );
        Self(root)
    }

    fn key(&self, verb: &str) -> String {
        format!(r"{}\Classes\{verb}", self.0)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = CURRENT_USER.remove_tree(&self.0);
    }
}

#[test]
fn replaces_the_preview_handler_and_restores_exact_previous_values() {
    let scratch = Scratch::new();
    let old = r#""C:\Downloads\Path Preview\current\rustyfiles.exe" "%1""#;
    let open = CURRENT_USER.create(scratch.key(OPEN)).unwrap();
    open.set_string("", old).unwrap();
    open.set_expand_string("DelegateExecute", "%ORIGINAL%").unwrap();
    open.set_string("Unrelated", "retain").unwrap();
    let previous_delegate = open.get_value("DelegateExecute").unwrap();

    let classes = format!(r"{}\Classes", scratch.0);
    let backup = format!(r"{}\Backup", scratch.0);
    let install = FolderLaunch::new(&classes, &backup);
    let exe = Path::new(PATH);
    assert!(!install.is_enabled(exe).unwrap());
    install.enable(exe).unwrap();
    install.enable(exe).unwrap();
    assert!(install.is_enabled(exe).unwrap());
    for (verb, suffix) in [(OPEN, r#" --open-folder "%1""#), (EXPLORE, r#" --open-folder "%1""#), (WIN_E, "")] {
        let key = CURRENT_USER.open(scratch.key(verb)).unwrap();
        assert_eq!(key.get_string("").unwrap(), format!("\"{PATH}\"{suffix}"));
        assert_eq!(key.get_string("DelegateExecute").unwrap(), "");
    }

    install.disable(exe).unwrap();
    install.disable(exe).unwrap();
    assert!(!install.is_enabled(exe).unwrap());
    assert_eq!(open.get_string("").unwrap(), old);
    assert_eq!(open.get_value("DelegateExecute").unwrap(), previous_delegate);
    assert_eq!(open.get_string("Unrelated").unwrap(), "retain");
    for verb in [EXPLORE, WIN_E] {
        let key = CURRENT_USER.open(scratch.key(verb)).unwrap();
        assert!(key.get_string("").is_err());
        assert!(key.get_string("DelegateExecute").is_err());
    }
}

#[test]
fn removing_path_does_not_overwrite_a_handler_changed_by_another_app() {
    let scratch = Scratch::new();
    let classes = format!(r"{}\Classes", scratch.0);
    let backup = format!(r"{}\Backup", scratch.0);
    let install = FolderLaunch::new(&classes, &backup);
    let exe = Path::new(PATH);
    install.enable(exe).unwrap();
    let open = CURRENT_USER.open(scratch.key(OPEN)).unwrap();
    let open = open.options().read().write().open("").unwrap();
    open.set_string("", "new handler").unwrap();
    open.set_string("DelegateExecute", "new delegate").unwrap();
    assert!(!install.is_enabled(exe).unwrap());
    install.disable(exe).unwrap();
    assert_eq!(open.get_string("").unwrap(), "new handler");
    assert_eq!(open.get_string("DelegateExecute").unwrap(), "new delegate");
}
