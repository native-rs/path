//! Windows Libraries (Documents, Music, Pictures, Videos, user-created ones). A library is a
//! virtual merge of several folders; we resolve it to its file-system folders so the UI can show
//! the merged contents (Files only opens the default folder). Blocking: off the UI thread.

use std::path::{Path, PathBuf};

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, STGM_READ, STGM_READWRITE};
use windows::Win32::UI::Shell::{
    DSFT_DETECT, DSFT_PRIVATE, DSFT_PUBLIC, FOLDERTYPEID_Documents, FOLDERTYPEID_GenericLibrary,
    FOLDERTYPEID_Music, FOLDERTYPEID_Pictures, FOLDERTYPEID_Videos, IShellItem, IShellItemArray, IShellLibrary,
    LFF_FORCEFILESYSTEM, SHCreateItemFromParsingName, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, ShellLibrary,
};
use windows::core::{GUID, PCWSTR};

use crate::shell::ensure_com;
use crate::wide::wide;

pub const NAMESPACE: &str = "::{031E4825-7B94-4DC3-B131-E946B44C8DD5}";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Library {
    /// The `.library-ms` file (stable identity).
    pub file: PathBuf,
    /// Localized display name ("Belgeler", "Music"…).
    pub name: String,
    /// File-system folders, in library order.
    pub folders: Vec<PathBuf>,
    /// Where new items go when the library is the target.
    pub default_save: Option<PathBuf>,
}

fn libraries_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Libraries"))
}

/// Resolves only a child of the Windows Libraries namespace, never another namespace item.
pub fn file_for_parsing_name(parsing: &str) -> Option<PathBuf> {
    let (parent, name) = parsing.rsplit_once('\\')?;
    let file = Path::new(name);
    if !parent.eq_ignore_ascii_case(NAMESPACE) || file.file_name()? != name
        || !file.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("library-ms"))
    {
        return None;
    }
    Some(libraries_dir()?.join(file))
}

fn display(item: &IShellItem, sigdn: windows::Win32::UI::Shell::SIGDN) -> Option<String> {
    unsafe {
        let p = item.GetDisplayName(sigdn).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

fn shell_item(path: &Path) -> windows::core::Result<IShellItem> {
    let name = wide(path);
    unsafe { SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None) }
}

fn shell_library(file: &Path, mode: u32) -> windows::core::Result<(IShellItem, IShellLibrary)> {
    ensure_com();
    let item = shell_item(file)?;
    unsafe {
        let library: IShellLibrary = CoCreateInstance(&ShellLibrary, None, CLSCTX_INPROC_SERVER)?;
        library.LoadLibraryFromItem(&item, mode)?;
        Ok((item, library))
    }
}

fn folders(library: &IShellLibrary) -> windows::core::Result<Vec<PathBuf>> {
    unsafe {
        let items: IShellItemArray = library.GetFolders(LFF_FORCEFILESYSTEM)?;
        let mut paths = Vec::new();
        for index in 0..items.GetCount()? {
            if let Ok(item) = items.GetItemAt(index) && let Some(path) = display(&item, SIGDN_FILESYSPATH) {
                paths.push(PathBuf::from(path));
            }
        }
        Ok(paths)
    }
}

fn default_folder(library: &IShellLibrary, how: windows::Win32::UI::Shell::DEFAULTSAVEFOLDERTYPE) -> Option<PathBuf> {
    let item = unsafe { library.GetDefaultSaveFolder::<IShellItem>(how).ok()? };
    display(&item, SIGDN_FILESYSPATH).map(PathBuf::from)
}

/// Loads one library file.
pub fn load(file: &Path) -> Option<Library> {
    let (item, library) = shell_library(file, STGM_READ.0).ok()?;
    let name = display(&item, SIGDN_NORMALDISPLAY)
        .unwrap_or_else(|| file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default());
    Some(Library {
        file: file.to_path_buf(),
        name,
        folders: folders(&library).unwrap_or_default(),
        default_save: default_folder(&library, DSFT_DETECT),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    General,
    Documents,
    Music,
    Pictures,
    Videos,
    Other(GUID),
}

impl Template {
    pub const OPTIONS: [Self; 5] = [Self::General, Self::Documents, Self::Music, Self::Pictures, Self::Videos];

    fn guid(self) -> GUID {
        match self {
            Self::General => FOLDERTYPEID_GenericLibrary,
            Self::Documents => FOLDERTYPEID_Documents,
            Self::Music => FOLDERTYPEID_Music,
            Self::Pictures => FOLDERTYPEID_Pictures,
            Self::Videos => FOLDERTYPEID_Videos,
            Self::Other(id) => id,
        }
    }

    fn from_guid(id: GUID) -> Self {
        Self::OPTIONS.into_iter().find(|template| template.guid() == id).unwrap_or(Self::Other(id))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Configuration {
    pub folders: Vec<PathBuf>,
    pub private_save: Option<PathBuf>,
    pub public_save: Option<PathBuf>,
    pub template: Template,
}

pub struct Edit {
    file: PathBuf,
    original: Vec<u8>,
    pub current: Configuration,
}

impl Edit {
    pub fn load(file: PathBuf) -> anyhow::Result<Self> {
        let original = std::fs::read(&file)?;
        let (_, library) = shell_library(&file, STGM_READ.0)?;
        let current = Configuration {
            folders: folders(&library)?,
            private_save: default_folder(&library, DSFT_PRIVATE),
            public_save: default_folder(&library, DSFT_PUBLIC),
            template: Template::from_guid(unsafe { library.GetFolderType()? }),
        };
        Ok(Self { file, original, current })
    }

    fn check_unchanged(&self) -> anyhow::Result<()> {
        anyhow::ensure!(std::fs::read(&self.file)? == self.original, Changed);
        Ok(())
    }

    /// Apply changes in memory first and commit once. Entries not exposed as file-system folders are left in the library.
    pub fn save(&self, desired: &Configuration) -> anyhow::Result<()> {
        self.check_unchanged()?;
        let (_, library) = shell_library(&self.file, STGM_READWRITE.0)?;
        unsafe {
            for added in desired.folders.iter().filter(|path| !self.current.folders.contains(path)) {
                library.AddFolder(&shell_item(added)?)?;
            }
            if self.current.folders.iter().any(|path| !desired.folders.contains(path)) {
                let members: IShellItemArray = library.GetFolders(LFF_FORCEFILESYSTEM)?;
                for index in 0..members.GetCount()? {
                    let member = members.GetItemAt(index)?;
                    if let Some(path) = display(&member, SIGDN_FILESYSPATH).map(PathBuf::from)
                        && self.current.folders.contains(&path) && !desired.folders.contains(&path)
                    {
                        library.RemoveFolder(&member)?;
                    }
                }
            }
            for (desired, before, flag) in [
                (&desired.private_save, &self.current.private_save, DSFT_PRIVATE),
                (&desired.public_save, &self.current.public_save, DSFT_PUBLIC),
            ] {
                if desired != before && let Some(path) = desired {
                    library.SetDefaultSaveFolder(flag, &shell_item(path)?)?;
                }
            }
            if desired.template != self.current.template {
                library.SetFolderType(&desired.template.guid())?;
            }
            self.check_unchanged()?;
            library.Commit()?;
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct Changed;

impl std::fmt::Display for Changed {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("The library changed while it was being edited")
    }
}

impl std::error::Error for Changed {}

/// All libraries of the current user, sorted by name. Libraries with no file-system folder
/// (empty, or only non-FS locations) are skipped.
pub fn list() -> Vec<Library> {
    let Some(dir) = libraries_dir() else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut out: Vec<Library> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("library-ms")))
        .filter_map(|p| load(&p))
        .filter(|l| !l.folders.is_empty())
        .collect();
    out.sort_by(|a, b| rf_core::sort::natural_cmp(&a.name, &b.name));
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn lists_libraries() {
        let libs = super::list();
        // Every listed library resolves to at least one existing folder.
        for l in &libs {
            assert!(!l.folders.is_empty(), "{l:?}");
            eprintln!("{} -> {:?} (save: {:?})", l.name, l.folders, l.default_save);
        }
    }
}
