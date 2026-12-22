//! Command icons: Fluent UI System Icons from `native-rs/design` (`icons/actions`), drawn
//! as single-colour SVG. Only the window's own buttons use the Windows icon font, as every
//! Windows title bar does.
//!
//! [`Icon`] has one variant per file of the Design release this crate is built from, named
//! after the file (`arrow_left.svg` is `Icon::ArrowLeft`), so a program never ships its own
//! copy of an action icon. File, folder and drive icons are not here: components request
//! those from the Windows Shell so they match the rest of the system. Where Windows has no
//! icon to give (an entry inside an archive, a file name on the clipboard), a list shows the
//! [`FileKind`] mark of Design `icons/files` instead.

/// Icon font shipped with Windows 11.
pub const ICON_FONT: &str = "Segoe Fluent Icons";
/// Same code points on Windows 10.
pub const ICON_FONT_FALLBACK: &str = "Segoe MDL2 Assets";

include!(concat!(env!("OUT_DIR"), "/icons.rs"));

/// Names by meaning for the commands most programs have.
#[allow(non_upper_case_globals)]
impl Icon {
    pub const Back: Self = Self::ArrowLeft;
    pub const Forward: Self = Self::ArrowRight;
    pub const Up: Self = Self::ArrowUp;
    pub const Refresh: Self = Self::ArrowClockwise;
    pub const NewFolder: Self = Self::FolderAdd;
    pub const Paste: Self = Self::ClipboardPaste;
    pub const Sort: Self = Self::ArrowSort;
    pub const View: Self = Self::GridDots;
    pub const More: Self = Self::MoreHorizontal;
    pub const Download: Self = Self::ArrowDownload;
    pub const Accept: Self = Self::Checkmark;
    pub const Cancel: Self = Self::Dismiss;
    pub const Menu: Self = Self::Navigation;
}

impl Icon {
    /// Code point shared by `Segoe Fluent Icons` and `Segoe MDL2 Assets`, for the four
    /// window buttons. `None` for every command icon: those are SVG.
    pub const fn glyph(self) -> Option<char> {
        match self {
            Self::WindowMinimize => Some('\u{E921}'),
            Self::WindowMaximize => Some('\u{E922}'),
            Self::WindowRestore => Some('\u{E923}'),
            Self::WindowClose => Some('\u{E8BB}'),
            _ => None,
        }
    }
}

/// The type mark of a file that has no Shell icon, from Design `icons/files`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FileKind {
    Folder,
    Pdf,
    Sheet,
    Word,
    Text,
}

impl FileKind {
    pub const ALL: [Self; 5] = [Self::Folder, Self::Pdf, Self::Sheet, Self::Word, Self::Text];

    /// The kind by the extension of `name`, any letter case. An unknown extension is `Text`.
    pub fn of(name: &str, folder: bool) -> Self {
        if folder {
            return Self::Folder;
        }
        let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let extension = file.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
        match extension.as_deref() {
            Some("pdf") => Self::Pdf,
            Some("xls" | "xlsx" | "csv") => Self::Sheet,
            Some("doc" | "docx") => Self::Word,
            _ => Self::Text,
        }
    }

    /// The mark as SVG, 16 × 16, with its own colours in both themes.
    pub const fn svg(self) -> &'static [u8] {
        match self {
            Self::Folder => include_bytes!("../icons/files/folder.svg"),
            Self::Pdf => include_bytes!("../icons/files/pdf.svg"),
            Self::Sheet => include_bytes!("../icons/files/sheet.svg"),
            Self::Word => include_bytes!("../icons/files/word.svg"),
            Self::Text => include_bytes!("../icons/files/text.svg"),
        }
    }
}
