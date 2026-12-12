const SPLITTER: f32 = 6.;
const MIN_INSPECTOR: f32 = 176.;
const MIN_LIST_WITH_INSPECTOR: f32 = 540.;

#[derive(Clone, Copy)]
pub(super) struct FileColumns {
    pub modified: bool,
    pub kind: bool,
    pub size: bool,
}

impl FileColumns {
    pub fn for_width(width: f32) -> Self {
        Self {
            modified: width >= 360.,
            kind: width >= 540.,
            size: width >= 250.,
        }
    }
}

pub(super) struct FileLayout {
    pub sidebar: f32,
    pub inspector: Option<f32>,
    pub list_width: f32,
}

impl FileLayout {
    pub fn new(viewport: f32, sidebar: f32, inspector: Option<f32>) -> Self {
        let sidebar = sidebar.min((viewport * 0.32).round().max(170.));
        let mut list_width = viewport - sidebar - SPLITTER;
        let inspector = inspector
            .map(|width| width.min(list_width - SPLITTER - MIN_LIST_WITH_INSPECTOR))
            .filter(|&width| width >= MIN_INSPECTOR);
        if let Some(width) = inspector {
            list_width -= width + SPLITTER;
        }
        Self {
            sidebar,
            inspector,
            list_width,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct GridLayout {
    pub columns: usize,
    pub tile_width: f32,
}

impl GridLayout {
    pub const GAP: f32 = 4.;

    pub fn new(width: f32, preferred: f32) -> Self {
        let available = (width - 16.).max(0.);
        let tile_width = preferred.min(available);
        let columns = ((available + Self::GAP) / (preferred + Self::GAP))
            .floor()
            .max(1.) as usize;
        Self {
            columns,
            tile_width,
        }
    }

    pub fn rows(self, files: usize) -> usize {
        files.div_ceil(self.columns)
    }

    pub fn entries(self, row: usize, files: usize) -> Range<usize> {
        let start = row.saturating_mul(self.columns).min(files);
        start..start.saturating_add(self.columns).min(files)
    }

    pub fn row_for(self, item: usize) -> usize {
        item / self.columns
    }

    pub fn artwork_size(self) -> f32 {
        (self.tile_width - 28.).clamp(16., 140.)
    }

    pub fn row_height(self) -> f32 {
        self.artwork_size() + 54.
    }
}

pub(super) fn popup_origin(
    cursor: (f32, f32),
    popup: (f32, f32),
    window: (f32, f32),
) -> (f32, f32) {
    const GAP: f32 = 4.;
    const EDGE: f32 = 8.;
    let rightmost = (window.0 - popup.0 - EDGE).max(EDGE);
    let lowest = (window.1 - popup.1 - EDGE).max(EDGE);
    let below = cursor.1 + GAP;
    let top = if below <= lowest {
        below
    } else {
        cursor.1 - popup.1 - GAP
    };
    (cursor.0.clamp(EDGE, rightmost), top.clamp(EDGE, lowest))
}
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum FileView {
    #[default]
    Details,
    Grid,
}

impl FileView {
    pub fn toggled(self) -> Self {
        match self {
            Self::Details => Self::Grid,
            Self::Grid => Self::Details,
        }
    }

    pub fn grid(self, width: f32, tile_width: f32) -> Option<GridLayout> {
        (self == Self::Grid).then(|| GridLayout::new(width, tile_width))
    }
}
