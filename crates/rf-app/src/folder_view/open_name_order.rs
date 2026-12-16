//! Extend a known complete path-name order with strictly new entries. No Entry copies.
use rf_core::{Entry, sort::{SortKey, SortSpec}};
use std::cmp::Ordering;

/// The caller proves this is the same sort and entry generation, and that only a suffix
/// was appended. Keep today's unstable full-sort behavior when displayed names tie.
pub(super) fn extend_name_order(entries: &[Entry], known: &[u32], sort: SortSpec) -> Option<Vec<u32>> {
    let n = known.len();
    let extra = entries.len().checked_sub(n)?;
    if sort.key != SortKey::Name || n < 512 || extra == 0 || extra > n {
        return None;
    }
    let entry = |i: u32| &entries[i as usize];
    let duplicate_shown = |s: &[u32]| s.windows(2).any(|p| entry(p[0]).shown() == entry(p[1]).shown());
    if duplicate_shown(known) {
        return None;
    }
    let mut tail: Vec<u32> = (u32::try_from(n).ok()?..u32::try_from(entries.len()).ok()?).collect();
    sort.sort_indices(entries, &mut tail);
    if duplicate_shown(&tail) {
        return None;
    }
    let cmp = |a, b| sort.compare(entry(a), entry(b));
    let mut out = Vec::with_capacity(entries.len());
    if cmp(*known.last()?, tail[0]) == Ordering::Less {
        out.extend_from_slice(known);
        out.extend_from_slice(&tail);
        return Some(out);
    }
    if cmp(*tail.last()?, known[0]) == Ordering::Less {
        out.extend_from_slice(&tail);
        out.extend_from_slice(known);
        return Some(out);
    }
    let (mut a, mut b) = (0, 0);
    while a < n && b < tail.len() {
        match cmp(known[a], tail[b]) {
            Ordering::Less => {
                out.push(known[a]);
                a += 1;
            }
            Ordering::Greater => {
                out.push(tail[b]);
                b += 1;
            }
            Ordering::Equal => return None,
        }
    }
    out.extend_from_slice(&known[a..]);
    out.extend_from_slice(&tail[b..]);
    Some(out)
}


#[cfg(test)]
mod tests {
    use super::*;
    use rf_core::{attrs, EntryKind, sort::SortDir};

    fn entries(n: usize) -> Vec<Entry> {
        (0..n).map(|i| {
            let forms = ["file", "Cafe\u{301}", "Café", "Снимок", "履歴", "İçerik", "foo 01"];
            let k = if i % 19 == 0 { EntryKind::Dir } else { EntryKind::File };
            let attr = if i % 23 == 0 { attrs::HIDDEN } else { 0 };
            Entry::new(&format!("{} {}-{}.txt", forms[i % forms.len()], i % 61, i), k, i as u64, i as i64, 4, attr)
        }).collect()
    }
    fn full(e: &[Entry], s: SortSpec) -> Vec<u32> {
        let mut v=(0..e.len() as u32).collect::<Vec<_>>();
        s.sort_indices(e, &mut v);
        v
    }

    #[test]
    fn exact_prefix_and_filtered_order_for_all_name_sort_directions() {
        let mut e = entries(2_093);
        // Keep the input order independent of the sort.
        for i in 0..e.len() {
            let j = (i * 1417 + 37) % e.len();
            e.swap(i, j);
        }
        for dir in [SortDir::Asc, SortDir::Desc] {
            for (dirs_first, files_first) in [(true, false), (false, true), (false, false)] {
                let s = SortSpec { key: SortKey::Name, dir, dirs_first, files_first };
                let sizes = [512, 650, 1024, 1536, 2048, e.len()];
                let mut known = full(&e[..sizes[0]], s);
                for size in sizes.into_iter().skip(1) {
                    let merged = extend_name_order(&e[..size], &known, s).unwrap();
                    let expected = full(&e[..size], s);
                    assert_eq!(merged, expected);
                    let visible = |xx: &[u32]| xx.iter().copied().filter(|&i| !e[i as usize].is_hidden() && e[i as usize].shown().contains('1')).collect::<Vec<_>>();
                    assert_eq!(visible(&merged), visible(&expected));
                    known = merged;
                }
            }
        }
    }

    #[test]
    fn same_localized_label_on_different_records_uses_the_old_sort() {
        let s = SortSpec::default();
        for (one,two) in [(1,2),(601,602),(1,601)] {
            let mut x = entries(760);
            x[one].label = Some("Изображения".into());
            x[two].label = Some("Изображения".into());
            assert!(extend_name_order(&x, &full(&x[..512], s), s).is_none());
        }
    }

    #[test]
    fn no_first_batch_wide_burst_or_other_sort_keys_take_the_new_route() {
        let s = SortSpec::default();
        let e = entries(1200);
        let same = full(&e[..512],s);
        assert!(extend_name_order(&e[..512], &[], s).is_none());
        assert!(extend_name_order(&e[..512], &same, s).is_none());
        assert!(extend_name_order(&e, &same, s).is_none());
        let size = SortSpec{key:SortKey::Size,..s};
        assert!(extend_name_order(&e[..768], &full(&e[..512],size), size).is_none());
    }
}
