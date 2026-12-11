#[path = "../src/app/panes.rs"]
#[expect(
    dead_code,
    reason = "The executable uses side labels and mutable lookup"
)]
mod panes;

use panes::{PaneSide, Panes, Tab, valid_transfer};
use std::path::{Path, PathBuf};

#[test]
fn each_side_keeps_its_own_history_when_the_active_side_changes() {
    let left = PathBuf::from(r"C:\Projects");
    let right = PathBuf::from(r"D:\Archive");
    let mut panes = Panes::new(Tab::new(left.clone()));
    assert!(!panes.activate(PaneSide::Right));
    panes.split(Tab::new(right.clone()));
    panes.active_mut().go(left.join("Path"));
    assert!(panes.activate(PaneSide::Right));
    panes.active_mut().go(right.join("2026"));
    assert!(panes.active_mut().step(-1));
    assert_eq!(panes.active().path(), right);
    assert!(panes.activate(PaneSide::Left));
    assert_eq!(panes.active().path(), left.join("Path"));
    assert!(!panes.active_mut().step(1));
}

#[test]
fn closing_the_other_side_keeps_the_current_folder() {
    let left = PathBuf::from(r"C:\Projects");
    let right = PathBuf::from(r"D:\Archive");
    let mut panes = Panes::new(Tab::new(left.clone()));
    panes.split(Tab::new(right.clone()));
    panes.activate(PaneSide::Right);
    panes.unsplit();
    assert_eq!(panes.active_side(), PaneSide::Left);
    assert_eq!(panes.active().path(), right);
    assert!(panes.get(PaneSide::Right).is_none());
}

#[test]
fn drag_rejects_the_source_and_descendants_and_accepts_a_peer_folder() {
    let files = [PathBuf::from(r"C:\Projects\Path")];
    assert!(!valid_transfer(&files, Path::new(r"c:\projects")));
    assert!(!valid_transfer(
        &files,
        Path::new(r"c:\projects\path\target")
    ));
    assert!(valid_transfer(&files, Path::new(r"D:\Archive")));
}
