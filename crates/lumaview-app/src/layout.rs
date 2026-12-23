//! Shared physical-pixel layout rules for painting, image transforms, and thumbnail loading.

pub const VIEWER_TOP: f32 = 38.;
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
pub const FILMSTRIP_TOP: f32 = VIEWER_TOP + 10.;
pub const FILMSTRIP_BOTTOM: f32 = 12.0;
pub const FILMSTRIP_GAP: f32 = 8.0;

pub fn filmstrip_width(w: f32, scale: f32, preferred: f32) -> f32 {
    let max = (w * 0.35).clamp(72. * scale, 280. * scale);
    (preferred * scale).max(72. * scale).min(max)
}

pub struct FilmstripLayout {
    pub thumb: f32,
    pub label: f32,
    pub stride: f32,
    pub capacity: usize,
}

impl FilmstripLayout {
    pub fn new(rail: f32, height: f32, scale: f32) -> Self {
        let available = height - (FILMSTRIP_TOP + FILMSTRIP_BOTTOM) * scale;
        let label = if rail >= 160. * scale {
            21. * scale
        } else {
            0.
        };
        let thumb = ((rail - 16. * scale) * (2. / 3.))
            .min(available - label)
            .max(1.);
        let gap = FILMSTRIP_GAP * scale;
        let stride = thumb + label + gap;
        let capacity = ((available + gap) / stride + 1e-4).floor().max(1.) as usize;
        Self {
            thumb,
            label,
            stride,
            capacity,
        }
    }
}

pub fn filmstrip_range(total: usize, current: usize, capacity: usize) -> std::ops::Range<usize> {
    let count = capacity.max(1).min(total);
    let start = current
        .min(total.saturating_sub(1))
        .saturating_sub(count / 2)
        .min(total.saturating_sub(count));
    start..start + count
}

pub fn filmstrip_window(total: usize, offset: f32, capacity: usize) -> std::ops::Range<usize> {
    let count = capacity.max(1).min(total);
    let max_start = total.saturating_sub(count);
    let start = (offset.round().max(0.0) as usize).min(max_start);
    start..start + count
}

/// Returns `(track_top, track_bottom, thumb_top, thumb_height)` when the
/// filmstrip has more items than fit on screen.
pub fn filmstrip_scrollbar(
    h: f32,
    s: f32,
    total: usize,
    offset: f32,
    capacity: usize,
) -> Option<(f32, f32, f32, f32)> {
    let cap = capacity.max(1);
    if total <= cap {
        return None;
    }
    let track_top = FILMSTRIP_TOP * s;
    let track_bottom = (h - FILMSTRIP_BOTTOM * s).max(track_top + 28.0 * s);
    let track_h = track_bottom - track_top;
    let max_offset = (total - cap) as f32;
    let thumb_h = (track_h * (cap as f32 / total as f32)).clamp(26.0 * s, track_h);
    let ratio = (offset / max_offset).clamp(0.0, 1.0);
    let thumb_top = track_top + (track_h - thumb_h) * ratio;
    Some((track_top, track_bottom, thumb_top, thumb_h))
}

/// Fit the image into the viewport with a symmetric margin, keeping it
/// vertically centered at full height while the top chrome floats over the canvas.
pub fn fit_image(
    viewport: (f32, f32, f32, f32),
    image: (f32, f32),
    scale: f32,
    fit_small: bool,
) -> (f32, f32) {
    let (l, t, r, b) = viewport;
    let (iw, ih) = image;
    let margin = 24. * scale;
    let width = (r - l - margin).max(64.);
    let height = (b - t - margin).max(64.);
    let zoom = (width / iw)
        .min(height / ih)
        .clamp(f32::EPSILON, if fit_small { 32. } else { 1. });
    (zoom, 0.)
}

pub fn image_viewport(
    w: f32,
    h: f32,
    scale: f32,
    editing: bool,
    rail: f32,
) -> (f32, f32, f32, f32) {
    if editing {
        (0., EDITOR_TOP * scale, w, h - EDITOR_BOTTOM * scale)
    } else {
        (rail, 0.0, w, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_keeps_canvas_and_dock_clear() {
        for s in [1., 1.25, 1.5, 2., 3.] {
            for (w, h) in [(360., 260.), (580., 400.), (720., 540.), (1280., 800.)] {
                let (l, t, r, b) = image_viewport(w * s, h * s, s, true, 108. * s);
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
                let (l, _, r, _) = image_viewport(
                    width * scale,
                    740.0 * scale,
                    scale,
                    false,
                    filmstrip_width(width * scale, scale, 108.),
                );
                assert!(l >= 72.0 * scale);
                assert!(r - l >= 252.0 * scale);
            }
        }
    }

    #[test]
    fn fitted_photo_uses_full_viewport_height_centered() {
        let bounds = (108., 0., 1600., 852.);
        let (zoom, offset) = fit_image(bounds, (1120., 828.), 1., false);
        assert_eq!((zoom, offset), (1., 0.));
        let (tall_zoom, tall_offset) = fit_image(bounds, (1000., 1656.), 1., false);
        assert!((tall_zoom - 0.5).abs() < 1e-5);
        assert_eq!(tall_offset, 0.);
        assert_eq!(fit_image(bounds, (1120., 600.), 1., false), (1., 0.));
    }

    #[test]
    fn filmstrip_drag_respects_dpi_and_window_limits() {
        for s in [1., 1.25, 1.5, 2., 3.] {
            assert_eq!(filmstrip_width(1200. * s, s, -20.), 72. * s);
            assert_eq!(filmstrip_width(1200. * s, s, 400.), 280. * s);
            assert_eq!(filmstrip_width(400. * s, s, 280.), 140. * s);
            assert_eq!(filmstrip_width(800. * s, s, 190.), 190. * s);
        }
    }

    #[test]
    fn loaded_thumbnails_exactly_match_visible_slots() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for height in [260.0, 540.0, 740.0, 1080.0, 2160.0] {
                for width in [72., 96., 108., 159., 160., 200., 280.] {
                    let h = height * scale;
                    let rail = FilmstripLayout::new(width * scale, h, scale);
                    assert_eq!(rail.label > 0., width >= 160.);
                    let bottom = FILMSTRIP_TOP * scale + rail.capacity as f32 * rail.stride
                        - FILMSTRIP_GAP * scale;
                    assert!(bottom <= h - FILMSTRIP_BOTTOM * scale + 0.01);
                    assert!(bottom + rail.stride > h - FILMSTRIP_BOTTOM * scale);
                }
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
        assert_eq!(filmstrip_window(100, 25.0, 8), 25..33);
        assert_eq!(filmstrip_window(100, 999.0, 8), 92..100);
        assert!(filmstrip_scrollbar(740., 1., 5, 0., 8).is_none());
        let (tt, tb, top, th) = filmstrip_scrollbar(740., 1., 1000, 500., 8).unwrap();
        assert!(th >= 26.0 && top >= tt && top + th <= tb + 0.01);
    }
}
