//! Ordered delivery for ordinary folder navigation. The listing thread owns the only
//! complete working set. Messages contain new entries in enumeration order, never a
//! replacement list: entry IDs already used for selection remain stable.

use super::{Entry, Filter, GroupBy, SortKey, SortSpec, SortThen, View, compute_view};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) const BATCH: usize = 512;
pub(super) const ORDER_LIMIT: usize = 20_000;
const MAX_DELTA: usize = 16 * BATCH;
const MIN_INTERVAL: Duration = Duration::from_millis(48);

/// Size can change when a directory walk returns. Ranks, property columns and groups
/// can depend on UI-owned data. Keep those, and multi-key sorts, on the old path.
pub(super) fn supported(sort: SortSpec, group: GroupBy, then: SortThen, property: bool) -> bool {
    !property && group == GroupBy::None && then.is_empty() && matches!(sort.key, SortKey::Name | SortKey::Modified | SortKey::Created | SortKey::Type)
}

pub(super) struct Delivery {
    pub(super) delta: Vec<Entry>,
    pub(super) order: Option<View>,
    pub(super) finished: Option<Result<usize, String>>,
    // The single producer only grants another credit when the receiver drops this one.
    _credit: Arc<()>,
}

pub(super) struct Publisher<'a> {
    all: Vec<Entry>,
    sent: usize,
    last: Option<Instant>,
    credit: Arc<()>,
    filter: &'a Filter,
    sort: SortSpec,
}

impl<'a> Publisher<'a> {
    pub(super) fn new(filter: &'a Filter, sort: SortSpec) -> Self {
        Self {
            all: Vec::new(),
            sent: 0,
            last: None,
            credit: Arc::new(()),
            filter,
            sort,
        }
    }

    fn order(&self, len: usize) -> View {
        compute_view(&self.all[..len], self.filter, self.sort, SortThen::NONE, GroupBy::None, None)
    }

    pub(super) fn push(&mut self, batch: Vec<Entry>, clock: impl Fn() -> Instant) -> Option<Delivery> {
        let short = batch.len() < BATCH;
        self.all.extend(batch);
        // list_dir emits a short batch only after closing the find handle. Send that
        // tail with the final order, not as a second redraw for a small directory.
        if short {
            return None;
        }
        let first = self.last.is_none();
        if self.last.is_some_and(|last| clock().saturating_duration_since(last) < MIN_INTERVAL) || Arc::get_mut(&mut self.credit).is_none() {
            return None;
        }
        // Never delay the first 512 for a worker sort. Over the threshold retain
        // Path's append-then-final-sort behaviour, but still coalesce messages.
        // A slow consumer might have missed many batches. Bound each interim copy
        // and order only the matching prefix. No queued backlog of old snapshots.
        let end = self.all.len().min(self.sent + MAX_DELTA);
        let order = (!first && end <= ORDER_LIMIT).then(|| self.order(end));
        let delta = self.all[self.sent..end].to_vec();
        self.sent = end;
        // Sorting a costly prefix must not consume the next cooldown.
        self.last = Some(clock());
        Some(Delivery {
            delta,
            order,
            finished: None,
            _credit: self.credit.clone(),
        })
    }

    /// The last packet is unconditional, even when a progress packet is still in
    /// flight or listing ended with an error. Move the unseen tail; don't clone it.
    pub(super) fn finish(mut self, result: Result<usize, String>) -> Delivery {
        let order = self.order(self.all.len());
        let delta = if self.sent == 0 { self.all } else { self.all.split_off(self.sent) };
        Delivery {
            delta,
            order: Some(order),
            finished: Some(result),
            _credit: self.credit,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rf_core::{EntryKind, SortDir, entry::attrs};

    fn entries(start: usize, n: usize) -> Vec<Entry> {
        (start..start + n)
            .map(|i| {
                let name = format!("файл-{}.{}", 100_000 - i, if i % 2 == 0 { "txt" } else { "jpg" });
                let kind = if i % 11 == 0 { EntryKind::Dir } else { EntryKind::File };
                let attrs = if i % 7 == 0 { attrs::HIDDEN } else { 0 };
                let mut e = Entry::new(&name, kind, i as u64, (i % 23) as i64, (i % 29) as i64, attrs);
                if i % 19 == 0 {
                    e.label = Some("Документы".into());
                }
                e
            })
            .collect()
    }

    fn assert_order(view: &View, all: &[Entry], filter: &Filter, sort: SortSpec) {
        let expected = compute_view(all, filter, sort, SortThen::NONE, GroupBy::None, None);
        assert!(view.matches(all.len(), filter, sort, GroupBy::None, SortThen::NONE));
        assert_eq!(view.sorted, expected.sorted);
        assert_eq!(view.visible, expected.visible);
        assert!(view.rows.is_empty() && view.row_of_vi.is_empty());
    }

    #[test]
    fn immediate_first_then_one_credit_and_one_unconditional_terminal_tail() {
        let filter = Filter::default();
        let sort = SortSpec::default();
        let mut p = Publisher::new(&filter, sort);
        let now = Instant::now();
        let first = p.push(entries(0, BATCH), || now).unwrap();
        assert_eq!(first.delta.len(), BATCH);
        assert!(first.order.is_none() && first.finished.is_none());
        assert!(p.push(entries(BATCH, BATCH), || now + MIN_INTERVAL).is_none());
        let mut received = first.delta;
        drop(first._credit);
        let middle = p.push(entries(2 * BATCH, BATCH), || now + MIN_INTERVAL * 2).unwrap();
        assert_eq!(middle.delta.len(), 2 * BATCH);
        received.extend(middle.delta);
        assert_order(middle.order.as_ref().unwrap(), &received, &filter, sort);
        assert!(p.push(entries(3 * BATCH, BATCH), || now + MIN_INTERVAL * 3).is_none());
        assert!(p.push(entries(4 * BATCH, 7), || now + MIN_INTERVAL * 4).is_none());
        let terminal = p.finish(Ok(4 * BATCH + 7));
        assert_eq!(terminal.finished, Some(Ok(4 * BATCH + 7)));
        received.extend(terminal.delta);
        assert!(received.iter().enumerate().all(|(i, e)| e.size == i as u64));
        assert_order(terminal.order.as_ref().unwrap(), &received, &filter, sort);
    }

    #[test]
    fn cooldown_coalesces_fast_batches_even_when_the_ui_is_idle() {
        let filter = Filter::default();
        let mut p = Publisher::new(&filter, SortSpec::default());
        let now = Instant::now();
        assert!(p.push(entries(0, BATCH), || now).is_some());
        assert!(p.push(entries(BATCH, BATCH), || now + MIN_INTERVAL / 2).is_none());
        assert_eq!(p.push(entries(2 * BATCH, BATCH), || now + MIN_INTERVAL).unwrap().delta.len(), 2 * BATCH);
        let terminal = p.finish(Ok(3 * BATCH));
        assert!(terminal.delta.is_empty());
        assert_eq!(terminal.order.unwrap().len, 3 * BATCH);
    }

    #[test]
    fn cooldown_starts_after_preparation_even_on_an_expensive_prefix() {
        let filter = Filter::default();
        let mut p = Publisher::new(&filter, SortSpec::default());
        let t = Instant::now();
        assert!(p.push(entries(0, BATCH), || t).is_some());
        let finished = t + MIN_INTERVAL * 4;
        let clock = std::cell::Cell::new(t + MIN_INTERVAL);
        assert!(p.push(entries(BATCH, BATCH), || clock.replace(finished)).is_some());
        assert!(p.push(entries(2 * BATCH, BATCH), || finished + MIN_INTERVAL / 2).is_none());
        assert!(p.push(entries(3 * BATCH, BATCH), || finished + MIN_INTERVAL).is_some());
    }

    #[test]
    fn partial_orders_match_the_existing_sort_and_reject_a_changed_spec() {
        for key in [SortKey::Name, SortKey::Type, SortKey::Created, SortKey::Modified] {
            for dir in [SortDir::Asc, SortDir::Desc] {
                let filter = Filter {
                    query: "ext:txt".into(),
                    ..Default::default()
                };
                let sort = SortSpec {
                    key,
                    dir,
                    ..Default::default()
                };
                let mut p = Publisher::new(&filter, sort);
                let now = Instant::now();
                let mut received = p.push(entries(0, BATCH), || now).unwrap().delta;
                let next = p.push(entries(BATCH, BATCH), || now + MIN_INTERVAL).unwrap();
                received.extend(next.delta);
                let v = next.order.unwrap();
                assert_order(&v, &received, &filter, sort);
                let n = received.len();
                assert!(!v.matches(n - 1, &filter, sort, GroupBy::None, SortThen::NONE));
                assert!(!v.matches(n, &Filter::default(), sort, GroupBy::None, SortThen::NONE));
                assert!(!v.matches(n, &filter, sort.toggled(key), GroupBy::None, SortThen::NONE));
                assert!(!v.matches(n, &filter, sort, GroupBy::Tag, SortThen::NONE));
                let then = SortThen::from_list(key, &[(SortKey::Size, SortDir::Asc)]);
                assert!(!v.matches(n, &filter, sort, GroupBy::None, then));
            }
        }
    }

    #[test]
    fn small_empty_and_failed_listings_have_one_terminal_packet() {
        let filter = Filter::default();
        let sort = SortSpec::default();
        for (n, result) in [
            (0, Ok(0)),
            (0, Err("access denied".to_string())),
            (17, Ok(17)),
            (113, Err("read failed".to_string())),
        ] {
            let mut p = Publisher::new(&filter, sort);
            if n > 0 {
                assert!(p.push(entries(0, n), Instant::now).is_none());
            }
            let terminal = p.finish(result.clone());
            assert_eq!(terminal.finished, Some(result));
            assert_eq!(terminal.delta.len(), n);
            assert_order(terminal.order.as_ref().unwrap(), &terminal.delta, &filter, sort);
        }
    }

    #[test]
    fn beyond_the_prefix_limit_append_until_the_single_final_order() {
        let filter = Filter::default();
        let sort = SortSpec::default();
        let mut p = Publisher::new(&filter, sort);
        let now = Instant::now();
        let mut received = p.push(entries(0, BATCH), || now).unwrap().delta;
        for i in 1..39 {
            assert!(p.push(entries(i * BATCH, BATCH), || now).is_none());
        }
        for i in 1..=3 {
            let packet = p.push(entries((38 + i) * BATCH, BATCH), || now + MIN_INTERVAL * i as u32).unwrap();
            assert!(packet.delta.len() <= MAX_DELTA);
            received.extend(packet.delta);
            if i < 3 {
                assert_eq!(received.len(), BATCH + i * MAX_DELTA);
                assert_order(packet.order.as_ref().unwrap(), &received, &filter, sort);
            } else {
                assert!(received.len() > ORDER_LIMIT);
                assert!(packet.order.is_none());
            }
        }
        let terminal = p.finish(Ok(received.len()));
        assert_order(terminal.order.as_ref().unwrap(), &received, &filter, sort);
    }

    #[test]
    fn only_ungrouped_intrinsic_single_key_listings_are_eligible() {
        let sort = SortSpec::default();
        assert!(supported(sort, GroupBy::None, SortThen::NONE, false));
        for key in [SortKey::Tag, SortKey::Path, SortKey::Size, SortKey::Sync] {
            assert!(!supported(SortSpec { key, ..sort }, GroupBy::None, SortThen::NONE, false));
        }
        for g in [GroupBy::Tag, GroupBy::Property, GroupBy::Name, GroupBy::Size, GroupBy::Folder] {
            assert!(!supported(sort, g, SortThen::NONE, false));
        }
        assert!(!supported(sort, GroupBy::None, SortThen::NONE, true));
        let then = SortThen::from_list(SortKey::Name, &[(SortKey::Modified, SortDir::Desc)]);
        assert!(!supported(sort, GroupBy::None, then, false));
    }
}
