use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result, ensure};
use rf_core::rename;

use crate::fileops::rename_no_replace;
use crate::replace_history::{file_id, read_information};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Identity {
    FileId((u32, u32, u32)),
    CreationTime(u32, u32),
}

impl Identity {
    fn read(path: &Path) -> io::Result<Self> {
        let info = read_information(path)?;
        let id = file_id(&info);
        // NTFS can give an incoming filename its former creation time during a
        // swap. The file index remains attached to the item across these moves.
        if id.1 != 0 || id.2 != 0 {
            Ok(Self::FileId(id))
        } else {
            Ok(Self::CreationTime(info.ftCreationTime.dwHighDateTime, info.ftCreationTime.dwLowDateTime))
        }
    }

    fn rename(self, dir: &Path, from: &str, to: &str) -> Result<()> {
        let source = dir.join(from);
        ensure!(Self::read(&source)? == self, "{}", rf_core::tr::tr("Bu ad artık başka bir öğeye ait."));
        Ok(rename_no_replace(&source, &dir.join(to))?)
    }
}

#[derive(Debug)]
pub struct RenameBatch {
    dir: PathBuf,
    entries: Vec<(String, String, Identity)>,
}

impl RenameBatch {
    pub fn apply(dir: &Path, pairs: &[(String, String)]) -> Result<Self> {
        let mut entries = Vec::new();
        let mut sources = HashSet::new();
        let mut destinations = HashSet::new();
        for (old, new) in pairs {
            ensure!(Path::new(old).file_name() == Some(std::ffi::OsStr::new(old)), "{}", rename::RenameError::InvalidChars);
            rename::validate(new).map_err(|error| anyhow::anyhow!("{new}: {error}"))?;
            ensure!(sources.insert(old.to_lowercase()) && destinations.insert(new.to_lowercase()), "{new}: {}", rename::RenameError::Duplicate);
            if old != new {
                let identity = Identity::read(&dir.join(old)).with_context(|| old.clone())?;
                entries.push((old.clone(), new.clone(), identity));
            }
        }
        let batch = Self { dir: dir.to_owned(), entries };
        batch.replay(false, || false)?;
        Ok(batch)
    }

    /// Undo and redo use the same swap-safe plan as the initial command. A failed
    /// step rolls back the successful physical moves in their exact reverse order.
    pub fn replay(&self, undo: bool, cancelled: impl Fn() -> bool) -> Result<bool> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let mut identities = HashMap::new();
        let mut reserved = HashSet::new();
        let pairs = self.entries.iter().map(|(old, new, identity)| {
            let (from, to) = if undo { (new, old) } else { (old, new) };
            identities.insert(from.clone(), *identity);
            reserved.insert(from.to_lowercase());
            reserved.insert(to.to_lowercase());
            (from.clone(), to.clone())
        }).collect::<Vec<_>>();
        let steps = rename::plan(&pairs, |_| loop {
            let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("~path-{}-{sequence}.tmp", std::process::id());
            if !reserved.contains(&name) && !self.dir.join(&name).try_exists().unwrap_or(false) {
                break name;
            }
        });
        let mut completed: Vec<(rename::Step, Identity)> = Vec::new();
        for step in steps {
            let identity = identities[&step.from];
            let stopped = cancelled();
            let failure = if stopped { None } else {
                match identity.rename(&self.dir, &step.from, &step.to) {
                    Ok(()) => {
                        identities.remove(&step.from);
                        identities.insert(step.to.clone(), identity);
                        completed.push((step, identity));
                        continue;
                    }
                    Err(error) => Some(format!("{} → {}: {error:#}", step.from, step.to)),
                }
            };
            let mut messages: Vec<_> = failure.into_iter().collect();
            for (done, item) in completed.into_iter().rev() {
                if let Err(error) = item.rename(&self.dir, &done.to, &done.from) {
                    messages.push(format!("{} → {}: {error:#}", self.dir.join(done.to).display(), done.from));
                }
            }
            ensure!(messages.is_empty(), "{}", messages.join("\n"));
            return Ok(false);
        }
        Ok(true)
    }
}
