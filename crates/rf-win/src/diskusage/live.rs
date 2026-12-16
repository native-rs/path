//! Bounded provisional logical-byte totals for the Disk Usage page.
//! The regular scanner and the final packed DiskTree remain authoritative.
use std::{
    cmp::Reverse,
    sync::Arc,
    time::{Duration, Instant},
};

use parking_lot::Mutex;

const NAMED: usize = 256;
const LIVE_BATCH: u16 = 256;
const PUBLISH_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Bucket {
    RootFiles,
    Directory(u16),
    Other,
}

/// Stable identity; not a DiskTree ID and not actionable.
#[derive(Clone, Debug)]
pub enum LiveLabel {
    RootFiles,
    Directory(Arc<str>),
    Other,
}

#[derive(Clone, Debug)]
pub struct LiveTile {
    pub label: LiveLabel,
    pub logical_bytes: u64,
    pub files: u64,
}

#[derive(Clone, Debug)]
pub struct LiveSnapshot {
    pub revision: u64,
    pub published: u32,
    pub elapsed: Duration,
    pub logical_bytes: u64,
    pub files: u64,
    /// Only processed bytes. Not a complete root ranking, estimated total or allocated size.
    pub tiles: Vec<LiveTile>,
}

#[derive(Default)]
struct Counts {
    bytes: u64,
    files: u64,
}

impl Counts {
    fn add(&mut self, bytes: u64, files: u64) {
        self.bytes = self.bytes.saturating_add(bytes);
        self.files = self.files.saturating_add(files);
    }
}

struct Folder {
    name: Arc<str>,
    counts: Counts,
}

#[derive(Default)]
struct State {
    root_files: Counts,
    other: Counts,
    folders: Vec<Folder>,
    dirty: u64,
    published: u32,
    last_elapsed: Duration,
    saw_bytes: bool,
    done: bool,
}

pub(super) struct Collector {
    start: Instant,
    state: Mutex<State>,
}

impl Collector {
    pub(super) fn new() -> Self {
        Self { start: Instant::now(), state: Mutex::new(State::default()) }
    }

    /// The caller checks the ordinal first; folders after the cap require no names or locking.
    pub(super) fn root_folder(&self, ordinal: usize, name: &str) -> Bucket {
        if ordinal >= NAMED {
            return Bucket::Other;
        }
        let mut s = self.state.lock();
        if s.done || s.folders.len() != ordinal {
            // The root enumerator is the sole writer of the names.
            return Bucket::Other;
        }
        let key = Bucket::Directory(ordinal as u16);
        s.folders.push(Folder { name: Arc::from(name), counts: Counts::default() });
        key
    }

    pub(super) fn batch(&self, bucket: Bucket) -> Batch<'_> {
        Batch { collector: self, bucket, bytes: 0, files: 0 }
    }

    pub(super) fn gui_qa_state(&self) -> (usize, usize, u32) {
        let s = self.state.lock();
        (s.folders.len(), s.folders.iter().map(|f| f.name.len()).sum(), s.published)
    }

    pub(super) fn finish(&self) {
        let mut s = self.state.lock();
        s.done = true;
        s.folders = Vec::new();
    }

    pub(super) fn snapshot_after(&self, revision: u64) -> Option<LiveSnapshot> {
        self.snapshot_after_at(revision, self.start.elapsed())
    }

    fn snapshot_after_at(&self, revision: u64, elapsed: Duration) -> Option<LiveSnapshot> {
        let mut s = self.state.lock();
        if s.done || s.dirty <= revision || !s.saw_bytes ||
            elapsed.saturating_sub(s.last_elapsed) < PUBLISH_INTERVAL
        {
            return None;
        }
        let mut tiles = Vec::with_capacity(s.folders.len() + 2);
        let mut total = Counts::default();
        let mut collect = |key, count: &Counts, label| {
            total.add(count.bytes, count.files);
            if count.bytes > 0 {
                tiles.push((key, LiveTile { label, logical_bytes: count.bytes, files: count.files }));
            }
        };
        collect(Bucket::RootFiles, &s.root_files, LiveLabel::RootFiles);
        for (i, f) in s.folders.iter().enumerate() {
            collect(Bucket::Directory(i as u16), &f.counts, LiveLabel::Directory(f.name.clone()));
        }
        collect(Bucket::Other, &s.other, LiveLabel::Other);

        // Update the mailbox clock atomically, then build order off the producer lock.
        s.last_elapsed = elapsed;
        s.published += 1;
        let (revision, published) = (s.dirty, s.published);
        drop(s);
        tiles.sort_unstable_by_key(|(key, tile)| (Reverse(tile.logical_bytes), *key));
        let tiles = tiles.into_iter().map(|(_, tile)| tile).collect();
        Some(LiveSnapshot {
            revision, published, elapsed, logical_bytes: total.bytes, files: total.files, tiles,
        })
    }

    fn flush(&self, bucket: Bucket, bytes: u64, files: u64) {
        let mut s = self.state.lock();
        if s.done {
            return;
        }
        let slot = match bucket {
            Bucket::RootFiles => &mut s.root_files,
            Bucket::Directory(i) if usize::from(i) < s.folders.len() => &mut s.folders[usize::from(i)].counts,
            Bucket::Directory(_) | Bucket::Other => &mut s.other,
        };
        slot.add(bytes, files);
        s.dirty += 1;
        s.saw_bytes |= bytes > 0;
    }
}

pub(super) struct Batch<'a> {
    collector: &'a Collector,
    bucket: Bucket,
    bytes: u64,
    files: u16,
}

impl Batch<'_> {
    pub(super) fn file(&mut self, bytes: u64) {
        self.bytes = self.bytes.saturating_add(bytes);
        self.files += 1;
        if self.files == LIVE_BATCH {
            self.commit();
        }
    }

    fn commit(&mut self) {
        if self.files > 0 {
            self.collector.flush(self.bucket, self.bytes, self.files.into());
            self.bytes = 0;
            self.files = 0;
        }
    }
}

impl Drop for Batch<'_> {
    fn drop(&mut self) {
        self.commit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_flat_folder_publishes_only_accumulated_bytes_before_done() {
        let l = Collector::new();
        let mut w = l.batch(Bucket::RootFiles);
        for _ in 0..LIVE_BATCH {
            w.file(17);
        }
        assert!(l.snapshot_after_at(0, Duration::from_millis(499)).is_none());
        let snap = l.snapshot_after_at(0, PUBLISH_INTERVAL).unwrap();
        assert_eq!((snap.published, snap.elapsed, snap.files, snap.logical_bytes), (1, PUBLISH_INTERVAL, 256, 4352));
        assert!(matches!(snap.tiles[0].label, LiveLabel::RootFiles));
        assert!(l.snapshot_after_at(snap.revision, PUBLISH_INTERVAL * 2).is_none());
        w.file(5);
        drop(w);
        assert!(l.snapshot_after_at(snap.revision, PUBLISH_INTERVAL + Duration::from_millis(10)).is_none());
        let later = l.snapshot_after_at(snap.revision, PUBLISH_INTERVAL * 2).unwrap();
        assert_eq!((later.published, later.files, later.logical_bytes), (2, 257, 4357));
        l.finish();
        assert!(l.snapshot_after_at(0, PUBLISH_INTERVAL * 3).is_none());
    }

    #[test]
    fn memory_is_bounded_and_tail_has_exact_processed_total() {
        let l = Collector::new();
        for ordinal in 0..12_345usize {
            let k = l.root_folder(ordinal, &format!("folder-{ordinal:05}"));
            l.batch(k).file(2);
        }
        let snap = l.snapshot_after_at(0, PUBLISH_INTERVAL).unwrap();
        assert_eq!(l.state.lock().folders.len(), NAMED);
        assert_eq!(snap.tiles.len(), NAMED + 1);
        assert_eq!((snap.files, snap.logical_bytes), (12_345, 24_690));
        let group = &snap.tiles[0];
        assert!(matches!(group.label, LiveLabel::Other));
        assert_eq!(group.logical_bytes, (12_345 - NAMED) as u64 * 2);
        assert!(matches!(&snap.tiles[1].label, LiveLabel::Directory(n) if &**n == "folder-00000"));
        assert_eq!(snap.tiles.iter().map(|t| t.logical_bytes).sum::<u64>(), snap.logical_bytes);
        assert_eq!(l.state.lock().folders.iter().map(|f| f.name.len()).sum::<usize>(), NAMED * 12);
    }

    #[test]
    fn no_empty_or_finished_snapshot() {
        let l = Collector::new();
        l.batch(Bucket::RootFiles).file(0);
        assert!(l.snapshot_after_at(0, PUBLISH_INTERVAL).is_none());
        l.finish();
        l.batch(Bucket::RootFiles).file(1000);
        assert!(l.snapshot_after_at(0, PUBLISH_INTERVAL * 2).is_none());
    }
}
