use super::{Path, PathBuf, Replacement, Stamp, Tracker, Transfer, Versions, ensure, io, remove_version, rename_no_replace};
use crate::{fastcopy, journal};
use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Mutex, atomic::{AtomicU64, Ordering}};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Serialize, Deserialize)]
struct Stage {
    directory: PathBuf,
    copy: Stamp,
}

#[derive(Debug, Serialize, Deserialize)]
struct ReplayPlan {
    source: PathBuf,
    destination: PathBuf,
    archive: PathBuf,
    moving: bool,
    undoing: bool,
    previous: Stamp,
    incoming: Stamp,
    stage: Option<Stage>,
}

struct Rename {
    from: PathBuf,
    to: PathBuf,
    stamp: Stamp,
}

impl Rename {
    fn new(from: &Path, to: &Path, stamp: Stamp) -> Self {
        Self { from: from.into(), to: to.into(), stamp }
    }

    fn apply(&self, reverse: bool) -> anyhow::Result<()> {
        let (from, to) = if reverse { (&self.to, &self.from) } else { (&self.from, &self.to) };
        self.stamp.check(from)?;
        rename_no_replace(from, to).with_context(|| format!("{} → {}", from.display(), to.display()))
    }
}

fn numbered_dir(parent: &Path, prefix: &str) -> io::Result<PathBuf> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!("{prefix}{}-{id}", std::process::id()));
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

fn named_child(dir: &Path, sibling: &Path, prefix: &str) -> bool {
    dir.parent() == sibling.parent()
        && dir.file_name().and_then(|n| n.to_str()).and_then(|name| name.strip_prefix(prefix))
            .and_then(|suffix| suffix.split_once('-'))
            .is_some_and(|(pid, id)| pid.parse::<u32>().is_ok() && id.parse::<u64>().is_ok())
}

impl ReplayPlan {
    fn new(history: &Replacement, kind: Transfer, undoing: bool, versions: &Versions, stage: Option<Stage>) -> Self {
        Self {
            source: history.source.clone(),
            destination: history.destination.clone(),
            archive: history.directory.clone(),
            moving: kind == Transfer::Move,
            undoing,
            previous: versions.previous,
            incoming: versions.incoming,
            stage,
        }
    }

    fn kind(&self) -> Transfer {
        if self.moving { Transfer::Move } else { Transfer::Copy }
    }

    fn valid(&self) -> bool {
        self.source.is_absolute() && self.destination.is_absolute() && self.source != self.destination
            && named_child(&self.archive, &self.destination, ".path-replacement-")
            && self.stage.as_ref().is_none_or(|stage| self.moving && named_child(&stage.directory, &self.source, ".path-replay-copy-"))
    }

    fn steps(&self) -> Vec<Rename> {
        let src = &self.source;
        let dst = &self.destination;
        let previous = self.archive.join("previous");
        let incoming = self.archive.join("incoming");
        let restore_previous = || Rename::new(&previous, dst, self.previous);
        let store_previous = || Rename::new(dst, &previous, self.previous);
        match (&self.stage, self.moving, self.undoing) {
            (Some(stage), _, true) => vec![
                Rename::new(dst, &incoming, self.incoming),
                Rename::new(&stage.directory.join("data"), src, stage.copy),
                restore_previous(),
            ],
            (Some(stage), _, false) => vec![
                Rename::new(src, &stage.directory.join("data"), self.incoming),
                store_previous(),
                Rename::new(&incoming, dst, stage.copy),
            ],
            (None, false, true) => vec![Rename::new(dst, &incoming, self.incoming), restore_previous()],
            (None, false, false) => vec![store_previous(), Rename::new(&incoming, dst, self.incoming)],
            (None, true, true) => vec![Rename::new(dst, src, self.incoming), restore_previous()],
            (None, true, false) => vec![store_previous(), Rename::new(src, dst, self.incoming)],
        }
    }

    fn new_incoming(&self) -> Stamp {
        self.stage.as_ref().map_or(self.incoming, |stage| stage.copy)
    }

    fn staged_copy(&self, stage: &Stage) -> PathBuf {
        if self.undoing { stage.directory.join("data") } else { self.archive.join("incoming") }
    }

    fn obsolete_copy(&self, stage: &Stage) -> PathBuf {
        if self.undoing { self.archive.join("incoming") } else { stage.directory.join("data") }
    }

    fn clean_stage(&self, completed: bool) -> io::Result<()> {
        let Some(stage) = &self.stage else { return Ok(()) };
        if completed {
            remove_version(&self.obsolete_copy(stage), self.incoming)?;
        } else {
            remove_version(&self.staged_copy(stage), stage.copy)?;
        }
        match std::fs::remove_dir(&stage.directory) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }

    /// The original files and the prepared copy are enough to identify each possible
    /// boundary between renames. A valid checksum alone does not authorize a rename.
    fn check_progress(&self, steps: &[Rename], completed: bool) -> anyhow::Result<usize> {
        let mut expected = BTreeMap::new();
        for step in steps {
            expected.entry(&step.to).or_insert(None);
            expected.insert(&step.from, Some(step.stamp));
        }
        let actual: BTreeMap<_, _> = expected.keys().map(|&path| Ok((path, Stamp::read_optional(path)?))).collect::<anyhow::Result<_>>()?;
        if !completed && expected == actual {
            return Ok(0);
        }
        for (i, step) in steps.iter().enumerate() {
            expected.insert(&step.from, None);
            expected.insert(&step.to, Some(step.stamp));
            if !completed && expected == actual {
                return Ok(i + 1);
            }
        }
        if completed {
            if let Some(stage) = &self.stage {
                let obsolete = self.obsolete_copy(stage);
                if actual.get(&obsolete).is_some_and(Option::is_none) {
                    if let Some(expected) = expected.get_mut(&obsolete) {
                        *expected = None;
                    }
                }
            }
            if expected == actual {
                return Ok(steps.len());
            }
        }
        anyhow::bail!("{} ↔ {}: {}", self.source.display(), self.destination.display(), io::Error::from(io::ErrorKind::AlreadyExists))
    }

    fn write(&self, path: &Path) -> anyhow::Result<journal::Writer> {
        let text = serde_json::to_string(self)?;
        let mut writer = journal::Writer::create(path)?;
        if let Err(error) = writer.record(&["R", &text]).and_then(|_| writer.sync()) {
            drop(writer);
            let _ = std::fs::remove_file(path);
            return Err(error.into());
        }
        Ok(writer)
    }

    fn start(&self) -> anyhow::Result<Option<(PathBuf, journal::Writer)>> {
        let Some(parent) = fastcopy::journal_dir() else { return Ok(None) };
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
        let path = parent.join(format!("{}-{time}-{id}.replay", std::process::id()));
        self.write(&path).map(|writer| Some((path, writer)))
    }

    fn notify(&self) {
        for parent in [self.destination.parent(), self.source.parent()].into_iter().flatten() {
            crate::shell::notify_updated(parent);
        }
    }
}

fn close_record(record: Option<(PathBuf, journal::Writer)>) -> io::Result<()> {
    if let Some((path, writer)) = record {
        drop(writer);
        std::fs::remove_file(path)?;
    }
    Ok(())
}

fn commit_record(record: &mut Option<(PathBuf, journal::Writer)>) -> io::Result<()> {
    if let Some((_, writer)) = record {
        writer.record(&["C"])?;
        writer.sync()?;
    }
    Ok(())
}

fn prepare_stage(history: &Replacement, undoing: bool, versions: &Versions, tracker: &Tracker) -> anyhow::Result<Option<Stage>> {
    let parent = history.source.parent().context("missing source parent")?;
    let directory = numbered_dir(parent, ".path-replay-copy-")?;
    let wide = crate::wide::long_path(&directory);
    unsafe {
        let _ = super::SetFileAttributesW(windows::core::PCWSTR(wide.as_ptr()), super::FILE_ATTRIBUTE_HIDDEN);
    }
    let (from, to) = if undoing { (history.destination.clone(), directory.join("data")) } else { (history.source.clone(), history.incoming()) };
    let copied = fastcopy::replay_transfer(Transfer::Copy, &from, &to, tracker);
    let result = (|| {
        if !copied? {
            return Ok(None);
        }
        let stamp = Stamp::read(&to)?;
        if let Err(error) = versions.incoming.check(&from).and_then(|_| {
            ensure!(fastcopy::same_meta(&from, &to), "{}: {}", from.display(), fastcopy::NOT_VERIFIED);
            Ok(())
        }) {
            let _ = remove_version(&to, stamp);
            return Err(error);
        }
        Ok(Some(Stage { directory: directory.clone(), copy: stamp }))
    })();
    if !matches!(&result, Ok(Some(_))) {
        let _ = std::fs::remove_dir(directory);
    }
    result
}

pub(super) fn run(history: &Replacement, kind: Transfer, undoing: bool, tracker: &Tracker, versions: &mut Versions) -> anyhow::Result<bool> {
    let mut stage = None;
    if kind == Transfer::Move {
        let source_parent = history.source.parent().context("missing source parent")?;
        let destination_parent = history.destination.parent().context("missing destination parent")?;
        if undoing {
            ensure!(Stamp::read_optional(&history.source)?.is_none(), "{}: {}", history.source.display(), io::Error::from(io::ErrorKind::AlreadyExists));
            versions.incoming.check(&history.destination)?;
            versions.previous.check(&history.previous())?;
            std::fs::create_dir_all(source_parent)?;
        } else {
            versions.incoming.check(&history.source)?;
            versions.previous.check(&history.destination)?;
        }
        let cross_volume = !fastcopy::same_volume(source_parent, destination_parent)
            || super::read_information(source_parent)?.dwVolumeSerialNumber != super::read_information(destination_parent)?.dwVolumeSerialNumber;
        if cross_volume {
            stage = prepare_stage(history, undoing, versions, tracker)?;
            if stage.is_none() {
                return Ok(false);
            }
        }
    }

    let plan = ReplayPlan::new(history, kind, undoing, versions, stage);
    let steps = plan.steps();
    let ready = (|| {
        ensure!(plan.check_progress(&steps, false)? == 0, "{}", history.destination.display());
        if tracker.cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        Ok(Some(plan.start()?))
    })();
    let mut record = match ready {
        Ok(Some(record)) => record,
        Ok(None) => {
            plan.clean_stage(false)?;
            return Ok(false);
        }
        Err(error) => {
            let _ = plan.clean_stage(false);
            return Err(error);
        }
    };
    for (i, step) in steps.iter().enumerate() {
        if let Err(error) = step.apply(false) {
            let rollback = steps[..i].iter().rev().try_for_each(|step| step.apply(true));
            if let Err(restore_error) = rollback {
                versions.preserve = true;
                return Err(error.context(restore_error.to_string()));
            }
            // The journal still describes the initial state, so retire it before discarding
            // the prepared copy on a successful rollback.
            close_record(record).inspect_err(|_| versions.preserve = true)?;
            plan.clean_stage(false)?;
            return Err(error);
        }
    }
    let finish = (|| -> anyhow::Result<()> {
        commit_record(&mut record)?;
        plan.clean_stage(true)?;
        close_record(record)?;
        Ok(())
    })();
    finish.inspect_err(|_| versions.preserve = true)?;
    versions.incoming = plan.new_incoming();
    plan.notify();
    Ok(true)
}

#[derive(Clone)]
pub struct InterruptedReplay {
    pub journal: PathBuf,
    pub destination: PathBuf,
    pub undoing: bool,
}

pub struct RecoveredReplay {
    pub kind: Transfer,
    pub undone: bool,
    pub replacement: Replacement,
}

fn read_plan(records: &[Vec<String>]) -> anyhow::Result<ReplayPlan> {
    let Some([tag, text]) = records.first().map(Vec::as_slice).filter(|r| r.first().is_some_and(|s| s == "R")) else {
        return Err(io::Error::from(io::ErrorKind::InvalidData).into());
    };
    debug_assert_eq!(tag, "R");
    let plan: ReplayPlan = serde_json::from_str(text)?;
    ensure!(plan.valid(), "{}", io::Error::from(io::ErrorKind::InvalidData));
    Ok(plan)
}

pub fn interrupted_replays() -> Vec<InterruptedReplay> {
    let Some(directory) = fastcopy::journal_dir() else { return Vec::new() };
    let Ok(files) = std::fs::read_dir(directory) else { return Vec::new() };
    let mut pending = Vec::new();
    for entry in files.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("replay") || journal::in_use(&path) {
            continue;
        }
        if let Ok(plan) = journal::read(&path).map_err(anyhow::Error::from).and_then(|records| read_plan(&records)) {
            pending.push(InterruptedReplay { journal: path, destination: plan.destination, undoing: plan.undoing });
        }
    }
    pending.sort_by(|a, b| a.journal.cmp(&b.journal));
    pending
}

pub fn recover_replay(path: &Path) -> anyhow::Result<RecoveredReplay> {
    let records = journal::read(path)?;
    let plan = read_plan(&records)?;
    let mut record = Some((path.into(), journal::rewrite(path, &records)?));
    let completed = records.iter().any(|r| r.first().is_some_and(|tag| tag == "C"));
    let steps = plan.steps();
    let offset = plan.check_progress(&steps, completed)?;
    for step in &steps[offset..] {
        step.apply(false)?;
    }
    if !completed {
        commit_record(&mut record)?;
    }
    plan.clean_stage(true)?;
    close_record(record)?;
    plan.notify();
    Ok(RecoveredReplay {
        kind: plan.kind(),
        undone: plan.undoing,
        replacement: Replacement {
            versions: Mutex::new(Versions { previous: plan.previous, incoming: plan.new_incoming(), preserve: false }),
            source: plan.source,
            destination: plan.destination,
            directory: plan.archive,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracker() -> Tracker {
        Tracker::new(Box::new(|_, _, _| {}), Default::default())
    }

    #[test]
    fn interrupted_replacement_replay_completes_at_exact_paths() {
        let root = std::env::temp_dir().join(format!("path-replay-recovery-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        for kind in [Transfer::Copy, Transfer::Move] {
            for (undoing, completed_steps) in [true, false].into_iter().flat_map(|undoing| (0..=2).map(move |boundary| (undoing, boundary))) {
                let source = root.join("source");
                let destination = root.join("destination");
                std::fs::write(&source, b"incoming data").unwrap();
                std::fs::write(&destination, b"previous data").unwrap();
                let incoming = root.join("staged-copy");
                let publish = if kind == Transfer::Copy {
                    std::fs::copy(&source, &incoming).unwrap();
                    &incoming
                } else {
                    &source
                };
                let history = Replacement::commit(&source, publish, &destination, |_| Ok(())).unwrap();
                if !undoing {
                    assert!(history.replay(kind, true, &tracker()).unwrap());
                }
                let state = history.versions.lock().unwrap();
                let plan = ReplayPlan::new(&history, kind, undoing, &state, None);
                drop(state);
                let journal = root.join("undo.replay");
                let writer = plan.write(&journal).unwrap();
                let steps = plan.steps();
                for step in &steps[..completed_steps] {
                    step.apply(false).unwrap();
                }
                std::mem::forget(history);
                drop(writer);

                if completed_steps == 1 {
                    std::fs::write(&destination, b"unrelated file").unwrap();
                    assert!(recover_replay(&journal).is_err());
                    assert!(journal.exists());
                    assert_eq!(std::fs::read(&destination).unwrap(), b"unrelated file");
                    std::fs::remove_file(&destination).unwrap();
                }
                let result = recover_replay(&journal).unwrap();
                assert_eq!(result.kind, kind);
                assert_eq!(result.undone, undoing);
                assert_eq!(std::fs::read(&destination).unwrap(), if undoing { b"previous data" } else { b"incoming data" });
                assert_eq!(source.exists(), undoing || kind == Transfer::Copy);
                assert!(result.replacement.replay(kind, !undoing, &tracker()).unwrap());
                drop(result);
                assert!(!journal.exists());
                std::fs::remove_file(destination).unwrap();
                if source.exists() {
                    std::fs::remove_file(source).unwrap();
                }
            }
        }
        std::fs::remove_dir(&root).unwrap();
    }

    #[test]
    #[ignore = "requires a second writable filesystem via PATH_QA_SECOND_ROOT"]
    fn interrupted_move_replay_on_two_volumes_recovers_after_rename_and_cleanup() {
        let root = std::env::temp_dir().join(format!("path-cross-replay-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let remote_root = PathBuf::from(std::env::var_os("PATH_QA_SECOND_ROOT").unwrap());
        let remote = remote_root.join(format!("replay-{}", std::process::id()));
        std::fs::create_dir(&remote).unwrap();
        let source = root.join("report.txt");
        let destination = remote.join("report.txt");
        for undoing in [true, false] {
            std::fs::write(&source, b"incoming data").unwrap();
            std::fs::write(&destination, b"previous data").unwrap();
            let mut worker = tracker();
            worker.ask = Some(Box::new(|_| Some(vec![fastcopy::Resolve::Replace])));
            worker.record_replacements.store(true, Ordering::Relaxed);
            let worker = std::sync::Arc::new(worker);
            assert!(fastcopy::transfer(Transfer::Move, std::slice::from_ref(&source), &remote, worker.clone()).unwrap());
            let history = worker.replacements.lock().unwrap().pop().unwrap();
            if !undoing {
                assert!(history.replay(Transfer::Move, true, &tracker()).unwrap());
            }
            let versions = history.versions.lock().unwrap();
            let stage = prepare_stage(&history, undoing, &versions, &tracker()).unwrap().unwrap();
            let plan = ReplayPlan::new(&history, Transfer::Move, undoing, &versions, Some(stage));
            drop(versions);
            let journal = root.join("move.replay");
            let mut writer = plan.write(&journal).unwrap();
            let steps = plan.steps();
            if undoing {
                steps[0].apply(false).unwrap();
            } else {
                for step in &steps {
                    step.apply(false).unwrap();
                }
                writer.record(&["C"]).unwrap();
                writer.sync().unwrap();
                plan.clean_stage(true).unwrap();
            }
            std::mem::forget(history);
            drop(writer);

            let result = recover_replay(&journal).unwrap();
            assert_eq!(result.kind, Transfer::Move);
            assert_eq!(result.undone, undoing);
            assert_eq!(std::fs::read(&destination).unwrap(), if undoing { b"previous data" } else { b"incoming data" });
            if undoing {
                assert_eq!(std::fs::read(&source).unwrap(), b"incoming data");
                std::fs::remove_file(&source).unwrap();
            } else {
                assert!(!source.exists());
            }
            drop(result);
            std::fs::remove_file(&destination).unwrap();
            assert!(!journal.exists());
        }
        std::fs::remove_dir(&remote).unwrap();
        std::fs::remove_dir(&root).unwrap();
    }
}
