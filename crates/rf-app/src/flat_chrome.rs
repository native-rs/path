#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BandSizes {
    pub tabs: u8,
    pub address: u8,
    pub commands: u8,
}

pub(crate) const fn band_sizes(compact: bool, commands: u8) -> BandSizes {
    let standard = if compact {
        BandSizes { tabs: 32, address: 40, commands: 38 }
    } else {
        BandSizes { tabs: 44, address: 48, commands: 42 }
    };
    if commands != 0 {
        BandSizes { commands, ..standard }
    } else {
        standard
    }
}

pub(crate) const fn lenses_enabled(glass: bool, flat: bool) -> bool {
    glass && !flat
}

pub(crate) const fn surface_alpha(solid: bool) -> f32 {
    if solid { 1. } else { 0.72 }
}

/// Keep the click outside the menu, and choose its side from viewport space rather than its contents.
pub(crate) fn context_menu_y(anchor: f32, top: f32, bottom: f32, height: f32, room_for_rows: f32) -> (f32, f32) {
    const GAP: f32 = 4.;
    if bottom - top <= GAP {
        return (top, height.min((bottom - top).max(0.)));
    }
    let anchor = anchor.clamp(top, bottom);
    let below_top = (anchor + GAP).min(bottom);
    let above_bottom = (anchor - GAP).max(top);
    let below = bottom - below_top;
    let above = above_bottom - top;
    if below < room_for_rows && below < above {
        let fit = height.min(above);
        (above_bottom - fit, fit)
    } else {
        (below_top, height.min(below))
    }
}
