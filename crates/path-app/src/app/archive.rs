use super::{Selection, SelectionMode, wide};
use gpui::{ScrollStrategy, UniformListScrollHandle};
use path_archive::{ArchiveEntry, Options, PasswordError};
use std::{
    collections::{BTreeMap, HashMap},
    ffi::OsStr,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use windows::{Win32::Storage::FileSystem::MoveFileW, core::PCWSTR};
use zeroize::{Zeroize, Zeroizing};

pub(super) type ArchivePassword = Arc<Zeroizing<String>>;

#[derive(Debug)]
pub(super) enum ArchiveError {
    Password(PasswordError),
    Message(String),
}

pub(super) enum ArchiveAction {
    Read,
    Extract(Vec<String>),
}

pub(super) struct PasswordPrompt {
    pub action: ArchiveAction,
    pub error: PasswordError,
}

impl PasswordPrompt {
    pub fn message(&self) -> &'static str {
        match self.error {
            PasswordError::Required => "Введите пароль архива",
            PasswordError::Wrong => "Неверный пароль архива",
        }
    }
}

pub(super) struct ArchiveItem {
    pub name: String,
    pub path: String,
    pub directory: bool,
    pub size: u64,
}

pub(super) struct ArchiveIndex(HashMap<String, Vec<ArchiveItem>>);

impl ArchiveIndex {
    pub fn children(&self, parent: &str) -> &[ArchiveItem] {
        self.0.get(parent).map(Vec::as_slice).unwrap_or_default()
    }

    fn new(entries: Vec<ArchiveEntry>) -> Self {
        let mut directories = HashMap::<String, BTreeMap<String, ArchiveItem>>::new();
        for entry in entries {
            let path = entry.path.replace('\\', "/");
            let parts: Vec<_> = path
                .split('/')
                .filter(|part| !part.is_empty() && *part != ".")
                .collect();
            if path.starts_with('/')
                || path.contains([':', '\0'])
                || parts.contains(&"..")
                || parts.len() > 128
            {
                continue;
            }
            let mut parent = String::new();
            for (index, name) in parts.iter().enumerate() {
                let path = if parent.is_empty() {
                    (*name).to_owned()
                } else {
                    format!("{parent}/{name}")
                };
                let directory = entry.is_dir || index + 1 < parts.len();
                let node = directories
                    .entry(parent)
                    .or_default()
                    .entry((*name).to_owned())
                    .or_insert_with(|| ArchiveItem {
                        name: (*name).to_owned(),
                        path: path.clone(),
                        directory,
                        size: entry.size,
                    });
                node.directory |= directory;
                parent = path;
            }
        }
        let children = directories
            .into_iter()
            .map(|(parent, children)| {
                let mut children: Vec<_> = children.into_values().collect();
                children.sort_by_key(|child| !child.directory);
                (parent, children)
            })
            .collect();
        Self(children)
    }
}

pub(super) struct ArchiveView {
    pub path: PathBuf,
    pub folder: String,
    pub index: Option<ArchiveIndex>,
    pub error: Option<String>,
    pub password: Option<ArchivePassword>,
    pub prompt: Option<PasswordPrompt>,
    pub extraction: Option<Arc<AtomicBool>>,
    pub open_id: Arc<()>,
    pub selection: Selection,
    pub scroll: UniformListScrollHandle,
}

impl ArchiveView {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            folder: String::new(),
            index: None,
            error: None,
            password: None,
            prompt: None,
            extraction: None,
            open_id: Arc::new(()),
            selection: Selection::default(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    pub fn up(&mut self) -> bool {
        if self.folder.is_empty() {
            return false;
        }
        let parent = self
            .folder
            .rsplit_once('/')
            .map_or("", |(parent, _)| parent);
        self.go(parent.to_owned());
        true
    }

    pub fn children(&self) -> &[ArchiveItem] {
        self.index
            .as_ref()
            .map(|index| index.children(&self.folder))
            .unwrap_or_default()
    }

    pub fn go(&mut self, folder: String) {
        self.folder = folder;
        self.selection.clear();
        self.scroll = UniformListScrollHandle::new();
    }

    pub fn choose(&mut self, index: usize, mode: SelectionMode) {
        let items = self
            .index
            .as_ref()
            .map(|index| index.children(&self.folder))
            .unwrap_or_default();
        self.selection
            .choose(index, items.iter().map(|item| OsStr::new(&item.path)), mode);
    }

    pub fn select_all(&mut self) {
        let items = self
            .index
            .as_ref()
            .map(|index| index.children(&self.folder))
            .unwrap_or_default();
        self.selection
            .all(items.iter().map(|item| OsStr::new(&item.path)));
    }

    pub fn move_selection(&mut self, delta: isize) {
        let items = self.children();
        if items.is_empty() {
            return;
        }
        let index = self
            .selection
            .lead()
            .and_then(|lead| items.iter().position(|item| OsStr::new(&item.path) == lead))
            .map_or(0, |index| index.saturating_add_signed(delta))
            .min(items.len() - 1);
        self.choose(index, SelectionMode::Replace);
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
    }

    pub fn open_selected_folder(&mut self) {
        let Some(lead) = self.selection.lead() else {
            return;
        };
        if let Some(item) = self
            .children()
            .iter()
            .find(|item| item.directory && OsStr::new(&item.path) == lead)
        {
            self.go(item.path.clone());
        }
    }

    pub fn selected_paths(&self) -> Vec<String> {
        self.selection
            .iter()
            .filter_map(|path| path.to_str().map(str::to_owned))
            .collect()
    }
}

impl Drop for ArchiveView {
    fn drop(&mut self) {
        if let Some(cancel) = &self.extraction {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

pub(super) fn known_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            path_archive::formats()
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
}

pub(super) fn list_archive(
    path: &Path,
    password: Option<&str>,
) -> Result<ArchiveIndex, ArchiveError> {
    let mut opts = Options {
        password: password.map(str::to_owned),
        ..Default::default()
    };
    let result = path_archive::list_with(path, &opts);
    opts.password.zeroize();
    result.map(ArchiveIndex::new).map_err(|error| {
        if let Some(password_error) = error.downcast_ref::<PasswordError>() {
            ArchiveError::Password(*password_error)
        } else {
            ArchiveError::Message("Не удалось прочитать архив".into())
        }
    })
}

pub(super) fn extract_archive(
    path: &Path,
    destination: &Path,
    selected: &[String],
    password: Option<&str>,
    cancel: &AtomicBool,
) -> Result<PathBuf, ArchiveError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(ArchiveError::Message("Распаковка отменена".into()));
    }
    let destination = std::fs::canonicalize(destination).map_err(|error| {
        ArchiveError::Message(format!("Папка для распаковки недоступна ({error})"))
    })?;
    let staging = tempfile::Builder::new()
        .prefix(".path-unpack-")
        .tempdir_in(&destination)
        .map_err(|error| {
            ArchiveError::Message(format!("Не удалось создать папку для распаковки ({error})"))
        })?;
    let mut opts = Options {
        only: selected.to_vec(),
        exact_selection: true,
        password: password.map(str::to_owned),
        ..Options::default()
    };
    let result = path_archive::extract_with(path, staging.path(), &opts, &mut |_| {}, &|| {
        cancel.load(Ordering::Relaxed)
    });
    opts.password.zeroize();
    let stats = result.map_err(|error| {
        if error.downcast_ref::<path_archive::Cancelled>().is_some() {
            ArchiveError::Message("Распаковка отменена".into())
        } else if let Some(password_error) = error.downcast_ref::<PasswordError>() {
            ArchiveError::Password(*password_error)
        } else {
            ArchiveError::Message(
                "Не удалось распаковать архив. Проверьте формат и свободное место.".into(),
            )
        }
    })?;
    if cancel.load(Ordering::Relaxed) {
        return Err(ArchiveError::Message("Распаковка отменена".into()));
    }
    if !selected.is_empty() && stats.files == 0 && stats.dirs == 0 {
        return Err(ArchiveError::Message(
            "В архиве нет выбранных файлов и папок, доступных для распаковки".into(),
        ));
    }

    let target = path_archive::named_dir(path, &destination);
    let from = wide(staging.path());
    let to = wide(&target);
    // Publish the completed directory without replacing a destination created during extraction.
    unsafe { MoveFileW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr())) }.map_err(|error| {
        ArchiveError::Message(format!(
            "Не удалось сохранить распакованные файлы ({error})"
        ))
    })?;
    let _ = staging.keep();
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_folders_for_members_without_directory_records() {
        let entry = |path: &str| ArchiveEntry {
            path: path.into(),
            size: 12,
            packed: 8,
            is_dir: false,
            modified_ms: 0,
            encrypted: false,
        };
        let index = ArchiveIndex::new(vec![entry("Проект/Смета.txt"), entry("Readme.txt")]);
        let root = index.children("");
        assert_eq!(root.len(), 2);
        assert_eq!(root[0].name, "Проект");
        assert!(root[0].directory);
        assert_eq!(index.children("Проект")[0].size, 12);
    }

    #[test]
    fn extracts_the_selected_folder_and_file_without_their_siblings() {
        let scratch = tempfile::tempdir().unwrap();
        let project = scratch.path().join("Проект");
        std::fs::create_dir_all(project.join("Материалы")).unwrap();
        std::fs::write(project.join("Материалы/Смета.txt"), "смета").unwrap();
        std::fs::write(project.join("Прочти.txt"), "читать").unwrap();
        std::fs::write(project.join("Скрытый.txt"), "оставить в архиве").unwrap();
        let archive = scratch.path().join("Копия.zip");
        path_archive::compress(
            &[project],
            &archive,
            path_archive::Format::Zip,
            5,
            &mut |_| {},
            &|| false,
        )
        .unwrap();
        let destination = scratch.path().join("Результат");
        std::fs::create_dir(&destination).unwrap();
        let occupied = destination.join("Копия");
        std::fs::create_dir(&occupied).unwrap();
        std::fs::write(occupied.join("Сохранить.txt"), "сохранить").unwrap();

        let selected = vec!["Проект/Материалы".into(), "Проект/Прочти.txt".into()];
        let cancelled = AtomicBool::new(true);
        assert!(extract_archive(&archive, &destination, &selected, None, &cancelled).is_err());
        assert_eq!(std::fs::read_dir(&destination).unwrap().count(), 1);
        cancelled.store(false, Ordering::Relaxed);
        assert!(
            extract_archive(
                &archive,
                &destination,
                &["Устаревший путь.txt".into()],
                None,
                &cancelled
            )
            .is_err()
        );
        assert_eq!(std::fs::read_dir(&destination).unwrap().count(), 1);
        let result = extract_archive(&archive, &destination, &selected, None, &cancelled).unwrap();
        assert_eq!(
            std::fs::read_to_string(result.join("Проект/Материалы/Смета.txt")).unwrap(),
            "смета"
        );
        assert_eq!(
            std::fs::read_to_string(result.join("Проект/Прочти.txt")).unwrap(),
            "читать"
        );
        assert!(!result.join("Проект/Скрытый.txt").exists());
        assert_eq!(
            std::fs::read_to_string(occupied.join("Сохранить.txt")).unwrap(),
            "сохранить"
        );
        assert_eq!(std::fs::read_dir(&destination).unwrap().count(), 2);
    }

    #[test]
    fn protects_archive_contents_until_the_correct_password_is_supplied() {
        let scratch = tempfile::tempdir().unwrap();
        let document = scratch.path().join("Заметки.txt");
        std::fs::write(&document, b"encrypted fixture").unwrap();
        let destination = scratch.path().join("out");
        std::fs::create_dir(&destination).unwrap();
        let password = " тестовый пароль ";
        let cancel = AtomicBool::new(false);
        for format in [path_archive::Format::Zip, path_archive::Format::SevenZ] {
            let archive = scratch
                .path()
                .join(format!("secret.{}", format.extension()));
            let opts = path_archive::CompressOptions {
                password: Some(password.into()),
                ..Default::default()
            };
            path_archive::compress_with(
                std::slice::from_ref(&document),
                &archive,
                format,
                1,
                &opts,
                &mut |_| {},
                &|| false,
            )
            .unwrap();
            if format == path_archive::Format::SevenZ {
                assert!(matches!(
                    list_archive(&archive, None),
                    Err(ArchiveError::Password(_))
                ));
            } else {
                assert_eq!(list_archive(&archive, None).unwrap().children("").len(), 1);
            }
            assert!(matches!(
                extract_archive(&archive, &destination, &[], None, &cancel),
                Err(ArchiveError::Password(_))
            ));
            assert!(matches!(
                extract_archive(&archive, &destination, &[], Some("wrong"), &cancel),
                Err(ArchiveError::Password(_))
            ));
            assert!(!destination.join("secret").exists());
            assert_eq!(
                list_archive(&archive, Some(password))
                    .unwrap()
                    .children("")
                    .len(),
                1
            );
            let result =
                extract_archive(&archive, &destination, &[], Some(password), &cancel).unwrap();
            assert_eq!(
                std::fs::read(result.join("Заметки.txt")).unwrap(),
                b"encrypted fixture"
            );
            std::fs::rename(result, destination.join(format.extension())).unwrap();
        }
    }
}
