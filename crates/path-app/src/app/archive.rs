use path_archive::{ArchiveEntry, PasswordError};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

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
    pub extraction: Option<Arc<AtomicBool>>,
    pub open_id: Arc<()>,
}

impl ArchiveView {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            folder: String::new(),
            index: None,
            error: None,
            extraction: None,
            open_id: Arc::new(()),
        }
    }

    pub fn up(&mut self) -> bool {
        if self.folder.is_empty() {
            return false;
        }
        self.folder.truncate(self.folder.rfind('/').unwrap_or(0));
        true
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

pub(super) fn list_archive(path: &Path) -> Result<ArchiveIndex, String> {
    path_archive::list(path)
        .map(ArchiveIndex::new)
        .map_err(|error| {
            if error.downcast_ref::<PasswordError>().is_some() {
                "Для просмотра этого архива нужен пароль".into()
            } else {
                "Не удалось прочитать архив".into()
            }
        })
}

pub(super) fn extract_archive(
    path: &Path,
    destination: &Path,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    let target = path_archive::named_dir(path, destination);
    std::fs::create_dir(&target)
        .map_err(|error| format!("Не удалось создать папку для распаковки ({error})"))?;
    let result = path_archive::extract(path, &target, &mut |_| {}, &|| {
        cancel.load(Ordering::Relaxed)
    });
    match result {
        Ok(_) => Ok(target),
        Err(error) => {
            let _ = std::fs::remove_dir(&target);
            if error.downcast_ref::<path_archive::Cancelled>().is_some() {
                Err("Распаковка отменена".into())
            } else if error.downcast_ref::<PasswordError>().is_some() {
                Err("Для распаковки этого архива нужен пароль".into())
            } else {
                Err("Не удалось распаковать архив. Проверьте формат и свободное место.".into())
            }
        }
    }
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
}
