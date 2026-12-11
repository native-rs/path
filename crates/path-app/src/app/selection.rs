#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn select_range_toggle_and_select_all_keep_a_lead() {
        let names = ["Первый", "Б", "В", "Последний"].map(OsStr::new);
        let mut selection = Selection::default();
        selection.choose(1, names, SelectionMode::Replace);
        selection.choose(3, names, SelectionMode::Range);
        assert_eq!(selection.len(), 3);
        assert_eq!(selection.lead(), Some(names[3]));
        selection.choose(2, names, SelectionMode::Toggle);
        assert_eq!(selection.len(), 2);
        assert!(!selection.contains(names[2]));
        selection.all(names);
        assert_eq!(selection.len(), 4);
        selection.clear();
        assert_eq!(selection.lead(), None);
    }

    #[test]
    fn density_is_bounded_and_changes_both_icons_and_rows() {
        let regular = Density::default();
        let mut expanded = regular;
        let mut compact = regular;
        for _ in 0..20 {
            expanded = expanded.step(true);
            compact = compact.step(false);
        }
        assert!(expanded.row_height() > regular.row_height());
        assert!(regular.row_height() > compact.row_height());
        assert!(expanded.icon_size() > regular.icon_size());
        assert_eq!(expanded, expanded.step(true));
        assert_eq!(compact, compact.step(false));
    }
}
