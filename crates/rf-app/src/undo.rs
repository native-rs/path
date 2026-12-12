//! Undo (Ctrl+Z) and redo (Ctrl+Y) for operations done in rustyfiles. The shell's own undo
//! stack is not scriptable, so we record what each operation did and run the inverse.

use crate::t;
use std::{collections::HashMap, path::PathBuf, sync::{Arc, atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering}}};

use gpui_kit::*;
use parking_lot::Mutex;
use rf_win::fileops::Transfer;
use rf_win::replace_history::Replacement;

#[derive(Debug, Clone)]
pub struct TransferEntry {
    source: PathBuf,
    destination: PathBuf,
    replacement: Option<Arc<Replacement>>,
}

#[derive(Debug, Clone)]
pub enum UndoOp {
    Renamed { from: PathBuf, to: PathBuf },
    RenamedBatch(Arc<rf_win::rename_batch::RenameBatch>),
    Created { path: PathBuf },
    /// Several items made by one command (the shortcuts of "Paste shortcut" or "Create shortcut"): one Ctrl+Z takes them all away.
    CreatedAll { paths: Vec<PathBuf> },
    Transferred { kind: Transfer, entries: Vec<TransferEntry> },
    /// An operation delegated to the shell can replace files without retaining their previous versions.
    UnrecoverableTransfer,
    /// (original path, path inside the Recycle Bin)
    Recycled { pairs: Vec<(PathBuf, PathBuf)> },
    /// "Flatten folder" on `dir`.
    Flattened { dir: PathBuf, rec: crate::ops::Flattened },
    /// One run of the folder organizer (all its moves, renames and recycled files).
    Organized { rec: crate::organizer::Record },
}

static STACK: Mutex<Vec<UndoOp>> = Mutex::new(Vec::new());
static REDO: Mutex<Vec<UndoOp>> = Mutex::new(Vec::new());
static REPLAYING: AtomicBool = AtomicBool::new(false);
static REVISION: AtomicU64 = AtomicU64::new(0);
const MAX: usize = 50;

pub fn transfers(kind: Transfer, pairs: Vec<(PathBuf, PathBuf)>, replacements: Vec<Replacement>) {
    let mut versions: HashMap<_, _> = replacements
        .into_iter()
        .map(|r| ((r.source().to_path_buf(), r.destination().to_path_buf()), Arc::new(r)))
        .collect();
    let entries = pairs
        .into_iter()
        .map(|pair| {
            let replacement = versions.remove(&pair);
            let (source, destination) = pair;
            TransferEntry { source, destination, replacement }
        })
        .collect();
    push(UndoOp::Transferred { kind, entries });
}

pub fn restore_replay(recovered: rf_win::replace_history::RecoveredReplay) {
    let entry = TransferEntry {
        source: recovered.replacement.source().to_path_buf(),
        destination: recovered.replacement.destination().to_path_buf(),
        replacement: Some(Arc::new(recovered.replacement)),
    };
    let mut redo = REDO.lock();
    let mut stack = STACK.lock();
    let history = if recovered.undone { &mut *redo } else { &mut *stack };
    history.push(UndoOp::Transferred { kind: recovered.kind, entries: vec![entry] });
    if history.len() > MAX {
        history.remove(0);
    }
    REVISION.fetch_add(1, Ordering::Relaxed);
}

pub fn clear() {
    let mut redo = REDO.lock();
    let mut stack = STACK.lock();
    let archived = (std::mem::take(&mut *redo), std::mem::take(&mut *stack));
    drop(stack);
    drop(redo);
    drop(archived);
}

/// Records a new user operation (a new operation drops whatever could be redone).
pub fn push(op: UndoOp) {
    let mut redo = REDO.lock();
    redo.clear();
    REVISION.fetch_add(1, Ordering::Relaxed);
    let mut s = STACK.lock();
    s.push(op);
    if s.len() > MAX {
        s.remove(0);
    }
}

/// A short name for what an operation did, for a menu entry that says what it would undo ("Geri al: Silme").
fn label(op: &UndoOp) -> &'static str {
    match op {
        UndoOp::RenamedBatch(_) => t!("Toplu yeniden adlandır"),
        UndoOp::Renamed { .. } => t!("Yeniden adlandırma"),
        UndoOp::Created { .. } | UndoOp::CreatedAll { .. } => t!("Oluşturma"),
        UndoOp::Transferred { kind: Transfer::Copy, .. } => t!("Kopyalama"),
        UndoOp::Transferred { kind: Transfer::Move, .. } => t!("Taşıma"),
        UndoOp::UnrecoverableTransfer => t!("Dosya işlemi"),
        UndoOp::Recycled { .. } => t!("Silme"),
        UndoOp::Flattened { .. } => t!("Klasörü düzleştirme"),
        UndoOp::Organized { .. } => t!("Düzenleme"),
    }
}

/// What Ctrl+Z would undo now and what Ctrl+Y would redo (`None`: nothing).
pub fn next_labels() -> (Option<&'static str>, Option<&'static str>) {
    if REPLAYING.load(Ordering::Relaxed) {
        return (None, None);
    }
    let redo = REDO.lock();
    (STACK.lock().last().filter(|op| !matches!(op, UndoOp::UnrecoverableTransfer)).map(label), redo.last().map(label))
}

/// Reverses the most recent operation (in the background, through the Status Center).
pub fn undo(cx: &mut App) {
    if REPLAYING.load(Ordering::Relaxed) {
        return;
    }
    let op = {
        let mut history = STACK.lock();
        if matches!(history.last(), Some(UndoOp::UnrecoverableTransfer)) {
            return;
        }
        history.pop()
    };
    let Some(op) = op else { return };
    undo_op(op, cx);
}

/// Whether the most recent operation is a copy, move or recycle that made `path` (a copy or
/// move's new item, or the item's place in the Recycle Bin). The cards that offer "Geri al" ask
/// this: the button undoes the top of the stack, so it must be their own operation's record.
pub fn last_made(path: &std::path::Path) -> bool {
    !REPLAYING.load(Ordering::Relaxed) && top_made(&STACK.lock(), path)
}

fn top_made(stack: &[UndoOp], path: &std::path::Path) -> bool {
    match stack.last() {
        Some(UndoOp::Transferred { entries, .. }) => entries.iter().any(|entry| entry.destination == path),
        Some(UndoOp::Recycled { pairs }) => pairs.iter().any(|(_, made)| made == path),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    // (not `use super::*`: the toolkit's glob brings an attribute named `test` that shadows the real one)
    use super::{PathBuf, Transfer, TransferEntry, UndoOp, top_made};

    #[test]
    fn the_undo_button_of_a_card_needs_its_own_record_on_top_of_the_stack() {
        let made = PathBuf::from(r"C:\rf-test-card\made.bin");
        let copy = UndoOp::Transferred {
            kind: Transfer::Copy,
            entries: vec![TransferEntry { source: PathBuf::from(r"C:\rf-test-card\src.bin"), destination: made.clone(), replacement: None }],
        };
        let bin = UndoOp::Recycled { pairs: vec![(PathBuf::from(r"C:\rf-test-card\gone.bin"), PathBuf::from(r"C:\$Recycle.Bin\S-1\$R123.bin"))] };
        assert!(!top_made(&[], &made), "an empty stack");
        assert!(top_made(&[copy.clone()], &made));
        assert!(!top_made(&[copy.clone()], std::path::Path::new(r"C:\rf-test-card\src.bin")), "the source is not what the copy made");
        assert!(top_made(std::slice::from_ref(&bin), std::path::Path::new(r"C:\$Recycle.Bin\S-1\$R123.bin")));
        // a newer operation on top: the button would undo that one instead
        assert!(!top_made(&[copy.clone(), UndoOp::Created { path: PathBuf::from(r"C:\rf-test-card\other") }], &made));
        assert!(top_made(&[bin, copy], &made));
    }
}

/// Takes one folder organizer run off the undo stack (the "Geri al" button of its Status Center row
/// undoes it itself) and keeps it for Ctrl+Y. False when it is not on the stack: it ran by itself, or
/// 50 newer operations have pushed it off, or it was undone already.
pub fn forget_organized(token: u64) -> bool {
    // (one lock for the search and the removal: a push from another thread cannot slip in between)
    let op = {
        let mut s = STACK.lock();
        let at = s.iter().rposition(|op| matches!(op, UndoOp::Organized { rec } if rec.token == token));
        at.map(|i| s.remove(i))
    };
    match op {
        Some(op) => {
            REDO.lock().push(op);
            true
        }
        None => false,
    }
}

fn undo_op(op: UndoOp, cx: &mut App) {
    // creating an item can't be replayed (its contents may have changed), everything else can
    let immediate = match &op {
        UndoOp::Created { .. } | UndoOp::CreatedAll { .. } | UndoOp::UnrecoverableTransfer | UndoOp::RenamedBatch(_) => false,
        UndoOp::Transferred { kind, entries } => *kind == Transfer::Copy && entries.iter().all(|entry| entry.replacement.is_none()),
        _ => true,
    };
    if immediate {
        REDO.lock().push(op.clone());
    }
    match op {
        UndoOp::RenamedBatch(batch) => replay_rename(batch, true, cx),
        UndoOp::Renamed { from, to } => {
            let name = from.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            crate::status_center::start(cx, format!("{} {name}", t!("Geri alınıyor: yeniden adlandırma →")), move |_| {
                rf_win::fileops::rename(&to, &name)
            });
        }
        UndoOp::Created { path } => crate::status_center::delete_ex(cx, vec![path], false, false),
        UndoOp::CreatedAll { paths } => crate::status_center::delete_ex(cx, paths, false, false),
        UndoOp::Transferred { entries, .. } if immediate => {
            crate::status_center::delete_ex(cx, entries.into_iter().map(|entry| entry.destination).collect(), false, false)
        }
        UndoOp::Transferred { kind, entries } => {
            replay_transfer(kind, entries, true, cx);
        }
        UndoOp::UnrecoverableTransfer => {}
        UndoOp::Recycled { pairs } => {
            let n = pairs.len();
            crate::status_center::start(cx, format!("{} {}", t!("Geri dönüşüm kutusundan geri yükleniyor:"), crate::i18n::items(n)), move |t| {
                // each item moved back by us, one at a time and cancellable (issue 571: the shell's verb could wait for ever)
                let cancel = t.cancel.clone();
                let r = rf_win::recycle::restore_moved(&pairs, &|| cancel.load(std::sync::atomic::Ordering::Relaxed));
                // an item whose old place is taken goes to the shell's restore, which asks what to do
                if !r.taken.is_empty() {
                    let wanted: Vec<String> = r.taken.iter().map(|(_, bin)| bin.to_string_lossy().to_lowercase()).collect();
                    let items: Vec<_> = rf_win::recycle::list()?
                        .into_iter()
                        .filter(|it| wanted.contains(&it.parsing_path.to_lowercase()))
                        .collect();
                    if !items.is_empty() {
                        rf_win::recycle::restore(&items)?;
                    }
                }
                anyhow::ensure!(r.done > 0 || !r.taken.is_empty() || r.gone == 0, t!("öğeler geri dönüşüm kutusunda bulunamadı"));
                Ok(true)
            });
        }
        UndoOp::Flattened { dir, rec } => {
            let name = rf_core::history::display_name(&dir);
            crate::status_center::start(cx, format!("{} {name}", t!("Geri alınıyor: düzleştirme →")), move |_| crate::ops::unflatten(&rec));
        }
        UndoOp::Organized { rec } => crate::organizer::undo_run(rec, None, cx),
    }
}

/// Repeats the last undone operation.
pub fn redo(cx: &mut App) {
    if REPLAYING.load(Ordering::Relaxed) {
        return;
    }
    let Some(op) = REDO.lock().pop() else { return };
    // it becomes undoable again
    if !matches!(op, UndoOp::Transferred { .. } | UndoOp::RenamedBatch(_)) {
        STACK.lock().push(op.clone());
    }
    match op {
        UndoOp::RenamedBatch(batch) => replay_rename(batch, false, cx),
        UndoOp::Renamed { from, to } => {
            let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            crate::status_center::start(cx, format!("{} {name}", t!("Yineleniyor: yeniden adlandırma →")), move |_| {
                rf_win::fileops::rename(&from, &name)
            });
        }
        UndoOp::Created { .. } | UndoOp::CreatedAll { .. } | UndoOp::UnrecoverableTransfer => {}
        UndoOp::Transferred { kind, entries } => {
            replay_transfer(kind, entries, false, cx);
        }
        UndoOp::Recycled { pairs } => {
            crate::status_center::delete_ex(cx, pairs.into_iter().map(|(orig, _)| orig).collect(), false, false)
        }
        UndoOp::Flattened { dir, rec } => {
            let name = rf_core::history::display_name(&dir);
            crate::status_center::start(cx, format!("{} {name}", t!("Yineleniyor: düzleştirme →")), move |_| crate::ops::reflatten(&rec));
        }
        UndoOp::Organized { rec } => crate::organizer::redo_run(rec, cx),
    }
}

fn replay_rename(batch: Arc<rf_win::rename_batch::RenameBatch>, undoing: bool, cx: &mut App) {
    let revision = REVISION.load(Ordering::Relaxed);
    REPLAYING.store(true, Ordering::Relaxed);
    let finish = move |batch, success| {
        let mut redo = REDO.lock();
        if REVISION.load(Ordering::Relaxed) == revision {
            let action = UndoOp::RenamedBatch(batch);
            if undoing == success {
                redo.push(action);
            } else {
                STACK.lock().push(action);
            }
        }
        REPLAYING.store(false, Ordering::Relaxed);
    };
    let work = batch.clone();
    let history = batch.clone();
    let command = if undoing { t!("Geri al") } else { t!("Yinele") };
    let title = format!("{command} · {}", t!("Toplu yeniden adlandır"));
    let id = crate::status_center::start_with_id(cx, title, move |tracker| {
        work.replay(undoing, || tracker.cancel.load(Ordering::Relaxed))
    }, Some(Box::new(move |success, cx| {
        finish(history, success);
        cx.refresh_windows();
    })));
    if id == 0 {
        finish(batch, false);
    }
}

fn replay_transfer(kind: Transfer, mut entries: Vec<TransferEntry>, undoing: bool, cx: &mut App) {
    let title = match undoing {
        true => t!("Geri al"),
        false => t!("Yinele"),
    };
    let operation = match kind {
        Transfer::Copy => t!("Kopyalama"),
        Transfer::Move => t!("Taşıma"),
    };
    let title = format!("{title} · {operation}");
    let settings = cx.global::<crate::settings::Settings>();
    let verify = settings.copy_verify.engine();
    let limit = u64::from(settings.copy_speed_limit) << 20;
    if undoing {
        entries.reverse();
    }
    let entries = Arc::new(entries);
    let operations = entries.clone();
    let history = entries.clone();
    let fast_bin = settings.fast_recycle;
    let completed = Arc::new(AtomicUsize::new(0));
    let written = completed.clone();
    let revision = REVISION.load(Ordering::Relaxed);
    REPLAYING.store(true, Ordering::Relaxed);
    let id = crate::status_center::start_with_id(cx, title, move |tracker| {
        tracker.set_verify(verify);
        tracker.limit.store(limit, Ordering::Relaxed);
        for entry in operations.iter() {
            let done = if let Some(replacement) = &entry.replacement {
                replacement.replay(kind, undoing, &tracker)?
            } else if undoing && kind == Transfer::Copy {
                let paths = std::slice::from_ref(&entry.destination);
                rf_win::preview_host::release_paths(paths, std::time::Duration::from_secs(2));
                let rest = if fast_bin { rf_win::fastrecycle::recycle(paths, &tracker) } else { paths.to_vec() };
                rest.is_empty() || rf_win::fileops::delete_tracked(&rest, false, tracker.clone())?
            } else {
                let (from, to) = if undoing { (&entry.destination, &entry.source) } else { (&entry.source, &entry.destination) };
                rf_win::fastcopy::replay_transfer(kind, from, to, &tracker)?
            };
            if !done {
                return Ok(false);
            }
            written.fetch_add(1, Ordering::Relaxed);
        }
        Ok(true)
    }, Some(Box::new(move |_, cx| {
        finish_replay(kind, Arc::unwrap_or_clone(history), undoing, completed.load(Ordering::Relaxed), revision);
        cx.refresh_windows();
    })));
    if id == 0 {
        // The worker is unavailable. The callback was dropped, so no work was started.
        finish_replay(kind, Arc::unwrap_or_clone(entries), undoing, 0, revision);
    }
}

fn finish_replay(kind: Transfer, mut entries: Vec<TransferEntry>, undoing: bool, completed: usize, revision: u64) {
    let mut redo = REDO.lock();
    if REVISION.load(Ordering::Relaxed) == revision {
        let mut stack = STACK.lock();
        let (original, opposite) = if undoing { (&mut *stack, &mut *redo) } else { (&mut *redo, &mut *stack) };
        let mut remaining = entries.split_off(completed);
        if undoing {
            entries.reverse();
            remaining.reverse();
        }
        if !remaining.is_empty() {
            original.push(UndoOp::Transferred { kind, entries: remaining });
        }
        if !entries.is_empty() {
            opposite.push(UndoOp::Transferred { kind, entries });
        }
    }
    REPLAYING.store(false, Ordering::Relaxed);
}
