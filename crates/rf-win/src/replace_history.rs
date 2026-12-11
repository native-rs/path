//! Versions retained by the transfer history. The directory lives next to the destination
//! so saving or restoring its file uses a rename, including on another volume.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, atomic::{AtomicU64, Ordering}};
use std::time::Duration;

use anyhow::{Context, ensure};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_INFO_EX,
    FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX_FLAGS,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FileDispositionInfo, FileDispositionInfoEx, GetFileInformationByHandle, SetFileAttributesW, SetFileInformationByHandle,
};

use crate::fileops::{Tracker, Transfer, rename_no_replace};

mod replay;

fn open_item(path: &Path, access: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(path)
}

fn information(file: &File) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }.map_err(to_io)?;
    Ok(info)
}

pub(crate) fn file_id(info: &BY_HANDLE_FILE_INFORMATION) -> (u32, u32, u32) {
    (info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow)
}

pub(crate) fn read_information(path: &Path) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
    information(&open_item(path, 0)?)
}

fn to_io(error: windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(error.code().0 & 0xFFFF)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
struct Stamp {
    id: (u32, u32, u32),
    size: (u32, u32),
    modified: (u32, u32),
    attributes: u32,
}

impl Stamp {
    fn read(path: &Path) -> io::Result<Self> {
        Self::of(read_information(path)?)
    }

    fn of(info: BY_HANDLE_FILE_INFORMATION) -> io::Result<Self> {
        let attributes = info.dwFileAttributes;
        if attributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT).0 != 0 {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "expected a regular file"));
        }
        Ok(Self {
            id: file_id(&info),
            size: (info.nFileSizeHigh, info.nFileSizeLow),
            modified: (info.ftLastWriteTime.dwHighDateTime, info.ftLastWriteTime.dwLowDateTime),
            attributes,
        })
    }

    fn check(self, path: &Path) -> anyhow::Result<()> {
        let actual = Self::read(path).with_context(|| path.display().to_string())?;
        ensure!(actual == self, "{}: {}", path.display(), io::Error::from(io::ErrorKind::AlreadyExists));
        Ok(())
    }
}

#[derive(Debug)]
struct Versions {
    previous: Stamp,
    incoming: Stamp,
    preserve: bool,
}

/// Written to the transfer journal before a replacement moves either file.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Prepared {
    directory: String,
    previous: Stamp,
    incoming: Stamp,
}

#[derive(Debug)]
pub(crate) struct PendingRestore {
    backup: PathBuf,
    destination: PathBuf,
    error: io::Error,
}

impl std::fmt::Display for PendingRestore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} → {} ({})", self.backup.display(), self.destination.display(), self.error)
    }
}

#[derive(Debug)]
pub struct Replacement {
    source: PathBuf,
    destination: PathBuf,
    directory: PathBuf,
    versions: Mutex<Versions>,
}

impl Replacement {
    pub(crate) fn commit(
        source: &Path,
        incoming: &Path,
        destination: &Path,
        before_publish: impl FnOnce(&Prepared) -> anyhow::Result<()>,
    ) -> anyhow::Result<Self> {
        let history = Self::prepare(source, incoming, destination)?;
        before_publish(&history.prepared())?;
        {
            let mut versions = history.versions.lock().unwrap();
            history.swap(incoming, &history.previous(), &mut versions)?;
        }
        Ok(history)
    }

    pub(crate) fn prepare(source: &Path, incoming: &Path, destination: &Path) -> anyhow::Result<Self> {
        let previous = Stamp::read(destination).with_context(|| destination.display().to_string())?;
        let newer = Stamp::read(incoming).with_context(|| incoming.display().to_string())?;
        let parent = destination.parent().with_context(|| destination.display().to_string())?;
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let directory = loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".path-replacement-{}-{id}", std::process::id()));
            match std::fs::create_dir(&path) {
                Ok(()) => break path,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error).with_context(|| path.display().to_string()),
            }
        };
        let wide = crate::wide::long_path(&directory);
        unsafe { let _ = SetFileAttributesW(windows::core::PCWSTR(wide.as_ptr()), FILE_ATTRIBUTE_HIDDEN); }
        Ok(Self {
            source: source.into(),
            destination: destination.into(),
            directory,
            versions: Mutex::new(Versions { previous, incoming: newer, preserve: false }),
        })
    }

    pub(crate) fn prepared(&self) -> Prepared {
        let versions = self.versions.lock().unwrap();
        Prepared {
            directory: self.directory.file_name().unwrap().to_string_lossy().into_owned(),
            previous: versions.previous,
            incoming: versions.incoming,
        }
    }

    /// Resolve an interrupted publication from the identities recorded before either rename.
    /// A recovered publication stays protected until the journal releases it to the history.
    pub(crate) fn recover(source: &Path, destination: &Path, prepared: Prepared) -> anyhow::Result<Option<Self>> {
        let valid_directory = prepared.directory.strip_prefix(".path-replacement-")
            .and_then(|suffix| suffix.split_once('-'))
            .is_some_and(|(process, id)| process.parse::<u32>().is_ok() && id.parse::<u64>().is_ok());
        ensure!(valid_directory, "{}", destination.display());
        let directory = destination.with_file_name(prepared.directory);
        let history = Self {
            source: source.into(),
            destination: destination.into(),
            directory,
            versions: Mutex::new(Versions { previous: prepared.previous, incoming: prepared.incoming, preserve: true }),
        };
        let backup = history.previous();
        let read = |p: &Path| match Stamp::read(p) {
            Ok(stamp) => Ok(Some(stamp)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| p.display().to_string()),
        };
        match (read(destination)?, read(&backup)?) {
            (Some(current), None) if current == prepared.previous => {}
            (None, Some(previous)) if previous == prepared.previous => {
                rename_no_replace(&backup, destination)
                    .with_context(|| format!("{} → {}", backup.display(), destination.display()))?;
            }
            (Some(current), Some(previous)) if current == prepared.incoming && previous == prepared.previous => {
                return Ok(Some(history));
            }
            _ => anyhow::bail!("{} ↔ {}: {}", destination.display(), backup.display(), io::Error::from(io::ErrorKind::AlreadyExists)),
        }
        let _ = std::fs::remove_dir(&history.directory);
        Ok(None)
    }

    pub(crate) fn release_from_journal(&self) {
        self.versions.lock().unwrap().preserve = false;
    }

    pub(crate) fn leave_for_recovery(&self) {
        self.versions.lock().unwrap().preserve = true;
    }

    pub fn source(&self) -> &Path {
        &self.source
    }

    pub fn destination(&self) -> &Path {
        &self.destination
    }

    pub(crate) fn previous(&self) -> PathBuf {
        self.directory.join("previous")
    }

    fn incoming(&self) -> PathBuf {
        self.directory.join("incoming")
    }

    fn swap(&self, incoming: &Path, displaced: &Path, versions: &mut Versions) -> anyhow::Result<()> {
        rename_no_replace(&self.destination, displaced).with_context(|| self.destination.display().to_string())?;
        if let Err(error) = rename_no_replace(incoming, &self.destination) {
            return Err(self.restore_displaced(displaced, versions, error.into()));
        }
        Ok(())
    }

    fn restore_displaced(&self, displaced: &Path, versions: &mut Versions, error: anyhow::Error) -> anyhow::Error {
        if let Err(restore_error) = rename_no_replace(displaced, &self.destination) {
            versions.preserve = true;
            return error.context(PendingRestore { backup: displaced.into(), destination: self.destination.clone(), error: restore_error });
        }
        error.context(self.destination.display().to_string())
    }

    /// Undo/redo one replacement at its exact paths. Replaying a copy uses the same bytes
    /// even if the original source was subsequently edited or removed.
    pub fn replay(&self, kind: Transfer, undoing: bool, tracker: &Tracker) -> anyhow::Result<bool> {
        while tracker.paused.load(Ordering::Relaxed) && !tracker.cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        if tracker.cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let mut versions = self.versions.lock().unwrap();
        ensure!(!versions.preserve, "{}", self.directory.display());
        let previous = self.previous();
        let incoming = self.incoming();
        match (kind, undoing) {
            (Transfer::Copy, true) => {
                versions.incoming.check(&self.destination)?;
                versions.previous.check(&previous)?;
                self.swap(&previous, &incoming, &mut versions)?;
            }
            (Transfer::Copy, false) => {
                versions.previous.check(&self.destination)?;
                versions.incoming.check(&incoming)?;
                self.swap(&incoming, &previous, &mut versions)?;
            }
            (Transfer::Move, true) => {
                versions.incoming.check(&self.destination)?;
                versions.previous.check(&previous)?;
                if !crate::fastcopy::replay_transfer(kind, &self.destination, &self.source, tracker)? {
                    return Ok(false);
                }
                versions.incoming = Stamp::read(&self.source).inspect_err(|_| versions.preserve = true)?;
                if let Err(error) = rename_no_replace(&previous, &self.destination) {
                    versions.preserve = true;
                    return Err(error).with_context(|| format!("{} → {}", previous.display(), self.destination.display()));
                }
            }
            (Transfer::Move, false) => {
                versions.previous.check(&self.destination)?;
                versions.incoming.check(&self.source)?;
                rename_no_replace(&self.destination, &previous).with_context(|| self.destination.display().to_string())?;
                match crate::fastcopy::replay_transfer(kind, &self.source, &self.destination, tracker) {
                    Ok(true) => {
                        versions.incoming = Stamp::read(&self.destination).inspect_err(|_| versions.preserve = true)?;
                    }
                    Ok(false) => {
                        if let Err(error) = rename_no_replace(&previous, &self.destination) {
                            versions.preserve = true;
                            return Err(error).with_context(|| format!("{} → {}", previous.display(), self.destination.display()));
                        }
                        return Ok(false);
                    }
                    Err(error) => return Err(self.restore_displaced(&previous, &mut versions, error)),
                }
            }
        }
        if let Some(parent) = self.destination.parent() {
            crate::shell::notify_updated(parent);
        }
        Ok(true)
    }
}

impl Drop for Replacement {
    fn drop(&mut self) {
        let versions = self.versions.lock().unwrap();
        if versions.preserve {
            return;
        }
        for (path, expected) in [(self.previous(), versions.previous), (self.incoming(), versions.incoming)] {
            if let Err(error) = remove_version(&path, expected) {
                log::warn!("transfer history: retained {} ({error})", path.display());
            }
        }
        let _ = std::fs::remove_dir(&self.directory);
    }
}

fn remove_version(path: &Path, expected: Stamp) -> io::Result<()> {
    let file = match open_item(path, DELETE.0) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if Stamp::of(information(&file)?)? != expected {
        return Err(io::Error::from(io::ErrorKind::AlreadyExists));
    }
    if expected.attributes & FILE_ATTRIBUTE_READONLY.0 == 0 {
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true.into() };
        return unsafe {
            SetFileInformationByHandle(
                HANDLE(file.as_raw_handle()),
                FileDispositionInfo,
                (&raw const disposition).cast(),
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        }.map_err(to_io);
    }
    // FILE_DISPOSITION_DELETE | FILE_DISPOSITION_IGNORE_READONLY_ATTRIBUTE. This removes
    // the archived entry without clearing the attribute on other hard links.
    let disposition = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_INFO_EX_FLAGS(FILE_DISPOSITION_FLAG_DELETE.0 | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0),
    };
    unsafe {
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileDispositionInfoEx,
            (&raw const disposition).cast(),
            size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
    }
    .map_err(to_io)
}
