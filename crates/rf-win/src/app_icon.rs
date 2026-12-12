//! Window and shortcut icons for this installation of Path.

use std::path::{Path, PathBuf};

use crate::shortcut;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};

struct WindowIcon(HICON);

impl Drop for WindowIcon {
    fn drop(&mut self) {
        unsafe { let _ = DestroyIcon(self.0); }
    }
}

fn resource_icon(resource: u16, width: i32, height: i32) -> Option<HICON> {
    use std::{cell::RefCell, collections::HashMap};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW};
    use windows::core::PCWSTR;

    // Windows borrows both handles. Main windows on the same UI thread can share them.
    thread_local! { static ICONS: RefCell<HashMap<(u16, i32, i32), WindowIcon>> = RefCell::default(); }
    ICONS.with_borrow_mut(|icons| {
        let key = (resource, width, height);
        if let Some(icon) = icons.get(&key) { return Some(icon.0); }
        let handle = unsafe {
            let module = GetModuleHandleW(None).ok()?;
            LoadImageW(Some(module.into()), PCWSTR(resource as usize as *const u16), IMAGE_ICON, width, height, LR_DEFAULTCOLOR).ok()?
        };
        let icon = HICON(handle.0);
        icons.insert(key, WindowIcon(icon));
        Some(icon)
    })
}

pub fn apply_to_window(hwnd: isize, dark: bool) {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows::Win32::UI::WindowsAndMessaging::{ICON_BIG, ICON_SMALL, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, SendMessageW, WM_SETICON};

    let hwnd = HWND(hwnd as *mut _);
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 { return; }
    let resource = if dark { 2 } else { 1 };
    for (kind, x, y) in [(ICON_SMALL, SM_CXSMICON, SM_CYSMICON), (ICON_BIG, SM_CXICON, SM_CYICON)] {
        let (width, height) = unsafe { (GetSystemMetricsForDpi(x, dpi), GetSystemMetricsForDpi(y, dpi)) };
        if let Some(icon) = resource_icon(resource, width, height) {
            unsafe { SendMessageW(hwnd, WM_SETICON, Some(WPARAM(kind as usize)), Some(LPARAM(icon.0 as isize))); }
        }
    }
}

const LINKS: [&str; 3] = ["Path.lnk", "Path Preview.lnk", "Path Rebuilt Preview.lnk"];

/// The places where the installer or Windows creates shortcuts.
pub fn candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
        let programs = appdata.join(r"Microsoft\Windows\Start Menu\Programs");
        let taskbar = appdata.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
        for dir in [programs.clone(), programs.join("native."), taskbar] {
            out.extend(LINKS.iter().map(|name| dir.join(name)));
        }
    }
    if let Some(desktop) = crate::desktop::items::user_desktop_dir() {
        out.extend(LINKS.iter().map(|name| desktop.join(name)));
    }
    out
}

/// The icon (`path`, index) a shortcut should have for the choice `wanted` (`None`: the program's own, an empty location).
fn wanted_location(wanted: Option<&str>) -> (String, i32) {
    match wanted.map(str::trim).filter(|w| !w.is_empty()) {
        Some(w) => (w.to_string(), 0),
        None => (String::new(), 0),
    }
}

/// Writes the icon to shortcuts targeting `program` and returns how many changed.
/// Errors on one shortcut (a read-only file, a pin that is gone) do not stop the others. The shell is not told ([`apply`] tells it).
pub fn apply_to(links: &[PathBuf], program: &Path, wanted: Option<&str>) -> usize {
    let (icon, index) = wanted_location(wanted);
    let resolved_program = program.canonicalize().ok();
    let mut changed = 0;
    for link in links.iter().filter(|l| l.is_file()) {
        let Ok(mut d) = shortcut::details(link) else { continue };
        if d.icon.eq_ignore_ascii_case(&icon) && d.icon_index == index {
            continue;
        }
        let matches = Path::new(&d.target).as_os_str().eq_ignore_ascii_case(program.as_os_str())
            || resolved_program.as_ref().is_some_and(|expected| {
                // The editable fields keep the raw %VAR% target. Resolve it only for comparison.
                shortcut::resolve(link).ok()
                    .and_then(|resolved| resolved.target.canonicalize().ok())
                    .is_some_and(|target| target.as_os_str().eq_ignore_ascii_case(expected.as_os_str()))
            });
        if !matches {
            continue;
        }
        d.icon = icon.clone();
        d.icon_index = index;
        match shortcut::save(link, &d) {
            Ok(()) => changed += 1,
            Err(e) => log::warn!("app icon: {}: {e:#}", link.display()),
        }
    }
    changed
}

/// [`apply_to`] the usual places ([`candidates`]), and the shell is told when anything changed (it keeps icons in its cache).
pub fn apply(wanted: Option<&str>) -> usize {
    let Ok(exe) = std::env::current_exe() else { return 0 };
    let program = crate::package::launch_path(&exe);
    let changed = apply_to(&candidates(), &program, wanted);
    if changed > 0 {
        unsafe {
            use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_own_shortcuts_get_the_icon_and_the_default_clears_it() {
        crate::shell::ensure_com();
        let dir = std::env::temp_dir().join(format!("rf-app-icon-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("Path.exe");
        let other = dir.join("rustyfiles.exe");
        let other_install = dir.join("another-install");
        std::fs::create_dir_all(&other_install).unwrap();
        let same_name = other_install.join("Path.exe");
        std::fs::write(&exe, b"x").unwrap();
        std::fs::write(&other, b"x").unwrap();
        std::fs::write(&same_name, b"x").unwrap();
        let ours = dir.join("ours.lnk");
        let theirs = dir.join("theirs.lnk");
        let other_path = dir.join("other-path.lnk");
        shortcut::create(&ours, &exe).unwrap();
        shortcut::create(&theirs, &other).unwrap();
        shortcut::create(&other_path, &same_name).unwrap();
        let icon = dir.join("mine.ico").to_string_lossy().into_owned();
        let links = [ours.clone(), theirs.clone(), other_path.clone(), dir.join("gone.lnk")];
        assert_eq!(apply_to(&links, &exe, Some(&icon)), 1, "only the shortcut to this installation");
        assert_eq!(shortcut::details(&ours).unwrap().icon, icon);
        assert_eq!(shortcut::details(&theirs).unwrap().icon, "");
        assert_eq!(shortcut::details(&other_path).unwrap().icon, "");
        assert_eq!(apply_to(&links, &exe, Some(&icon)), 0, "nothing to do the second time");
        assert_eq!(apply_to(&links, &exe, None), 1);
        assert_eq!(shortcut::details(&ours).unwrap().icon, "", "the default: the program's own icon");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
