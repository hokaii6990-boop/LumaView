//! Shared physical-pixel layout rules for painting, image transforms, and thumbnail loading.

pub const EDITOR_TOP: f32 = 46.0;
pub const EDITOR_BOTTOM: f32 = 98.;

pub const LIST_WIDTH: f32 = 252.;
pub const LIST_ROW: f32 = 38.;
pub const LIST_TOP: f32 = 56.;
pub const LIST_INSET: f32 = LIST_WIDTH + 12.;

#[derive(Clone, Copy)]
pub struct ObjectList {
    pub left: f32,
    pub rows: usize,
    pub height: f32,
    pub docked: bool,
}

impl ObjectList {
    pub fn layout(w: f32, h: f32, count: usize) -> Self {
        let docked = w >= 560. && h >= 380.;
        let bottom = if docked { EDITOR_BOTTOM + 8. } else { 10. };
        let room = ((h - LIST_TOP - bottom - 92.) / LIST_ROW).floor().max(1.) as usize;
        let rows = room.min(count.max(1));
        Self {
            left: w - LIST_INSET,
            rows,
            height: 92. + rows as f32 * LIST_ROW,
            docked,
        }
    }
    pub fn contains(self, x: f32, y: f32) -> bool {
        (self.left..=self.left + LIST_WIDTH).contains(&x)
            && (LIST_TOP..=LIST_TOP + self.height).contains(&y)
    }
}

pub fn dock_count(width: f32) -> usize {
    if width >= 580. {
        13
    } else {
        (((width - 36.) / 40.).floor() as usize).clamp(4, 12) - 1
    }
}
pub const FILMSTRIP_TOP: f32 = 58.0;
pub const FILMSTRIP_BOTTOM: f32 = 12.0;
pub const FILMSTRIP_GAP: f32 = 8.0;

pub fn filmstrip_width(w: f32, scale: f32) -> f32 {
    (108.0 * scale).min((w * 0.30).max(72.0 * scale))
}

pub fn filmstrip_thumb_height(w: f32, scale: f32) -> f32 {
    ((filmstrip_width(w, scale) - 16.0 * scale) * 0.66).clamp(42.0 * scale, 62.0 * scale)
}

pub fn filmstrip_capacity(w: f32, h: f32, scale: f32) -> usize {
    let available = h - (FILMSTRIP_TOP + FILMSTRIP_BOTTOM) * scale;
    let stride = filmstrip_thumb_height(w, scale) + FILMSTRIP_GAP * scale;
    ((available + FILMSTRIP_GAP * scale) / stride)
        .floor()
        .max(1.0) as usize
}

pub fn filmstrip_range(total: usize, current: usize, capacity: usize) -> std::ops::Range<usize> {
    let count = capacity.max(1).min(total);
    let start = current
        .min(total.saturating_sub(1))
        .saturating_sub(count / 2)
        .min(total.saturating_sub(count));
    start..start + count
}

pub fn image_viewport(
    w: f32,
    h: f32,
    scale: f32,
    editing: bool,
    filmstrip: bool,
) -> (f32, f32, f32, f32) {
    if editing {
        (0., EDITOR_TOP * scale, w, h - EDITOR_BOTTOM * scale)
    } else if filmstrip && !editing {
        (filmstrip_width(w, scale), 0.0, w, h)
    } else {
        (0.0, 0.0, w, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_keeps_canvas_and_dock_clear() {
        for s in [1., 1.25, 1.5, 2., 3.] {
            for (w, h) in [(360., 260.), (580., 400.), (720., 540.), (1280., 800.)] {
                let (l, t, r, b) = image_viewport(w * s, h * s, s, true, true);
                assert_eq!((l, r), (0., w * s));
                assert!(t >= 46. * s && b > t && b <= h * s - 96. * s);
                let count = dock_count(w);
                assert!((count + (count < 13) as usize) as f32 * 40. + 24. <= w);
            }
        }
    }

    #[test]
    fn review_rail_preserves_a_positive_canvas() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for width in [360.0, 520.0, 1120.0] {
                let (l, _, r, _) = image_viewport(width * scale, 740.0 * scale, scale, false, true);
                assert!(l >= 72.0 * scale);
                assert!(r - l >= 252.0 * scale);
            }
        }
    }

    #[test]
    fn loaded_thumbnails_exactly_match_visible_slots() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for height in [260.0, 540.0, 740.0, 1080.0, 2160.0] {
                let w = 1120.0 * scale;
                let h = height * scale;
                let count = filmstrip_capacity(w, h, scale);
                let thumb = filmstrip_thumb_height(w, scale);
                let bottom = FILMSTRIP_TOP * scale + count as f32 * (thumb + FILMSTRIP_GAP * scale)
                    - FILMSTRIP_GAP * scale;
                assert!(bottom <= h - FILMSTRIP_BOTTOM * scale + 0.01);
                assert!(bottom + thumb + FILMSTRIP_GAP * scale > h - FILMSTRIP_BOTTOM * scale);
            }
        }
    }

    #[test]
    fn review_range_includes_current_photo_at_every_position() {
        for total in [1, 2, 5, 30, 200] {
            for capacity in [1, 3, 9, 30] {
                for current in 0..total {
                    let range = filmstrip_range(total, current, capacity);
                    assert!(range.contains(&current));
                    assert!(range.end <= total);
                    assert_eq!(range.len(), capacity.min(total));
                }
            }
        }
        assert!(filmstrip_range(0, 0, 5).is_empty());
    }
}
