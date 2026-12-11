#[path = "../src/app/layout.rs"]
mod layout;

use layout::FileLayout;

#[test]
fn narrow_window_prioritizes_names_and_hides_inspector() {
    let layout = FileLayout::new(680., 318., Some(420.));
    assert_eq!(layout.sidebar, 218.);
    assert_eq!(layout.inspector, None);
    assert!(layout.columns.modified);
    assert!(!layout.columns.kind);
    assert!(layout.columns.size);
}

#[test]
fn normal_window_keeps_all_columns_and_both_panes() {
    let layout = FileLayout::new(1120., 228., Some(248.));
    assert_eq!(layout.sidebar, 228.);
    assert_eq!(layout.inspector, Some(248.));
    assert!(layout.columns.modified && layout.columns.kind && layout.columns.size);
}

#[test]
fn inspector_is_retained_at_its_preferred_width_after_enlarging() {
    assert_eq!(FileLayout::new(720., 200., Some(320.)).inspector, None);
    assert_eq!(FileLayout::new(1280., 200., Some(320.)).inspector, Some(320.));
    assert_eq!(FileLayout::new(1280., 200., None).inspector, None);
}
