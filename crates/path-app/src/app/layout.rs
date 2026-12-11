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
    pub columns: FileColumns,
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
            columns: FileColumns::for_width(list_width),
        }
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
