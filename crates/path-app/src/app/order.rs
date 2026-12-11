use native_fs::{Entry, NameFilter};
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, path::Path};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum SortColumn {
    #[default]
    Name,
    Modified,
    Kind,
    Size,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub(super) struct Sort {
    pub column: SortColumn,
    pub descending: bool,
}

impl Sort {
    pub fn click(self, column: SortColumn) -> Self {
        let descending = if self.column == column {
            !self.descending
        } else {
            matches!(column, SortColumn::Modified | SortColumn::Size)
        };
        Self { column, descending }
    }
}

/// Entries arrive in the SDK's natural name order, directories first.
pub(super) fn visible_order(rows: &[Entry], query: &str, hidden: bool, sort: Sort) -> Vec<usize> {
    let filter = NameFilter::new(query, hidden);
    let mut visible: Vec<_> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| filter.accepts(entry).then_some(index))
        .collect();
    match sort.column {
        SortColumn::Name if sort.descending => {
            let first_file = visible.partition_point(|&index| rows[index].is_dir());
            visible[..first_file].reverse();
            visible[first_file..].reverse();
        }
        SortColumn::Name => {}
        SortColumn::Modified => sort_by(rows, &mut visible, sort, |entry| entry.modified),
        SortColumn::Size => sort_by(rows, &mut visible, sort, |entry| entry.size),
        SortColumn::Kind => sort_by(rows, &mut visible, sort, |entry| {
            Some(
                Path::new(&entry.name)
                    .extension()?
                    .to_string_lossy()
                    .to_lowercase(),
            )
        }),
    }
    visible
}

fn sort_by<T: Ord>(
    rows: &[Entry],
    visible: &mut [usize],
    sort: Sort,
    key: impl Fn(&Entry) -> Option<T>,
) {
    visible.sort_by_cached_key(|&index| {
        let entry = &rows[index];
        (
            !entry.is_dir(),
            Directed {
                value: key(entry),
                descending: sort.descending,
            },
        )
    });
}

#[derive(PartialEq, Eq)]
struct Directed<T> {
    value: Option<T>,
    descending: bool,
}

impl<T: Ord> Ord for Directed<T> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.descending
            .cmp(&other.descending)
            .then_with(|| match (&self.value, &other.value) {
                (Some(left), Some(right)) if self.descending => right.cmp(left),
                (Some(left), Some(right)) => left.cmp(right),
                _ => self.value.is_none().cmp(&other.value.is_none()),
            })
    }
}

impl<T: Ord> PartialOrd for Directed<T> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
