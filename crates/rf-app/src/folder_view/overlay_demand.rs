//! One folder's Windows Shell overlay demand. No disk IO or GPUI dependencies here.
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const BATCH: usize = 64;
type Name = Arc<str>;

/// One actual viewport, nearest rows before farther ones. Bounds are layout units, not file IDs.
pub(super) fn around(
    range: Range<usize>,
    margin: usize,
    total: usize,
) -> impl Iterator<Item = usize> {
    let end = range.end.min(total);
    let start = range.start.min(end);
    let margin = if start < end { margin } else { 0 };
    (start..end)
        .chain(end..end.saturating_add(margin).min(total))
        .chain((start.saturating_sub(margin)..start).rev())
}

#[derive(Default)]
pub(super) struct Demand {
    wanted: Vec<Name>,
    wanted_set: HashSet<Name>,
    // Positive and negative entries both belong to the current viewport + overscan.
    known: HashMap<Name, Option<i32>>,
    dirty: HashSet<Name>,
    ready: VecDeque<Name>,
    failures: HashMap<Name, u8>,
    active: Option<InFlight>,
}

struct InFlight {
    cancel: Arc<AtomicBool>,
    names: Vec<Name>,
    replaced: HashSet<Name>,
}

pub(super) struct Batch {
    pub(super) names: Vec<Name>,
    pub(super) cancel: Arc<AtomicBool>,
}

type Answer = Result<Option<i32>, ()>;

/// Same fold as the folder watch patcher, for case-only renames.
pub(super) fn fold(s: &str) -> std::borrow::Cow<'_, str> {
    if s.bytes().all(|b| b.is_ascii() && !b.is_ascii_uppercase()) {
        s.into()
    } else {
        s.to_lowercase().into()
    }
}

impl Demand {
    pub(super) fn set(&mut self, names: Vec<Name>) {
        if names.is_empty() {
            self.clear();
            return;
        }
        if self.wanted == names {
            return;
        }
        let wanted = names.iter().cloned().collect::<HashSet<_>>();
        let cap = names.len().max(BATCH);
        // Keep only the overlapping names after a scroll. If work overlaps the new
        // viewport, let it make progress; finish() rejects results for nonmembers.
        if let Some(active) = &self.active
            && !active
                .names
                .iter()
                .any(|name| wanted.contains(name) && !active.replaced.contains(name))
        {
            self.cancel();
        }
        self.known.retain(|name, _| wanted.contains(name));
        self.dirty.retain(|name| wanted.contains(name));
        self.ready.retain(|name| wanted.contains(name));
        self.failures.retain(|name, _| wanted.contains(name));
        if self.known.capacity() > cap.saturating_mul(4) {
            self.known.shrink_to(cap);
        }
        if self.failures.capacity() > cap.saturating_mul(4) {
            self.failures.shrink_to(cap);
        }
        if self.dirty.capacity() > cap.saturating_mul(4) {
            self.dirty.shrink_to(cap);
        }
        if self.ready.capacity() > cap.saturating_mul(4) {
            self.ready.shrink_to(cap);
        }
        self.wanted_set = wanted;
        self.wanted = names;
    }

    /// Explicit layout changes invalidate work, but not already completed names.
    pub(super) fn pause(&mut self) {
        // Keep these names until prepaint supplies the new plan. A watch deadline
        // or replacement can arrive between changing the layout and painting it.
        self.cancel();
    }

    pub(super) fn clear(&mut self) {
        self.cancel();
        self.wanted = Vec::new();
        self.wanted_set = HashSet::new();
        self.known = HashMap::new();
        self.dirty = HashSet::new();
        self.ready = VecDeque::new();
        self.failures = HashMap::new();
    }

    fn cancel(&self) {
        if let Some(job) = &self.active {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn index(&self, name: &str) -> Option<i32> {
        self.known.get(name).copied().flatten()
    }

    /// Mark watched names for one deferred refresh. Retain the last completed badge
    /// on writes to the same file. A structural change removes it immediately and
    /// rejects just that name's old reply, not the healthy rest of the batch.
    pub(super) fn watched(
        &mut self,
        changed: Option<&HashSet<String>>,
        replaced: &HashSet<String>,
    ) -> bool {
        if let Some(job) = &mut self.active {
            for name in &job.names {
                if !replaced.is_empty() && replaced.contains(fold(name).as_ref()) {
                    job.replaced.insert(name.clone());
                }
            }
        }
        let mut changed_badge = false;
        for name in &self.wanted {
            let key = fold(name);
            if replaced.contains(key.as_ref()) {
                changed_badge |= self.known.remove(name).flatten().is_some();
                self.failures.remove(name);
            }
            if changed.is_none_or(|names| names.contains(key.as_ref())) {
                self.dirty.insert(name.clone());
            }
        }
        changed_badge
    }

    pub(super) fn refresh_pending(&self) -> bool {
        !self.dirty.is_empty()
    }

    /// One timer, anchored at the first event in a burst; later events don't reset it.
    /// FIFO preserves progress for every name over multiple batches.
    pub(super) fn ready_refresh(&mut self) {
        let queued = self.ready.iter().cloned().collect::<HashSet<_>>();
        for name in &self.wanted {
            if self.dirty.remove(name) {
                self.failures.remove(name);
                if !queued.contains(name) {
                    self.ready.push_back(name.clone());
                }
            }
        }
    }

    fn can_try(&self, name: &Name) -> bool {
        self.failures.get(name).copied().unwrap_or(0) < 2
    }

    pub(super) fn start(&mut self) -> Option<Batch> {
        if self.active.is_some() {
            return None;
        }
        let mut names = Vec::new();
        while names.len() < BATCH {
            let Some(name) = self.ready.pop_front() else {
                break;
            };
            if self.can_try(&name) {
                names.push(name);
            }
        }
        let queued = names.iter().collect::<HashSet<_>>();
        let more = self
            .wanted
            .iter()
            .filter(|name| {
                !self.known.contains_key(*name) && self.can_try(name) && !queued.contains(*name)
            })
            .take(BATCH - names.len())
            .cloned()
            .collect::<Vec<_>>();
        names.extend(more);
        if names.is_empty() {
            return None;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.active = Some(InFlight {
            names: names.clone(),
            cancel: cancel.clone(),
            replaced: HashSet::new(),
        });
        Some(Batch { names, cancel })
    }

    pub(super) fn finish(&mut self, batch: Batch, found: Vec<Answer>) -> bool {
        if !self
            .active
            .as_ref()
            .is_some_and(|job| Arc::ptr_eq(&job.cancel, &batch.cancel))
        {
            return false;
        }
        let active = self.active.take().expect("checked above");
        let mut repaint = false;
        if !batch.cancel.load(Ordering::Relaxed) {
            let mut found = found.into_iter();
            for name in batch.names {
                let overlay = found.next().unwrap_or(Err(()));
                if !self.wanted_set.contains(&name) || active.replaced.contains(&name) {
                    continue;
                }
                match overlay {
                    Ok(overlay) => {
                        repaint |= self.known.insert(name.clone(), overlay).flatten() != overlay;
                        self.failures.remove(&name);
                    }
                    Err(()) => {
                        let tries = self.failures.entry(name.clone()).or_default();
                        *tries = tries.saturating_add(1);
                        if *tries < 2 && !self.ready.contains(&name) {
                            self.ready.push_back(name);
                        }
                    }
                }
            }
        }
        repaint
            || !self.ready.is_empty()
            || self
                .wanted
                .iter()
                .any(|name| !self.known.contains_key(name) && self.can_try(name))
    }
}

impl Drop for Demand {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(from: usize, to: usize) -> Vec<Name> {
        (from..to).map(|i| Arc::from(format!("file-{i}"))).collect()
    }

    fn misses(n: usize) -> Vec<Answer> {
        vec![Ok(None); n]
    }

    fn keys(names: &[&str]) -> HashSet<String> {
        names.iter().map(|name| fold(name).into_owned()).collect()
    }

    #[test]
    fn continuous_watch_does_not_cancel_or_blank_stable_items() {
        let mut d = Demand::default();
        d.set(names(7000, 7003));
        let initial = d.start().unwrap();
        assert!(d.finish(initial, vec![Ok(Some(1)); 3]));
        let empty = keys(&[]);
        let offscreen = keys(&["file-42"]);
        for _ in 0..200 {
            assert!(!d.watched(Some(&offscreen), &empty));
            assert!(!d.refresh_pending());
            assert!(d.start().is_none());
        }
        let changed = keys(&["file-7001"]);
        d.watched(Some(&changed), &empty);
        assert!(d.refresh_pending());
        assert!(d.start().is_none());
        d.ready_refresh(); // fixed deadline from first event, not reset by events
        let slow = d.start().unwrap();
        assert_eq!(slow.names, names(7001, 7002));
        for _ in 0..200 {
            assert!(!d.watched(Some(&changed), &empty));
            assert_eq!(d.index("file-7001"), Some(1));
            assert!(!slow.cancel.load(Ordering::Relaxed));
            assert!(d.start().is_none());
        }
        d.ready_refresh(); // another deadline elapses during the slow request
        assert!(d.finish(slow, vec![Ok(Some(2))]));
        assert_eq!(d.index("file-7001"), Some(2));
        let latest = d.start().unwrap();
        assert_eq!(latest.names, names(7001, 7002));
        assert!(d.finish(latest, misses(1)));
        assert_eq!(d.index("file-7001"), None);
        assert_eq!(d.index("file-7002"), Some(1));
        assert!(!d.refresh_pending());
        assert!(d.start().is_none());
    }

    #[test]
    fn replacement_during_refresh_rejects_that_result_without_poisoning_batch() {
        let mut d = Demand::default();
        d.set(names(0, 2));
        let old = d.start().unwrap();
        let change = keys(&["FILE-0"]);
        d.watched(Some(&change), &change);
        assert!(!old.cancel.load(Ordering::Relaxed));
        assert!(d.finish(old, vec![Ok(Some(5)), Ok(Some(6))]));
        assert_eq!(d.index("file-0"), None);
        assert_eq!(d.index("file-1"), Some(6));
        let new = d.start().unwrap();
        assert_eq!(new.names, names(0, 1));
        assert!(d.finish(new, vec![Ok(Some(7))]));
        assert_eq!(d.index("file-0"), Some(7));
    }

    #[test]
    fn failed_shell_calls_retry_once_and_are_not_negative_results() {
        let mut d = Demand::default();
        d.set(names(0, 2));
        let first = d.start().unwrap();
        assert!(d.finish(first, vec![Ok(None), Err(())]));
        let retry = d.start().unwrap();
        assert_eq!(retry.names, names(1, 2));
        assert!(!d.finish(retry, vec![])); // failed bind or worker
        assert_eq!(d.known.get("file-0"), Some(&None));
        assert!(!d.known.contains_key("file-1"));
        assert!(d.start().is_none());
        d.watched(Some(&keys(&["file-1"])), &keys(&[]));
        d.ready_refresh();
        let changed = d.start().unwrap();
        assert!(d.finish(changed, vec![Ok(Some(4))]));
        assert_eq!(d.index("file-1"), Some(4));
    }

    #[test]
    fn only_viewport_and_nearest_margin_not_prefix_even_past_5000() {
        let v = around(7000..7003, 2, 100000).collect::<Vec<_>>();
        assert_eq!(v, [7000, 7001, 7002, 7003, 7004, 6999, 6998]);
        assert_eq!(around(1..2, 3, 3).collect::<Vec<_>>(), [1, 2, 0]);
        assert_eq!(around(8..9, 2, 3).count(), 0);
        assert_eq!(around(2..2, 2, 3).count(), 0);
    }

    #[test]
    fn bounds_batch_and_negative_caches_without_render_loop() {
        let mut d = Demand::default();
        d.set(names(7000, 7090));
        let a = d.start().unwrap();
        assert_eq!(a.names.len(), 64);
        assert!(d.start().is_none());
        assert!(d.finish(a, misses(64)));
        let b = d.start().unwrap();
        assert_eq!(b.names.len(), 26);
        assert!(!d.finish(b, misses(26)));
        assert!(d.start().is_none());
        assert_eq!(d.known.len(), 90);
        d.set(names(7080, 7100));
        assert_eq!(d.known.len(), 10);
        assert_eq!(d.start().unwrap().names, names(7090, 7100));
    }

    #[test]
    fn same_target_does_not_cancel_but_scroll_and_filter_reject_late_hits() {
        let mut d = Demand::default();
        d.set(names(7000, 7004));
        let a = d.start().unwrap();
        d.set(names(7000, 7004));
        assert!(!a.cancel.load(Ordering::Relaxed));
        d.set(names(9000, 9004));
        assert!(a.cancel.load(Ordering::Relaxed));
        assert!(d.start().is_none());
        assert!(d.finish(a, vec![Ok(Some(5)); 4]));
        assert_eq!(d.index("file-7000"), None);
        let b = d.start().unwrap();
        assert!(d.finish(b, vec![Ok(Some(1)); 4]));
        assert_eq!(d.index("file-9000"), Some(1));
    }

    #[test]
    fn match_by_identity_not_filename_after_watch_or_navigation() {
        let mut d = Demand::default();
        d.set(names(7000, 7002));
        let old = d.start().unwrap();
        d.clear();
        d.set(names(7000, 7002));
        assert!(old.cancel.load(Ordering::Relaxed));
        assert!(d.start().is_none());
        assert!(d.finish(old, vec![Ok(Some(5)); 2]));
        assert_eq!(d.index("file-7000"), None);
        let new = d.start().unwrap();
        assert!(d.finish(new, vec![Ok(Some(8)); 2]));
        assert_eq!(d.index("file-7000"), Some(8));
        d.clear();
        assert_eq!(d.index("file-7000"), None);
    }

    #[test]
    fn layout_can_reorder_names_without_losing_valid_cache_or_accepting_old_work() {
        let mut d = Demand::default();
        d.set(names(0, 2));
        let seed = d.start().unwrap();
        assert!(d.finish(seed, vec![Ok(Some(5)); 2]));
        d.set(names(0, 3));
        let old = d.start().unwrap();
        d.pause();
        d.set(names(0, 3).into_iter().rev().collect());
        assert!(old.cancel.load(Ordering::Relaxed));
        assert!(d.start().is_none());
        assert_eq!(d.index("file-0"), Some(5));
        assert!(d.finish(old, vec![Ok(Some(1)); 1]));
        assert_eq!(d.index("file-2"), None);
        let fresh = d.start().unwrap();
        assert_eq!(fresh.names, names(2, 3));
        d.set(Vec::new());
        assert!(fresh.cancel.load(Ordering::Relaxed));
        assert_eq!(d.index("file-0"), None);
        assert!(!d.finish(fresh, vec![]));
    }

    #[test]
    fn refresh_deadline_during_layout_change_is_not_lost() {
        let mut d = Demand::default();
        d.set(names(0, 2));
        let initial = d.start().unwrap();
        assert!(d.finish(initial, vec![Ok(Some(1)); 2]));
        d.watched(Some(&keys(&["file-0"])), &keys(&[]));
        d.pause();
        d.ready_refresh();
        d.set(names(0, 2));
        let refresh = d.start().unwrap();
        assert_eq!(refresh.names, names(0, 1));
        assert!(d.finish(refresh, vec![Ok(Some(7))]));
        assert_eq!(d.index("file-0"), Some(7));
    }

    #[test]
    fn replacement_during_layout_change_invalidates_cached_badge() {
        let mut d = Demand::default();
        d.set(names(0, 2));
        let initial = d.start().unwrap();
        assert!(d.finish(initial, vec![Ok(Some(1)); 2]));
        d.pause();
        let change = keys(&["file-0"]);
        assert!(d.watched(Some(&change), &change));
        d.set(names(0, 2));
        assert_eq!(d.index("file-0"), None);
        assert_eq!(d.index("file-1"), Some(1));
        assert_eq!(d.start().unwrap().names, names(0, 1));
    }

    #[test]
    fn drop_cancels_worker_and_clearing_does_not_restart_empty_demand() {
        let mut d = Demand::default();
        d.set(names(0, 2));
        let a = d.start().unwrap();
        d.clear();
        assert!(!d.finish(a, vec![Ok(Some(2)); 2]));
        assert!(d.start().is_none());
        d.set(names(0, 2));
        let b = d.start().unwrap();
        drop(d);
        assert!(b.cancel.load(Ordering::Relaxed));
    }
}
