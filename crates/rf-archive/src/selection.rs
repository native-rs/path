//! Selection statistics from an archive directory listing. No extraction or filesystem reads.
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use super::ArchiveEntry;

#[derive(Default, Debug)]
pub struct Counts {
    pub bytes: u64,
    pub files: usize,
    /// Includes the selected directories themselves.
    pub dirs: usize,
    pub selected_files: usize,
    pub selected_dirs: usize,
    /// The timestamp of an explicit entry, meaningful for a single selected item.
    pub modified_ms: i64,
}

/// Count each visible member once, including directories implied by descendant names.
/// Roots are archive-relative names with forward slashes, as used in the browser.
pub fn count_members(entries: &[ArchiveEntry], roots: &HashSet<String>) -> Counts {
    let mut dirs = HashSet::new();
    let mut files = HashMap::new();
    let mut counts = Counts::default();
    for entry in entries {
        let path: Cow<'_, str> = if entry.path.contains('\\') {
            Cow::Owned(entry.path.replace('\\', "/"))
        } else {
            Cow::Borrowed(&entry.path)
        };
        let name = path.trim_matches('/');
        // Borrow keys from the shared listing in the ordinary forward-slash case.
        let key = |segment: &str| match &path {
            Cow::Borrowed(raw) => Cow::Borrowed(&raw.trim_matches('/')[..segment.len()]),
            Cow::Owned(_) => Cow::Owned(segment.to_owned()),
        };
        let mut included = false;
        for (sep, _) in name.match_indices('/') {
            let ancestor = &name[..sep];
            included |= roots.contains(ancestor);
            if included && !dirs.contains(ancestor) {
                dirs.insert(key(ancestor));
            }
        }
        let selected = roots.contains(name);
        if !selected && !included { continue; }
        if selected { counts.modified_ms = entry.modified_ms; }
        if entry.is_dir {
            dirs.insert(key(name));
        } else {
            files.insert(key(name), entry.size);
        }
    }
    counts.selected_dirs = roots.iter().filter(|p| dirs.contains(p.as_str())).count();
    counts.selected_files = roots.iter().filter(|p| files.contains_key(p.as_str())).count();
    counts.dirs = dirs.len();
    counts.files = files.len();
    counts.bytes = files.values().fold(0u64, |sum, &size| sum.saturating_add(size));
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, size: u64) -> ArchiveEntry {
        ArchiveEntry { path: name.into(), size, packed: 0, is_dir: name.ends_with('/'), modified_ms: 123, encrypted: false }
    }

    #[test]
    fn implied_and_explicit_folders_and_overlapping_selection() {
        let entries = [
            entry("Docs/Nested/file", 4000), entry("Docs/Empty/", 0),
            entry("Docs2/other", 85), entry(r"Docs\Nested\second", 96),
        ];
        let roots = HashSet::from(["Docs".into(), "Docs/Nested/file".into()]);
        let counts = count_members(&entries, &roots);
        assert_eq!((counts.files, counts.dirs, counts.bytes), (2, 3, 4096));
        assert_eq!((counts.selected_files, counts.selected_dirs), (1, 1));
    }

    #[test]
    fn repeated_member_uses_the_last_visible_record_and_marks_missing_roots() {
        let entries = [entry("file", 3), entry("file", 5), entry("Empty/", 0)];
        let roots = HashSet::from(["file".into(), "Empty".into(), "absent".into()]);
        let counts = count_members(&entries, &roots);
        assert_eq!((counts.files, counts.dirs, counts.bytes), (1, 1, 5));
        assert_eq!((counts.selected_files, counts.selected_dirs), (1, 1));
    }
}
