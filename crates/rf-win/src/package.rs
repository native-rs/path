//! Whether this process runs from an MSIX package: the Microsoft Store edition (notes/design/2026-12-08-store-edition.md). Such a
//! copy is updated by the Store, not by Velopack, and its writes to the user's registry go to a private copy unless the manifest
//! leaves a key out of that.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const PATH_EXECUTABLE: &str = "Path.exe";
const CARGO_EXECUTABLE: &str = "rustyfiles.exe";

/// Whether this executable handles the file manager's commands and helper arguments.
pub fn is_file_manager(exe: &Path) -> bool {
    exe.file_name().is_some_and(|name| {
        name.eq_ignore_ascii_case(PATH_EXECUTABLE) || name.eq_ignore_ascii_case(CARGO_EXECUTABLE)
    })
}

fn file_manager_for(exe: &Path, is_file: impl FnOnce(&Path) -> bool) -> PathBuf {
    if is_file_manager(exe) {
        return exe.to_path_buf();
    }
    let path = exe.with_file_name(PATH_EXECUTABLE);
    if is_file(&path) { path } else { exe.with_file_name(CARGO_EXECUTABLE) }
}

/// Finds Path from its own process or from a companion in the same directory.
pub fn file_manager_beside(exe: &Path) -> PathBuf {
    file_manager_for(exe, Path::is_file)
}

// kernel32 has had this since Windows 8, like `dock::iconload`'s package calls: the `windows` crate feature that wraps it is not
// enabled here. It only reads.
unsafe extern "system" {
    fn GetCurrentPackageFullName(len: *mut u32, name: *mut u16) -> i32;
}

/// The package's full name ("Publisher.App_1.2.0.0_x64__hash"), or None for a copy that is not packaged (Velopack, portable, a
/// build), where Windows answers APPMODEL_ERROR_NO_PACKAGE.
pub fn full_name() -> Option<String> {
    let mut len = 0u32;
    // ERROR_INSUFFICIENT_BUFFER with the length when packaged
    if unsafe { GetCurrentPackageFullName(&mut len, std::ptr::null_mut()) } != 122 || len == 0 || len > 1024 {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    if unsafe { GetCurrentPackageFullName(&mut len, buf.as_mut_ptr()) } != 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..len.saturating_sub(1) as usize]))
}

/// Whether the Microsoft Store has an update of this app waiting. The Store edition still checks for updates, and the answer leads
/// to the Store (the user, 2026-12-08: "the update check stays, but it should send people to the Store"); it asks the Store
/// itself, not GitHub, since a release reaches the Store only after its certification. Blocking: off the UI thread. An error when
/// the Store cannot be asked (a copy that is not from the Store, no network).
pub fn store_update_available() -> anyhow::Result<bool> {
    let store = windows::Services::Store::StoreContext::GetDefault()?;
    let updates = store.GetAppAndOptionalStorePackageUpdatesAsync()?.join()?;
    Ok(updates.Size()? > 0)
}

/// The path other programs and Windows are given to start rustyfiles: the registry (default file manager, Start with Windows),
/// jump lists, the Open/Save dialog's DLL and the browser add-on's host. For a packaged copy that is the app execution alias
/// (`%LOCALAPPDATA%\Microsoft\WindowsApps\rustyfiles.exe`, AppxManifest.xml): the package's own folder under WindowsApps
/// changes with every Store update, and other programs may not start an exe there by its path. Anything else: `exe` itself.
pub fn launch_path(exe: &std::path::Path) -> std::path::PathBuf {
    if is_packaged()
        && let Some(alias) = std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("Microsoft").join("WindowsApps").join("rustyfiles.exe"))
        && alias.exists()
    {
        return alias;
    }
    exe.to_path_buf()
}

/// [`full_name`] is some: asked once, a process does not change package.
pub fn is_packaged() -> bool {
    static PACKAGED: OnceLock<bool> = OnceLock::new();
    *PACKAGED.get_or_init(|| full_name().is_some())
}

#[cfg(test)]
mod tests {
    use super::{file_manager_for, is_file_manager};

    #[test]
    fn packaged_companions_select_the_path_executable() {
        let current = std::path::Path::new(r"C:\Apps\native Path\current");
        let path = current.join("Path.exe");
        let cargo = current.join("rustyfiles.exe");
        let look = current.join("directlook.exe");

        assert_eq!(file_manager_for(&look, |_| true), path);
        assert_eq!(file_manager_for(&look, |candidate| candidate == cargo), cargo);
        assert_eq!(file_manager_for(&cargo, |_| true), cargo);
        assert_eq!(file_manager_for(&path, |_| false), path);
        assert!(!is_file_manager(&look));
    }

    #[test]
    fn a_test_run_is_not_packaged() {
        assert_eq!(super::full_name(), None);
        assert!(!super::is_packaged());
    }
}
