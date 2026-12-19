//! Placement of transient windows on a single monitor, in physical pixels.
//! Pass MONITORINFO.rcWork, not the virtual desktop or full monitor bounds.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorkArea {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl WorkArea {
    /// Restore a saved origin, or anchor at the lower right. Dimensions and
    /// offsets must already use the target monitor's DPI. Invalid bounds
    /// indicate a disconnected monitor and require a new monitor lookup.
    pub fn popup(
        self,
        origin: Option<(i32, i32)>,
        size: (i32, i32),
        margin: i32,
    ) -> Option<Placement> {
        let width = self.right.checked_sub(self.left)?.min(size.0);
        let height = self.bottom.checked_sub(self.top)?.min(size.1);
        if width <= 0 || height <= 0 {
            return None;
        }
        let max_x = self.right - width;
        let max_y = self.bottom - height;
        let gap = margin.max(0);
        let (x, y) = origin.unwrap_or((max_x.saturating_sub(gap), max_y.saturating_sub(gap)));
        Some(Placement {
            x: x.clamp(self.left, max_x),
            y: y.clamp(self.top, max_y),
            width,
            height,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: WorkArea = WorkArea {
        left: -1920,
        top: -50,
        right: 0,
        bottom: 990,
    };

    #[test]
    fn keeps_an_offset_from_the_taskbar_at_each_scale() {
        for dpi in [96, 120, 144, 192] {
            let px = |dip| dip * dpi / 96;
            let size = (px(420), px(444));
            let p = AREA.popup(None, size, px(16)).unwrap();
            assert_eq!(p.x + p.width, -px(16));
            assert_eq!(p.y + p.height, 990 - px(16));
        }
    }

    #[test]
    fn saved_positions_are_clamped_after_a_display_change() {
        let p = AREA.popup(Some((500, -100)), (420, 444), 16).unwrap();
        assert_eq!((p.x, p.y), (-420, -50));
        let p = AREA.popup(None, (2100, 1300), 16).unwrap();
        assert_eq!((p.x, p.y, p.width, p.height), (-1920, -50, 1920, 1040));
        assert_eq!(AREA.popup(None, (0, 20), 0), None);
        let missing = WorkArea {
            right: -2000,
            ..AREA
        };
        assert_eq!(missing.popup(None, (420, 444), 0), None);
    }
}
