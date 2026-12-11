//! Our own copy / move engine: many files at once with `CopyFile2` (attributes, times and
//! alternate data streams come along), instead of the shell engine's one-file-at-a-time
//! pipeline. Names that already exist at the destination are ours to handle too (like Files):
//! folders merge, and every clashing file is put to the user once, in one list (replace, skip
//! or keep both).
//!
//! * Moves on one volume are renames (instant); onto another volume a copy, after which each
//!   source file is deleted only once its copy checks out.
//! * "Replace" copies to a temporary name first and swaps it in at the end, so a failed or
//!   cancelled copy never costs the file that was there.
//! * Small files are spread over folders: threads writing into the same folder wait on its
//!   lock (20 000 files: ~3 400/s in folder order, ~6 500/s spread).
//! * Pause, a speed limit and byte-accurate progress run in CopyFile2's progress callback.
//! * Crash-safe: the planned job list goes to a journal (synced to disk) before the first byte
//!   is copied, and finished files are recorded as they complete. If the app dies mid-copy,
//!   [`interrupted`] finds the job on the next start and [`resume`] carries it on with the same
//!   decisions (conflicts aren't asked again); every file the journal or the destination says
//!   is done is re-checked against its source before it's skipped.
//!
//! Left to the shell engine, so behavior stays Explorer's where it matters: items containing
//! links / junctions, a folder into itself, paths that aren't plain file system paths, and
//! files that fail here (access denied, in use, …) — retried through the shell at the end,
//! which can ask for elevation.
//!
//! Blocking: call from a worker thread.

use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicI32, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::Storage::FileSystem::{
    COPY_FILE_FAIL_IF_EXISTS, COPY_FILE_RESTARTABLE, COPYFILE2_CALLBACK_CHUNK_FINISHED, COPYFILE2_EXTENDED_PARAMETERS, COPYFILE2_MESSAGE,
    COPYFILE2_MESSAGE_ACTION, COPYFILE2_PROGRESS_CANCEL, COPYFILE2_PROGRESS_CONTINUE, CopyFile2, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAGS_AND_ATTRIBUTES, GetFileAttributesW, MOVE_FILE_FLAGS, MOVEFILE_REPLACE_EXISTING, MoveFileExW, SetFileAttributesW,
};
use windows::core::PCWSTR;

use crate::fileops::{Tracker, Transfer};
use crate::wide::long_path;

/// Files above this size are copied unbuffered (no point filling the cache with them).
/// Files above this size are started first (they set the pace; small ones fill the gaps).
const BIG: u64 = 8 << 20;
/// With a journal, files above this size are copied restartably (Windows keeps the progress in
/// the target), so a copy cut off by a crash carries on mid-file instead of starting over. The
/// bookkeeping costs about 30 % (1 GB: 364 ms against 285 ms), and a file under 2 GB copies
/// again in about a second, so only the files where carrying on saves real time use it.
const RESTARTABLE_MIN: u64 = 2 << 30;
/// A rename counts like this many bytes of progress.
const RENAME_WEIGHT: u64 = 64 << 10;

/// How copies are checked after writing.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum Verify {
    #[default]
    Off,
    /// Same size and modification time.
    Quick,
    /// Same bytes, read back from the disk (not from the cache).
    Full,
}

/// A name that already exists at the destination.
#[derive(Clone, Debug)]
pub struct Conflict {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub src_dir: bool,
    pub dst_dir: bool,
    pub src_size: u64,
    pub dst_size: u64,
    pub src_time: Option<SystemTime>,
    pub dst_time: Option<SystemTime>,
}

impl Conflict {
    /// A file against a folder (or the other way round): it can't replace, only skip or keep both.
    pub fn mismatched(&self) -> bool {
        self.src_dir != self.dst_dir
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Resolve {
    Replace,
    Skip,
    KeepBoth,
    /// Kept beside the one there under this name ("Copy as…", discussion 1194). A name that is taken as well, or that is not a
    /// plain name, is numbered from there as KeepBoth numbers: never a replace.
    As(String),
}

/// A name that stays in the folder it is given for: not empty, no separator, no drive or stream colon, not "." or "..".
fn plain_name(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty() && n != "." && n != ".." && !n.contains(['\\', '/', ':']) && n == name
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Op {
    Copy,
    Rename,
}

/// One file to copy, or one item to rename into place.
#[derive(Clone, Debug)]
struct Job {
    src: PathBuf,
    dst: PathBuf,
    size: u64,
    op: Op,
    /// The destination exists and is to be replaced.
    replace: bool,
    /// A partial copy from an earlier run may be at the destination of a new file.
    overwrite_partial: bool,
    /// A restartable copy cut off earlier: carry it on where it stopped.
    resume: bool,
}

/// What a transfer will do, worked out before anything is written.
#[derive(Default)]
struct Plan {
    /// Folders to create (copies), parents first.
    dirs: Vec<PathBuf>,
    jobs: Vec<Job>,
    conflicts: Vec<(Conflict, Job)>,
    /// (source, destination) of every item this transfer creates, for undo.
    undo: Vec<(PathBuf, PathBuf)>,
    /// (source folder, its new copy): attributes are copied once the contents are in.
    new_dirs: Vec<(PathBuf, PathBuf)>,
    /// Source folders whose contents are taken file by file (moves remove them when empty).
    src_dirs: Vec<PathBuf>,
    /// Top-level sources for the shell engine.
    whole: Vec<PathBuf>,
    /// Destination paths this plan writes (lowercase), so "keep both" picks a free name.
    taken: HashSet<String>,
}

/// Whether two paths are the same file or folder (volume serial and file index).
fn same_file(a: &Path, b: &Path) -> bool {
    use crate::replace_history::{file_id, read_information};
    matches!((read_information(a), read_information(b)), (Ok(x), Ok(y)) if file_id(&x) == file_id(&y))
}

fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

fn is_reparse(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
}

/// A link or junction somewhere in the tree: the shell copes with those.
struct HasLink;

impl Plan {
    /// Plans one top-level source; on a link inside it, nothing of it is kept and it goes to
    /// the shell whole.
    fn top(&mut self, src: &Path, dest_dir: &Path, rename: bool) {
        let Some(name) = src.file_name() else {
            self.whole.push(src.to_path_buf());
            return;
        };
        let dst = dest_dir.join(name);
        let meta = match std::fs::symlink_metadata(src) {
            Ok(m) if !is_reparse(&m) => m,
            _ => {
                self.whole.push(src.to_path_buf());
                return;
            }
        };
        // a folder into itself or below itself: the shell refuses it with its own message
        if meta.is_dir() && inside(dest_dir, src) {
            self.whole.push(src.to_path_buf());
            return;
        }
        let mut sub = Plan { taken: std::mem::take(&mut self.taken), ..Default::default() };
        match sub.visit(src, &dst, &meta, rename) {
            Ok(()) => {
                self.taken = std::mem::take(&mut sub.taken);
                self.dirs.extend(sub.dirs);
                self.jobs.extend(sub.jobs);
                self.conflicts.extend(sub.conflicts);
                self.undo.extend(sub.undo);
                self.new_dirs.extend(sub.new_dirs);
                self.src_dirs.extend(sub.src_dirs);
            }
            Err(HasLink) => {
                // drop what it reserved
                let mut taken = std::mem::take(&mut sub.taken);
                for j in sub.jobs.iter().chain(sub.conflicts.iter().map(|c| &c.1)) {
                    taken.remove(&key(&j.dst));
                }
                for d in &sub.dirs {
                    taken.remove(&key(d));
                }
                self.taken = taken;
                self.whole.push(src.to_path_buf());
            }
        }
    }

    fn visit(&mut self, src: &Path, dst: &Path, meta: &std::fs::Metadata, rename: bool) -> Result<(), HasLink> {
        // already planned by another source of this transfer (same name from two folders)
        if self.taken.contains(&key(dst)) {
            let free = self.free_name(dst, meta.is_dir());
            return self.visit(src, &free, meta, rename);
        }
        let there = std::fs::symlink_metadata(dst).ok();
        // the destination IS the source, reached by another path (Z: and \\nas\share, a
        // junction, subst): nothing to do. As a conflict, "Replace" wrote the file over itself
        // and a move then deleted the "source", the only copy.
        if there.is_some() && same_file(src, dst) {
            return Ok(());
        }
        match there {
            None if rename => {
                self.taken.insert(key(dst));
                self.jobs.push(Job { src: src.into(), dst: dst.into(), size: RENAME_WEIGHT, op: Op::Rename, replace: false, overwrite_partial: false, resume: false });
                self.undo.push((src.into(), dst.into()));
            }
            None if meta.is_dir() => {
                self.new_tree(src, dst)?;
                self.undo.push((src.into(), dst.into()));
            }
            None => {
                self.taken.insert(key(dst));
                self.jobs.push(Job { src: src.into(), dst: dst.into(), size: meta.len(), op: Op::Copy, replace: false, overwrite_partial: false, resume: false });
                self.undo.push((src.into(), dst.into()));
            }
            // folder onto folder: merge, item by item
            Some(d) if meta.is_dir() && d.is_dir() && !is_reparse(&d) => {
                self.src_dirs.push(src.into());
                let rd = std::fs::read_dir(src).map_err(|_| HasLink)?;
                for e in rd.flatten() {
                    let m = std::fs::symlink_metadata(e.path()).map_err(|_| HasLink)?;
                    if is_reparse(&m) {
                        return Err(HasLink);
                    }
                    self.visit(&e.path(), &dst.join(e.file_name()), &m, rename)?;
                }
            }
            Some(d) => {
                use std::os::windows::fs::MetadataExt;
                // Reserve the existing path before another incoming item can claim it.
                self.taken.insert(key(dst));
                let c = Conflict {
                    src: src.into(),
                    dst: dst.into(),
                    src_dir: meta.is_dir(),
                    dst_dir: d.is_dir(),
                    src_size: if meta.is_dir() { 0 } else { meta.len() },
                    dst_size: if d.is_dir() { 0 } else { d.file_size() },
                    src_time: meta.modified().ok(),
                    dst_time: d.modified().ok(),
                };
                if meta.is_dir() {
                    // walked now, so a link inside is found before anything is asked
                    check_tree(src)?;
                }
                let size = if rename { RENAME_WEIGHT } else { meta.len() };
                self.conflicts.push((c, Job { src: src.into(), dst: dst.into(), size, op: if rename { Op::Rename } else { Op::Copy }, replace: false, overwrite_partial: false, resume: false }));
            }
        }
        Ok(())
    }

    /// A whole new folder: its folders and files (copies).
    fn new_tree(&mut self, src: &Path, dst: &Path) -> Result<(), HasLink> {
        self.taken.insert(key(dst));
        self.dirs.push(dst.into());
        self.new_dirs.push((src.into(), dst.into()));
        let mut stack = vec![(src.to_path_buf(), dst.to_path_buf())];
        while let Some((from, to)) = stack.pop() {
            let rd = std::fs::read_dir(&from).map_err(|_| HasLink)?;
            for e in rd.flatten() {
                let m = e.metadata().map_err(|_| HasLink)?;
                if is_reparse(&m) {
                    return Err(HasLink);
                }
                let (a, b) = (e.path(), to.join(e.file_name()));
                if m.is_dir() {
                    self.dirs.push(b.clone());
                    self.new_dirs.push((a.clone(), b.clone()));
                    stack.push((a, b));
                } else {
                    self.jobs.push(Job { src: a, dst: b, size: m.len(), op: Op::Copy, replace: false, overwrite_partial: false, resume: false });
                }
            }
        }
        Ok(())
    }

    /// Applies the user's answers to the conflicts.
    fn resolve(&mut self, answers: &[Resolve]) {
        let conflicts = std::mem::take(&mut self.conflicts);
        for ((c, mut job), r) in conflicts.into_iter().zip(answers.iter().cloned()) {
            let r = if r == Resolve::Replace && c.mismatched() { Resolve::KeepBoth } else { r };
            match r {
                Resolve::Skip => {}
                Resolve::Replace => {
                    job.replace = true;
                    self.undo.push((job.src.clone(), job.dst.clone()));
                    self.jobs.push(job);
                }
                Resolve::KeepBoth | Resolve::As(_) => {
                    let wanted = match &r {
                        Resolve::As(name) if plain_name(name) => Some(c.dst.with_file_name(name)),
                        _ => None,
                    };
                    let dst = match wanted {
                        Some(w) if !self.taken.contains(&key(&w)) && std::fs::symlink_metadata(&w).is_err() => w,
                        Some(w) => self.free_name(&w, c.src_dir),
                        None => self.free_name(&c.dst, c.src_dir),
                    };
                    if job.op == Op::Rename || !c.src_dir {
                        self.taken.insert(key(&dst));
                        self.undo.push((job.src.clone(), dst.clone()));
                        self.jobs.push(Job { dst, ..job });
                    } else if self.new_tree(&c.src, &dst).is_ok() {
                        self.undo.push((c.src.clone(), dst));
                    }
                }
            }
        }
    }

    /// "name (2).ext", "name (3).ext", … : the first that neither exists nor is planned.
    fn free_name(&self, dst: &Path, is_dir: bool) -> PathBuf {
        let dir = dst.parent().unwrap_or(Path::new(""));
        let name = dst.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let (stem, ext) = match name.rfind('.') {
            Some(i) if i > 0 && !is_dir => (name[..i].to_string(), name[i..].to_string()),
            _ => (name.clone(), String::new()),
        };
        (2..)
            .map(|n| dir.join(format!("{stem} ({n}){ext}")))
            .find(|p| !self.taken.contains(&key(p)) && std::fs::symlink_metadata(p).is_err())
            .expect("a free name")
    }
}

/// Errors if there is a link or junction anywhere under `dir`.
fn check_tree(dir: &Path) -> Result<(), HasLink> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).map_err(|_| HasLink)?.flatten() {
            let m = e.metadata().map_err(|_| HasLink)?;
            if is_reparse(&m) {
                return Err(HasLink);
            }
            if m.is_dir() {
                stack.push(e.path());
            }
        }
    }
    Ok(())
}

/// Plans `sources` into `dest_dir`: what goes where, and what clashes.
fn plan(sources: &[PathBuf], dest_dir: &Path, rename: bool) -> Plan {
    let mut p = Plan::default();
    for s in sources {
        p.top(s, dest_dir, rename);
    }
    p
}

/// Big files first, then the rest taken from each folder in turn.
fn order(jobs: Vec<Job>) -> Vec<Job> {
    let (mut big, small): (Vec<Job>, Vec<Job>) = jobs.into_iter().partition(|j| j.size >= BIG);
    big.sort_by_key(|j| std::cmp::Reverse(j.size));
    let mut folders: Vec<std::collections::VecDeque<Job>> = Vec::new();
    let mut at: std::collections::HashMap<PathBuf, usize> = Default::default();
    for j in small {
        let parent = j.dst.parent().map(Path::to_path_buf).unwrap_or_default();
        let ix = *at.entry(parent).or_insert_with(|| {
            folders.push(Default::default());
            folders.len() - 1
        });
        folders[ix].push_back(j);
    }
    let mut out = big;
    loop {
        let before = out.len();
        for q in folders.iter_mut() {
            if let Some(j) = q.pop_front() {
                out.push(j);
            }
        }
        if out.len() == before {
            break;
        }
    }
    out
}

/// Progress, pause, speed limit and cancel, shared by the copy threads.
struct Run<'a> {
    tracker: &'a Tracker,
    /// In temporary names (".name.<tag>.rfpart"): the journal's id (the same when the job is
    /// resumed, so a restartable copy finds its partial file again), else a run-specific id.
    tag: String,
    /// Journaled: big copies between local paths can be restarted mid-file.
    restartable: bool,
    total: u64,
    done: AtomicU64,
    /// Turned non-zero to stop CopyFile2 (it removes the partial file).
    cancel: AtomicI32,
    /// Speed limit clock: (since, bytes counted since then).
    clock: Mutex<(Instant, u64)>,
    last_report: Mutex<Instant>,
}

impl Run<'_> {
    fn cancelled(&self) -> bool {
        if self.tracker.cancel.load(Ordering::Relaxed) {
            self.cancel.store(1, Ordering::Relaxed);
        }
        self.cancel.load(Ordering::Relaxed) != 0
    }

    /// Blocks while paused; the paused time doesn't count against the speed limit.
    fn wait_if_paused(&self) {
        if !self.tracker.paused.load(Ordering::Relaxed) {
            return;
        }
        let from = Instant::now();
        while self.tracker.paused.load(Ordering::Relaxed) && !self.cancelled() {
            std::thread::sleep(Duration::from_millis(100));
        }
        let mut c = self.clock.lock().unwrap();
        c.0 += from.elapsed();
    }

    fn add(&self, bytes: u64, name: Option<&Path>) {
        self.done.fetch_add(bytes, Ordering::Relaxed);
        let limit = self.tracker.limit.load(Ordering::Relaxed);
        if limit > 0 {
            let wait = {
                let mut c = self.clock.lock().unwrap();
                c.1 += bytes;
                let due = Duration::from_secs_f64(c.1 as f64 / limit as f64);
                due.saturating_sub(c.0.elapsed())
            };
            if !wait.is_zero() {
                std::thread::sleep(wait.min(Duration::from_millis(500)));
            }
        }
        let mut last = self.last_report.lock().unwrap();
        if last.elapsed() >= Duration::from_millis(50) {
            *last = Instant::now();
            drop(last);
            self.report(name);
        }
    }

    fn report(&self, name: Option<&Path>) {
        let d = self.done.load(Ordering::Relaxed).min(self.total);
        let permille = (d as u128 * 1000 / self.total.max(1) as u128) as u32;
        // the bytes first: the interface reads them when the report below reaches it
        self.tracker.bytes.set(d, self.total);
        (self.tracker.on_progress)(1000, permille, name.and_then(|n| n.file_name()).map(|n| n.to_string_lossy().into_owned()));
    }
}

/// CopyFile2's per-file callback context.
struct FileCtx<'a> {
    run: &'a Run<'a>,
    name: &'a Path,
    sent: Cell<u64>,
}

unsafe extern "system" fn on_chunk(msg: *const COPYFILE2_MESSAGE, ctx: *const core::ffi::c_void) -> COPYFILE2_MESSAGE_ACTION {
    // SAFETY: CopyFile2 calls back on the copying thread while `ctx` (a FileCtx on that
    // thread's stack) is alive.
    let (msg, ctx) = unsafe { (&*msg, &*(ctx as *const FileCtx)) };
    if msg.Type == COPYFILE2_CALLBACK_CHUNK_FINISHED {
        let total = unsafe { msg.Info.ChunkFinished.uliTotalBytesTransferred };
        let delta = total.saturating_sub(ctx.sent.replace(total));
        ctx.run.add(delta, Some(ctx.name));
    }
    ctx.run.wait_if_paused();
    if ctx.run.cancelled() { COPYFILE2_PROGRESS_CANCEL } else { COPYFILE2_PROGRESS_CONTINUE }
}

/// A handle on `src` held while it is copied, that lets it be read and written but not deleted, moved or renamed: issue 608, a
/// source deleted mid-copy (CopyFile2 lets it go) was copied on to the end and only then reported missing. Now deleting it says it is
/// in use, as Explorer does while it copies a file. It has read access, never used: a handle with attributes access alone keeps no
/// sharing, so it would hold nothing. `None` when it can't be had, and the copy goes on without it.
fn hold_source(src: &Path) -> Option<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ_WRITE: u32 = 1 | 2;
    std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ_WRITE).open(src).ok()
}

/// Sources at least this big are held while they are copied ([`hold_source`]).
const HOLD_MIN: u64 = 1 << 20;

/// Restartable copies use smaller chunks and are much slower with an SMB source or destination (issue 938).
/// A network copy cut off by a crash starts that file over; the journal still skips completed files.
fn copies_restartably(journal: bool, size: u64, src: &Path, dst: &Path) -> bool {
    journal && size >= RESTARTABLE_MIN && !crate::drives::is_network_path(src) && !crate::drives::is_network_path(dst)
}

/// `restart`: carry on a restartable copy into an existing partial `dst`.
fn copy_file(src: &Path, dst: &Path, size: u64, run: &Run, restart: bool) -> windows::core::Result<()> {
    // (let go when this returns: a move deletes the source after it). Only a file big enough to take a while is held: the second
    // handle more than doubled the time of each small file (10,000 files of 4 KB to another NVMe: 2.46 s held, 1.03 s not;
    // robocopy /MT:16 0.97 s), most likely because CopyFile2 then can't take its oplock on the source, and a file copied in well
    // under a millisecond has no time to be deleted halfway (issue 608 was about big files).
    let _held = (size >= HOLD_MIN).then(|| hold_source(src)).flatten();
    let (s, d) = (long_path(src), long_path(dst));
    // Buffered, like Explorer: unbuffered writes of big files measured twice as slow
    // (1 GB: 755 ms against Windows' 348 ms; buffered 285 against 265).
    let mut flags = if restart { 0 } else { COPY_FILE_FAIL_IF_EXISTS.0 };
    if copies_restartably(run.restartable, size, src, dst) {
        flags |= COPY_FILE_RESTARTABLE.0;
    }
    let ctx = FileCtx { run, name: src, sent: Cell::new(0) };
    let params = COPYFILE2_EXTENDED_PARAMETERS {
        dwSize: std::mem::size_of::<COPYFILE2_EXTENDED_PARAMETERS>() as u32,
        dwCopyFlags: windows::Win32::Storage::FileSystem::COPYFILE_FLAGS(flags),
        pfCancel: run.cancel.as_ptr() as *mut windows_core::BOOL,
        pProgressRoutine: Some(on_chunk),
        pvCallbackContext: &ctx as *const FileCtx as *mut core::ffi::c_void,
    };
    let r = unsafe { CopyFile2(PCWSTR(s.as_ptr()), PCWSTR(d.as_ptr()), Some(&params)) };
    // whatever the callback didn't count (an empty file reports no chunk)
    run.add(size.max(1).saturating_sub(ctx.sent.get()), None);
    r
}

/// Moves `from` over `to` (replacing it when asked), clearing a read-only flag in the way.
fn move_into_place(from: &Path, to: &Path, replace: bool) -> windows::core::Result<()> {
    let (f, t) = (long_path(from), long_path(to));
    let flags = if replace { MOVEFILE_REPLACE_EXISTING } else { MOVE_FILE_FLAGS(0) };
    let r = unsafe { MoveFileExW(PCWSTR(f.as_ptr()), PCWSTR(t.as_ptr()), flags) };
    if r.is_err() && replace {
        unsafe {
            let a = GetFileAttributesW(PCWSTR(t.as_ptr()));
            if a != u32::MAX && a & FILE_ATTRIBUTE_READONLY.0 != 0 {
                let _ = SetFileAttributesW(PCWSTR(t.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(a & !FILE_ATTRIBUTE_READONLY.0));
                return MoveFileExW(PCWSTR(f.as_ptr()), PCWSTR(t.as_ptr()), flags);
            }
        }
    }
    r
}

/// A temporary name next to `dst` for a copy that replaces it.
fn part_name(dst: &Path, tag: &str) -> PathBuf {
    let name = dst.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    dst.with_file_name(format!(".{name}.{tag}.rfpart"))
}

/// A copy into `to`; a resumed one carries on, and starts over if Windows can't (the partial
/// file is removed first).
fn copy_or_resume(j: &Job, to: &Path, run: &Run) -> windows::core::Result<()> {
    if j.resume && std::fs::symlink_metadata(to).is_ok() {
        match copy_file(&j.src, to, j.size, run, true) {
            Ok(()) => {
                log::info!("fastcopy: carried on {} where it stopped", j.dst.display());
                return Ok(());
            }
            Err(e) if run.cancelled() => return Err(e),
            Err(e) => {
                log::info!("fastcopy: resume of {} failed ({e}), copying it again", j.dst.display());
                let _ = std::fs::remove_file(to);
            }
        }
    }
    copy_file(&j.src, to, j.size, run, false)
}

/// Whether a copy into a WSL distribution drops the download mark Windows writes beside it (Settings > Files & folders). Set by
/// the app before each transfer.
pub static DROP_WSL_ZONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether `p` is inside a WSL distribution (`\\wsl.localhost\<distro>` or `\\wsl$\<distro>`, also in the `\\?\UNC\` spelling).
pub fn on_wsl(p: &Path) -> bool {
    let s = p.to_string_lossy().to_lowercase();
    let s = s.strip_prefix(r"\\?\unc\").or_else(|| s.strip_prefix(r"\\")).unwrap_or("");
    s.starts_with(r"wsl.localhost\") || s.starts_with(r"wsl$\")
}

/// The files the download mark becomes beside `file` on a WSL drive, in both spellings.
///
/// WHY (a user on Discord, 2026-11-20: "Automatically delete Zone.Identifier files that Windows creates after every new file is
/// copied into a WSL drive"): CopyFile2 brings a downloaded file's `Zone.Identifier` stream along. A WSL distribution's file system
/// has no streams, so its file server stores the stream as a file of its own named "file:Zone.Identifier", which Windows lists with
/// the colon as U+F03A (the private-use stand-in WSL gives characters Windows names can't have). Both spellings are tried: the
/// stream's own (the file server maps it to that file) and the listed one.
fn wsl_zone_files(file: &Path) -> [PathBuf; 2] {
    let mut a = file.as_os_str().to_owned();
    a.push(":Zone.Identifier");
    let mut b = file.as_os_str().to_owned();
    b.push("\u{F03A}Zone.Identifier");
    [PathBuf::from(a), PathBuf::from(b)]
}

/// Removes the download mark's file beside a copy that landed on a WSL drive, when the setting asks for it.
fn drop_wsl_zone(dst: &Path) {
    if !DROP_WSL_ZONE.load(Ordering::Relaxed) || !on_wsl(dst) {
        return;
    }
    for f in wsl_zone_files(dst) {
        if std::fs::remove_file(&f).is_ok() {
            log::info!("fastcopy: dropped the download mark beside {}", dst.display());
            break;
        }
    }
}

fn run_job(j: &Job, run: &Run, journal: Option<(&Jr, usize)>) -> anyhow::Result<()> {
    let r = run_job_inner(j, run, journal);
    if r.is_ok() && j.op == Op::Copy {
        drop_wsl_zone(&j.dst);
    }
    r
}

fn publish_job(j: &Job, incoming: &Path, run: &Run, journal: Option<(&Jr, usize)>) -> anyhow::Result<()> {
    if j.replace && run.tracker.record_replacements.load(Ordering::Relaxed) {
        let history = crate::replace_history::Replacement::commit(&j.src, incoming, &j.dst, |prepared| {
            if let Some((journal, index)) = journal {
                journal.prepare_replacement(index, prepared)?;
            }
            Ok(())
        })?;
        run.tracker.replacements.lock().unwrap().push(history);
    } else {
        move_into_place(incoming, &j.dst, j.replace || j.overwrite_partial)?;
        if j.replace {
            run.tracker.unrecorded_replace.store(true, Ordering::Relaxed);
        }
    }
    Ok(())
}

fn run_job_inner(j: &Job, run: &Run, journal: Option<(&Jr, usize)>) -> anyhow::Result<()> {
    match j.op {
        Op::Rename => {
            let r = publish_job(j, &j.src, run, journal);
            run.add(j.size, Some(&j.src));
            r
        }
        Op::Copy if j.replace || j.overwrite_partial => {
            let tmp = part_name(&j.dst, &run.tag);
            if run.restartable && !j.resume {
                let _ = std::fs::remove_file(&tmp);
            }
            copy_or_resume(j, &tmp, run)?;
            drop_wsl_zone(&tmp);
            publish_job(j, &tmp, run, journal).inspect_err(|_| {
                let _ = std::fs::remove_file(&tmp);
            })
        }
        Op::Copy => Ok(copy_or_resume(j, &j.dst, run)?),
    }
}

/// What a transfer did here: undo pairs, files copied (source, copy), and what is left for
/// the shell.
#[derive(Default)]
pub struct Outcome {
    pub undo: Vec<(PathBuf, PathBuf)>,
    /// Single files that failed here: (source, destination folder).
    pub failed: Vec<(PathBuf, PathBuf)>,
    /// Top-level sources the shell should transfer whole.
    pub whole: Vec<PathBuf>,
    replacement_error: Option<anyhow::Error>,
    recovery_needed: bool,
    copied: Vec<(PathBuf, PathBuf)>,
    src_dirs: Vec<PathBuf>,
    cancelled: bool,
}

/// Plans, asks about conflicts, journals the plan and runs a transfer with our engine (`rename`
/// = a move on one volume). Everything it can't do is in the returned leftovers. The journal is
/// returned open: the caller closes it once `finish` is done (a crash before that leaves it).
fn execute(kind: Transfer, sources: &[PathBuf], dest_dir: &Path, tracker: &Tracker, threads: usize, rename: bool) -> (Outcome, Option<Jr>) {
    if tracker.cancel.load(Ordering::Relaxed) {
        return (Outcome { cancelled: true, ..Default::default() }, None);
    }
    let mut p = plan(sources, dest_dir, rename);
    if !p.conflicts.is_empty() && !tracker.cancel.load(Ordering::Relaxed) {
        let list: Vec<Conflict> = p.conflicts.iter().map(|c| c.0.clone()).collect();
        let answers = match &tracker.ask {
            Some(ask) => ask(&list),
            None => Some(vec![Resolve::KeepBoth; list.len()]),
        };
        match answers {
            Some(a) => p.resolve(&a),
            None => tracker.cancel.store(true, Ordering::Relaxed),
        }
    }
    if tracker.cancel.load(Ordering::Relaxed) {
        return (Outcome { cancelled: true, ..Default::default() }, None);
    }
    p.jobs = order(std::mem::take(&mut p.jobs));
    let jr = journal_start(kind, rename, tracker.verify_mode(), sources, dest_dir, &p);
    let n = p.jobs.len();
    let out = run_jobs(p, tracker, threads, jr.as_ref().map(|j| (j, (0..n).collect::<Vec<_>>())), Vec::new());
    (out, jr)
}

/// Creates the plan's folders and runs its jobs (already ordered) on `threads` threads.
/// `journal`: where finished jobs are recorded, with each job's index in the journal.
/// `already`: (source, copy) pairs done before (a resumed job), checked and finished like the
/// rest.
fn run_jobs(mut p: Plan, tracker: &Tracker, threads: usize, journal: Option<(&Jr, Vec<usize>)>, already: Vec<(PathBuf, PathBuf)>) -> Outcome {
    let mut created_dirs = Vec::new();
    for d in &p.dirs {
        if tracker.cancel.load(Ordering::Relaxed) {
            break;
        }
        match std::fs::create_dir(d) {
            Ok(()) => created_dirs.push(d),
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
                log::warn!("fastcopy: mkdir {}: {e}", d.display());
            }
            Err(_) => {}
        }
    }
    let jobs = std::mem::take(&mut p.jobs);
    static NEXT_TRANSFER: AtomicU64 = AtomicU64::new(0);
    let tag = journal
        .as_ref()
        .and_then(|(jr, _)| jr.path.file_stem())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| {
            let id = NEXT_TRANSFER.fetch_add(1, Ordering::Relaxed);
            format!("{}-transfer-{id}", std::process::id())
        });
    let run = Run {
        tracker,
        tag,
        restartable: journal.is_some(),
        total: jobs.iter().map(|j| j.size.max(1)).sum::<u64>().max(1),
        done: AtomicU64::new(0),
        cancel: AtomicI32::new(0),
        clock: Mutex::new((Instant::now(), 0)),
        last_report: Mutex::new(Instant::now() - Duration::from_secs(1)),
    };
    let next = AtomicUsize::new(0);
    let failed = Mutex::new(Vec::new());
    let replacement_error = Mutex::new(None);
    let recovery_needed = std::sync::atomic::AtomicBool::new(false);
    let done = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..threads.clamp(1, jobs.len().max(1)) {
            s.spawn(|| {
                loop {
                    run.wait_if_paused();
                    if run.cancelled() {
                        return;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(j) = jobs.get(i) else { return };
                    let record = journal.as_ref().map(|(jr, indices)| (*jr, indices[i]));
                    match run_job(j, &run, record) {
                        Ok(()) => {
                            done.lock().unwrap().push(i);
                            if let Some((jr, ix)) = &journal {
                                jr.done(ix[i]);
                            }
                        }
                        Err(e) => {
                            if e.downcast_ref::<crate::replace_history::PendingRestore>().is_some() {
                                recovery_needed.store(true, Ordering::Relaxed);
                            }
                            if !run.cancelled() {
                                if j.replace && tracker.record_replacements.load(Ordering::Relaxed) {
                                    // A shell retry would discard the backup required by the history.
                                    replacement_error.lock().unwrap().get_or_insert(e);
                                } else {
                                    log::info!("fastcopy: {} → shell ({e})", j.src.display());
                                    failed.lock().unwrap().push(i);
                                }
                            }
                        }
                    }
                }
            });
        }
    });
    run.report(None);
    if let Some((jr, _)) = &journal {
        jr.sync();
    }
    let cancelled = run.cancelled();
    if cancelled {
        // Only directories made by this run, deepest first. Completed copies and pre-existing directories stay.
        for dir in created_dirs.into_iter().rev() {
            let _ = std::fs::remove_dir(dir);
        }
    }
    // folder attributes (hidden, read-only, …) once their contents are in
    for (src, dst) in &p.new_dirs {
        if let Ok(m) = std::fs::metadata(src) {
            use std::os::windows::fs::MetadataExt;
            let w = long_path(dst);
            unsafe {
                let _ = SetFileAttributesW(PCWSTR(w.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(m.file_attributes()));
            }
        }
    }
    let failed: Vec<(PathBuf, PathBuf)> = failed
        .into_inner()
        .unwrap()
        .into_iter()
        .filter_map(|i| jobs[i].dst.parent().map(|d| (jobs[i].src.clone(), d.to_path_buf())))
        .collect();
    let done_indices = done.into_inner().unwrap();
    let done_pairs: HashSet<(&Path, &Path)> = done_indices.iter().map(|&i| (jobs[i].src.as_path(), jobs[i].dst.as_path())).collect();
    let job_pairs: HashSet<(&Path, &Path)> = jobs.iter().map(|j| (j.src.as_path(), j.dst.as_path())).collect();
    let undo: Vec<(PathBuf, PathBuf)> = p
        .undo
        .into_iter()
        .filter(|(s, d)| {
            if job_pairs.contains(&(s.as_path(), d.as_path())) {
                done_pairs.contains(&(s.as_path(), d.as_path()))
            } else {
                !cancelled || done_indices.iter().any(|&i| jobs[i].dst.starts_with(d))
            }
        })
        .collect();
    let mut copied = already;
    copied.extend(done_indices.into_iter().filter(|&i| jobs[i].op == Op::Copy).map(|i| (jobs[i].src.clone(), jobs[i].dst.clone())));
    Outcome {
        undo, failed, whole: p.whole, replacement_error: replacement_error.into_inner().unwrap(),
        recovery_needed: recovery_needed.load(Ordering::Relaxed), copied, src_dirs: p.src_dirs, cancelled,
    }
}

/// Tells the shell once about each folder a transfer changed: the sources' folders, then the destination. Once per folder, not per
/// item: every call costs the shell a look at the folder, about 9 ms in one of 50,000 files, which made the notes of a 2,000-file move
/// take 18 s.
fn notify_folders<'a>(parents: impl Iterator<Item = &'a Path>, dest_dir: &Path) {
    let mut seen: HashSet<&Path> = HashSet::new();
    for p in parents {
        if p != dest_dir && seen.insert(p) {
            crate::shell::notify_updated(p);
        }
    }
    crate::shell::notify_updated(dest_dir);
}

/// Copies `sources` into `dest_dir` in parallel (conflicts as `tracker.ask` says; without it
/// both are kept). Returns the undo pairs and the leftovers for the shell.
pub fn copy(sources: &[PathBuf], dest_dir: &Path, tracker: &Tracker, threads: usize) -> Outcome {
    let (out, jr) = execute(Transfer::Copy, sources, dest_dir, tracker, threads, false);
    if let Some(j) = jr {
        j.close();
    }
    out
}

static REPLAY_STAGES: AtomicU64 = AtomicU64::new(0);

/// Replays one history entry to its recorded path without merging, overwriting or numbering it.
pub fn replay_transfer(kind: Transfer, source: &Path, destination: &Path, tracker: &Tracker) -> anyhow::Result<bool> {
    while tracker.paused.load(Ordering::Relaxed) && !tracker.cancel.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(50));
    }
    if tracker.cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let parent = destination.parent().ok_or_else(|| anyhow::anyhow!("{}", destination.display()))?;
    match std::fs::symlink_metadata(destination) {
        Ok(_) => return Err(anyhow::anyhow!("{}: {}", destination.display(), std::io::Error::from(std::io::ErrorKind::AlreadyExists))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let meta = std::fs::symlink_metadata(source)?;
    anyhow::ensure!(!meta.is_dir() || !inside(destination, source), "{} → {}", source.display(), destination.display());
    std::fs::create_dir_all(parent)?;
    if kind == Transfer::Move && same_volume(source, destination) {
        // Mount points can cross volumes even within one drive letter.
        match crate::fileops::rename_no_replace(source, destination) {
            Ok(()) => {
                notify_folders(source.parent().into_iter(), parent);
                return Ok(true);
            }
            Err(error) if error.raw_os_error() == Some(windows::Win32::Foundation::ERROR_NOT_SAME_DEVICE.0 as i32) => {}
            Err(error) => return Err(anyhow::anyhow!("{}: {error}", destination.display())),
        }
    }
    anyhow::ensure!(!is_reparse(&meta), "{}: reparse point", source.display());
    let stage = loop {
        let id = REPLAY_STAGES.fetch_add(1, Ordering::Relaxed);
        let stage = parent.join(format!(".path-replay-{}-{id}", std::process::id()));
        match std::fs::create_dir(&stage) {
            Ok(()) => break stage,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    };
    let result = replay_from_stage(kind, source, destination, &stage, &meta, tracker);
    if let Err(error) = std::fs::remove_dir_all(&stage) {
        log::warn!("transfer history: {}: {error}", stage.display());
    }
    result
}

fn replay_from_stage(
    kind: Transfer,
    source: &Path,
    destination: &Path,
    stage: &Path,
    meta: &std::fs::Metadata,
    tracker: &Tracker,
) -> anyhow::Result<bool> {
    let partial = stage.join("data");
    let mut plan = Plan::default();
    plan.visit(source, &partial, meta, false).map_err(|_| anyhow::anyhow!("{}: could not read the file tree", source.display()))?;
    let dirs = plan.new_dirs.clone();
    let files = plan.jobs.len();
    let count = threads_for(&[source.to_path_buf()], &partial);
    let outcome = run_jobs(plan, tracker, count, None, Vec::new());
    if outcome.cancelled || tracker.cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }
    anyhow::ensure!(outcome.copied.len() == files, "{}: could not copy every file", source.display());
    anyhow::ensure!(dirs.iter().all(|(_, copy)| copy.is_dir()), "{}: could not create every folder", destination.display());
    let verify = match (kind, tracker.verify_mode()) {
        (Transfer::Move, Verify::Off) => Verify::Quick,
        (_, mode) => mode,
    };
    anyhow::ensure!(check(&outcome.copied, verify, tracker).is_empty(), "{}: {}", source.display(), NOT_VERIFIED);
    if tracker.cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }
    crate::fileops::rename_no_replace(&partial, destination).map_err(|e| anyhow::anyhow!("{}: {e}", destination.display()))?;
    if kind == Transfer::Move {
        let files: Vec<_> = outcome.copied.into_iter().map(|(from, _)| from).collect();
        let source_dirs: Vec<_> = dirs.into_iter().map(|(from, _)| from).collect();
        let removed = crate::fastdelete::remove_verified(&files, &source_dirs);
        notify_folders(source.parent().into_iter(), destination.parent().expect("validated destination parent"));
        anyhow::ensure!(removed, "{}: {}", source.display(), crate::engine_guard::PartlyDone { op: crate::engine_guard::Op::Move, left: None });
    } else if let Some(parent) = destination.parent() {
        crate::shell::notify_updated(parent);
    }
    Ok(true)
}

/// Copy or move with our engine where it can, the shell engine for the rest. Returns like
/// `fileops::transfer_tracked`; undo pairs land in `tracker.results`. A verification failure
/// is an `Err` (the copies stay).
pub fn transfer(kind: Transfer, sources: &[PathBuf], dest_dir: &Path, tracker: Arc<Tracker>) -> anyhow::Result<bool> {
    if tracker.cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }
    // A destination that is gone is made again: Undo of a move that merged folders moves files back into the source folder the
    // merge removed once it was empty (issue 1632: "Undo fails after a folder-merge Move"). Nothing else asks for a folder that
    // does not exist; one the user cannot write to still fails below, as before.
    if !dest_dir.exists() && local_fs(dest_dir) {
        let _ = std::fs::create_dir_all(dest_dir);
    }
    // pasting where the items already are ("x - Copy"), and anything not on a plain file
    // system path: the shell's way
    let same_dir = sources.iter().all(|s| s.parent() == Some(dest_dir));
    if same_dir || !local_fs(dest_dir) || !sources.iter().all(|s| local_fs(s)) {
        return crate::fileops::transfer_tracked(kind, sources, dest_dir, tracker);
    }
    let (here, there): (Vec<PathBuf>, Vec<PathBuf>) = sources.iter().cloned().partition(|s| kind == Transfer::Move && same_volume(s, dest_dir));
    let mut ok = true;
    if !here.is_empty() {
        // one thread: renames into one folder from several threads at once wait on each other in NTFS (2,000 files from a folder
        // of 50,000 into its subfolder: 42.7 s on 4 threads, 0.59 s on 1, where a plain loop of renames takes 0.61 s)
        ok &= execute_tracked(Transfer::Move, &here, dest_dir, &tracker, 1, true)?;
    }
    if !there.is_empty() && !tracker.cancel.load(Ordering::Relaxed) {
        let threads = threads_for(&there, dest_dir);
        ok &= execute_tracked(kind, &there, dest_dir, &tracker, threads, false)?;
    }
    notify_folders(sources.iter().filter_map(|s| s.parent()), dest_dir);
    Ok(ok && !tracker.cancel.load(Ordering::Relaxed))
}

fn execute_tracked(kind: Transfer, sources: &[PathBuf], dest: &Path, tracker: &Arc<Tracker>, threads: usize, rename: bool) -> anyhow::Result<bool> {
    let first = tracker.replacements.lock().unwrap().len();
    let (out, journal) = execute(kind, sources, dest, tracker, threads, rename);
    let recovery_needed = out.recovery_needed;
    let result = finish(kind, sources, dest, tracker, out);
    if let Some(journal) = journal {
        if recovery_needed {
            hold_replacements(tracker, first);
        } else {
            journal.close();
        }
    }
    result
}

fn hold_replacements(tracker: &Tracker, first: usize) {
    tracker.unrecorded_replace.store(true, Ordering::Relaxed);
    for history in tracker.replacements.lock().unwrap().drain(first..) {
        history.leave_for_recovery();
    }
}

/// After our engine: the shell for the leftovers, verification, and for moves the removal of
/// what was moved.
fn finish(kind: Transfer, sources: &[PathBuf], dest_dir: &Path, tracker: &Arc<Tracker>, out: Outcome) -> anyhow::Result<bool> {
    tracker.results.lock().unwrap().extend(out.undo.iter().cloned());
    if out.cancelled || tracker.cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }
    // our byte counting is over: what follows (the shell's leftovers, the check, the removal of
    // a move's sources) reports other units on this tracker, and a byte count left standing at
    // its last value would read as a speed of 0 with no time left while the percentage moves
    tracker.bytes.set(0, 0);
    let mut ok = true;
    // Leftovers go to the shell's engine. With no shell it refuses them, and our engine has ALREADY copied the rest: the refusal is
    // counted and the verification and (for a move) the removal of the verified sources still happen, then the user is told how many
    // items are left (`PartlyDone`), instead of being told nothing changed while the copies sit at the destination.
    let mut left = 0usize;
    if !out.whole.is_empty() {
        ok &= absorb_no_shell(crate::fileops::transfer_tracked(kind, &out.whole, dest_dir, tracker.clone()), out.whole.len(), &mut left)?;
    }
    // failed single files: one shell call per destination folder
    let mut by_dir: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    for (f, d) in &out.failed {
        match by_dir.iter_mut().find(|(x, _)| x == d) {
            Some((_, v)) => v.push(f.clone()),
            None => by_dir.push((d.clone(), vec![f.clone()])),
        }
    }
    for (d, fs) in by_dir {
        let t = leftover_tracker(tracker);
        let result = crate::fileops::transfer_tracked(kind, &fs, &d, t.clone());
        if t.unrecorded_replace.load(Ordering::Relaxed) {
            tracker.unrecorded_replace.store(true, Ordering::Relaxed);
        }
        ok &= absorb_no_shell(result, fs.len(), &mut left)?;
    }
    // checks: asked for, or a move about to delete its sources
    let mode = match (tracker.verify_mode(), kind) {
        (Verify::Off, Transfer::Move) => Verify::Quick,
        (m, _) => m,
    };
    let bad = check(&out.copied, mode, tracker);
    if tracker.cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }
    if kind == Transfer::Move {
        // only sources whose copy checked out go; skipped and failed ones stay
        let bad_set: HashSet<&PathBuf> = bad.iter().collect();
        let files: Vec<PathBuf> = out.copied.iter().filter(|(s, _)| !bad_set.contains(s)).map(|(s, _)| s.clone()).collect();
        // folders emptied by the move: merged ones, and whole ones copied across volumes
        let mut dirs: Vec<PathBuf> = out.src_dirs.clone();
        for (s, _) in &out.undo {
            if s.is_dir() && sources.iter().any(|t| s.starts_with(t)) {
                walk_dirs(s, &mut dirs);
            }
        }
        dirs.sort_by_key(|d| d.components().count());
        dirs.dedup();
        if !crate::fastdelete::remove_verified(&files, &dirs) {
            log::info!("fastcopy: some sources stay (skipped, failed or changed meanwhile)");
        }
    }
    if !bad.is_empty() {
        let names: Vec<String> = bad.iter().take(5).filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
        anyhow::bail!("{}: {} ({})", NOT_VERIFIED, bad.len(), names.join(", "));
    }
    if let Some(error) = out.replacement_error {
        return Err(error);
    }
    if left > 0 {
        let op = if kind == Transfer::Copy { crate::engine_guard::Op::Copy } else { crate::engine_guard::Op::Move };
        return Err(crate::engine_guard::PartlyDone { op, left: Some(left) }.into());
    }
    Ok(ok)
}

/// The tracker for the single files our engine could not write, handed to the shell's engine. Its results stay its own (the shell
/// reports them; those files' undo is covered by their folder), but its progress goes to the operation's card and the card's Pause and
/// Stop hold it. WHY (issue 1498): a file pasted into the root of C: is refused to our engine (administrators only) and copied by the
/// shell's engine after Windows' prompt; with a tracker of its own the card stood at 0 % until the end and Pause did nothing.
fn leftover_tracker(main: &Arc<Tracker>) -> Arc<Tracker> {
    let to = main.clone();
    let mut t = Tracker::new(Box::new(move |total, done, name| (to.on_progress)(total, done, name)), main.cancel.clone());
    t.paused = main.paused.clone();
    Arc::new(t)
}

/// The answer of a leftover hand-over to the shell's engine, with "no shell is running" turned into a count of items left (`false`: not
/// everything is done) and every other error passed on as it was.
fn absorb_no_shell(r: anyhow::Result<bool>, items: usize, left: &mut usize) -> anyhow::Result<bool> {
    match r {
        Err(e) if e.downcast_ref::<crate::engine_guard::NoShellEngine>().is_some() => {
            *left += items;
            Ok(false)
        }
        other => other,
    }
}

// ---------------------------------------------------------------- crash-safe job journal
//
// One file per running plan in the journal folder, records (see `journal`):
//   B kind(c|m) rename(0|1) verify(0|1|2) dest sources…   the job
//   D dir · N src dst · S src_dir · W whole                 the plan's folders and shell items
//   J op(c|r) replace(0|1) size src dst                    one per job, in run order
//   P                                                       the plan is complete (synced)
//   F index                                                 job `index` finished (batched)
// A journal without P never started copying. Closing a journal deletes it, so what's left in the
// folder is exactly the jobs that were cut off.

static JOURNAL_DIR: OnceLock<PathBuf> = OnceLock::new();
/// Finished-file records are flushed to disk at most this often (a lost one only means that
/// file is checked again on resume).
const JOURNAL_SYNC: Duration = Duration::from_millis(250);

/// Where journals live; set once at startup. Without it nothing is journaled.
pub fn set_journal_dir(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let _ = JOURNAL_DIR.set(dir);
}

pub(crate) fn journal_dir() -> Option<&'static Path> {
    JOURNAL_DIR.get().map(PathBuf::as_path)
}

struct Jr {
    w: Mutex<(crate::journal::Writer, Instant)>,
    path: PathBuf,
}

impl Jr {
    fn prepare_replacement(&self, index: usize, prepared: &crate::replace_history::Prepared) -> anyhow::Result<()> {
        let record = serde_json::to_string(prepared)?;
        let mut writer = self.w.lock().unwrap();
        writer.0.record(&["R", &index.to_string(), &record])?;
        writer.0.sync()?;
        writer.1 = Instant::now();
        Ok(())
    }

    fn done(&self, index: usize) {
        let mut g = self.w.lock().unwrap();
        let _ = g.0.record(&["F", &index.to_string()]);
        if g.1.elapsed() >= JOURNAL_SYNC {
            let _ = g.0.sync();
            g.1 = Instant::now();
        }
    }
    fn sync(&self) {
        let _ = self.w.lock().unwrap().0.sync();
    }
    /// The job ended (done, failed or cancelled by the user): nothing to resume.
    fn close(self) {
        let Jr { w, path } = self;
        drop(w);
        let _ = std::fs::remove_file(&path);
    }
}

fn ps(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn journal_start(kind: Transfer, rename: bool, verify: Verify, sources: &[PathBuf], dest: &Path, p: &Plan) -> Option<Jr> {
    let dir = JOURNAL_DIR.get()?;
    static N: AtomicUsize = AtomicUsize::new(0);
    let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let path = dir.join(format!("{}-{stamp}-{}.jrn", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let mut w = crate::journal::Writer::create(&path).map_err(|e| log::warn!("journal: {}: {e}", path.display())).ok()?;
    let b = |x: bool| if x { "1" } else { "0" };
    let written = (|| -> std::io::Result<()> {
        let mut head = vec!["B".to_string(), (if kind == Transfer::Move { "m" } else { "c" }).into(), b(rename).into(), (verify as u8).to_string(), ps(dest)];
        head.extend(sources.iter().map(|x| ps(x)));
        w.record(&head.iter().map(String::as_str).collect::<Vec<_>>())?;
        for d in &p.dirs {
            w.record(&["D", &ps(d)])?;
        }
        for (a, c) in &p.new_dirs {
            w.record(&["N", &ps(a), &ps(c)])?;
        }
        for d in &p.src_dirs {
            w.record(&["S", &ps(d)])?;
        }
        for x in &p.whole {
            w.record(&["W", &ps(x)])?;
        }
        for j in &p.jobs {
            w.record(&["J", if j.op == Op::Copy { "c" } else { "r" }, b(j.replace), &j.size.to_string(), &ps(&j.src), &ps(&j.dst)])?;
        }
        w.record(&["P"])?;
        w.sync()
    })();
    if let Err(e) = written {
        log::warn!("journal: {}: {e}", path.display());
        drop(w);
        let _ = std::fs::remove_file(&path);
        return None;
    }
    Some(Jr { w: Mutex::new((w, Instant::now())), path })
}

/// A job that was cut off (the app closed or crashed while it ran).
#[derive(Clone, Debug)]
pub struct Interrupted {
    pub journal: PathBuf,
    pub kind: Transfer,
    pub verify: Verify,
    pub sources: Vec<PathBuf>,
    pub dest: PathBuf,
    /// Jobs in the plan, and how many were recorded as finished.
    pub files: usize,
    pub done: usize,
}

struct Loaded {
    info: Interrupted,
    rename: bool,
    records: Vec<Vec<String>>,
}

fn load(path: &Path) -> Option<Loaded> {
    let records = crate::journal::read(path).ok()?;
    let head = records.first().filter(|r| r.len() >= 5 && r[0] == "B")?;
    if !records.iter().any(|r| r[0] == "P") {
        return None;
    }
    let kind = if head[1] == "m" { Transfer::Move } else { Transfer::Copy };
    let verify = match head[3].as_str() {
        "1" => Verify::Quick,
        "2" => Verify::Full,
        _ => Verify::Off,
    };
    let files = records.iter().filter(|r| r[0] == "J").count();
    let done = records.iter().filter(|r| r[0] == "F").filter_map(|r| r.get(1)?.parse::<usize>().ok()).collect::<HashSet<_>>().len();
    Some(Loaded {
        rename: head[2] == "1",
        info: Interrupted { journal: path.to_path_buf(), kind, verify, sources: head[5..].iter().map(PathBuf::from).collect(), dest: PathBuf::from(&head[4]), files, done },
        records,
    })
}

/// Jobs left unfinished by an earlier run. Journals that never got past planning (nothing was
/// copied) are removed; journals still open (a running job, maybe in another window's process)
/// are left alone.
pub fn interrupted() -> Vec<Interrupted> {
    let Some(dir) = JOURNAL_DIR.get() else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("jrn") || crate::journal::in_use(&path) {
            continue;
        }
        match load(&path) {
            Some(l) => out.push(l.info),
            None => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    out.sort_by(|a, b| a.journal.cmp(&b.journal));
    out
}

fn planned_jobs(records: &[Vec<String>]) -> Vec<Job> {
    records.iter().filter_map(|r| match r.as_slice() {
        [tag, op, replace, size, src, dst] if tag == "J" => Some(Job {
            op: if op == "r" { Op::Rename } else { Op::Copy },
            replace: replace == "1",
            size: size.parse().unwrap_or(0),
            src: src.into(),
            dst: dst.into(),
            resume: false,
            overwrite_partial: false,
        }),
        _ => None,
    }).collect()
}

fn reconcile_replacements(
    records: &[Vec<String>],
    jobs: &[Job],
) -> anyhow::Result<BTreeMap<usize, Option<crate::replace_history::Replacement>>> {
    let mut prepared = BTreeMap::new();
    for record in records.iter().filter(|record| record[0] == "R") {
        let [_, index, state] = record.as_slice() else {
            return Err(std::io::Error::from(std::io::ErrorKind::InvalidData).into());
        };
        prepared.insert(index.parse::<usize>()?, state.as_str());
    }
    let mut recovered = BTreeMap::new();
    for (index, state) in prepared {
        let job = jobs.get(index).filter(|job| job.replace).ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidData))?;
        let history = crate::replace_history::Replacement::recover(&job.src, &job.dst, serde_json::from_str(state)?)?;
        recovered.insert(index, history);
    }
    Ok(recovered)
}

/// Discard the unfinished work. Restore files that were displaced but never replaced,
/// and hand completed replacements to the undo history.
pub fn discard(journal: &Path) -> anyhow::Result<Vec<(Transfer, crate::replace_history::Replacement)>> {
    let writer = crate::journal::Writer::append(journal)?;
    let mut completed = Vec::new();
    if let Some(l) = load(journal) {
        let jobs = planned_jobs(&l.records);
        for (index, history) in reconcile_replacements(&l.records, &jobs)? {
            let Some(history) = history else { continue };
            let job = &jobs[index];
            let kind = if l.info.kind == Transfer::Move && (job.op == Op::Rename || !job.src.try_exists()?) {
                Transfer::Move
            } else {
                Transfer::Copy
            };
            completed.push((kind, history));
        }
    }
    drop(writer);
    std::fs::remove_file(journal)?;
    for (_, history) in &completed {
        history.release_from_journal();
    }
    Ok(completed)
}

/// Carries an interrupted job on with its original plan: no conflict is asked again. A file is
/// skipped when it finished or when its recorded identities confirm it was published.
/// Moves delete copied sources only after the check.
pub fn resume(journal: &Path, tracker: Arc<Tracker>) -> anyhow::Result<bool> {
    let first = tracker.replacements.lock().unwrap().len();
    let Some(l) = load(journal) else {
        if !crate::journal::in_use(journal) {
            let _ = std::fs::remove_file(journal);
        }
        return Ok(true);
    };
    let tag = journal.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut p = Plan::default();
    let mut finished: HashSet<usize> = HashSet::new();
    let jobs = planned_jobs(&l.records);
    for r in &l.records {
        match (r[0].as_str(), r.len()) {
            ("D", 2) => p.dirs.push(PathBuf::from(&r[1])),
            ("N", 3) => p.new_dirs.push((PathBuf::from(&r[1]), PathBuf::from(&r[2]))),
            ("S", 2) => p.src_dirs.push(PathBuf::from(&r[1])),
            ("W", 2) => p.whole.push(PathBuf::from(&r[1])),
            ("F", 2) => {
                if let Ok(i) = r[1].parse() {
                    finished.insert(i);
                }
            }
            _ => {}
        }
    }
    // Drop a torn tail and acquire the writer before touching any of the paths.
    let w = crate::journal::rewrite(journal, &l.records)?;
    let jr = Jr { w: Mutex::new((w, Instant::now())), path: journal.to_path_buf() };
    let recovered = reconcile_replacements(&l.records, &jobs)?;
    if !recovered.is_empty() {
        tracker.record_replacements.store(true, Ordering::Relaxed);
    }
    let mut already = Vec::new();
    let mut recovered_pairs = Vec::new();
    let mut index = Vec::new();
    for (i, mut j) in jobs.into_iter().enumerate() {
        let src_there = std::fs::symlink_metadata(&j.src).is_ok();
        let dst_there = std::fs::symlink_metadata(&j.dst).is_ok();
        let recovery = recovered.get(&i);
        if recovery.is_some_and(Option::is_some) {
            if j.op == Op::Copy && src_there {
                already.push((j.src.clone(), j.dst.clone()));
            }
            recovered_pairs.push((j.src, j.dst));
            continue;
        }
        match j.op {
            Op::Rename => {
                if !src_there {
                    continue; // renamed before the cut
                }
            }
            Op::Copy => {
                let tmp = part_name(&j.dst, &tag);
                if !src_there {
                    let _ = std::fs::remove_file(&tmp);
                    continue; // a move that already deleted it: its copy checked out then
                }
                if dst_there && finished.contains(&i) && recovery.is_none() {
                    let _ = std::fs::remove_file(&tmp);
                    already.push((j.src.clone(), j.dst.clone()));
                    continue;
                }
                if copies_restartably(true, j.size, &j.src, &j.dst) && (if j.replace { std::fs::symlink_metadata(&tmp).is_ok() } else { dst_there }) {
                    // a restartable copy cut off mid-way: it carries on where it stopped
                    j.resume = true;
                } else {
                    let _ = std::fs::remove_file(&tmp);
                    // Replace a partial copy or the file the plan already meant to replace.
                    j.overwrite_partial = dst_there && !j.replace;
                }
            }
        }
        if j.replace && tracker.record_replacements.load(Ordering::Relaxed) {
            p.undo.push((j.src.clone(), j.dst.clone()));
        }
        index.push(i);
        p.jobs.push(j);
    }
    if !l.rename && l.info.kind == Transfer::Move {
        for s in &l.info.sources {
            if s.is_dir() && !p.whole.contains(s) {
                walk_dirs(s, &mut p.src_dirs);
            }
        }
    }
    tracker.set_verify(l.info.verify);
    let threads = if l.rename { 4 } else { threads_for(&l.info.sources, &l.info.dest) };
    let mut out = run_jobs(p, &tracker, threads, Some((&jr, index)), already);
    out.undo.extend(recovered_pairs);
    let recovery_needed = out.recovery_needed;
    let kind = if l.rename { Transfer::Move } else { l.info.kind };
    let r = finish(kind, &l.info.sources, &l.info.dest, &tracker, out);
    if !recovery_needed {
        jr.close();
        for history in recovered.into_values().flatten() {
            history.release_from_journal();
            tracker.replacements.lock().unwrap().push(history);
        }
    } else {
        hold_replacements(&tracker, first);
    }
    notify_folders(l.info.sources.iter().filter_map(|s| s.parent()), &l.info.dest);
    r
}

/// Error text for copies that didn't verify (translated by the app).
pub const NOT_VERIFIED: &str = "Doğrulanamayan dosyalar";
/// Shown while copies are read back.
pub const VERIFYING: &str = "Doğrulanıyor…";

/// Every folder under `dir` (and `dir`).
fn walk_dirs(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if let Ok(rd) = std::fs::read_dir(&d) {
            for e in rd.flatten() {
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    stack.push(e.path());
                }
            }
        }
        out.push(d);
    }
}

/// Sources whose copy doesn't match.
fn check(pairs: &[(PathBuf, PathBuf)], mode: Verify, tracker: &Tracker) -> Vec<PathBuf> {
    if mode == Verify::Off || pairs.is_empty() {
        return Vec::new();
    }
    if mode == Verify::Full {
        (tracker.on_progress)(1000, 0, Some(VERIFYING.to_string()));
    }
    let next = AtomicUsize::new(0);
    let bad = Mutex::new(Vec::new());
    // (reading both copies back: as many at once as the copy itself took, a spinning disk one)
    let threads = pairs.first().map_or(2, |(a, b)| threads_for(std::slice::from_ref(a), b)).min(8);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    if tracker.cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((a, b)) = pairs.get(i) else { return };
                    let same = match mode {
                        Verify::Quick => same_meta(a, b),
                        _ => same_meta(a, b) && same_bytes(a, b).unwrap_or(false),
                    };
                    if !same {
                        log::warn!("fastcopy: {} does not match {}", b.display(), a.display());
                        bad.lock().unwrap().push(a.clone());
                    }
                    if mode == Verify::Full && i % 16 == 0 {
                        (tracker.on_progress)(1000, (i * 1000 / pairs.len()) as u32, None);
                    }
                }
            });
        }
    });
    bad.into_inner().unwrap()
}

/// Same size and modification time (CopyFile2 keeps it; 2 s of slack for FAT/exFAT sticks).
pub(crate) fn same_meta(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) else { return false };
    if ma.len() != mb.len() {
        return false;
    }
    match (ma.modified(), mb.modified()) {
        (Ok(x), Ok(y)) => x.duration_since(y).or_else(|_| y.duration_since(x)).is_ok_and(|d| d <= Duration::from_secs(2)),
        _ => false,
    }
}

fn same_readers(fa: &mut impl std::io::Read, fb: &mut impl std::io::Read, ba: &mut [u8], bb: &mut [u8]) -> std::io::Result<bool> {
    loop {
        let n = fb.read(bb)?;
        if n == 0 {
            return Ok(fa.read(&mut ba[..1])? == 0);
        }
        let mut m = 0;
        while m < n {
            let k = fa.read(&mut ba[m..n])?;
            if k == 0 {
                return Ok(false);
            }
            m += k;
        }
        if ba[..n] != bb[..n] {
            return Ok(false);
        }
    }
}

/// Same bytes; the copy is read past the cache (what the disk holds, not what was just
/// written to memory).
fn same_bytes(a: &Path, b: &Path) -> std::io::Result<bool> {
    use std::os::windows::fs::OpenOptionsExt;
    const CHUNK: usize = 1 << 20;
    const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
    const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
    struct Aligned(*mut u8, std::alloc::Layout);
    impl Drop for Aligned {
        fn drop(&mut self) {
            unsafe { std::alloc::dealloc(self.0, self.1) }
        }
    }
    let mut fa = std::fs::OpenOptions::new().read(true).custom_flags(FILE_FLAG_SEQUENTIAL_SCAN).open(a)?;
    let mut fb = std::fs::OpenOptions::new().read(true).custom_flags(FILE_FLAG_NO_BUFFERING).open(b)?;
    // unbuffered reads need a sector-aligned buffer
    let layout = std::alloc::Layout::from_size_align(CHUNK, 4096).expect("layout");
    let buf = Aligned(unsafe { std::alloc::alloc(layout) }, layout);
    if buf.0.is_null() {
        return Ok(false);
    }
    let bb = unsafe { std::slice::from_raw_parts_mut(buf.0, CHUNK) };
    let mut ba = vec![0u8; CHUNK];
    same_readers(&mut fa, &mut fb, &mut ba, bb)
}

/// `inner` is `outer` or inside it, comparing like Windows does (case-insensitive, either
/// separator).
fn inside(inner: &Path, outer: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let (i, o) = (norm(inner), norm(outer));
    i == o || i.strip_prefix(&o).is_some_and(|rest| rest.starts_with('\\'))
}

/// Same drive letter or same `\\server\share`: a move there is a rename.
pub(crate) fn same_volume(a: &Path, b: &Path) -> bool {
    use std::path::Component;
    let root = |p: &Path| match p.components().next() {
        Some(Component::Prefix(x)) => Some(x.as_os_str().to_string_lossy().to_lowercase()),
        _ => None,
    };
    root(a).is_some() && root(a) == root(b)
}

/// The kinds chosen by hand for drives (Settings › Advanced), by volume key ("E:"): they win over what Windows reports.
static DISK_OVERRIDES: std::sync::RwLock<Vec<(String, crate::drives::DiskKind)>> = std::sync::RwLock::new(Vec::new());

/// Sets the hand-chosen disk kinds (the app, before each transfer).
pub fn set_disk_overrides(list: Vec<(String, crate::drives::DiskKind)>) {
    *DISK_OVERRIDES.write().unwrap_or_else(|e| e.into_inner()) = list;
}

/// The kind of disk the engine sizes its work for at `p`: the one chosen by hand, or what Windows reports.
pub fn kind_for(p: &Path) -> crate::drives::DiskKind {
    let key = volume_key(p);
    let chosen = DISK_OVERRIDES.read().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| k.eq_ignore_ascii_case(&key)).map(|(_, kind)| *kind);
    chosen.unwrap_or_else(|| crate::drives::disk_kind(p))
}

/// How many files at once on a kind of disk, with `cores` processor threads. A spinning disk takes one (two make its head jump
/// between them); removable media, network shares and unknown disks two; a SATA SSD up to 8; an NVMe SSD up to 16. A DRAM-less NVMe
/// drive takes as many as one with DRAM: measured with 10,000 small files on one (WD Blue SN5000), 16 at once was fastest (4.1 s,
/// 8 at once 5.7 s, 4 at once 9.5 s).
pub fn threads_for_kind(kind: crate::drives::DiskKind, cores: usize) -> usize {
    use crate::drives::DiskKind::*;
    match kind {
        Hdd => 1,
        UsbStick | Network | Unknown => 2,
        SataSsd => cores.clamp(4, 8),
        NvmeSsd | DramlessSsd => cores.clamp(4, 16),
    }
}

/// Parallel copies pay off on SSDs. A spinning disk on either side copies ONE file at a time: two at once already make its head
/// jump between them, and the copy turns from sequential into random reads (issue 679: an HDD and an HDD-backed NAS were much slower
/// than Explorer). So does a USB disk that does not say what it is (most likely a spinning one in an enclosure). Network shares
/// (whose disks we can't ask about) and USB sticks take two.
fn threads_for(sources: &[PathBuf], dest: &Path) -> usize {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let paths = sources.iter().map(PathBuf::as_path).chain(std::iter::once(dest));
    // the fewest any side allows; once per drive or share (5,000 files selected in one folder asked the same disk 5,000 times,
    // each a volume open and a query, before the first byte)
    let mut most = cores.clamp(4, 16);
    let mut seen = std::collections::HashSet::new();
    for p in paths {
        if !seen.insert(volume_key(p)) {
            continue;
        }
        most = most.min(threads_for_kind(kind_for(p), cores));
    }
    most
}

/// The drive (`C:`) or share (`\\server\share`) a path is on, to ask about each once.
fn volume_key(p: &Path) -> String {
    let s = p.to_string_lossy();
    let s = s.strip_prefix(r"\\?\UNC\").map(|r| format!(r"\\{r}")).unwrap_or_else(|| s.strip_prefix(r"\\?\").unwrap_or(&s).to_string());
    if s.len() >= 2 && s.as_bytes()[1] == b':' {
        return s[..2].to_ascii_uppercase();
    }
    if let Some(rest) = s.strip_prefix(r"\\") {
        let mut parts = rest.split('\\');
        return format!(r"\\{}\{}", parts.next().unwrap_or(""), parts.next().unwrap_or("")).to_lowercase();
    }
    s
}

/// Whether `p` is on a local or network file system path we can copy into directly (not a
/// shell namespace, library, phone, …).
fn local_fs(p: &Path) -> bool {
    let s = p.to_string_lossy();
    (s.len() >= 3 && s.as_bytes()[1] == b':') || s.starts_with(r"\\") && !s.starts_with(r"\\?\")
}

#[cfg(test)]
mod leftover_tests {
    use super::*;

    #[test]
    fn the_shells_leftovers_report_on_the_operations_card_and_obey_its_pause() {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let s = seen.clone();
        let main = Arc::new(Tracker::new(Box::new(move |t, d, n| s.lock().unwrap().push((t, d, n))), Arc::new(std::sync::atomic::AtomicBool::new(false))));
        let t = leftover_tracker(&main);
        (t.on_progress)(10, 4, Some("big.iso".into()));
        assert_eq!(*seen.lock().unwrap(), vec![(10, 4, Some("big.iso".to_string()))]);
        main.paused.store(true, Ordering::Relaxed);
        assert!(t.paused.load(Ordering::Relaxed), "the card's Pause holds the shell's part");
        main.cancel.store(true, Ordering::Relaxed);
        assert!(t.cancel.load(Ordering::Relaxed));
        t.results.lock().unwrap().push(("a".into(), "b".into()));
        assert!(main.results.lock().unwrap().is_empty(), "its results stay its own");
    }
}

#[cfg(test)]
mod tests {

    /// Issue 938: Windows uses the faster plain copy when either end is on SMB.
    #[test]
    fn only_big_journaled_copies_between_local_paths_are_restartable() {
        use std::path::Path;
        let big = super::RESTARTABLE_MIN;
        let local = std::env::temp_dir().join("big.bin");
        assert!(super::copies_restartably(true, big, &local, &local));
        assert!(!super::copies_restartably(true, big - 1, &local, &local), "under 2 GB: plain");
        assert!(!super::copies_restartably(false, big, &local, &local), "no journal: plain");
        for network in [Path::new(r"\\server\share\big.bin"), Path::new(r"\\?\UNC\server\share\big.bin")] {
            assert!(!super::copies_restartably(true, big, network, &local));
            assert!(!super::copies_restartably(true, big, &local, network));
        }
    }

    /// Issue 608: while a file is copied it can't be deleted or renamed away, and can still be read and copied.
    #[test]
    fn a_file_being_copied_cannot_be_deleted() {
        let dir = std::env::temp_dir().join(format!("rf-hold-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("a.bin");
        std::fs::write(&src, vec![7u8; 4096]).unwrap();
        let held = hold_source(&src).expect("held");
        assert_eq!(std::fs::remove_file(&src).unwrap_err().raw_os_error(), Some(32), "in use");
        assert!(std::fs::rename(&src, dir.join("b.bin")).is_err());
        assert_eq!(std::fs::read(&src).unwrap().len(), 4096);
        let (s, d) = (long_path(&src), long_path(&dir.join("c.bin")));
        unsafe { CopyFile2(PCWSTR(s.as_ptr()), PCWSTR(d.as_ptr()), None) }.unwrap();
        drop(held);
        std::fs::remove_file(&src).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn each_kind_of_disk_gets_its_number_of_files_at_once() {
        use crate::drives::DiskKind::*;
        assert_eq!(super::threads_for_kind(Hdd, 32), 1);
        assert_eq!(super::threads_for_kind(UsbStick, 32), 2);
        assert_eq!(super::threads_for_kind(Network, 32), 2);
        assert_eq!(super::threads_for_kind(SataSsd, 32), 8);
        assert_eq!(super::threads_for_kind(NvmeSsd, 32), 16);
        assert_eq!(super::threads_for_kind(DramlessSsd, 2), 4);
        // a kind chosen by hand wins over what Windows says
        super::set_disk_overrides(vec![("Q:".into(), Hdd)]);
        assert_eq!(super::kind_for(std::path::Path::new(r"q:\x\y")), Hdd);
        super::set_disk_overrides(Vec::new());
    }

    #[test]
    fn volume_keys_group_by_drive_and_share() {
        use super::volume_key;
        use std::path::Path;
        assert_eq!(volume_key(Path::new(r"c:\a\b.txt")), "C:");
        assert_eq!(volume_key(Path::new(r"\\?\C:\uzun\yol")), "C:");
        assert_eq!(volume_key(Path::new(r"\\NAS\Paylaşım\x")), r"\\nas\paylaşım");
        assert_eq!(volume_key(Path::new(r"\\?\UNC\nas\paylaşım\y")), r"\\nas\paylaşım");
    }

    use super::*;

    #[test]
    fn wsl_paths_and_their_download_mark_files() {
        assert!(on_wsl(Path::new(r"\\wsl.localhost\Ubuntu\home\me\a.jpg")));
        assert!(on_wsl(Path::new(r"\\WSL$\Ubuntu\tmp")));
        assert!(on_wsl(Path::new(r"\\?\UNC\wsl.localhost\Debian\x")));
        assert!(!on_wsl(Path::new(r"C:\wsl.localhost\x")));
        assert!(!on_wsl(Path::new(r"\\nas\wsl.localhost")));
        let [a, b] = wsl_zone_files(Path::new(r"\\wsl.localhost\Ubuntu\a.jpg"));
        assert_eq!(a, Path::new(r"\\wsl.localhost\Ubuntu\a.jpg:Zone.Identifier"));
        assert_eq!(b.to_string_lossy(), "\\\\wsl.localhost\\Ubuntu\\a.jpg\u{F03A}Zone.Identifier");
    }

    /// The same file by two spellings is one file; two files are two.
    #[test]
    fn same_file_through_another_path() {
        let dir = std::env::temp_dir().join(format!("rf-samefile-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
        std::fs::write(&a, "x").unwrap();
        std::fs::write(&b, "x").unwrap();
        assert!(same_file(&a, &dir.join("sub").join("..").join("A.TXT")));
        assert!(same_file(&dir, &dir.join("sub").join("..")));
        assert!(!same_file(&a, &b));
        assert!(!same_file(&a, &dir.join("missing")));
        let _ = std::fs::remove_dir_all(&dir);
    }
    use std::sync::atomic::AtomicBool;

    fn tracker() -> Tracker {
        Tracker::new(Box::new(|_, _, _| {}), Arc::new(AtomicBool::new(false)))
    }

    /// A copy cut off half-way (some files finished and recorded, one partial at its real name,
    /// a replace whose temporary copy was left behind), then resumed: the result is the same as
    /// an uncut copy, nothing is asked again, the user's "replace" answer still holds, and the
    /// journal is gone.
    #[test]
    fn resume_after_a_crash() {
        let b = base("resume");
        let src = b.join("kaynak");
        tree(&src);
        let dst = b.join("hedef");
        std::fs::create_dir_all(dst.join("kaynak")).unwrap();
        // an older file the user chose to replace
        std::fs::write(dst.join("kaynak/kök.txt"), b"eski").unwrap();
        set_journal_dir(std::env::temp_dir().join("rf-journals-test"));
        let t = answering(Resolve::Replace);
        let mut p = plan(std::slice::from_ref(&src), &dst, false);
        let list: Vec<Conflict> = p.conflicts.iter().map(|c| c.0.clone()).collect();
        p.resolve(&vec![Resolve::Replace; list.len()]);
        p.jobs = order(std::mem::take(&mut p.jobs));
        let jr = journal_start(Transfer::Copy, false, Verify::Full, std::slice::from_ref(&src), &dst, &p).expect("journal");
        for d in &p.dirs {
            let _ = std::fs::create_dir(d);
        }
        // the "crash": a third of the files done (most recorded), one partial, one torn temp
        let tag = jr.path.file_stem().unwrap().to_string_lossy().into_owned();
        let run = Run { tracker: &t, tag: tag.clone(), restartable: true, total: 1, done: AtomicU64::new(0), cancel: AtomicI32::new(0), clock: Mutex::new((Instant::now(), 0)), last_report: Mutex::new(Instant::now()) };
        let n = p.jobs.len();
        for (i, j) in p.jobs.iter().enumerate().take(n / 3) {
            run_job(j, &run, None).unwrap();
            if i % 4 != 0 {
                jr.done(i); // every 4th finished file's record is lost
            }
        }
        let partial = p.jobs[n / 3].clone();
        std::fs::write(&partial.dst, b"yarim").unwrap();
        let rep = p.jobs.iter().find(|j| j.replace).expect("the replace job").dst.clone();
        let name = rep.file_name().unwrap().to_string_lossy().into_owned();
        std::fs::write(rep.with_file_name(format!(".{name}.{tag}.rfpart")), b"yarim").unwrap();
        jr.sync();
        let journal = jr.path.clone();
        drop(jr); // the process dies: the journal stays
        let found = interrupted().into_iter().find(|i| i.journal == journal).expect("the cut job is found");
        assert_eq!(found.dest, dst);
        assert!(found.done > 0 && found.done < found.files);
        // resume: nothing is asked (an `ask` that panics proves it)
        let mut t2 = tracker();
        t2.ask = Some(Box::new(|_| panic!("resume must not ask")));
        assert!(resume(&journal, Arc::new(t2)).unwrap());
        same(&src, &dst.join("kaynak"));
        assert!(!journal.exists(), "the journal is removed once the job is done");
        let leftovers = std::fs::read_dir(dst.join("kaynak")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".rfpart")).count();
        assert_eq!(leftovers, 0);
        let _ = std::fs::remove_dir_all(&b);
    }

    fn answering(r: Resolve) -> Tracker {
        let mut t = tracker();
        t.ask = Some(Box::new(move |c| Some(vec![r.clone(); c.len()])));
        t
    }

    #[test]
    fn copy_as_keeps_the_one_there_and_names_the_arriving_one() {
        let b = base("copyas");
        let (src, dst) = (b.join("src"), b.join("dst"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(src.join("a.txt"), b"yeni").unwrap();
        std::fs::write(dst.join("a.txt"), b"eski").unwrap();
        std::fs::write(dst.join("taken.txt"), b"var").unwrap();
        let one = || vec![src.join("a.txt")];
        transfer(Transfer::Copy, &one(), &dst, Arc::new(answering(Resolve::As("b.txt".into())))).unwrap();
        assert_eq!(std::fs::read(dst.join("b.txt")).unwrap(), b"yeni");
        assert_eq!(std::fs::read(dst.join("a.txt")).unwrap(), b"eski", "the one there is kept");
        // a name taken meanwhile: numbered from it, never replaced
        transfer(Transfer::Copy, &one(), &dst, Arc::new(answering(Resolve::As("taken.txt".into())))).unwrap();
        assert_eq!(std::fs::read(dst.join("taken.txt")).unwrap(), b"var");
        assert_eq!(std::fs::read(dst.join("taken (2).txt")).unwrap(), b"yeni");
        // not a plain name: it cannot leave the folder; numbered as "keep both"
        transfer(Transfer::Copy, &one(), &dst, Arc::new(answering(Resolve::As(r"..\out.txt".into())))).unwrap();
        assert!(!b.join("out.txt").exists());
        assert_eq!(std::fs::read(dst.join("a (2).txt")).unwrap(), b"yeni");
        let _ = std::fs::remove_dir_all(&b);
    }

    fn base(name: &str) -> PathBuf {
        let b = std::env::temp_dir().join(format!("rf-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&b);
        std::fs::create_dir_all(&b).unwrap();
        b
    }

    fn tree(root: &Path) {
        let _ = std::fs::remove_dir_all(root);
        std::fs::create_dir_all(root.join("a/b/c")).unwrap();
        std::fs::create_dir_all(root.join("boş klasör")).unwrap();
        std::fs::write(root.join("kök.txt"), b"merhaba").unwrap();
        std::fs::write(root.join("a/boş.dat"), b"").unwrap();
        let big: Vec<u8> = (0..3_000_000u32).map(|i| (i * 31 % 251) as u8).collect();
        std::fs::write(root.join("a/b/büyük.bin"), &big).unwrap();
        for i in 0..300 {
            std::fs::write(root.join(format!("a/b/c/f{i}.txt")), format!("dosya {i}").repeat(i + 1)).unwrap();
        }
    }

    fn same(a: &Path, b: &Path) {
        let ma = std::fs::metadata(a).unwrap();
        let mb = std::fs::metadata(b).unwrap();
        assert_eq!(ma.is_dir(), mb.is_dir(), "{}", b.display());
        if ma.is_dir() {
            let mut na: Vec<_> = std::fs::read_dir(a).unwrap().map(|e| e.unwrap().file_name()).collect();
            let mut nb: Vec<_> = std::fs::read_dir(b).unwrap().map(|e| e.unwrap().file_name()).collect();
            na.sort();
            nb.sort();
            assert_eq!(na, nb, "{}", b.display());
            for n in na {
                same(&a.join(&n), &b.join(&n));
            }
        } else {
            assert_eq!(std::fs::read(a).unwrap(), std::fs::read(b).unwrap(), "{}", b.display());
            assert_eq!(ma.modified().unwrap(), mb.modified().unwrap(), "{}", b.display());
        }
    }

    fn same_bytes_tree(a: &Path, b: &Path) {
        let mut stack = vec![(a.to_path_buf(), b.to_path_buf())];
        while let Some((x, y)) = stack.pop() {
            for e in std::fs::read_dir(&x).unwrap() {
                let e = e.unwrap();
                let (p, q) = (e.path(), y.join(e.file_name()));
                if p.is_dir() {
                    stack.push((p, q));
                } else {
                    assert_eq!(std::fs::read(&p).unwrap(), std::fs::read(&q).unwrap(), "{}", q.display());
                }
            }
        }
    }

    #[test]
    fn copies_a_tree_exactly() {
        let base = base("fastcopy");
        let (src, dst) = (base.join("kaynak"), base.join("hedef"));
        tree(&src);
        std::fs::create_dir_all(&dst).unwrap();
        let t = tracker();
        let out = copy(&[src.clone(), src.join("kök.txt")], &dst, &t, 8);
        assert!(out.whole.is_empty() && out.failed.is_empty());
        assert_eq!(out.undo.len(), 2);
        same(&src, &dst.join("kaynak"));
        same(&src.join("kök.txt"), &dst.join("kök.txt"));
        // again into the same place, nobody asked: the folder merges, every file gets a twin
        let out = copy(&[src.clone()], &dst, &t, 8);
        assert!(out.whole.is_empty());
        assert!(dst.join("kaynak/kök (2).txt").exists());
        assert!(dst.join("kaynak/a/b/c/f7 (2).txt").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The byte counts the interface turns into a speed: all of them by the end, never more than the total.
    #[test]
    fn the_tracker_ends_with_every_byte_counted() {
        let base = base("fastcopy-bytes");
        let (src, dst) = (base.join("kaynak"), base.join("hedef"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(src.join("a.bin"), vec![7u8; 300_000]).unwrap();
        std::fs::write(src.join("b.bin"), vec![9u8; 120_000]).unwrap();
        let t = tracker();
        assert_eq!(t.bytes.get(), (0, 0), "nothing is counted before a report");
        let out = copy(&[src.join("a.bin"), src.join("b.bin")], &dst, &t, 2);
        assert!(out.whole.is_empty() && out.failed.is_empty());
        assert_eq!(t.bytes.get(), (420_000, 420_000));
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The whole transfer, not only the copy stage: when our byte counting is over the counter
    /// is cleared so the interface goes on with the units of what follows.
    #[test]
    fn the_byte_count_is_cleared_when_the_copy_stage_is_over() {
        let base = base("fastcopy-bytes-end");
        let (src, dst) = (base.join("kaynak"), base.join("hedef"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(src.join("a.bin"), vec![7u8; 200_000]).unwrap();
        let t = Arc::new(tracker());
        let ok = transfer(Transfer::Copy, &[src.join("a.bin")], &dst, t.clone()).unwrap();
        assert!(ok);
        assert!(dst.join("a.bin").exists());
        assert_eq!(t.bytes.get(), (0, 0));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn conflicts_replace_skip_keep_both() {
        let base = base("conflicts");
        let (src, dst) = (base.join("kaynak"), base.join("hedef"));
        std::fs::create_dir_all(src.join("alt")).unwrap();
        std::fs::create_dir_all(dst.join("kaynak/alt")).unwrap();
        std::fs::write(src.join("alt/aynı.txt"), b"yeni").unwrap();
        std::fs::write(src.join("alt/yeni.txt"), b"sadece kaynakta").unwrap();
        std::fs::write(dst.join("kaynak/alt/aynı.txt"), b"eski").unwrap();
        std::fs::write(dst.join("kaynak/alt/sadece hedefte.txt"), "kalır".as_bytes()).unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        // skip: the old file stays, the new one arrives, the merge keeps the rest
        let mut t = tracker();
        let a2 = asked.clone();
        t.ask = Some(Box::new(move |c| {
            a2.lock().unwrap().extend(c.iter().map(|c| c.dst.clone()));
            Some(vec![Resolve::Skip; c.len()])
        }));
        transfer(Transfer::Copy, &[src.clone()], &dst, Arc::new(t)).unwrap();
        assert_eq!(*asked.lock().unwrap(), vec![dst.join("kaynak/alt/aynı.txt")], "only the clashing file is asked");
        assert_eq!(std::fs::read(dst.join("kaynak/alt/aynı.txt")).unwrap(), b"eski");
        assert_eq!(std::fs::read(dst.join("kaynak/alt/yeni.txt")).unwrap(), b"sadece kaynakta");
        assert!(dst.join("kaynak/alt/sadece hedefte.txt").exists());
        // keep both
        transfer(Transfer::Copy, &[src.clone()], &dst, Arc::new(answering(Resolve::KeepBoth))).unwrap();
        assert_eq!(std::fs::read(dst.join("kaynak/alt/aynı (2).txt")).unwrap(), b"yeni");
        assert_eq!(std::fs::read(dst.join("kaynak/alt/aynı.txt")).unwrap(), b"eski");
        // replace (a read-only target included), no temporary file left behind
        let target = dst.join("kaynak/alt/aynı.txt");
        let mut perm = std::fs::metadata(&target).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&target, perm).unwrap();
        transfer(Transfer::Copy, &[src.clone()], &dst, Arc::new(answering(Resolve::Replace))).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"yeni");
        let leftovers = std::fs::read_dir(dst.join("kaynak/alt")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".rfpart")).count();
        assert_eq!(leftovers, 0);
        // cancel at the question: nothing written
        let mut t = tracker();
        t.ask = Some(Box::new(|_| None));
        std::fs::write(src.join("alt/başka.txt"), b"x").unwrap();
        assert!(!transfer(Transfer::Copy, &[src.clone()], &dst, Arc::new(t)).unwrap());
        assert!(!dst.join("kaynak/alt/başka.txt").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn keep_both_never_takes_a_planned_name() {
        let base = base("freename");
        let (src, dst) = (base.join("kaynak"), base.join("hedef"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        // "a (2).txt" is copied in this same run; the clashing "a.txt" must become "a (3).txt"
        std::fs::write(src.join("a.txt"), b"yeni a").unwrap();
        std::fs::write(src.join("a (2).txt"), b"kaynaktaki a (2)").unwrap();
        std::fs::write(dst.join("a.txt"), b"eski a").unwrap();
        transfer(Transfer::Copy, &[src.join("a.txt"), src.join("a (2).txt")], &dst, Arc::new(answering(Resolve::KeepBoth))).unwrap();
        assert_eq!(std::fs::read(dst.join("a.txt")).unwrap(), b"eski a");
        assert_eq!(std::fs::read(dst.join("a (2).txt")).unwrap(), b"kaynaktaki a (2)");
        assert_eq!(std::fs::read(dst.join("a (3).txt")).unwrap(), b"yeni a");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn replacing_an_existing_name_keeps_both_incoming_files() {
        for kind in [Transfer::Copy, Transfer::Move] {
            let b = base("duplicate-replace");
            let first = b.join("first/report.txt");
            let second = b.join("second/report.txt");
            let destination = b.join("destination");
            for dir in [first.parent().unwrap(), second.parent().unwrap(), &destination] {
                std::fs::create_dir(dir).unwrap();
            }
            let replaced = destination.join("report.txt");
            let numbered = destination.join("report (2).txt");
            std::fs::write(&first, b"first incoming file").unwrap();
            std::fs::write(&second, b"second incoming file").unwrap();
            std::fs::write(&replaced, b"previous file").unwrap();

            let mut t = tracker();
            t.ask = Some(Box::new(|conflicts| {
                assert_eq!(conflicts.len(), 1);
                Some(vec![Resolve::Replace])
            }));
            let t = Arc::new(t);
            assert!(transfer(kind, &[first.clone(), second.clone()], &destination, t.clone()).unwrap());

            assert_eq!(std::fs::read(&replaced).unwrap(), b"first incoming file");
            assert_eq!(std::fs::read(&numbered).unwrap(), b"second incoming file");
            assert_eq!(std::fs::read_dir(&destination).unwrap().count(), 2);
            let results = t.results.lock().unwrap();
            assert_eq!(results.len(), 2);
            assert!(results.contains(&(first.clone(), replaced)));
            assert!(results.contains(&(second.clone(), numbered)));
            assert_eq!(first.exists(), kind == Transfer::Copy);
            assert_eq!(second.exists(), kind == Transfer::Copy);
            std::fs::remove_dir_all(&b).unwrap();
        }
    }

    #[test]
    fn replaced_files_restore_both_versions_on_undo_and_redo() {
        for kind in [Transfer::Copy, Transfer::Move] {
            let b = base("replace-history");
            let src = b.join("source");
            let dst = b.join("destination");
            std::fs::create_dir(&src).unwrap();
            std::fs::create_dir(&dst).unwrap();
            let from = src.join("report.txt");
            let to = dst.join("report.txt");
            std::fs::write(&from, b"incoming").unwrap();
            std::fs::write(&to, b"previous").unwrap();
            let mut permissions = std::fs::metadata(&to).unwrap().permissions();
            permissions.set_readonly(true);
            std::fs::set_permissions(&to, permissions).unwrap();

            let t = Arc::new(answering(Resolve::Replace));
            t.record_replacements.store(true, Ordering::Relaxed);
            assert!(transfer(kind, &[from.clone()], &dst, t.clone()).unwrap());
            assert!(!t.unrecorded_replace.load(Ordering::Relaxed));
            assert_eq!(std::fs::read(&to).unwrap(), b"incoming");
            assert_eq!(from.exists(), kind == Transfer::Copy);
            let saved = std::mem::take(&mut *t.replacements.lock().unwrap());
            assert_eq!(saved.len(), 1);
            let history = &saved[0];
            assert_eq!(history.source(), &from);
            assert_eq!(history.destination(), &to);

            // Repeat the sequence, including the read-only destination that has to go back to
            // the history directory on redo.
            for attempt in 0..2 {
                assert!(history.replay(kind, true, &tracker()).unwrap());
                assert_eq!(std::fs::read(&to).unwrap(), b"previous");
                assert!(std::fs::metadata(&to).unwrap().permissions().readonly());
                if kind == Transfer::Copy {
                    if attempt == 0 {
                        assert_eq!(std::fs::read(&from).unwrap(), b"incoming");
                        std::fs::remove_file(&from).unwrap();
                    }
                    assert!(!from.exists());
                } else {
                    assert_eq!(std::fs::read(&from).unwrap(), b"incoming");
                }
                assert!(history.replay(kind, false, &tracker()).unwrap());
                assert_eq!(std::fs::read(&to).unwrap(), b"incoming");
                assert!(!from.exists());
            }
            drop(saved);
            assert_eq!(std::fs::read_dir(&dst).unwrap().count(), 1);
            std::fs::remove_dir_all(&b).unwrap();
        }
    }

    #[test]
    fn replacement_rolls_back_if_windows_refuses_to_publish() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};

        let b = base("replace-rollback");
        let from = b.join("incoming.txt");
        let to = b.join("report.txt");
        std::fs::write(&from, b"incoming").unwrap();
        std::fs::write(&to, b"previous").unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0)
            .open(&from)
            .unwrap();
        assert!(crate::replace_history::Replacement::commit(&from, &from, &to, |_| Ok(())).is_err());
        assert_eq!(std::fs::read(&from).unwrap(), b"incoming");
        assert_eq!(std::fs::read(&to).unwrap(), b"previous");
        assert_eq!(std::fs::read_dir(&b).unwrap().count(), 2);
        drop(lock);
        std::fs::remove_dir_all(&b).unwrap();
    }

    #[test]
    fn replacement_history_leaves_edited_and_unrelated_files_alone() {
        let b = base("replace-history-edited");
        let dst = b.join("destination");
        std::fs::create_dir(&dst).unwrap();
        let from = b.join("report.txt");
        let to = dst.join("report.txt");
        std::fs::write(&from, b"incoming").unwrap();
        std::fs::write(&to, b"previous").unwrap();
        let t = Arc::new(answering(Resolve::Replace));
        t.record_replacements.store(true, Ordering::Relaxed);
        assert!(transfer(Transfer::Move, &[from.clone()], &dst, t.clone()).unwrap());
        let saved = std::mem::take(&mut *t.replacements.lock().unwrap());
        std::fs::write(&from, b"some other report").unwrap();

        assert!(saved[0].replay(Transfer::Move, true, &tracker()).is_err());
        assert_eq!(std::fs::read(&from).unwrap(), b"some other report");
        assert_eq!(std::fs::read(&to).unwrap(), b"incoming");
        std::fs::remove_file(&from).unwrap();
        std::fs::write(&to, b"new edits to the incoming file").unwrap();

        assert!(saved[0].replay(Transfer::Move, true, &tracker()).is_err());
        assert!(!from.exists());
        assert_eq!(std::fs::read(&to).unwrap(), b"new edits to the incoming file");
        drop(saved);
        std::fs::remove_dir_all(&b).unwrap();
    }

    #[test]
    #[ignore = "requires a second writable filesystem via PATH_QA_SECOND_ROOT"]
    fn replacement_history_moves_between_filesystems() {
        let b = base("replace-between-filesystems");
        let other = PathBuf::from(std::env::var_os("PATH_QA_SECOND_ROOT").expect("second filesystem fixture root"));
        let remote = other.join(format!("transfer-{}", std::process::id()));
        std::fs::create_dir(&remote).unwrap();
        assert_ne!(crate::replace_history::file_id(&crate::replace_history::read_information(&b).unwrap()).0,
                   crate::replace_history::file_id(&crate::replace_history::read_information(&remote).unwrap()).0);
        for (src, dst) in [(&b, &remote), (&remote, &b)] {
            let from = src.join("report.txt");
            let to = dst.join("report.txt");
            std::fs::write(&from, b"moving to another filesystem").unwrap();
            std::fs::write(&to, b"previous file").unwrap();
            let t = Arc::new(answering(Resolve::Replace));
            t.record_replacements.store(true, Ordering::Relaxed);
            t.set_verify(Verify::Full);
            assert!(transfer(Transfer::Move, &[from.clone()], dst, t.clone()).unwrap());
            assert!(!from.exists());
            assert_eq!(std::fs::read(&to).unwrap(), b"moving to another filesystem");
            let saved = std::mem::take(&mut *t.replacements.lock().unwrap());
            assert_eq!(saved.len(), 1);
            assert!(saved[0].replay(Transfer::Move, true, &tracker()).unwrap());
            assert_eq!(std::fs::read(&from).unwrap(), b"moving to another filesystem");
            assert_eq!(std::fs::read(&to).unwrap(), b"previous file");
            assert!(saved[0].replay(Transfer::Move, false, &tracker()).unwrap());
            assert!(!from.exists());
            assert_eq!(std::fs::read(&to).unwrap(), b"moving to another filesystem");
            drop(saved);
            std::fs::remove_file(to).unwrap();
        }
        std::fs::remove_dir(&remote).unwrap();
        std::fs::remove_dir(&b).unwrap();
    }

    #[test]
    fn moves_on_one_volume_rename_and_merge() {
        let base = base("rename");
        let (src, dst) = (base.join("kaynak"), base.join("hedef"));
        tree(&src);
        std::fs::create_dir_all(dst.join("kaynak/a")).unwrap();
        std::fs::write(dst.join("kaynak/kök.txt"), b"eski").unwrap();
        std::fs::write(dst.join("kaynak/a/hedefte.txt"), "kalır".as_bytes()).unwrap();
        let t = Arc::new(answering(Resolve::Skip));
        assert!(transfer(Transfer::Move, &[src.clone()], &dst, t.clone()).unwrap());
        // merged: the clash skipped (stays in the source), the rest moved
        assert_eq!(std::fs::read(dst.join("kaynak/kök.txt")).unwrap(), b"eski");
        assert_eq!(std::fs::read(src.join("kök.txt")).unwrap(), b"merhaba");
        assert!(dst.join("kaynak/a/b/c/f299.txt").exists());
        assert!(dst.join("kaynak/a/hedefte.txt").exists());
        assert!(!src.join("a").exists(), "emptied folders go");
        assert!(src.exists(), "the source keeps the skipped file");
        // undo pairs name what was moved, never the merged folder itself
        let res = t.results.lock().unwrap().clone();
        assert!(!res.iter().any(|(_, d)| *d == dst.join("kaynak")), "{res:?}");
        // a plain rename of a whole folder
        let lone = base.join("tek");
        std::fs::create_dir_all(lone.join("iç")).unwrap();
        assert!(transfer(Transfer::Move, &[lone.clone()], &dst, Arc::new(tracker())).unwrap());
        assert!(!lone.exists() && dst.join("tek/iç").is_dir());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn undo_moves_back_into_a_folder_the_merge_removed() {
        // issue 1632: a merge move deletes the emptied source folder; Undo then moves the files back into a folder that is gone
        let base = base("undo-merge");
        let (gone, dst) = (base.join("kaynak").join("Fotoğraflar"), base.join("hedef"));
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(dst.join("resim.jpg"), b"jpg").unwrap();
        assert!(transfer(Transfer::Move, &[dst.join("resim.jpg")], &gone, Arc::new(tracker())).unwrap());
        assert_eq!(std::fs::read(gone.join("resim.jpg")).unwrap(), b"jpg");
        assert!(!dst.join("resim.jpg").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn replay_move_restores_and_repeats_the_exact_keep_both_name() {
        let base = base("replay-move");
        let source = base.join("source");
        let target = base.join("target");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        let original = source.join("документ.txt");
        let existing = target.join("документ.txt");
        std::fs::write(&original, b"incoming").unwrap();
        std::fs::write(&existing, b"already there").unwrap();
        let t = Arc::new(answering(Resolve::KeepBoth));
        assert!(transfer(Transfer::Move, &[original.clone()], &target, t.clone()).unwrap());
        let moved = t.results.lock().unwrap()[0].1.clone();
        assert_ne!(moved, existing);
        assert!(!original.exists());
        assert!(replay_transfer(Transfer::Move, &moved, &original, &tracker()).unwrap());
        assert_eq!(std::fs::read(&original).unwrap(), b"incoming");
        assert!(!moved.exists());
        assert!(replay_transfer(Transfer::Move, &original, &moved, &tracker()).unwrap());
        assert!(!original.exists());
        assert_eq!(std::fs::read(&moved).unwrap(), b"incoming");
        assert_eq!(std::fs::read(&existing).unwrap(), b"already there");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn replay_copy_keeps_its_exact_name_and_refuses_a_later_occupant() {
        let base = base("replay-copy");
        let source = base.join("input");
        let target = base.join("target/output");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join("file.txt"), b"new data").unwrap();
        assert!(replay_transfer(Transfer::Copy, &source, &target, &tracker()).unwrap());
        assert_eq!(std::fs::read(target.join("file.txt")).unwrap(), b"new data");
        assert_eq!(std::fs::read(source.join("file.txt")).unwrap(), b"new data");
        std::fs::write(target.join("file.txt"), b"other data").unwrap();
        assert!(replay_transfer(Transfer::Copy, &source, &target, &tracker()).is_err());
        assert_eq!(std::fs::read(target.join("file.txt")).unwrap(), b"other data");
        assert_eq!(std::fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn replay_cancellation_and_an_occupied_move_leave_files_in_place() {
        let base = base("replay-occupied");
        let source = base.join("after.txt");
        let target = base.join("before.txt");
        std::fs::write(&source, b"moved item").unwrap();
        std::fs::write(&target, b"another item").unwrap();
        assert!(replay_transfer(Transfer::Move, &source, &target, &tracker()).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"another item");
        assert_eq!(std::fs::read(&source).unwrap(), b"moved item");
        let t = tracker();
        t.cancel.store(true, Ordering::Relaxed);
        let missing = base.join("absent/before.txt");
        assert!(!replay_transfer(Transfer::Move, &source, &missing, &t).unwrap());
        assert!(!missing.parent().unwrap().exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn transfer_history_distinguishes_a_completed_overwrite_from_keep_both() {
        let base = base("history-overwrite");
        let files = base.join("files");
        std::fs::create_dir(&files).unwrap();
        let source = base.join("doc.txt");
        let existing = files.join("doc.txt");
        std::fs::write(&source, b"incoming").unwrap();
        std::fs::write(&existing, b"previous contents").unwrap();

        let kept = Arc::new(answering(Resolve::KeepBoth));
        assert!(transfer(Transfer::Copy, &[source.clone()], &files, kept.clone()).unwrap());
        assert!(!kept.unrecorded_replace.load(Ordering::Relaxed));
        assert_eq!(std::fs::read(&existing).unwrap(), b"previous contents");

        let replaced = Arc::new(answering(Resolve::Replace));
        assert!(transfer(Transfer::Copy, &[source.clone()], &files, replaced.clone()).unwrap());
        assert!(replaced.unrecorded_replace.load(Ordering::Relaxed));
        assert_eq!(std::fs::read(&existing).unwrap(), b"incoming");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn move_deletes_sources_only_after_everything_arrived() {
        let base = base("fastmove");
        let (src, keep, dst) = (base.join("kaynak"), base.join("kopya-referans"), base.join("hedef"));
        tree(&src);
        tree(&keep);
        std::fs::create_dir_all(&dst).unwrap();
        let lone = base.join("tek dosya.txt");
        std::fs::write(&lone, b"tek").unwrap();
        // the cross-volume path, exercised on one volume
        let t = Arc::new(tracker());
        let (out, jr) = execute(Transfer::Move, &[src.clone(), lone.clone()], &dst, &t, 8, false);
        assert!(finish(Transfer::Move, &[src.clone(), lone.clone()], &dst, &t, out).unwrap());
        if let Some(j) = jr {
            j.close();
        }
        assert!(!src.exists() && !lone.exists(), "sources removed");
        same_bytes_tree(&keep, &dst.join("kaynak"));
        assert_eq!(std::fs::read(dst.join("tek dosya.txt")).unwrap(), b"tek");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn verify_catches_a_changed_copy() {
        let base = base("verify");
        let (src, dst) = (base.join("kaynak"), base.join("hedef"));
        tree(&src);
        std::fs::create_dir_all(&dst).unwrap();
        let t = tracker();
        t.set_verify(Verify::Full);
        assert!(transfer(Transfer::Copy, &[src.clone()], &dst, Arc::new(t)).unwrap(), "a clean copy verifies");
        let pairs = vec![(src.join("a/b/büyük.bin"), dst.join("kaynak/a/b/büyük.bin"))];
        assert!(check(&pairs, Verify::Full, &tracker()).is_empty());
        // flip one byte in the middle, keep size and time
        let f = dst.join("kaynak/a/b/büyük.bin");
        let time = std::fs::metadata(&f).unwrap().modified().unwrap();
        let mut bytes = std::fs::read(&f).unwrap();
        bytes[1_500_000] ^= 0xFF;
        std::fs::write(&f, &bytes).unwrap();
        std::fs::File::options().write(true).open(&f).unwrap().set_modified(time).unwrap();
        assert!(check(&pairs, Verify::Quick, &tracker()).is_empty(), "size and time still match");
        assert_eq!(check(&pairs, Verify::Full, &tracker()), vec![src.join("a/b/büyük.bin")]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn pause_holds_and_speed_limit_slows() {
        let base = base("pause");
        let src = base.join("kaynak");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(base.join("hedef")).unwrap();
        std::fs::write(src.join("2mb.bin"), vec![1u8; 2 << 20]).unwrap();
        // 4 MB/s limit: 2 MB take ~0.5 s
        let t = tracker();
        t.limit.store(4 << 20, Ordering::Relaxed);
        let start = Instant::now();
        copy(&[src.join("2mb.bin")], &base.join("hedef"), &t, 2);
        assert!(start.elapsed() >= Duration::from_millis(350), "{:?}", start.elapsed());
        // paused: nothing happens until resumed
        let t = Arc::new(tracker());
        t.paused.store(true, Ordering::Relaxed);
        let t2 = t.clone();
        let (s2, d2) = (src.clone(), base.join("hedef2"));
        std::fs::create_dir_all(&d2).unwrap();
        let h = std::thread::spawn(move || copy(&[s2.join("2mb.bin")], &d2, &t2, 2).undo.len());
        std::thread::sleep(Duration::from_millis(400));
        assert!(!base.join("hedef2/2mb.bin").exists(), "nothing copied while paused");
        t.paused.store(false, Ordering::Relaxed);
        assert_eq!(h.join().unwrap(), 1);
        assert!(base.join("hedef2/2mb.bin").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn order_spreads_small_files_over_folders() {
        let j = |d: &str, f: &str, size: u64| Job { src: PathBuf::from(format!("s/{d}/{f}")), dst: PathBuf::from(format!("d/{d}/{f}")), size, op: Op::Copy, replace: false, overwrite_partial: false, resume: false };
        let jobs = vec![j("a", "1", 10), j("a", "2", 10), j("a", "3", 10), j("b", "1", 10), j("b", "2", 10), j("c", "big", 100 << 20)];
        let order: Vec<String> = order(jobs).iter().map(|j| j.dst.to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(order, ["d/c/big", "d/a/1", "d/b/1", "d/a/2", "d/b/2", "d/a/3"]);
    }

    #[test]
    fn inside_is_case_insensitive() {
        assert!(inside(Path::new(r"c:\a\alt"), Path::new(r"C:\A")));
        assert!(inside(Path::new(r"C:\A"), Path::new(r"c:/a/")));
        assert!(!inside(Path::new(r"C:\ab"), Path::new(r"C:\a")));
    }

    #[test]
    fn volumes_and_self_nesting() {
        assert!(same_volume(Path::new(r"C:\a"), Path::new(r"c:\b\c")));
        assert!(!same_volume(Path::new(r"C:\a"), Path::new(r"D:\a")));
        assert!(same_volume(Path::new(r"\\nas\paylaşım\a"), Path::new(r"\\NAS\paylaşım\b")));
        assert!(!same_volume(Path::new(r"\\nas\a\x"), Path::new(r"\\nas\b\x")));
        // a folder into its own subfolder is left to the shell (which refuses it)
        let base = base("fastnest");
        std::fs::create_dir_all(base.join("a/alt")).unwrap();
        let t = tracker();
        let out = copy(&[base.join("a")], &base.join("a/alt"), &t, 2);
        assert!(out.undo.is_empty() && out.whole == vec![base.join("a")]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cancel_stops_without_partial_files() {
        let base = base("fastcopy-c");
        let (src, dst) = (base.join("kaynak"), base.join("hedef"));
        tree(&src);
        std::fs::create_dir_all(&dst).unwrap();
        let t = tracker();
        t.cancel.store(true, Ordering::Relaxed);
        let _ = copy(&[src.clone()], &dst, &t, 4);
        assert!(std::fs::read_dir(&dst).unwrap().next().is_none(), "a pre-cancelled copy must not leave empty folders");
        let absent = base.join("absent");
        assert!(!transfer(Transfer::Move, &[src.clone()], &absent, Arc::new(t)).unwrap());
        assert!(!absent.exists(), "a pre-cancelled move must not create its destination");
        assert!(src.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cancelling_a_conflict_stops_every_phase_of_the_transfer() {
        let base = base("fastcopy-cancel-conflict");
        let (src, dst) = (base.join("source"), base.join("destination"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        let a = src.join("a.txt");
        let b = src.join("b.txt");
        let old = dst.join("a.txt");
        std::fs::write(&a, b"incoming").unwrap();
        std::fs::write(&b, b"unrelated item in the same move").unwrap();
        std::fs::write(&old, b"existing").unwrap();
        let mut t = tracker();
        t.ask = Some(Box::new(|_| None));
        let t = Arc::new(t);
        assert!(!transfer(Transfer::Move, &[a.clone(), b.clone()], &dst, t.clone()).unwrap());
        assert!(t.cancel.load(Ordering::Relaxed), "later phases must see the cancellation");
        assert!(t.results.lock().unwrap().is_empty());
        assert_eq!(std::fs::read(a).unwrap(), b"incoming");
        assert_eq!(std::fs::read(b).unwrap(), b"unrelated item in the same move");
        assert_eq!(std::fs::read(old).unwrap(), b"existing");
        assert!(!dst.join("b.txt").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Our engine has done its part; what it could not do goes to the shell's engine, and with no shell that is refused. The user must
    /// then be told what is true: the rest WAS done.
    fn done_by_us(base: &Path) -> (PathBuf, PathBuf, Outcome) {
        let (src, dst) = (base.join("kaynak"), base.join("hedef"));
        std::fs::create_dir_all(src.join("tree")).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(src.join("done.txt"), b"copied by our engine").unwrap();
        std::fs::write(src.join("locked.txt"), b"our engine could not copy this one").unwrap();
        std::fs::copy(src.join("done.txt"), dst.join("done.txt")).unwrap();
        let pair = (src.join("done.txt"), dst.join("done.txt"));
        let out = Outcome {
            undo: vec![pair.clone()],
            failed: vec![(src.join("locked.txt"), dst.clone())],
            whole: vec![src.join("tree")],
            replacement_error: None,
            recovery_needed: false,
            copied: vec![pair],
            src_dirs: Vec::new(),
            cancelled: false,
        };
        (src, dst, out)
    }

    #[test]
    fn a_copy_whose_leftovers_need_a_missing_shell_says_how_many_are_left_and_not_that_nothing_changed() {
        let base = base("fastcopy-noshell-copy");
        let (src, dst, out) = done_by_us(&base);
        let t = Arc::new(tracker());
        let sources = [src.join("done.txt"), src.join("locked.txt"), src.join("tree")];
        let r = crate::engine_guard::with_no_shell(|| finish(Transfer::Copy, &sources, &dst, &t, out));
        let e = r.expect_err("two items could not be copied");
        let partly = e.downcast_ref::<crate::engine_guard::PartlyDone>().expect("the typed error, not the shell's refusal");
        assert_eq!((partly.op, partly.left), (crate::engine_guard::Op::Copy, Some(2)));
        assert!(!e.to_string().contains("Nothing was changed"), "{e}");
        assert!(dst.join("done.txt").exists(), "what our engine copied stays");
        assert_eq!(t.results.lock().unwrap().len(), 1, "and its undo pair was recorded");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_move_with_leftovers_the_shell_must_do_still_removes_the_sources_that_were_copied_and_checked() {
        let base = base("fastcopy-noshell-move");
        let (src, dst, out) = done_by_us(&base);
        let t = Arc::new(tracker());
        let sources = [src.join("done.txt"), src.join("locked.txt"), src.join("tree")];
        let r = crate::engine_guard::with_no_shell(|| finish(Transfer::Move, &sources, &dst, &t, out));
        let e = r.expect_err("two items could not be moved");
        assert_eq!(e.downcast_ref::<crate::engine_guard::PartlyDone>().map(|p| (p.op, p.left)), Some((crate::engine_guard::Op::Move, Some(2))));
        assert!(!src.join("done.txt").exists(), "the move is not left half done: the checked copy's source is gone");
        assert!(dst.join("done.txt").exists());
        assert!(src.join("locked.txt").exists() && src.join("tree").exists(), "what was not moved stays where it was");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn other_errors_from_the_shell_engine_still_end_the_finish_as_before() {
        let mut left = 0;
        assert!(absorb_no_shell(Err(anyhow::anyhow!("disk full")), 3, &mut left).is_err());
        assert_eq!(left, 0);
        assert!(absorb_no_shell(Ok(true), 3, &mut left).unwrap());
        assert!(!absorb_no_shell(Err(crate::engine_guard::NoShellEngine { op: crate::engine_guard::Op::Copy }.into()), 3, &mut left).unwrap());
        assert_eq!(left, 3);
    }

    #[test]
    fn cancelled_replace_does_not_record_untouched_undo() {
        let base = base("fastcopy-cancel-replace-undo");
        let (src, dst) = (base.join("kaynak"), base.join("hedef"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(src.join("a.txt"), b"new").unwrap();
        std::fs::write(dst.join("a.txt"), b"old").unwrap();
        let mut t = answering(Resolve::Replace);
        t.cancel.store(true, Ordering::Relaxed);
        let t = Arc::new(t);
        let ok = transfer(Transfer::Copy, &[src.join("a.txt")], &dst, t.clone()).unwrap();
        assert!(!ok);
        assert!(t.results.lock().unwrap().is_empty(), "cancelled replace must not record untouched undo pairs");
        assert_eq!(std::fs::read(dst.join("a.txt")).unwrap(), b"old");
        let _ = std::fs::remove_dir_all(&base);
    }

    struct InterruptedReplacement {
        root: PathBuf,
        src: PathBuf,
        dst: PathBuf,
        journal: PathBuf,
        archived: PathBuf,
    }

    fn interrupted_replacement(name: &str, kind: Transfer, published: bool) -> InterruptedReplacement {
        let root = base(name);
        let destination = root.join("destination");
        std::fs::create_dir(&destination).unwrap();
        let src = root.join("report.txt");
        let dst = destination.join("report.txt");
        std::fs::write(&src, b"incoming data").unwrap();
        std::fs::write(&dst, b"previous data").unwrap();
        set_journal_dir(std::env::temp_dir().join("rf-journals-test"));
        let rename = kind == Transfer::Move;
        let mut p = plan(std::slice::from_ref(&src), &destination, rename);
        p.resolve(&[Resolve::Replace]);
        let jr = journal_start(kind, rename, Verify::Full, std::slice::from_ref(&src), &destination, &p).unwrap();
        let journal = jr.path.clone();
        let incoming = if rename {
            src.clone()
        } else {
            let name = part_name(&dst, jr.path.file_stem().unwrap().to_str().unwrap());
            std::fs::copy(&src, &name).unwrap();
            let source_time = std::fs::metadata(&src).unwrap().modified().unwrap();
            std::fs::File::options().write(true).open(&name).unwrap().set_modified(source_time).unwrap();
            name
        };
        let saved = crate::replace_history::Replacement::prepare(&src, &incoming, &dst).unwrap();
        jr.prepare_replacement(0, &saved.prepared()).unwrap();
        let archived = saved.previous();
        crate::fileops::rename_no_replace(&dst, &archived).unwrap();
        if published {
            crate::fileops::rename_no_replace(&incoming, &dst).unwrap();
        }
        // Skip Drop to model a process dying before its finished-file record.
        std::mem::forget(saved);
        InterruptedReplacement { root, src, dst, journal, archived }
    }

    #[test]
    fn resume_reconciles_replacement_before_and_after_publication() {
        for kind in [Transfer::Copy, Transfer::Move] {
            for published in [false, true] {
                let InterruptedReplacement { root, src, dst, journal, archived } = interrupted_replacement("replace-interrupted", kind, published);
                let t = Arc::new(tracker());
                assert!(resume(&journal, t.clone()).unwrap());
                assert_eq!(std::fs::read(&dst).unwrap(), b"incoming data");
                assert_eq!(src.exists(), kind == Transfer::Copy);
                let history = std::mem::take(&mut *t.replacements.lock().unwrap());
                assert_eq!(history.len(), 1);
                assert!(history[0].replay(kind, true, &tracker()).unwrap());
                assert_eq!(std::fs::read(&dst).unwrap(), b"previous data");
                assert_eq!(std::fs::read(&src).unwrap(), b"incoming data");
                drop(history);
                assert!(!journal.exists());
                assert!(!archived.exists());
                std::fs::remove_dir_all(&root).unwrap();
            }
        }
    }

    #[test]
    fn discard_leaves_an_unrelated_occupant_and_restores_when_the_path_is_free() {
        let InterruptedReplacement { root, src, dst, journal, archived } =
            interrupted_replacement("discard-replacement", Transfer::Move, false);
        std::fs::write(&dst, b"unrelated file").unwrap();
        assert!(resume(&journal, Arc::new(tracker())).is_err());
        assert!(discard(&journal).is_err());
        assert!(journal.exists());
        assert_eq!(std::fs::read(&dst).unwrap(), b"unrelated file");
        assert_eq!(std::fs::read(&archived).unwrap(), b"previous data");
        assert_eq!(std::fs::read(&src).unwrap(), b"incoming data");
        std::fs::remove_file(&dst).unwrap();
        assert!(discard(&journal).unwrap().is_empty());
        assert_eq!(std::fs::read(&dst).unwrap(), b"previous data");
        assert!(!journal.exists());
        assert!(!archived.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn discard_keeps_an_already_published_replacement_in_undo_history() {
        let InterruptedReplacement { root, src, dst, journal, archived } =
            interrupted_replacement("discard-published", Transfer::Move, true);
        let completed = discard(&journal).unwrap();
        assert_eq!(completed.len(), 1);
        let (kind, replacement) = &completed[0];
        assert_eq!(*kind, Transfer::Move);
        assert_eq!(std::fs::read(&dst).unwrap(), b"incoming data");
        assert!(replacement.replay(*kind, true, &tracker()).unwrap());
        assert_eq!(std::fs::read(&dst).unwrap(), b"previous data");
        assert_eq!(std::fs::read(&src).unwrap(), b"incoming data");
        drop(completed);
        assert!(!journal.exists());
        assert!(!archived.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn cancelling_resume_keeps_an_already_published_replacement_in_undo_history() {
        let InterruptedReplacement { root, src, dst, journal, archived } =
            interrupted_replacement("cancel-published-replacement", Transfer::Move, true);
        let t = Arc::new(tracker());
        t.cancel.store(true, Ordering::Relaxed);
        assert!(!resume(&journal, t.clone()).unwrap());
        assert_eq!(&*t.results.lock().unwrap(), &[(src.clone(), dst.clone())]);
        let saved = std::mem::take(&mut *t.replacements.lock().unwrap());
        assert_eq!(saved.len(), 1);
        assert!(saved[0].replay(Transfer::Move, true, &tracker()).unwrap());
        assert_eq!(std::fs::read(&dst).unwrap(), b"previous data");
        assert_eq!(std::fs::read(&src).unwrap(), b"incoming data");
        drop(saved);
        assert!(!journal.exists());
        assert!(!archived.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn resume_does_not_skip_unrecorded_replace_with_same_meta() {
        let base = base("fastcopy-resume-replace");
        let (src, dst) = (base.join("kaynak"), base.join("hedef"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        let src_file = src.join("a.txt");
        let dst_file = dst.join("a.txt");
        std::fs::write(&src_file, b"AAAA").unwrap();
        std::fs::write(&dst_file, b"BBBB").unwrap();
        let mtime = std::fs::metadata(&src_file).unwrap().modified().unwrap();
        std::fs::File::options().write(true).open(&dst_file).unwrap().set_modified(mtime).unwrap();

        set_journal_dir(std::env::temp_dir().join("rf-journals-test"));
        let mut p = plan(std::slice::from_ref(&src_file), &dst, false);
        let len = p.conflicts.len();
        p.resolve(&vec![Resolve::Replace; len]);
        let jr = journal_start(Transfer::Move, false, Verify::Quick, std::slice::from_ref(&src_file), &dst, &p).expect("journal");
        let journal = jr.path.clone();
        drop(jr);

        assert!(resume(&journal, Arc::new(tracker())).unwrap());
        assert_eq!(std::fs::read(&dst_file).unwrap(), b"AAAA", "unrecorded replace with same size+mtime must not be skipped");
        assert!(!src_file.exists(), "move deletes verified source after replacing");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resume_cross_volume_move_removes_empty_source_dirs() {
        let base = base("fastcopy-resume-dirs");
        let (src, dst) = (base.join("kaynak"), base.join("hedef"));
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(src.join("sub/f.txt"), b"data").unwrap();

        set_journal_dir(std::env::temp_dir().join("rf-journals-test"));
        let p = plan(std::slice::from_ref(&src), &dst, false);
        let jr = journal_start(Transfer::Move, false, Verify::Quick, std::slice::from_ref(&src), &dst, &p).expect("journal");
        let journal = jr.path.clone();
        drop(jr);

        assert!(resume(&journal, Arc::new(tracker())).unwrap());
        assert_eq!(std::fs::read(dst.join("kaynak/sub/f.txt")).unwrap(), b"data");
        assert!(!src.exists(), "resumed cross-volume move must remove empty source folders");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn same_readers_handles_short_reads() {
        struct ShortReader<'a> {
            data: &'a [u8],
            step: usize,
        }
        impl std::io::Read for ShortReader<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let n = self.data.len().min(buf.len()).min(self.step);
                buf[..n].copy_from_slice(&self.data[..n]);
                self.data = &self.data[n..];
                Ok(n)
            }
        }
        let a: Vec<u8> = (0..100u8).collect();
        let mut b_diff = a.clone();
        b_diff[95] ^= 0xFF;
        let mut ba = [0u8; 64];
        let mut bb = [0u8; 64];

        assert!(same_readers(&mut ShortReader { data: &a, step: 7 }, &mut ShortReader { data: &a, step: 13 }, &mut ba, &mut bb).unwrap());
        assert!(!same_readers(&mut ShortReader { data: &a, step: 7 }, &mut ShortReader { data: &b_diff, step: 13 }, &mut ba, &mut bb).unwrap());
        assert!(!same_readers(&mut ShortReader { data: &a, step: 7 }, &mut ShortReader { data: &a[..99], step: 13 }, &mut ba, &mut bb).unwrap());
        assert!(!same_readers(&mut ShortReader { data: &a[..99], step: 7 }, &mut ShortReader { data: &a, step: 13 }, &mut ba, &mut bb).unwrap());
    }
}
