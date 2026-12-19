//! Streaming read-only walk. Directory iterators are kept only along the current path.
use std::{
    cmp::Reverse,
    collections::BinaryHeap,
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
const LIMIT: usize = 5000;
const DEPTH: usize = 128;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Row {
    pub bytes: u64,
    pub path: PathBuf,
    pub folder: bool,
}
#[derive(Default)]
pub struct Report {
    pub files: u64,
    pub skipped: u64,
    pub total: u64,
    pub matches: u64,
    pub rows: Vec<Row>,
}
fn redirected(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}
pub fn walk(
    root: &Path,
    query: Option<&str>,
    stop: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> io::Result<Report> {
    walk_stream(root, query, stop, |seen, bytes, child| {
        if child.is_none() {
            progress(seen, bytes);
        }
    })
}

/// A child event carries a direct child's final accessible size, never a partial subtree.
/// No follow-up stats, directory reads, global index, or raw-volume access.
pub fn walk_stream(
    root: &Path,
    query: Option<&str>,
    stop: &AtomicBool,
    mut progress: impl FnMut(u64, u64, Option<&Row>),
) -> io::Result<Report> {
    if redirected(&root.symlink_metadata()?) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut report = Report::default();
    let mut top = BinaryHeap::<Reverse<Row>>::new();
    let needle = query.map(|s| s.trim().to_lowercase());
    if needle.as_deref() == Some("") {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut stack = vec![(root.read_dir()?, None::<PathBuf>, 0u64)];
    let mut seen = 0u64;
    let mut publish = |row: Row| {
        top.push(Reverse(row));
        if top.len() > LIMIT {
            top.pop();
        }
    };
    while !stack.is_empty() {
        if stop.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let depth = stack.len();
        let Some(next) = stack.last_mut().unwrap().0.next() else {
            let (_, path, subtotal) = stack.pop().unwrap();
            if let Some(parent) = stack.last_mut() {
                parent.2 = parent.2.saturating_add(subtotal)
            }
            if let Some(path) = path {
                if needle.is_none() {
                    report.matches += 1;
                    let row = Row {
                        path,
                        bytes: subtotal,
                        folder: true,
                    };
                    progress(seen, report.total, Some(&row));
                    publish(row);
                }
            }
            continue;
        };
        seen += 1;
        if seen % 1024 == 0 {
            progress(seen, report.total, None)
        }
        let Ok(entry) = next else {
            report.skipped += 1;
            continue;
        };
        let Ok(kind) = entry.file_type() else {
            report.skipped += 1;
            continue;
        };
        if kind.is_symlink() || !(kind.is_dir() || kind.is_file()) {
            report.skipped += 1;
            continue;
        }
        let matched = needle.as_ref().is_some_and(|q| {
            entry
                .file_name()
                .to_string_lossy()
                .to_lowercase()
                .contains(q)
        });
        // A name search does not need metadata for every unrelated file.
        if needle.is_some() && !matched && kind.is_file() {
            report.files += 1;
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            report.skipped += 1;
            continue;
        };
        if redirected(&meta) {
            report.skipped += 1;
            continue;
        }
        let dir = meta.is_dir();
        if matched || (needle.is_none() && !dir && depth == 1) {
            report.matches += 1;
            let row = Row {
                bytes: if dir { 0 } else { meta.len() },
                path: entry.path(),
                folder: dir,
            };
            if needle.is_some() {
                if report.rows.len() < LIMIT {
                    report.rows.push(row)
                }
            } else {
                progress(seen, report.total.saturating_add(meta.len()), Some(&row));
                publish(row)
            }
        }
        if dir {
            if depth >= DEPTH {
                report.skipped += 1;
                continue;
            }
            match entry.path().read_dir() {
                Ok(rd) => stack.push((
                    rd,
                    (depth == 1 && needle.is_none()).then(|| entry.path()),
                    0,
                )),
                Err(_) => report.skipped += 1,
            }
        } else {
            report.files += 1;
            if needle.is_none() {
                report.total = report.total.saturating_add(meta.len());
                let frame = stack.last_mut().unwrap();
                frame.2 = frame.2.saturating_add(meta.len());
            }
        }
    }
    if needle.is_none() {
        report.rows = top
            .into_sorted_vec()
            .into_iter()
            .map(|Reverse(row)| row)
            .collect();
    } else {
        report.rows.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sums_by_direct_child_and_searches_unicode() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("a/b")).unwrap();
        for (f, n) in [("a/b/ТЕСТ.txt", 17), ("a/тест-2", 5), ("readme", 8)] {
            fs::write(d.path().join(f), vec![0; n]).unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(d.path(), d.path().join("a/cycle")).unwrap();
        let stop = AtomicBool::new(false);
        let r = walk(d.path(), None, &stop, |_, _| {}).unwrap();
        assert_eq!((r.total, r.files, r.rows.len()), (30, 3, 2));
        assert_eq!(r.rows[0].bytes, 22);
        let r = walk(d.path(), Some("тест"), &stop, |_, _| {}).unwrap();
        assert_eq!((r.matches, r.rows.len()), (2, 2));
        stop.store(true, Ordering::Relaxed);
        assert!(
            matches!(walk(d.path(),None,&stop,|_,_|{}),Err(e) if e.kind()==io::ErrorKind::Interrupted)
        );
    }
    #[test]
    fn bounded_report_keeps_largest() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..LIMIT + 2 {
            fs::write(d.path().join(i.to_string()), []).unwrap()
        }
        fs::write(d.path().join("heavy"), [42; 16]).unwrap();
        let stop = AtomicBool::new(false);
        for q in [None, Some("1")] {
            let now = std::time::Instant::now();
            let r = walk(d.path(), q, &stop, |_, _| {}).unwrap();
            println!("{q:?}: {} files, {}us", r.files, now.elapsed().as_micros());
            if q.is_none() {
                assert_eq!(r.rows.len(), LIMIT);
                assert_eq!(r.rows[0].bytes, 16);
                assert_eq!(r.matches, LIMIT as u64 + 3);
            }
        }
    }
}

#[cfg(test)]
mod early_child_tests {
    use super::*;
    #[test]
    fn early_child_uses_final_sizes_and_respects_cancellation() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        for (p, bytes) in [("a/one/i", 7), ("b/two", 11), ("loose", 13)] {
            let path = root.join(p);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, vec![0u8; bytes]).unwrap();
        }
        let cancel = AtomicBool::new(false);
        let mut announced = Vec::new();
        let report = walk_stream(root, None, &cancel, |_, _, child| {
            if let Some(row) = child {
                announced.push(row.clone());
            }
        })
        .unwrap();
        let first = announced[0].clone();
        announced.sort();
        let mut final_rows = report.rows.clone();
        final_rows.sort();
        assert_eq!(announced, final_rows);
        assert_eq!((report.total, report.files, report.skipped), (31, 3, 0));
        let mut delivered = 0;
        let result = walk_stream(root, None, &cancel, |_, _, child| {
            if let Some(row) = child {
                assert_eq!(*row, first);
                delivered += 1;
                cancel.store(true, Ordering::Relaxed);
            }
        });
        assert!(matches!(result,Err(error) if error.kind()==io::ErrorKind::Interrupted));
        assert_eq!(delivered, 1);
    }
}
