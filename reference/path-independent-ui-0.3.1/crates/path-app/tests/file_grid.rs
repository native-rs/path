#[path = "../src/app/layout.rs"]
#[expect(
    dead_code,
    reason = "The executable also uses details and popup layouts"
)]
mod layout;

use layout::GridLayout;

#[test]
fn rows_cover_every_file_once_and_keep_the_final_partial_row() {
    let grid = GridLayout::new(442., 128.);
    assert_eq!(grid.columns, 3);
    assert_eq!(grid.rows(8), 3);
    assert_eq!(grid.entries(1, 8), 3..6);
    assert_eq!(grid.entries(2, 8), 6..8);
    assert_eq!(grid.row_for(7), 2);
}

#[test]
fn a_narrow_pane_never_clips_the_single_tile() {
    let grid = GridLayout::new(78., 152.);
    assert_eq!(grid.columns, 1);
    assert_eq!(grid.tile_width, 62.);
    assert_eq!(grid.entries(0, 0), 0..0);
}

#[test]
fn standard_grid_fits_nine_columns_without_crowding_the_artwork() {
    let grid = GridLayout::new(1200., 124.);
    assert_eq!(grid.columns, 9);
    assert_eq!(grid.artwork_size(), 96.);
    assert_eq!(grid.row_height(), 150.);
}
