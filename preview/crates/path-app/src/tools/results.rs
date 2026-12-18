//! A rendered result is actionable only while it still names the current file.
use super::scan::{Report, Row};
use std::path::Path;

pub(super) fn after_find_edit(
    report: &mut Report,
    root: Option<&Path>,
    query: &str,
) -> &'static str {
    // Drop the previous query's actions and count together, including on clear.
    *report = Report::default();
    if root.is_none() {
        "Выбери папку или диск"
    } else if query.trim().is_empty() {
        "Введи часть имени и нажми Enter"
    } else {
        "Enter · начать поиск"
    }
}

pub(super) fn current_row<'a>(
    report: &'a Report,
    index: usize,
    expected: &Path,
) -> Option<&'a Row> {
    report.rows.get(index).filter(|row| row.path == expected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::scan::walk;
    use std::{fs, sync::atomic::AtomicBool};

    #[test]
    fn edit_discards_shown_hits_until_the_new_query_is_submitted() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let old = root.join("Смета.txt");
        let new = root.join("Заказ.txt");
        fs::write(&old, []).unwrap();
        fs::write(&new, []).unwrap();
        let scan = |q| walk(root, Some(q), &AtomicBool::new(false), |_, _| {}).unwrap();
        let mut report = scan("смета");
        assert!(current_row(&report, 0, &old).is_some());
        assert_eq!(
            after_find_edit(&mut report, Some(root), "заказ"),
            "Enter · начать поиск"
        );
        assert_eq!(report.matches, 0);
        assert!(current_row(&report, 0, &old).is_none());
        report = scan("заказ");
        // Even a pending click from the old visual row 0 cannot operate on its replacement.
        assert!(current_row(&report, 0, &old).is_none());
        assert!(current_row(&report, 0, &new).is_some());
    }

    #[test]
    fn blank_query_and_missing_root_give_actionable_hints() {
        let mut report = Report::default();
        assert_eq!(
            after_find_edit(&mut report, Some(Path::new(".")), "  "),
            "Введи часть имени и нажми Enter"
        );
        assert_eq!(
            after_find_edit(&mut report, None, "заказ"),
            "Выбери папку или диск"
        );
    }
}
