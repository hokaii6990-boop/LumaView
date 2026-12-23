use anyhow::Result;
use lumaview_image::loader::{FileVersion, decode_with_options};
use std::path::{Path, PathBuf};

/// Curated modern annotation palette (RGB).
pub const PALETTE: [[u8; 3]; 6] = [
    [244, 63, 94],   // Crimson
    [245, 158, 11],  // Amber
    [16, 185, 129],  // Emerald
    [56, 189, 248],  // Sky
    [248, 250, 252], // Snow White
    [15, 23, 42],    // Obsidian
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditTool {
    Select,
    Crop,
    Arrow,
    Line,
    Rect,
    Ellipse,
    Pen,
    Highlighter,
    Step,
    Mosaic,
    Blur,
    Text,
    Adjust,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CropAspect {
    Free,
    Ratio1x1,
    Ratio4x3,
    Ratio16x9,
    Ratio3x2,
}

impl CropAspect {
    pub fn label(self) -> &'static str {
        match self {
            Self::Free => "自由",
            Self::Ratio1x1 => "1:1",
            Self::Ratio4x3 => "4:3",
            Self::Ratio16x9 => "16:9",
            Self::Ratio3x2 => "3:2",
        }
    }

    pub fn ratio(self) -> Option<f32> {
        match self {
            Self::Free => None,
            Self::Ratio1x1 => Some(1.0),
            Self::Ratio4x3 => Some(4.0 / 3.0),
            Self::Ratio16x9 => Some(16.0 / 9.0),
            Self::Ratio3x2 => Some(3.0 / 2.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CropHandle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
    Move,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorPreset {
    Original,
    Mono,
    Vivid,
    Warm,
    Film,
}

impl ColorPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "原图",
            Self::Mono => "黑白",
            Self::Vivid => "鲜艳",
            Self::Warm => "暖调",
            Self::Film => "胶片",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorAdjust {
    /// -1.0 ..= 1.0 (0.0 = neutral)
    pub brightness: f32,
    /// -1.0 ..= 1.0 (0.0 = neutral)
    pub contrast: f32,
    /// -1.0 ..= 1.0 (0.0 = neutral, -1.0 = grayscale)
    pub saturation: f32,
    /// -1.0 ..= 1.0 (0.0 = neutral, + = warm, - = cool)
    pub warmth: f32,
    pub preset: ColorPreset,
}

impl Default for ColorAdjust {
    fn default() -> Self {
        Self {
            brightness: 0.0,
            contrast: 0.0,
            saturation: 0.0,
            warmth: 0.0,
            preset: ColorPreset::Original,
        }
    }
}

impl ColorAdjust {
    pub fn is_neutral(&self) -> bool {
        self.brightness.abs() < 1e-3
            && self.contrast.abs() < 1e-3
            && self.saturation.abs() < 1e-3
            && self.warmth.abs() < 1e-3
    }

    pub fn apply_preset(&mut self, preset: ColorPreset) {
        self.preset = preset;
        match preset {
            ColorPreset::Original => {
                self.brightness = 0.0;
                self.contrast = 0.0;
                self.saturation = 0.0;
                self.warmth = 0.0;
            }
            ColorPreset::Mono => {
                self.brightness = 0.02;
                self.contrast = 0.18;
                self.saturation = -1.0;
                self.warmth = 0.0;
            }
            ColorPreset::Vivid => {
                self.brightness = 0.04;
                self.contrast = 0.14;
                self.saturation = 0.35;
                self.warmth = 0.05;
            }
            ColorPreset::Warm => {
                self.brightness = 0.03;
                self.contrast = 0.06;
                self.saturation = 0.12;
                self.warmth = 0.32;
            }
            ColorPreset::Film => {
                self.brightness = -0.02;
                self.contrast = 0.20;
                self.saturation = -0.18;
                self.warmth = 0.14;
            }
        }
    }

    /// Returns the Direct2D row-vector 5x4 color matrix `[m11..m54]` matching CPU export exactly.
    pub fn to_matrix_5x4(&self) -> [f32; 20] {
        let b_add = self.brightness;
        let c = (1.0 + self.contrast).max(0.05);
        let s = (1.0 + self.saturation).max(0.0);
        let wr = self.warmth * (34.0 / 255.0);
        let wb = -self.warmth * (34.0 / 255.0);

        let tr = (b_add + wr - 0.5) * c + 0.5;
        let tg = (b_add - 0.5) * c + 0.5;
        let tb = (b_add + wb - 0.5) * c + 0.5;

        let sr = (1.0 - s) * 0.2126;
        let sg = (1.0 - s) * 0.7152;
        let sb = (1.0 - s) * 0.0722;

        let m11 = c * (sr + s);
        let m12 = c * sr;
        let m13 = c * sr;

        let m21 = c * sg;
        let m22 = c * (sg + s);
        let m23 = c * sg;

        let m31 = c * sb;
        let m32 = c * sb;
        let m33 = c * (sb + s);

        let m51 = (sr + s) * tr + sg * tg + sb * tb;
        let m52 = sr * tr + (sg + s) * tg + sb * tb;
        let m53 = sr * tr + sg * tg + (sb + s) * tb;

        [
            m11, m12, m13, 0.0, // input R
            m21, m22, m23, 0.0, // input G
            m31, m32, m33, 0.0, // input B
            0.0, 0.0, 0.0, 1.0, // input A
            m51, m52, m53, 0.0, // constant bias
        ]
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct CropRect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl CropRect {
    pub fn normalized(self, max_w: f32, max_h: f32) -> Self {
        let l = self.x0.min(self.x1).clamp(0.0, max_w);
        let r = self.x0.max(self.x1).clamp(0.0, max_w);
        let t = self.y0.min(self.y1).clamp(0.0, max_h);
        let b = self.y0.max(self.y1).clamp(0.0, max_h);
        Self {
            x0: l,
            y0: t,
            x1: r,
            y1: b,
        }
    }

    pub fn width(&self) -> f32 {
        (self.x1 - self.x0).abs()
    }

    pub fn height(&self) -> f32 {
        (self.y1 - self.y0).abs()
    }

    pub fn is_valid(&self) -> bool {
        self.width() >= 8.0 && self.height() >= 8.0
    }

    pub fn from_drag_points(
        ax: f32,
        ay: f32,
        cx: f32,
        cy: f32,
        aspect: CropAspect,
        max_w: f32,
        max_h: f32,
    ) -> Self {
        let ax = ax.clamp(0.0, max_w);
        let ay = ay.clamp(0.0, max_h);
        let mut cx = cx.clamp(0.0, max_w);
        let mut cy = cy.clamp(0.0, max_h);
        if let Some(ratio) = aspect.ratio() {
            let dx = cx - ax;
            let dy = cy - ay;
            let sx = if dx >= 0.0 { 1.0 } else { -1.0 };
            let sy = if dy >= 0.0 { 1.0 } else { -1.0 };
            let mut w = dx.abs();
            let mut h = dy.abs();
            if w / ratio > h {
                h = w / ratio;
            } else {
                w = h * ratio;
            }
            let max_dx = if sx > 0.0 { max_w - ax } else { ax };
            let max_dy = if sy > 0.0 { max_h - ay } else { ay };
            if w > max_dx {
                w = max_dx;
                h = w / ratio;
            }
            if h > max_dy {
                h = max_dy;
                w = h * ratio;
            }
            cx = ax + sx * w;
            cy = ay + sy * h;
        }
        Self {
            x0: ax,
            y0: ay,
            x1: cx,
            y1: cy,
        }
        .normalized(max_w, max_h)
    }

    pub fn hit_handle(&self, ix: f32, iy: f32, tol: f32) -> Option<CropHandle> {
        let l = self.x0.min(self.x1);
        let r = self.x0.max(self.x1);
        let t = self.y0.min(self.y1);
        let b = self.y0.max(self.y1);
        let mx = (l + r) * 0.5;
        let my = (t + b) * 0.5;

        let near = |px: f32, py: f32| (ix - px).abs() <= tol && (iy - py).abs() <= tol;
        if near(l, t) {
            return Some(CropHandle::TopLeft);
        }
        if near(r, t) {
            return Some(CropHandle::TopRight);
        }
        if near(l, b) {
            return Some(CropHandle::BottomLeft);
        }
        if near(r, b) {
            return Some(CropHandle::BottomRight);
        }
        if near(mx, t) {
            return Some(CropHandle::Top);
        }
        if near(mx, b) {
            return Some(CropHandle::Bottom);
        }
        if near(l, my) {
            return Some(CropHandle::Left);
        }
        if near(r, my) {
            return Some(CropHandle::Right);
        }
        if ix >= l && ix <= r && iy >= t && iy <= b {
            return Some(CropHandle::Move);
        }
        None
    }

    pub fn apply_handle_drag(
        &mut self,
        handle: CropHandle,
        dx: f32,
        dy: f32,
        max_w: f32,
        max_h: f32,
        aspect: CropAspect,
    ) {
        let n = self.normalized(max_w, max_h);
        let min_sz = 8.0_f32.min(n.width()).min(n.height());
        let (mut l, mut t, mut r, mut b) = (n.x0, n.y0, n.x1, n.y1);

        match handle {
            CropHandle::Move => {
                let w = r - l;
                let h = b - t;
                l = (l + dx).clamp(0.0, (max_w - w).max(0.0));
                t = (t + dy).clamp(0.0, (max_h - h).max(0.0));
                r = l + w;
                b = t + h;
            }
            CropHandle::TopLeft => {
                l = (l + dx).clamp(0.0, r - min_sz);
                t = (t + dy).clamp(0.0, b - min_sz);
                if let Some(ratio) = aspect.ratio() {
                    let out = Self::from_drag_points(r, b, l, t, CropAspect::Free, max_w, max_h);
                    let cand = Self::from_drag_points(r, b, out.x0, out.y0, aspect, max_w, max_h);
                    let _ = ratio;
                    *self = cand;
                    return;
                }
            }
            CropHandle::TopRight => {
                r = (r + dx).clamp(l + min_sz, max_w);
                t = (t + dy).clamp(0.0, b - min_sz);
                if aspect.ratio().is_some() {
                    *self = Self::from_drag_points(l, b, r, t, aspect, max_w, max_h);
                    return;
                }
            }
            CropHandle::BottomLeft => {
                l = (l + dx).clamp(0.0, r - min_sz);
                b = (b + dy).clamp(t + min_sz, max_h);
                if aspect.ratio().is_some() {
                    *self = Self::from_drag_points(r, t, l, b, aspect, max_w, max_h);
                    return;
                }
            }
            CropHandle::BottomRight => {
                r = (r + dx).clamp(l + min_sz, max_w);
                b = (b + dy).clamp(t + min_sz, max_h);
                if aspect.ratio().is_some() {
                    *self = Self::from_drag_points(l, t, r, b, aspect, max_w, max_h);
                    return;
                }
            }
            CropHandle::Left => {
                l = (l + dx).clamp(0.0, r - min_sz);
                if let Some(ratio) = aspect.ratio() {
                    let w = (r - l).max(min_sz);
                    let h = (w / ratio).min(max_h);
                    let cy = (t + b) * 0.5;
                    t = (cy - h * 0.5).clamp(0.0, max_h - h);
                    b = t + h;
                    l = r - h * ratio;
                }
            }
            CropHandle::Right => {
                r = (r + dx).clamp(l + min_sz, max_w);
                if let Some(ratio) = aspect.ratio() {
                    let w = (r - l).max(min_sz);
                    let h = (w / ratio).min(max_h);
                    let cy = (t + b) * 0.5;
                    t = (cy - h * 0.5).clamp(0.0, max_h - h);
                    b = t + h;
                    r = l + h * ratio;
                }
            }
            CropHandle::Top => {
                t = (t + dy).clamp(0.0, b - min_sz);
                if let Some(ratio) = aspect.ratio() {
                    let h = (b - t).max(min_sz);
                    let w = (h * ratio).min(max_w);
                    let cx = (l + r) * 0.5;
                    l = (cx - w * 0.5).clamp(0.0, max_w - w);
                    r = l + w;
                    t = b - w / ratio;
                }
            }
            CropHandle::Bottom => {
                b = (b + dy).clamp(t + min_sz, max_h);
                if let Some(ratio) = aspect.ratio() {
                    let h = (b - t).max(min_sz);
                    let w = (h * ratio).min(max_w);
                    let cx = (l + r) * 0.5;
                    l = (cx - w * 0.5).clamp(0.0, max_w - w);
                    r = l + w;
                    b = t + w / ratio;
                }
            }
        }
        *self = Self {
            x0: l,
            y0: t,
            x1: r,
            y1: b,
        };
    }

    pub fn snap_to_aspect(&mut self, aspect: CropAspect, max_w: f32, max_h: f32) {
        let Some(ratio) = aspect.ratio() else {
            return;
        };
        let n = self.normalized(max_w, max_h);
        let cx = (n.x0 + n.x1) * 0.5;
        let cy = (n.y0 + n.y1) * 0.5;
        let mut w = n.width().max(24.0);
        let mut h = (w / ratio).max(24.0);
        if w > max_w {
            w = max_w;
            h = w / ratio;
        }
        if h > max_h {
            h = max_h;
            w = h * ratio;
        }
        let l = (cx - w * 0.5).clamp(0.0, (max_w - w).max(0.0));
        let t = (cy - h * 0.5).clamp(0.0, (max_h - h).max(0.0));
        *self = Self {
            x0: l,
            y0: t,
            x1: (l + w).min(max_w),
            y1: (t + h).min(max_h),
        };
    }
}

use EditTool::*;
pub use lumaview_core::config::{EditorPreferences, ToolStyle};
use std::sync::Arc;

pub type Point = (f32, f32);
impl EditTool {
    pub fn pixels(self) -> bool {
        matches!(self, Mosaic | Blur)
    }
    pub fn line(self) -> bool {
        matches!(self, Line | Arrow)
    }
    pub fn brush(self) -> bool {
        matches!(self, Pen | Highlighter)
    }
    pub fn shape(self) -> bool {
        matches!(self, Rect | Ellipse)
    }
    pub fn range(self) -> (f32, f32) {
        match self {
            Text => (6., 512.),
            Step => (12., 256.),
            Mosaic => (2., 128.),
            Blur => (1., 64.),
            _ => (1., 128.),
        }
    }
    pub fn defaults(self, extent: f32) -> ToolStyle {
        let w = (extent / 280.).round().clamp(3., 10.);
        let mut st = ToolStyle {
            size: w,
            ..Default::default()
        };
        match self {
            Highlighter => {
                st.size = w * 4.;
                st.color = [255, 207, 12];
                st.alpha = 36;
            }
            Text => {
                st.size = (extent / 36.).round().clamp(22., 64.);
                st.fill = [255, 255, 255];
            }
            Step => st.size = (w * 6. + 12.).min(68.),
            Mosaic => st.size = 16.,
            Blur => st.size = 8.,
            _ => {}
        }
        st
    }
}

impl CropRect {
    pub fn new((x0, y0): Point, (x1, y1): Point) -> Self {
        Self { x0, y0, x1, y1 }
    }
    pub fn a(self) -> Point {
        (self.x0, self.y0)
    }
    pub fn b(self) -> Point {
        (self.x1, self.y1)
    }
    pub fn bounds(self) -> Self {
        Self {
            x0: self.x0.min(self.x1),
            y0: self.y0.min(self.y1),
            x1: self.x0.max(self.x1),
            y1: self.y0.max(self.y1),
        }
    }
    pub fn offset(self, x: f32, y: f32) -> Self {
        Self::new((self.x0 + x, self.y0 + y), (self.x1 + x, self.y1 + y))
    }
    pub fn union(self, o: Self) -> Self {
        Self {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }
    pub fn overlaps(self, o: Self) -> bool {
        self.x0 < o.x1 && self.x1 > o.x0 && self.y0 < o.y1 && self.y1 > o.y0
    }
    pub fn corners(self) -> [Point; 4] {
        [self.a(), (self.x1, self.y0), self.b(), (self.x0, self.y1)]
    }
}
fn distance(a: Point, b: Point) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}
fn segment(p: Point, a: Point, b: Point) -> f32 {
    let (x, y) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * x + (p.1 - a.1) * y) / (x * x + y * y).max(0.001)).clamp(0., 1.);
    distance(p, (a.0 + x * t, a.1 + y * t))
}

/// Brush points are local to the bounding box, so moving a long stroke costs O(1).
#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub id: u64,
    pub tool: EditTool,
    pub rect: CropRect,
    pub style: ToolStyle,
    pub points: Arc<Vec<Point>>,
    pub text: String,
    pub number: u32,
}
impl Annotation {
    pub fn arrow_head(&self) -> [Point; 2] {
        let r = self.rect;
        let angle = (r.y1 - r.y0).atan2(r.x1 - r.x0);
        let len = (self.style.size * 4.2)
            .max(10.)
            .min(distance(r.a(), r.b()) * 0.72);
        [angle - 0.5, angle + 0.5].map(|v| (r.x1 - len * v.cos(), r.y1 - len * v.sin()))
    }
    pub fn hit(&self, p: Point, tol: f32) -> bool {
        let r = self.rect.bounds();
        let t = tol + self.style.size / 2.;
        if p.0 < r.x0 - t || p.0 > r.x1 + t || p.1 < r.y0 - t || p.1 > r.y1 + t {
            return self.tool == Arrow
                && self
                    .arrow_head()
                    .iter()
                    .any(|&h| segment(p, h, self.rect.b()) <= t);
        }
        match self.tool {
            Arrow | Line => {
                segment(p, self.rect.a(), self.rect.b()) <= t
                    || (self.tool == Arrow
                        && self
                            .arrow_head()
                            .iter()
                            .any(|&h| segment(p, h, self.rect.b()) <= t))
            }
            Pen | Highlighter => self
                .points
                .windows(2)
                .any(|w| segment((p.0 - r.x0, p.1 - r.y0), w[0], w[1]) <= t),
            Ellipse | Step => {
                let (rx, ry) = (r.width() / 2., r.height() / 2.);
                let d = ((p.0 - r.x0 - rx) / rx.max(0.1)).hypot((p.1 - r.y0 - ry) / ry.max(0.1));
                let edge = if self.tool == Step { tol } else { t };
                (d - 1.).abs() * rx.min(ry) <= edge
                    || (d <= 1. && (self.tool == Step || self.style.fill_alpha != 0))
            }
            Rect => {
                self.style.fill_alpha > 0
                    || p.0 <= r.x0 + t
                    || p.0 >= r.x1 - t
                    || p.1 <= r.y0 + t
                    || p.1 >= r.y1 - t
            }
            _ => p.0 >= r.x0 - tol && p.0 <= r.x1 + tol && p.1 >= r.y0 - tol && p.1 <= r.y1 + tol,
        }
    }
    pub fn handles(&self) -> Vec<Point> {
        if self.tool.line() {
            vec![self.rect.a(), self.rect.b()]
        } else {
            self.rect.bounds().corners().to_vec()
        }
    }
    pub fn set_size(&mut self, size: f32) {
        let s = size.clamp(self.tool.range().0, self.tool.range().1);
        let d = (s - self.style.size) / 2.;
        self.style.size = s;
        if self.tool == Step {
            let r = &mut self.rect;
            r.x0 -= d;
            r.x1 += d;
            r.y0 -= d;
            r.y1 += d;
        }
    }
    pub fn reshape(&mut self, handle: usize, p: Point, shift: bool) {
        let r = self.rect;
        if self.tool.line() {
            self.rect = if handle == 0 {
                CropRect::new(constrain(r.b(), p, shift, true), r.b())
            } else {
                CropRect::new(r.a(), constrain(r.a(), p, shift, true))
            };
            return;
        }
        let anchor = r.bounds().corners()[(handle + 2) % 4];
        let mut target = CropRect::new(anchor, p).bounds();
        let uniform = shift || matches!(self.tool, Text | Step);
        if uniform {
            let mut k =
                (target.width() / r.width().max(1.)).max(target.height() / r.height().max(1.));
            if matches!(self.tool, Text | Step) {
                let prev = self.style.size;
                self.set_size((k * prev).round());
                k = self.style.size / prev;
            }
            target = CropRect::new(
                anchor,
                (
                    anchor.0 + (p.0 - anchor.0).signum() * r.width() * k,
                    anchor.1 + (p.1 - anchor.1).signum() * r.height() * k,
                ),
            )
            .bounds();
        }
        if (target.width() < 1. || target.height() < 1.) && !self.tool.brush() {
            return;
        }
        if self.tool.brush() {
            let (sx, sy) = (
                target.width() / r.width().max(0.01),
                target.height() / r.height().max(0.01),
            );
            for v in Arc::make_mut(&mut self.points) {
                v.0 *= sx;
                v.1 *= sy
            }
        }
        self.rect = target;
    }
}
pub fn constrain(a: Point, p: Point, shift: bool, line: bool) -> Point {
    if !shift {
        return p;
    }
    let (x, y) = (p.0 - a.0, p.1 - a.1);
    if line {
        let unit = std::f32::consts::FRAC_PI_4;
        let v = (y.atan2(x) / unit).round() * unit;
        (a.0 + v.cos() * x.hypot(y), a.1 + v.sin() * x.hypot(y))
    } else {
        let d = x.abs().max(y.abs());
        (a.0 + x.signum() * d, a.1 + y.signum() * d)
    }
}

/// Maps current image pixels back into a single immutable decoding, including after crops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub origin: isize,
    pub dx: isize,
    pub dy: isize,
}
impl Frame {
    pub fn index(self, x: u32, y: u32) -> usize {
        (self.origin + self.dx * x as isize + self.dy * y as isize) as usize * 4
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub frame: Frame,
    pub adjust: ColorAdjust,
    pub annotations: Vec<Annotation>,
}
#[derive(Clone)]
pub struct Snapshot {
    pub base_rgba: Arc<Vec<u8>>,
    pub doc: Document,
    pub jpeg_quality: u8,
}
#[derive(Debug)]
enum Change {
    Object {
        index: usize,
        previous: Option<Annotation>,
        present: bool,
    },
    Reorder(usize, usize),
    Adjust(ColorAdjust),
    Transform(Document),
}
#[derive(Debug)]
struct Entry {
    revision: u64,
    change: Change,
}
#[derive(Debug, Clone)]
pub struct TextEdit {
    pub anchor: usize,
    pub cursor: usize,
}
impl TextEdit {
    pub fn range(&self) -> std::ops::Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }
}
#[derive(Debug, Clone)]
pub enum Drag {
    Draw(Point),
    Move(Point, Annotation),
    Resize(usize, Annotation),
    TextSelect,
    Crop(Point),
    CropHandle(CropHandle, Point, CropRect),
}
pub struct EditorSession {
    pub source_path: PathBuf,
    pub source_version: Option<FileVersion>,
    pub base_rgba: Arc<Vec<u8>>,
    pub doc: Document,
    pub tool: EditTool,
    pub prefs: EditorPreferences,
    pub selected: Option<u64>,
    pub drag: Option<Drag>,
    pub crop_draft: Option<CropRect>,
    pub crop_aspect: CropAspect,
    pub typing: Option<TextEdit>,
    pub jpeg_quality: u8,
    pub revision: u64,
    saved: u64,
    serial: u64,
    undo_stack: Vec<Entry>,
    redo_stack: Vec<Entry>,
    pending: Option<Change>,
    pub dirty: Option<CropRect>,
    pub frame_dirty: bool,
}
impl std::ops::Deref for EditorSession {
    type Target = Document;
    fn deref(&self) -> &Document {
        &self.doc
    }
}
impl std::ops::DerefMut for EditorSession {
    fn deref_mut(&mut self) -> &mut Document {
        &mut self.doc
    }
}
impl std::ops::Deref for Document {
    type Target = Frame;
    fn deref(&self) -> &Frame {
        &self.frame
    }
}
impl EditorSession {
    pub fn open(path: &Path, rotation: i32, h: bool, v: bool) -> Result<Self> {
        Self::open_with_options(path, rotation, h, v, true, None)
    }
    pub fn open_with_options(
        path: &Path,
        rotation: i32,
        h: bool,
        v: bool,
        icc: bool,
        expected: Option<FileVersion>,
    ) -> Result<Self> {
        let version = FileVersion::read(path)?;
        anyhow::ensure!(
            expected.is_none_or(|e| e == version),
            "原图已变化，请按 F5 刷新"
        );
        let (img, _, _) = decode_with_options(path, icc)?;
        anyhow::ensure!(FileVersion::read(path)? == version, "原图已变化，请刷新");
        let mut session = Self::from_view(path, img, rotation, h, v);
        session.source_version = Some(version);
        Ok(session)
    }
    pub fn from_display(
        w: u32,
        h: u32,
        bgra: &[u8],
        rotation: i32,
        flip_h: bool,
        flip_v: bool,
    ) -> Result<Self> {
        let mut pixels = bgra.to_vec();
        for p in pixels.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            let a = p[3] as u32;
            if a != 0 && a != 255 {
                for v in &mut p[..3] {
                    *v = ((u32::from(*v) * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        let img = image::RgbaImage::from_raw(w, h, pixels)
            .ok_or_else(|| anyhow::anyhow!("图像尺寸不符"))?;
        Ok(Self::from_view(
            Path::new(""),
            img.into(),
            rotation,
            flip_h,
            flip_v,
        ))
    }

    /// Mirror in source coordinates before rotating, just like the viewer matrix.
    pub fn from_view(
        path: &Path,
        mut img: image::DynamicImage,
        rotation: i32,
        h: bool,
        v: bool,
    ) -> Self {
        if h {
            img = img.fliph()
        }
        if v {
            img = img.flipv()
        }
        let img = match rotation.rem_euclid(360) {
            90 => img.rotate90(),
            180 => img.rotate180(),
            270 => img.rotate270(),
            _ => img,
        }
        .into_rgba8();
        Self::new(path.to_owned(), img.width(), img.height(), img.into_raw())
    }
    pub fn new(source_path: PathBuf, width: u32, height: u32, rgba: Vec<u8>) -> Self {
        assert_eq!(rgba.len(), width as usize * height as usize * 4);
        Self {
            source_path,
            source_version: None,
            base_rgba: Arc::new(rgba),
            doc: Document {
                frame: Frame {
                    width,
                    height,
                    origin: 0,
                    dx: 1,
                    dy: width as isize,
                },
                adjust: Default::default(),
                annotations: vec![],
            },
            tool: Arrow,
            prefs: Default::default(),
            selected: None,
            drag: None,
            crop_draft: None,
            crop_aspect: CropAspect::Free,
            typing: None,
            jpeg_quality: 92,
            revision: 0,
            saved: 0,
            serial: 0,
            undo_stack: vec![],
            redo_stack: vec![],
            pending: None,
            dirty: None,
            frame_dirty: false,
        }
    }
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            base_rgba: self.base_rgba.clone(),
            doc: self.doc.clone(),
            jpeg_quality: self.jpeg_quality,
        }
    }
    pub fn modified(&self) -> bool {
        self.revision != self.saved || self.changed()
    }
    pub fn mark_saved(&mut self, id: u64) {
        self.saved = id
    }
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }
    pub fn object(&self) -> Option<&Annotation> {
        let id = self.selected?;
        self.annotations.iter().find(|a| a.id == id)
    }
    pub fn object_mut(&mut self) -> Option<&mut Annotation> {
        let id = self.selected?;
        self.doc.annotations.iter_mut().find(|a| a.id == id)
    }
    pub fn active(&self) -> EditTool {
        self.object().map_or(self.tool, |a| a.tool)
    }
    pub fn style_for(&self, t: EditTool) -> ToolStyle {
        let default = t.defaults(self.width.max(self.height) as f32);
        let mut s = self
            .prefs
            .tools
            .get(&format!("{t:?}"))
            .copied()
            .unwrap_or(default);
        let (l, h) = t.range();
        s.size = if s.size.is_finite() {
            s.size.clamp(l, h)
        } else {
            default.size
        };
        s.align = s.align.min(2);
        s.start = s.start.clamp(1, 999);
        s.alpha = s.alpha.min(100);
        s.fill_alpha = s.fill_alpha.min(100);
        s
    }
    pub fn style(&self) -> ToolStyle {
        self.object()
            .map_or_else(|| self.style_for(self.tool), |a| a.style)
    }
    pub fn set_style(&mut self, s: ToolStyle) {
        let t = self.active();
        if self.typing.is_none() {
            self.begin_object()
        }
        if let Some(a) = self.object_mut() {
            a.set_size(s.size);
            a.style = s;
        }
        self.prefs.tools.insert(format!("{t:?}"), s);
    }
    pub fn reset_style(&mut self) {
        let t = self.active();
        self.set_style(t.defaults(self.width.max(self.height) as f32));
        self.prefs.tools.remove(&format!("{t:?}"));
    }
    pub fn begin_object(&mut self) {
        if self.pending.is_some() {
            return;
        }
        if let Some(index) = self
            .annotations
            .iter()
            .position(|a| Some(a.id) == self.selected)
        {
            self.pending = Some(Change::Object {
                index,
                previous: Some(self.annotations[index].clone()),
                present: true,
            })
        }
    }
    pub fn begin_adjust(&mut self) {
        if self.pending.is_none() {
            self.pending = Some(Change::Adjust(self.adjust))
        }
    }
    fn changed(&self) -> bool {
        match &self.pending {
            None => false,
            Some(Change::Object {
                index,
                previous,
                present,
            }) => {
                if !present {
                    return previous.is_some();
                }
                let new = self.annotations.get(*index);
                if previous.is_none()
                    && new.is_some_and(|a| a.tool == Text && a.text.trim().is_empty())
                {
                    return false;
                }
                previous.as_ref() != new
            }
            Some(Change::Reorder(a, b)) => a != b,
            Some(Change::Transform(d)) => d != &self.doc,
            Some(Change::Adjust(old)) => *old != self.adjust,
        }
    }
    fn invalidate(&mut self, c: &Change) {
        match c {
            Change::Transform(_) => self.frame_dirty = true,
            Change::Reorder(a, b) => {
                if self.annotations[*a].tool.pixels() {
                    let r = self.annotations[*a]
                        .rect
                        .bounds()
                        .union(self.annotations[*b].rect.bounds());
                    self.dirty = Some(self.dirty.map_or(r, |old| old.union(r)));
                }
            }
            Change::Object {
                index,
                previous,
                present,
            } => {
                for a in previous
                    .iter()
                    .chain(self.doc.annotations.get(*index).filter(|_| *present))
                    .filter(|a| a.tool.pixels())
                {
                    let r = a.rect.bounds();
                    self.dirty = Some(self.dirty.map_or(r, |old| old.union(r)))
                }
            }
            _ => {}
        }
    }
    pub fn finish(&mut self) {
        if self.typing.is_some() {
            return;
        }
        let changed = self.changed();
        if let Some(change) = self.pending.take()
            && changed
        {
            self.invalidate(&change);
            self.undo_stack.push(Entry {
                revision: self.revision,
                change,
            });
            self.serial += 1;
            self.revision = self.serial;
            self.redo_stack.clear();
        }
    }
    fn swap(&mut self, c: &mut Change) {
        match c {
            Change::Object {
                index,
                previous,
                present,
            } => {
                let current = present.then(|| self.doc.annotations.remove(*index));
                *present = previous.is_some();
                if let Some(old) = previous.take() {
                    self.doc.annotations.insert(*index, old)
                }
                *previous = current;
            }
            Change::Reorder(a, b) => self.doc.annotations.swap(*a, *b),
            Change::Adjust(adj) => std::mem::swap(&mut self.doc.adjust, adj),
            Change::Transform(d) => std::mem::swap(&mut self.doc, d),
        }
    }
    pub fn cancel(&mut self) {
        if let Some(mut c) = self.pending.take() {
            self.swap(&mut c)
        }
        self.typing = None;
        match self.drag.take() {
            Some(Drag::CropHandle(_, _, original)) => self.crop_draft = Some(original),
            Some(Drag::Crop(_)) => self.crop_draft = None,
            _ => {}
        }
        if self.object().is_none() {
            self.selected = None
        }
    }
    fn travel(&mut self, redo: bool) {
        self.commit_text_draft();
        self.finish();
        self.selected = None;
        self.crop_draft = None;
        self.drag = None;
        if let Some(mut entry) = if redo {
            self.redo_stack.pop()
        } else {
            self.undo_stack.pop()
        } {
            self.invalidate(&entry.change);
            self.swap(&mut entry.change);
            std::mem::swap(&mut self.revision, &mut entry.revision);
            if redo {
                self.undo_stack.push(entry)
            } else {
                self.redo_stack.push(entry)
            }
        }
    }
    pub fn undo(&mut self) {
        self.travel(false)
    }
    pub fn redo(&mut self) {
        self.travel(true)
    }
    pub fn delete(&mut self) {
        self.begin_object();
        if let Some(Change::Object { index, present, .. }) = &mut self.pending
            && *present
        {
            self.doc.annotations.remove(*index);
            *present = false;
            self.selected = None;
        }
        self.typing = None;
        self.finish()
    }
    pub fn nudge(&mut self, dx: f32, dy: f32) {
        self.begin_object();
        if let Some(a) = self.object_mut() {
            a.rect = a.rect.offset(dx, dy)
        }
        self.finish()
    }
    pub fn set_tool(&mut self, t: EditTool) {
        self.commit_text_draft();
        self.finish();
        self.selected = None;
        self.crop_draft = None;
        self.tool = t;
    }
    pub fn next_step_number(&self) -> u32 {
        self.annotations
            .iter()
            .filter(|a| a.tool == Step)
            .map(|a| a.number + 1)
            .max()
            .unwrap_or(1)
            .max(self.style_for(Step).start)
            .min(999)
    }
    pub fn start_text(&mut self, pos: usize) {
        self.begin_object();
        self.typing = Some(TextEdit {
            anchor: pos,
            cursor: pos,
        })
    }
    pub fn insert_text(&mut self, s: &str) {
        if let Some(edit) = self.typing.as_ref() {
            let range = edit.range();
            let end = range.start + s.len();
            if let Some(a) = self.object_mut() {
                a.text.replace_range(range, s);
            }
            self.typing = Some(TextEdit {
                anchor: end,
                cursor: end,
            });
        }
    }
    pub fn commit_text_draft(&mut self) {
        if self.typing.take().is_some() {
            if self.object().is_some_and(|a| a.text.trim().is_empty()) {
                if matches!(self.pending, Some(Change::Object { previous: None, .. })) {
                    self.cancel()
                } else {
                    self.delete()
                }
            } else {
                self.finish()
            }
        }
    }

    /// Same front-to-back order for selection, the object list and hit tests.
    /// Pixel effects are baked into the base before vector ink is composited.
    pub fn stack(&self) -> impl DoubleEndedIterator<Item = &Annotation> {
        let top = self.annotations.iter().rev();
        top.clone()
            .filter(|a| !a.tool.pixels())
            .chain(top.filter(|a| a.tool.pixels()))
    }

    pub fn hit(&self, p: Point, tol: f32) -> Option<u64> {
        self.stack().find(|a| a.hit(p, tol)).map(|a| a.id)
    }

    /// A lower annotation explicitly selected in Select mode must still be
    /// draggable even when another annotation completely covers it.
    pub fn pointer_target(&self, p: Point, tol: f32) -> Option<u64> {
        if self.tool == Select
            && let Some(a) = self.object()
            && a.hit(p, tol)
        {
            return Some(a.id);
        }
        self.hit(p, tol)
    }

    pub fn select_annotation(&mut self, id: u64) {
        if self.drag.is_some() || self.crop_draft.is_some() || self.typing.is_some() {
            return;
        }
        if self.annotations.iter().any(|a| a.id == id) {
            self.finish();
            self.tool = Select;
            self.selected = Some(id);
        }
    }

    pub fn cycle_annotation(&mut self, reverse: bool) {
        let mut items = self.stack().map(|a| a.id);
        let next = if reverse {
            items.rfind(|id| Some(*id) == self.selected);
            items
                .next_back()
                .or_else(|| self.stack().next_back().map(|a| a.id))
        } else {
            items.find(|id| Some(*id) == self.selected);
            items.next().or_else(|| self.stack().next().map(|a| a.id))
        };
        drop(items);
        if let Some(id) = next {
            self.select_annotation(id);
        }
    }

    fn neighbor(&self, up: bool) -> Option<(usize, usize)> {
        let index = self
            .annotations
            .iter()
            .position(|a| Some(a.id) == self.selected)?;
        let pixels = self.annotations[index].tool.pixels();
        let same = |i: &usize| self.annotations[*i].tool.pixels() == pixels;
        let to = if up {
            (index + 1..self.annotations.len()).find(same)?
        } else {
            (0..index).rev().find(same)?
        };
        Some((index, to))
    }

    pub fn can_reorder(&self, up: bool) -> bool {
        self.neighbor(up).is_some()
    }

    pub fn reorder(&mut self, up: bool) {
        if self.typing.is_some() || self.drag.is_some() {
            return;
        }
        self.finish();
        if let Some((from, to)) = self.neighbor(up) {
            self.pending = Some(Change::Reorder(from, to));
            self.doc.annotations.swap(from, to);
            self.finish();
        }
    }

    fn insert_annotation(&mut self, a: Annotation) {
        self.pending = Some(Change::Object {
            index: self.annotations.len(),
            previous: None,
            present: true,
        });
        self.selected = Some(a.id);
        self.doc.annotations.push(a);
    }

    pub fn duplicate(&mut self) {
        if self.typing.is_some() || self.drag.is_some() {
            return;
        }
        self.finish();
        let Some(mut a) = self.object().cloned() else {
            return;
        };
        self.serial += 1;
        a.id = self.serial;
        if a.tool == Step {
            a.number = self.next_step_number();
        }
        let bounds = a.rect.bounds();
        let step = (self.width.min(self.height) as f32 / 32.).clamp(4., 96.);
        // Prefer down/right. Reverse near an edge rather than losing the copy.
        let shift = |lo: f32, hi: f32, max: u32| {
            let forward = (max as f32 - hi).max(0.);
            if forward >= step || forward >= lo {
                step.min(forward)
            } else {
                -step.min(lo.max(0.))
            }
        };
        a.rect = a.rect.offset(
            shift(bounds.x0, bounds.x1, self.width),
            shift(bounds.y0, bounds.y1, self.height),
        );
        self.insert_annotation(a);
        self.finish();
    }

    pub fn hit_handle(&self, p: Point, tol: f32) -> Option<usize> {
        self.object()?
            .handles()
            .iter()
            .position(|&v| distance(v, p) < tol * 1.65)
    }

    pub fn pointer_down(&mut self, p: Point, tol: f32, force_draw: bool) {
        self.commit_text_draft();
        if self.tool == Crop {
            if let Some(r) = self.crop_draft
                && let Some(h) = r.hit_handle(p.0, p.1, tol * 2.)
            {
                self.drag = Some(Drag::CropHandle(h, p, r))
            } else {
                self.crop_draft = Some(CropRect::new(p, p));
                self.drag = Some(Drag::Crop(p))
            }
            return;
        }
        if !force_draw {
            if let Some(handle) = self.hit_handle(p, tol) {
                let o = self.object().unwrap().clone();
                self.drag = Some(Drag::Resize(handle, o));
                self.begin_object();
                return;
            }
            if let Some(id) = self.pointer_target(p, tol) {
                self.selected = Some(id);
                self.begin_object();
                self.drag = Some(Drag::Move(p, self.object().unwrap().clone()));
                return;
            }
        }
        self.selected = None;
        if matches!(self.tool, Select | Adjust)
            || p.0 < 0.
            || p.1 < 0.
            || p.0 >= self.width as f32
            || p.1 >= self.height as f32
        {
            return;
        }
        self.serial += 1;
        let id = self.serial;
        let style = self.style();
        let (tool, mut rect) = (self.tool, CropRect::new(p, p));
        if tool == Step {
            let r = style.size / 2.;
            rect = CropRect::new((p.0 - r, p.1 - r), (p.0 + r, p.1 + r));
        }
        let a = Annotation {
            id,
            tool,
            style,
            rect,
            points: Arc::new(if tool.brush() { vec![(0., 0.)] } else { vec![] }),
            text: String::new(),
            number: if tool == Step {
                self.next_step_number()
            } else {
                0
            },
        };
        self.insert_annotation(a);
        match tool {
            Step => self.finish(),
            Text => self.start_text(0),
            _ => self.drag = Some(Drag::Draw(p)),
        }
    }
    pub fn pointer_move(&mut self, p: Point, shift: bool) {
        let (w, h) = (self.width as f32, self.height as f32);
        match self.drag.clone() {
            Some(Drag::Draw(start)) => {
                let p = (p.0.clamp(0., w), p.1.clamp(0., h));
                if let Some(a) = self.object_mut() {
                    if a.tool.brush() {
                        let pts = Arc::make_mut(&mut a.points);
                        let next = (p.0 - start.0, p.1 - start.1);
                        if distance(*pts.last().unwrap(), next) >= 0.4 {
                            pts.push(next)
                        }
                    } else {
                        a.rect = CropRect::new(start, constrain(start, p, shift, a.tool.line()));
                    }
                }
            }
            Some(Drag::Crop(start)) => {
                self.crop_draft = Some(CropRect::from_drag_points(
                    start.0,
                    start.1,
                    p.0,
                    p.1,
                    self.crop_aspect,
                    w,
                    h,
                ))
            }
            Some(Drag::CropHandle(handle, start, mut r)) => {
                r.apply_handle_drag(handle, p.0 - start.0, p.1 - start.1, w, h, self.crop_aspect);
                self.crop_draft = Some(r);
            }
            Some(Drag::Move(start, original)) => {
                if let Some(a) = self.object_mut() {
                    let (mut dx, mut dy) = (p.0 - start.0, p.1 - start.1);
                    if shift {
                        if dx.abs() > dy.abs() {
                            dy = 0.
                        } else {
                            dx = 0.
                        }
                    }
                    a.rect = original.rect.offset(dx, dy)
                }
            }
            Some(Drag::Resize(handle, mut original)) => {
                original.reshape(handle, p, shift);
                if let Some(a) = self.object_mut() {
                    *a = original
                }
            }
            _ => {}
        }
    }
    pub fn pointer_up(&mut self) {
        match self.drag.take() {
            Some(Drag::Draw(_)) => {
                let Some(a) = self.object_mut() else { return };
                if a.tool.brush() {
                    let pts = Arc::make_mut(&mut a.points);
                    if pts.len() == 1 {
                        pts.push((0.01, 0.01))
                    }
                    let b = pts
                        .iter()
                        .fold(CropRect::default(), |r, &v| r.union(CropRect::new(v, v)));
                    a.rect = b.offset(a.rect.x0, a.rect.y0);
                    for q in pts {
                        q.0 -= b.x0;
                        q.1 -= b.y0;
                    }
                    self.selected = None;
                } else if if a.tool.line() {
                    distance(a.rect.a(), a.rect.b()) < 1.
                } else {
                    a.rect.width() < 1. || a.rect.height() < 1.
                } {
                    self.cancel();
                    return;
                } else if !a.tool.line() {
                    a.rect = a.rect.bounds()
                }
            }
            Some(Drag::Crop(_)) if self.crop_draft.is_some_and(|r| !r.is_valid()) => {
                self.crop_draft = None
            }
            _ => {}
        }
        self.finish();
    }
    fn transform(&mut self, frame: Frame, map: impl Fn(Point) -> Point) {
        self.pending = Some(Change::Transform(self.doc.clone()));
        self.selected = None;
        self.crop_draft = None;
        self.doc.frame = frame;
        for a in &mut self.doc.annotations {
            let old = a.rect;
            let r = CropRect::new(map(old.a()), map(old.b()));
            a.rect = if a.tool.line() {
                r
            } else if a.tool == Text {
                let cx = (r.x0 + r.x1 - old.width()) / 2.;
                let cy = (r.y0 + r.y1 - old.height()) / 2.;
                CropRect::new((cx, cy), (cx + old.width(), cy + old.height()))
            } else {
                r.bounds()
            };
            if a.tool.brush() {
                for v in Arc::make_mut(&mut a.points) {
                    let q = map((old.x0 + v.0, old.y0 + v.1));
                    *v = (q.0 - a.rect.x0, q.1 - a.rect.y0);
                }
            }
        }
        self.finish();
    }
    pub fn apply_crop(&mut self) -> bool {
        let Some(c) = self.crop_draft.take() else {
            return false;
        };
        let c = c.normalized(self.width as f32, self.height as f32);
        if !c.is_valid() {
            return false;
        }
        let (x, y) = (c.x0.round() as u32, c.y0.round() as u32);
        let f = self.frame;
        self.transform(
            Frame {
                origin: (f.index(x, y) / 4) as isize,
                width: c.x1.round() as u32 - x,
                height: c.y1.round() as u32 - y,
                ..f
            },
            |(px, py)| (px - x as f32, py - y as f32),
        );
        true
    }
    pub fn rotate_90(&mut self, cw: bool) {
        let f = self.frame;
        let (origin, dx, dy) = if cw {
            (f.index(0, f.height - 1), -f.dy, f.dx)
        } else {
            (f.index(f.width - 1, 0), f.dy, -f.dx)
        };
        self.transform(
            Frame {
                width: f.height,
                height: f.width,
                origin: (origin / 4) as isize,
                dx,
                dy,
            },
            |(x, y)| {
                if cw {
                    (f.height as f32 - y, x)
                } else {
                    (y, f.width as f32 - x)
                }
            },
        );
    }
    pub fn flip_horizontal(&mut self) {
        let f = self.frame;
        self.transform(
            Frame {
                origin: (f.index(f.width - 1, 0) / 4) as isize,
                dx: -f.dx,
                ..f
            },
            |(x, y)| (f.width as f32 - x, y),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn session() -> EditorSession {
        EditorSession::new("test.png".into(), 100, 80, vec![255; 100 * 80 * 4])
    }
    fn draw(e: &mut EditorSession, t: EditTool, p: Point, q: Point) {
        e.set_tool(t);
        e.pointer_down(p, 1., true);
        e.pointer_move(q, false);
        e.pointer_up()
    }

    #[test]
    fn duplicate_has_independent_history_and_preserves_ink_and_step_sequence() {
        let mut e = session();
        draw(&mut e, Step, (90., 70.), (90., 70.));
        let original = e.object().unwrap().clone();
        e.mark_saved(e.revision);
        e.duplicate();
        let copy = e.object().unwrap().clone();
        assert_ne!(original.id, copy.id);
        assert_eq!(copy.style, original.style);
        assert_eq!(copy.number, original.number + 1);
        assert!(copy.rect.x0 < original.rect.x0 && copy.rect.y0 < original.rect.y0);
        assert!(e.modified());
        e.undo();
        assert!(!e.modified());
        assert_eq!(e.annotations.as_slice(), std::slice::from_ref(&original));
        e.redo();
        assert_eq!(e.annotations, [original, copy]);
        draw(&mut e, Pen, (12., 16.), (65., 40.));
        let ink = e.annotations.last().unwrap().clone();
        e.select_annotation(ink.id);
        e.duplicate();
        assert!(Arc::ptr_eq(&ink.points, &e.object().unwrap().points));
        e.nudge(4., -1.);
        assert_eq!(e.annotations[2], ink);
        e.delete();
        assert_eq!(e.annotations.len(), 3);
        e.undo();
        assert_eq!(e.annotations.len(), 4);
    }

    #[test]
    fn reorder_and_cycle_follow_render_order_in_both_groups() {
        let mut e = session();
        for tool in [Rect, Mosaic, Ellipse, Blur] {
            draw(&mut e, tool, (10., 10.), (60., 60.));
        }
        let order = |e: &EditorSession| e.stack().map(|a| a.tool).collect::<Vec<_>>();
        assert_eq!(order(&e), [Ellipse, Rect, Blur, Mosaic]);
        e.set_tool(Select);
        for t in [Ellipse, Rect, Blur, Mosaic, Ellipse] {
            e.cycle_annotation(false);
            assert_eq!(e.object().unwrap().tool, t);
        }
        e.cycle_annotation(true);
        assert_eq!(e.object().unwrap().tool, Mosaic);
        e.dirty = None;
        e.reorder(true);
        assert_eq!(order(&e), [Ellipse, Rect, Mosaic, Blur]);
        assert!(e.dirty.take().is_some());
        assert!(!e.can_reorder(true));
        let revision = e.revision;
        e.reorder(true);
        assert_eq!(e.revision, revision);
        e.undo();
        assert_eq!(order(&e), [Ellipse, Rect, Blur, Mosaic]);
        assert!(e.dirty.take().is_some());
        e.redo();
        e.cycle_annotation(false);
        e.reorder(false);
        assert_eq!(order(&e), [Rect, Ellipse, Mosaic, Blur]);
        e.undo();
        e.undo();
        assert_eq!(order(&e), [Ellipse, Rect, Blur, Mosaic]);
    }

    #[test]
    fn undo_redo_and_crop_track_modified_and_bounds() {
        let mut e = session();
        assert!(!e.modified());
        draw(&mut e, Rect, (10., 10.), (50., 50.));
        assert!(e.modified());
        e.undo();
        assert!(!e.modified());
        e.redo();
        assert!(e.modified());
        e.mark_saved(e.revision);
        let data = e.base_rgba.clone();
        e.crop_draft = Some(CropRect::new((10., 10.), (40., 30.)));
        assert!(e.apply_crop());
        assert!(e.modified());
        assert_eq!((e.width, e.height), (30, 20));
        assert_eq!(e.annotations[0].rect, CropRect::new((0., 0.), (40., 40.)));
        e.undo();
        assert!(!e.modified());
        assert!(Arc::ptr_eq(&data, &e.base_rgba));
        e.redo();
        assert_eq!(e.frame.index(0, 0), 1010 * 4);
        e.undo();
        e.flip_horizontal();
        assert!(!e.can_redo());
        assert!(e.modified());
    }
    #[test]
    fn editor_rotate_90_updates_dimensions_and_annotations() {
        let mut e = session();
        draw(&mut e, Line, (10., 20.), (30., 20.));
        e.rotate_90(true);
        assert_eq!((e.width, e.height), (80, 100));
        assert_eq!(e.annotations[0].rect, CropRect::new((60., 10.), (60., 30.)));
        assert_eq!(e.frame.index(0, 0), 7900 * 4);
        e.rotate_90(false);
        assert_eq!(e.frame.index(99, 79), 7999 * 4);
        e.flip_horizontal();
        assert_eq!(e.frame.index(0, 0), 99 * 4);
    }
    #[test]
    fn step_counter_and_crop_handles_work() {
        let mut e = session();
        assert_eq!(e.next_step_number(), 1);
        e.set_tool(Step);
        e.pointer_down((20., 20.), 1., false);
        assert_eq!(e.next_step_number(), 2);
        let mut r = CropRect::from_drag_points(10., 10., 70., 50., CropAspect::Ratio1x1, 100., 80.);
        assert_eq!(r.width(), r.height());
        assert_eq!(r.hit_handle(r.x1, r.y1, 8.), Some(CropHandle::BottomRight));
        assert_eq!(
            r.hit_handle(r.x0 + 15., r.y0 + 15., 4.),
            Some(CropHandle::Move)
        );
        r.apply_handle_drag(CropHandle::Move, 10., 5., 100., 80., CropAspect::Ratio1x1);
        assert_eq!(r.x0, 20.);
    }
    #[test]
    fn continuous_draw_reselect_resize_cancel_delete_and_branch() {
        let mut e = session();
        draw(&mut e, Arrow, (5., 10.), (90., 10.));
        let id = e.selected.unwrap();
        e.pointer_down((5., 40.), 1., false);
        e.pointer_move((90., 40.), false);
        e.pointer_up();
        assert_eq!(e.annotations.len(), 2);
        e.pointer_down((45., 10.), 1., false);
        assert_eq!(e.selected, Some(id));
        for y in 10..20 {
            e.pointer_move((45., y as f32), false)
        }
        e.pointer_up();
        assert_eq!(e.annotations[0].rect.y0, 19.);
        e.undo();
        assert_eq!(e.annotations[0].rect.y0, 10.);
        e.pointer_down((45., 10.), 1., false);
        e.pointer_up();
        e.pointer_down((90., 10.), 1., false);
        e.pointer_move((80., 22.), true);
        e.pointer_up();
        assert!((e.annotations[0].rect.y1 - 10.).abs() < 0.01);
        let before = e.doc.clone();
        e.pointer_down((45., 10.), 1., false);
        e.pointer_move((23., 27.), false);
        e.cancel();
        assert_eq!(e.doc, before);
        e.delete();
        assert_eq!(e.annotations.len(), 1);
        e.undo();
        assert_eq!(e.doc, before);
        e.redo();
        assert_eq!(e.annotations.len(), 1);
    }
    #[test]
    fn slider_drag_is_one_change_and_preserves_saved_revision() {
        let mut e = session();
        draw(&mut e, Rect, (0., 0.), (90., 60.));
        let saved = e.revision;
        let old = e.style();
        for i in 5..80 {
            e.set_style(ToolStyle {
                size: i as f32,
                fill_alpha: 65,
                ..old
            })
        }
        e.finish();
        e.mark_saved(saved);
        assert!(e.modified());
        e.undo();
        assert_eq!(e.annotations[0].style, old);
        assert!(!e.modified());
        e.redo();
        assert_eq!(e.annotations[0].style.size, 79.);
        e.begin_adjust();
        e.adjust.brightness = 0.65;
        e.finish();
        e.undo();
        assert!(e.adjust.is_neutral());
    }
    #[test]
    fn partial_filter_matches_full_image_after_move() {
        let mut e = session();
        for (i, v) in Arc::make_mut(&mut e.base_rgba).iter_mut().enumerate() {
            *v = (i % 241) as u8
        }
        draw(&mut e, Mosaic, (4., 10.), (47., 48.));
        draw(&mut e, Blur, (39., 20.), (72., 58.));
        e.dirty = None;
        e.nudge(6., -5.);
        let s = e.snapshot();
        let patch = crate::pipeline::render_region(&s, e.dirty);
        let full = crate::pipeline::render_region(&s, None);
        assert!(patch.width < 100 && patch.height < 80);
        assert_eq!(patch.x, 4);
        for (y, row) in patch
            .bgra
            .chunks_exact(patch.width as usize * 4)
            .enumerate()
        {
            let off = ((patch.y as usize + y) * 100 + patch.x as usize) * 4;
            assert_eq!(row, &full.bgra[off..off + row.len()])
        }
    }
}

#[test]
fn all_view_transforms_match_export_on_asymmetric_image() {
    let pixels =
        image::RgbaImage::from_fn(3, 2, |x, y| image::Rgba([(y * 3 + x) as u8, 0, 0, 255]));
    for angle in [0, 90, 180, 270] {
        for h in [false, true] {
            for v in [false, true] {
                let ed =
                    EditorSession::from_view(Path::new("x"), pixels.clone().into(), angle, h, v);
                let bytes = crate::pipeline::export_base_rgba(&ed.snapshot());
                for y in 0..2 {
                    for x in 0..3 {
                        let u = if h { 2 - x } else { x };
                        let t = if v { 1 - y } else { y };
                        let (i, j) = match angle {
                            90 => (1 - t, u),
                            180 => (2 - u, 1 - t),
                            270 => (t, 2 - u),
                            _ => (u, t),
                        };
                        assert_eq!(bytes[((j * ed.width + i) * 4) as usize], (y * 3 + x) as u8);
                    }
                }
            }
        }
    }
}
