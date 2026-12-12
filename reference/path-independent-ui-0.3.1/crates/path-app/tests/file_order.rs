#[path = "../src/app/order.rs"]
mod order;

use native_fs::Entry;
use order::{Sort, SortColumn, visible_order};

fn rows() -> Vec<Entry> {
    let dir = tempfile::tempdir().unwrap();
    for (name, bytes) in [("file10.txt", 8), ("file2.txt", 1), ("notes.md", 2)] {
        std::fs::write(dir.path().join(name), vec![0; bytes]).unwrap();
    }
    std::fs::create_dir(dir.path().join("Archive")).unwrap();
    let mut rows = Vec::new();
    native_fs::scan(dir.path(), 256, || false, |batch| rows.extend(batch)).unwrap();
    native_fs::sort_by_name(&mut rows);
    rows
}

fn names(rows: &[Entry], query: &str, sort: Sort) -> Vec<String> {
    visible_order(rows, query, false, sort)
        .into_iter()
        .map(|index| rows[index].display_name().into_owned())
        .collect()
}

#[test]
fn name_direction_keeps_folders_first_and_orders_numbers_naturally() {
    let rows = rows();
    assert_eq!(
        names(&rows, "", Sort::default()),
        ["Archive", "file2.txt", "file10.txt", "notes.md"]
    );
    assert_eq!(
        names(&rows, "", Sort::default().click(SortColumn::Name)),
        ["Archive", "notes.md", "file10.txt", "file2.txt"]
    );
}

#[test]
fn selecting_size_starts_biggest_first_and_filters_the_current_folder() {
    let rows = rows();
    let sort = Sort::default().click(SortColumn::Size);
    assert_eq!(
        names(&rows, "", sort),
        ["Archive", "file10.txt", "notes.md", "file2.txt"]
    );
    assert_eq!(
        names(&rows, "ext:txt", sort.click(SortColumn::Size)),
        ["file2.txt", "file10.txt"]
    );
    assert_eq!(
        names(&rows, "", sort.click(SortColumn::Kind)),
        ["Archive", "notes.md", "file2.txt", "file10.txt"]
    );
}
