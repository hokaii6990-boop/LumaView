use crate::gpu::{SharedGpu, WindowSurface};
use crate::ui::{UiAction, pt2, rect_f};
use lumaview_editor::EditTool;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_F, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_ELLIPSE,
    D2D1_QUADRATIC_BEZIER_SEGMENT, D2D1_ROUNDED_RECT, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, ID2D1DeviceContext, ID2D1PathGeometry,
    ID2D1SolidColorBrush,
};

#[derive(Debug, Clone, Copy, PartialEq)]
enum SvgSeg {
    MoveTo(f32, f32),
    LineTo(f32, f32),
    CubicTo(f32, f32, f32, f32, f32, f32),
    QuadTo(f32, f32, f32, f32),
    ArcTo {
        rx: f32,
        ry: f32,
        rot_deg: f32,
        large_arc: bool,
        sweep_cw: bool,
        x: f32,
        y: f32,
    },
    Close,
}

struct PathScanner<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> PathScanner<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            bytes: s.as_bytes(),
            pos: 0,
        }
    }

    fn skip_sep(&mut self) {
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b.is_ascii_whitespace() || b == b',' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek_cmd(&mut self) -> Option<u8> {
        self.skip_sep();
        let &b = self.bytes.get(self.pos)?;
        if b.is_ascii_alphabetic() {
            Some(b)
        } else {
            None
        }
    }

    fn has_number(&mut self) -> bool {
        self.skip_sep();
        let Some(&b) = self.bytes.get(self.pos) else {
            return false;
        };
        b.is_ascii_digit() || b == b'-' || b == b'+' || b == b'.'
    }

    fn next_float(&mut self) -> Option<f32> {
        self.skip_sep();
        let start = self.pos;
        if let Some(&b) = self.bytes.get(self.pos)
            && (b == b'-' || b == b'+')
        {
            self.pos += 1;
        }
        let mut saw_digit = false;
        while let Some(&b) = self.bytes.get(self.pos) {
            if b.is_ascii_digit() {
                saw_digit = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if let Some(&b'.') = self.bytes.get(self.pos) {
            self.pos += 1;
            while let Some(&b) = self.bytes.get(self.pos) {
                if b.is_ascii_digit() {
                    saw_digit = true;
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }
        if !saw_digit {
            self.pos = start;
            return None;
        }
        if let Some(&b) = self.bytes.get(self.pos)
            && (b == b'e' || b == b'E')
        {
            let exp_start = self.pos;
            self.pos += 1;
            if let Some(&sign) = self.bytes.get(self.pos)
                && (sign == b'-' || sign == b'+')
            {
                self.pos += 1;
            }
            let mut exp_digits = false;
            while let Some(&d) = self.bytes.get(self.pos) {
                if d.is_ascii_digit() {
                    exp_digits = true;
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if !exp_digits {
                self.pos = exp_start;
            }
        }
        std::str::from_utf8(&self.bytes[start..self.pos])
            .ok()?
            .parse::<f32>()
            .ok()
    }

    fn next_flag(&mut self) -> Option<bool> {
        self.skip_sep();
        let &b = self.bytes.get(self.pos)?;
        if b == b'0' {
            self.pos += 1;
            Some(false)
        } else if b == b'1' {
            self.pos += 1;
            Some(true)
        } else {
            None
        }
    }
}

fn parse_svg_path(d: &str) -> Vec<SvgSeg> {
    let mut sc = PathScanner::new(d);
    let mut out = Vec::with_capacity(32);
    let mut cmd: u8 = 0;
    let mut cur = (0.0f32, 0.0f32);
    let mut start = (0.0f32, 0.0f32);
    let mut last_cubic: Option<(f32, f32)> = None;
    let mut last_quad: Option<(f32, f32)> = None;

    loop {
        if let Some(c) = sc.peek_cmd() {
            sc.pos += 1;
            cmd = c;
            if cmd == b'Z' || cmd == b'z' {
                out.push(SvgSeg::Close);
                cur = start;
                last_cubic = None;
                last_quad = None;
                continue;
            }
        } else if cmd == 0 || !sc.has_number() {
            break;
        }

        let rel = cmd.is_ascii_lowercase();
        let base_x = if rel { cur.0 } else { 0.0 };
        let base_y = if rel { cur.1 } else { 0.0 };

        match cmd {
            b'M' | b'm' => {
                let (Some(x), Some(y)) = (sc.next_float(), sc.next_float()) else {
                    break;
                };
                cur = (base_x + x, base_y + y);
                start = cur;
                out.push(SvgSeg::MoveTo(cur.0, cur.1));
                cmd = if rel { b'l' } else { b'L' };
                last_cubic = None;
                last_quad = None;
            }
            b'L' | b'l' => {
                let (Some(x), Some(y)) = (sc.next_float(), sc.next_float()) else {
                    break;
                };
                cur = (base_x + x, base_y + y);
                out.push(SvgSeg::LineTo(cur.0, cur.1));
                last_cubic = None;
                last_quad = None;
            }
            b'H' | b'h' => {
                let Some(x) = sc.next_float() else {
                    break;
                };
                cur.0 = base_x + x;
                out.push(SvgSeg::LineTo(cur.0, cur.1));
                last_cubic = None;
                last_quad = None;
            }
            b'V' | b'v' => {
                let Some(y) = sc.next_float() else {
                    break;
                };
                cur.1 = base_y + y;
                out.push(SvgSeg::LineTo(cur.0, cur.1));
                last_cubic = None;
                last_quad = None;
            }
            b'C' | b'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    sc.next_float(),
                    sc.next_float(),
                    sc.next_float(),
                    sc.next_float(),
                    sc.next_float(),
                    sc.next_float(),
                ) else {
                    break;
                };
                let c1 = (base_x + x1, base_y + y1);
                let c2 = (base_x + x2, base_y + y2);
                cur = (base_x + x, base_y + y);
                out.push(SvgSeg::CubicTo(c1.0, c1.1, c2.0, c2.1, cur.0, cur.1));
                last_cubic = Some(c2);
                last_quad = None;
            }
            b'S' | b's' => {
                let (Some(x2), Some(y2), Some(x), Some(y)) = (
                    sc.next_float(),
                    sc.next_float(),
                    sc.next_float(),
                    sc.next_float(),
                ) else {
                    break;
                };
                let c1 = match last_cubic {
                    Some((px, py)) => (2.0 * cur.0 - px, 2.0 * cur.1 - py),
                    None => cur,
                };
                let c2 = (base_x + x2, base_y + y2);
                cur = (base_x + x, base_y + y);
                out.push(SvgSeg::CubicTo(c1.0, c1.1, c2.0, c2.1, cur.0, cur.1));
                last_cubic = Some(c2);
                last_quad = None;
            }
            b'Q' | b'q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) = (
                    sc.next_float(),
                    sc.next_float(),
                    sc.next_float(),
                    sc.next_float(),
                ) else {
                    break;
                };
                let c1 = (base_x + x1, base_y + y1);
                cur = (base_x + x, base_y + y);
                out.push(SvgSeg::QuadTo(c1.0, c1.1, cur.0, cur.1));
                last_quad = Some(c1);
                last_cubic = None;
            }
            b'T' | b't' => {
                let (Some(x), Some(y)) = (sc.next_float(), sc.next_float()) else {
                    break;
                };
                let c1 = match last_quad {
                    Some((px, py)) => (2.0 * cur.0 - px, 2.0 * cur.1 - py),
                    None => cur,
                };
                cur = (base_x + x, base_y + y);
                out.push(SvgSeg::QuadTo(c1.0, c1.1, cur.0, cur.1));
                last_quad = Some(c1);
                last_cubic = None;
            }
            b'A' | b'a' => {
                let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep), Some(x), Some(y)) = (
                    sc.next_float(),
                    sc.next_float(),
                    sc.next_float(),
                    sc.next_flag(),
                    sc.next_flag(),
                    sc.next_float(),
                    sc.next_float(),
                ) else {
                    break;
                };
                cur = (base_x + x, base_y + y);
                out.push(SvgSeg::ArcTo {
                    rx: rx.abs(),
                    ry: ry.abs(),
                    rot_deg: rot,
                    large_arc: large,
                    sweep_cw: sweep,
                    x: cur.0,
                    y: cur.1,
                });
                last_cubic = None;
                last_quad = None;
            }
            _ => break,
        }
    }

    out
}

unsafe fn build_svg_geometry(
    gpu: &SharedGpu,
    d: &str,
    cx: f32,
    cy: f32,
    unit: f32,
    rot_deg: f32,
    filled: bool,
) -> Option<ID2D1PathGeometry> {
    let segs = parse_svg_path(d);
    if segs.is_empty() {
        return None;
    }

    let rad = rot_deg.to_radians();
    let (sin_r, cos_r) = rad.sin_cos();
    let map = |vx: f32, vy: f32| {
        let dx = vx - 12.0;
        let dy = vy - 12.0;
        let (rx, ry) = if rot_deg == 0.0 {
            (dx, dy)
        } else {
            (dx * cos_r - dy * sin_r, dx * sin_r + dy * cos_r)
        };
        pt2(cx + rx * unit, cy + ry * unit)
    };

    unsafe {
        let geo = gpu.d2d_factory.CreatePathGeometry().ok()?;
        let sink = geo.Open().ok()?;
        let begin_flag = if filled {
            D2D1_FIGURE_BEGIN_FILLED
        } else {
            D2D1_FIGURE_BEGIN_HOLLOW
        };
        let mut fig_open = false;

        for seg in segs {
            match seg {
                SvgSeg::MoveTo(x, y) => {
                    if fig_open {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    sink.BeginFigure(map(x, y), begin_flag);
                    fig_open = true;
                }
                SvgSeg::LineTo(x, y) if fig_open => {
                    sink.AddLine(map(x, y));
                }
                SvgSeg::CubicTo(x1, y1, x2, y2, x, y) if fig_open => {
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: map(x1, y1),
                        point2: map(x2, y2),
                        point3: map(x, y),
                    });
                }
                SvgSeg::QuadTo(x1, y1, x, y) if fig_open => {
                    sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                        point1: map(x1, y1),
                        point2: map(x, y),
                    });
                }
                SvgSeg::ArcTo {
                    rx,
                    ry,
                    rot_deg: seg_rot,
                    large_arc,
                    sweep_cw,
                    x,
                    y,
                } if fig_open => {
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: map(x, y),
                        size: D2D_SIZE_F {
                            width: rx * unit,
                            height: ry * unit,
                        },
                        rotationAngle: seg_rot + rot_deg,
                        sweepDirection: if sweep_cw {
                            D2D1_SWEEP_DIRECTION_CLOCKWISE
                        } else {
                            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                        },
                        arcSize: if large_arc {
                            D2D1_ARC_SIZE_LARGE
                        } else {
                            D2D1_ARC_SIZE_SMALL
                        },
                    });
                }
                SvgSeg::Close if fig_open => {
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    fig_open = false;
                }
                _ => {}
            }
        }
        if fig_open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close().ok()?;
        Some(geo.into())
    }
}

struct IconCanvas<'a> {
    gpu: &'a SharedGpu,
    dc: &'a ID2D1DeviceContext,
    brush: &'a ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    unit: f32,
    sw: f32,
}

impl<'a> IconCanvas<'a> {
    #[inline]
    fn pt(&self, vx: f32, vy: f32) -> windows_numerics::Vector2 {
        pt2(
            self.cx + (vx - 12.0) * self.unit,
            self.cy + (vy - 12.0) * self.unit,
        )
    }

    #[inline]
    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT {
            rect: rect_f(
                self.cx + (x - 12.0) * self.unit,
                self.cy + (y - 12.0) * self.unit,
                self.cx + (x + w - 12.0) * self.unit,
                self.cy + (y + h - 12.0) * self.unit,
            ),
            radiusX: 0.0,
            radiusY: 0.0,
        }
    }

    unsafe fn stroke_svg_rot(&self, d: &str, rot_deg: f32, sw: f32) {
        unsafe {
            if let Some(geo) =
                build_svg_geometry(self.gpu, d, self.cx, self.cy, self.unit, rot_deg, false)
            {
                self.dc
                    .DrawGeometry(&geo, self.brush, sw, Some(&self.gpu.round_stroke));
            }
        }
    }

    #[inline]
    unsafe fn stroke_svg(&self, d: &str) {
        unsafe {
            self.stroke_svg_rot(d, 0.0, self.sw);
        }
    }

    unsafe fn fill_svg(&self, d: &str) {
        unsafe {
            if let Some(geo) =
                build_svg_geometry(self.gpu, d, self.cx, self.cy, self.unit, 0.0, true)
            {
                self.dc.FillGeometry(&geo, self.brush, None);
            }
        }
    }

    #[inline]
    unsafe fn stroke_circle(&self, vx: f32, vy: f32, vr: f32) {
        unsafe {
            self.dc.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: self.pt(vx, vy),
                    radiusX: vr * self.unit,
                    radiusY: vr * self.unit,
                },
                self.brush,
                self.sw,
                Some(&self.gpu.round_stroke),
            );
        }
    }

    #[inline]
    unsafe fn fill_circle(&self, vx: f32, vy: f32, vr: f32) {
        unsafe {
            self.dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: self.pt(vx, vy),
                    radiusX: vr * self.unit,
                    radiusY: vr * self.unit,
                },
                self.brush,
            );
        }
    }

    #[inline]
    unsafe fn stroke_rounded_rect(&self, x: f32, y: f32, w: f32, h: f32, rx: f32) {
        let mut rr = self.rect(x, y, w, h);
        rr.radiusX = rx * self.unit;
        rr.radiusY = rx * self.unit;
        unsafe {
            self.dc
                .DrawRoundedRectangle(&rr, self.brush, self.sw, Some(&self.gpu.round_stroke));
        }
    }

    #[inline]
    unsafe fn fill_rounded_rect(&self, x: f32, y: f32, w: f32, h: f32, rx: f32) {
        let mut rr = self.rect(x, y, w, h);
        rr.radiusX = rx * self.unit;
        rr.radiusY = rx * self.unit;
        unsafe {
            self.dc.FillRoundedRectangle(&rr, self.brush);
        }
    }
}

const LUCIDE_SETTINGS: &str = "M9.671 4.136a2.34 2.34 0 0 1 4.659 0 2.34 2.34 0 0 0 3.319 1.915 2.34 2.34 0 0 1 2.33 4.033 2.34 2.34 0 0 0 0 3.831 2.34 2.34 0 0 1-2.33 4.033 2.34 2.34 0 0 0-3.319 1.915 2.34 2.34 0 0 1-4.659 0 2.34 2.34 0 0 0-3.32-1.915 2.34 2.34 0 0 1-2.33-4.033 2.34 2.34 0 0 0 0-3.831A2.34 2.34 0 0 1 6.35 6.051a2.34 2.34 0 0 0 3.319-1.915";
const LUCIDE_MOON: &str = "M20.985 12.486a9 9 0 1 1-9.473-9.472c.405-.022.617.46.402.803a6 6 0 0 0 8.268 8.268c.344-.215.825-.004.803.401";
const LUCIDE_PIN_BODY: &str = "M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z";
const LUCIDE_PLAY: &str = "M6 4.75a1.75 1.75 0 0 1 2.63-1.51l11.2 6.5a1.75 1.75 0 0 1 0 3.02l-11.2 6.5A1.75 1.75 0 0 1 6 17.75z";
const LUCIDE_PENCIL: &str = "M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z M15 5l4 4";

/// Draws Lucide & ImageGlass Onda vector icons on a crisp 24x24 unit grid via Direct2D.
#[allow(clippy::too_many_arguments)]
pub unsafe fn draw_ui_icon(
    gpu: &SharedGpu,
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    action: UiAction,
    cx: f32,
    cy: f32,
    s: f32,
    maximized: bool,
    dark_mode: bool,
    pinned: bool,
) {
    let ic = IconCanvas {
        gpu,
        dc,
        brush,
        cx,
        cy,
        unit: 0.78 * s,
        sw: 1.48 * s,
    };
    unsafe {
        match action {
            UiAction::ToggleInfoPanel | UiAction::SettingsTabAbout => {
                ic.stroke_circle(12.0, 12.0, 9.6);
                ic.stroke_svg("M12 16v-4");
                ic.fill_circle(12.0, 8.0, 0.98);
            }
            UiAction::ToggleFilmstrip => {
                ic.stroke_rounded_rect(3.0, 3.0, 18.0, 18.0, 2.4);
                ic.stroke_svg("M9 3v18");
            }
            UiAction::OpenSettings => {
                ic.stroke_svg(LUCIDE_SETTINGS);
                ic.stroke_circle(12.0, 12.0, 3.0);
            }
            UiAction::ToggleTheme | UiAction::SetDarkMode(_) => {
                if action == UiAction::SetDarkMode(false)
                    || (action == UiAction::ToggleTheme && dark_mode)
                {
                    ic.stroke_circle(12.0, 12.0, 4.0);
                    ic.stroke_svg(
                        "M12 2v2 M12 20v2 M4.93 4.93l1.41 1.41 M17.66 17.66l1.41 1.41 M2 12h2 M20 12h2 M6.34 17.66l-1.41 1.41 M19.07 4.93l-1.41 1.41",
                    );
                } else {
                    ic.stroke_svg(LUCIDE_MOON);
                }
            }
            UiAction::SettingsTabGeneral => {
                ic.stroke_svg("M3 7h3 M11 7h10 M3 17h10 M18 17h3");
                ic.stroke_circle(8.5, 7., 2.5);
                ic.stroke_circle(15.5, 17., 2.5);
            }
            UiAction::SetWheelZoom(_) => {
                ic.stroke_rounded_rect(5., 2., 14., 20., 7.);
                ic.stroke_svg("M12 6v4");
            }
            UiAction::ToggleCheckerboard => {
                ic.stroke_rounded_rect(3., 3., 18., 18., 2.5);
                for (x, y) in [(9., 3.), (3., 9.), (15., 9.), (9., 15.)] {
                    ic.fill_rounded_rect(x, y, 6., 6., 0.);
                }
            }
            UiAction::ToggleFitSmall => {
                ic.stroke_svg(
                    "M9 3H3v6 M15 3h6v6 M3 15v6h6 M21 15v6h-6 M8 16l8-8 M11 8h5v5 M8 11v5h5",
                );
            }
            UiAction::ToggleIcc => {
                for (x, y) in [(12., 8.), (8., 15.), (16., 15.)] {
                    ic.stroke_circle(x, y, 5.6);
                }
            }
            UiAction::ToggleAnimations => {
                ic.stroke_circle(12., 12., 9.5);
                ic.fill_svg(
                    "M9.5 8a.7.7 0 0 1 1-.6l6.3 4a.7.7 0 0 1 0 1.2l-6.3 4a.7.7 0 0 1-1-.6z",
                );
            }
            UiAction::ToggleRememberBounds => {
                ic.stroke_rounded_rect(2.5, 4., 19., 16., 2.4);
                ic.stroke_svg("M3 9h18");
                ic.fill_circle(6., 6.5, 0.8);
                ic.fill_circle(9., 6.5, 0.8);
            }
            UiAction::ToggleAutoUpdate => {
                ic.stroke_svg(
                    "M21 4v6h-6 M3 20v-6h6 M21 10a9.2 9.2 0 0 0-17-2 M3 14a9.2 9.2 0 0 0 17 2",
                );
            }
            UiAction::OpenDefaultApps | UiAction::OpenRepo | UiAction::OpenChangelogWeb => {
                ic.stroke_svg("M10 5H5a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-5 M14 3h7v7 M21 3L10 14");
            }
            UiAction::OpenChangelog => {
                ic.stroke_svg(
                    "M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z M14 2v6h6 M8 13h8 M8 17h5",
                );
            }
            UiAction::Pin => {
                if pinned {
                    let base = brush.GetColor();
                    let soft = D2D1_COLOR_F {
                        a: base.a * 0.25,
                        ..base
                    };
                    brush.SetColor(&soft);
                    ic.fill_svg(LUCIDE_PIN_BODY);
                    brush.SetColor(&base);
                    ic.stroke_svg(LUCIDE_PIN_BODY);
                    ic.stroke_svg("M12 17v5");
                } else {
                    ic.stroke_svg_rot(LUCIDE_PIN_BODY, 45.0, ic.sw);
                    ic.stroke_svg_rot("M12 17v5", 45.0, ic.sw);
                }
            }
            UiAction::Minimize => {
                ic.stroke_svg("M5.5 12h13");
            }
            UiAction::Maximize => {
                if maximized {
                    ic.stroke_rounded_rect(4.0, 8.0, 12.0, 12.0, 2.2);
                    ic.stroke_svg("M8 5h10a2 2 0 0 1 2 2v10");
                } else {
                    ic.stroke_rounded_rect(4.5, 4.5, 15.0, 15.0, 2.5);
                }
            }
            UiAction::Close => {
                ic.stroke_svg("M6.5 6.5l11 11 M17.5 6.5l-11 11");
            }
            UiAction::Prev => {
                ic.stroke_svg_rot("m14.5 18-6-6 6-6", 0.0, 1.65 * s);
            }
            UiAction::Next => {
                ic.stroke_svg_rot("m9.5 18 6-6-6-6", 0.0, 1.65 * s);
            }
            UiAction::ZoomOut => {
                ic.stroke_circle(11.0, 11.0, 7.8);
                ic.stroke_svg("m20.5 20.5-4.2-4.2 M8 11h6");
            }
            UiAction::ZoomIn => {
                ic.stroke_circle(11.0, 11.0, 7.8);
                ic.stroke_svg("m20.5 20.5-4.2-4.2 M11 8v6 M8 11h6");
            }
            UiAction::RotateLeft | UiAction::ResetWindowBounds => {
                ic.stroke_svg("M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8 M3 3v5h5");
            }
            UiAction::RotateRight => {
                ic.stroke_svg("M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8 M21 3v5h-5");
            }
            UiAction::FlipH => {
                ic.stroke_rounded_rect(3.5, 10.0, 5.2, 10.2, 1.7);
                ic.stroke_rounded_rect(15.3, 10.0, 5.2, 10.2, 1.7);
                ic.stroke_svg(
                    "M4.5 6C8.2 2.4 15.8 2.4 19.5 6 M4.5 3v3h3 M16.5 6h3V3 M12 10.2v2.4 M12 17.6V20",
                );
            }
            UiAction::Copy => {
                ic.stroke_rounded_rect(8.0, 8.0, 13.5, 13.5, 2.2);
                ic.stroke_svg("M4.5 16c-1.1 0-2-.9-2-2V4.5c0-1.1.9-2 2-2H14c1.1 0 2 .9 2 2");
            }
            UiAction::OpenFile | UiAction::OpenConfigDir => {
                ic.stroke_svg(
                    "M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z",
                );
            }
            _ => {}
        }
    }
}

/// Draws crisp vector Play / Pause glyphs for the animated image toggle pill.
pub unsafe fn draw_anim_toggle_icon(
    gpu: &SharedGpu,
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    s: f32,
    playing: bool,
) {
    let ic = IconCanvas {
        gpu,
        dc,
        brush,
        cx,
        cy,
        unit: 0.56 * s,
        sw: 1.35 * s,
    };
    unsafe {
        if playing {
            for vx in [7.2, 13.4] {
                ic.fill_rounded_rect(vx, 5.2, 3.4, 13.6, 1.2);
            }
        } else {
            let base = brush.GetColor();
            let soft = D2D1_COLOR_F {
                a: base.a * 0.20,
                ..base
            };
            brush.SetColor(&soft);
            ic.fill_svg(LUCIDE_PLAY);
            brush.SetColor(&base);
            ic.stroke_svg(LUCIDE_PLAY);
        }
    }
}

/// Draws the Lucide empty-state photo frame icon inside the launch card.
pub unsafe fn draw_empty_image_icon(
    gpu: &SharedGpu,
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    s: f32,
) {
    let ic = IconCanvas {
        gpu,
        dc,
        brush,
        cx,
        cy,
        unit: 1.18 * s,
        sw: 1.85 * s,
    };
    unsafe {
        ic.stroke_rounded_rect(3.0, 3.0, 18.0, 18.0, 2.5);
        ic.fill_circle(9.0, 9.0, 1.75);
        ic.stroke_svg("m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21");
    }
}

/// Draws the redesigned 12 editor tool icons on a 24x24 grid.
pub unsafe fn draw_edit_icon(
    gpu: &SharedGpu,
    surface: &WindowSurface,
    tool: EditTool,
    cx: f32,
    cy: f32,
    s: f32,
) {
    let brush = &surface.brush;
    let ic = IconCanvas {
        gpu,
        dc: &surface.dc,
        brush,
        cx,
        cy,
        unit: 0.78 * s,
        sw: 1.48 * s,
    };
    unsafe {
        match tool {
            EditTool::Select => ic.stroke_svg("M4 3 20 12 13 13 10 20 4 3 M13 13 20 20"),
            EditTool::Crop => {
                ic.stroke_svg("M6 2v14a2 2 0 0 0 2 2h14 M18 22V8a2 2 0 0 0-2-2H2");
            }
            EditTool::Adjust => {
                ic.stroke_svg(
                    "M10 5H3 M12 19H3 M14 3v4 M16 17v4 M21 12h-9 M21 19h-5 M21 5h-7 M8 10v4 M8 12H3",
                );
            }
            EditTool::Arrow => {
                ic.stroke_svg("M7 7h10v10 M7 17 17 7");
            }
            EditTool::Line => {
                ic.stroke_svg("M6.5 17.5 17.5 6.5");
                ic.stroke_circle(5.0, 19.0, 2.0);
                ic.stroke_circle(19.0, 5.0, 2.0);
            }
            EditTool::Rect => {
                ic.stroke_rounded_rect(3.0, 5.0, 18.0, 14.0, 2.5);
            }
            EditTool::Ellipse => {
                surface.dc.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: pt2(cx, cy),
                        radiusX: 9.0 * ic.unit,
                        radiusY: 6.5 * ic.unit,
                    },
                    brush,
                    ic.sw,
                    Some(&gpu.round_stroke),
                );
            }
            EditTool::Pen => {
                ic.stroke_svg(LUCIDE_PENCIL);
            }
            EditTool::Highlighter => {
                ic.stroke_svg(
                    "m9 11-6 6v3h9l3-3 M22 12l-4.6 4.6a2 2 0 0 1-2.8 0l-5.2-5.2a2 2 0 0 1 0-2.8L14 4",
                );
            }
            EditTool::Step => {
                ic.stroke_circle(12.0, 12.0, 9.0);
                ic.stroke_svg("M10.8 9.2 12.4 8v8 M10.5 16h3.8");
            }
            EditTool::Text => {
                ic.stroke_svg("M12 4v16 M4 7V5a1 1 0 0 1 1-1h14a1 1 0 0 1 1 1v2 M9 20h6");
            }
            EditTool::Mosaic => {
                let base = brush.GetColor();
                let opacities = [[1.0, 0.28, 0.72], [0.28, 1.0, 0.24], [0.72, 0.24, 1.0]];
                let starts = [4.0f32, 9.8, 15.6];
                for (r, row_op) in opacities.iter().enumerate() {
                    for (c, &op) in row_op.iter().enumerate() {
                        brush.SetColor(&D2D1_COLOR_F {
                            a: base.a * op,
                            ..base
                        });
                        ic.fill_rounded_rect(starts[c], starts[r], 4.4, 4.4, 1.1);
                    }
                }
                brush.SetColor(&base);
            }
            EditTool::Blur => {
                let base = brush.GetColor();
                for (vx, vy, vr, op) in [
                    (9.6f32, 13.8f32, 5.0f32, 0.86f32),
                    (15.0, 10.8, 4.5, 0.45),
                    (12.0, 7.4, 2.6, 0.22),
                ] {
                    brush.SetColor(&D2D1_COLOR_F {
                        a: base.a * op,
                        ..base
                    });
                    ic.fill_circle(vx, vy, vr);
                }
                brush.SetColor(&base);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lucide_settings_and_pin_paths_cleanly() {
        let gear = parse_svg_path(LUCIDE_SETTINGS);
        assert!(
            matches!(gear.first(), Some(SvgSeg::MoveTo(x, y)) if (*x - 9.671).abs() < 0.01 && (*y - 4.136).abs() < 0.01)
        );
        let arc_count = gear
            .iter()
            .filter(|s| matches!(s, SvgSeg::ArcTo { .. }))
            .count();
        assert_eq!(arc_count, 12);

        let pin = parse_svg_path(LUCIDE_PIN_BODY);
        assert!(
            matches!(pin.first(), Some(SvgSeg::MoveTo(x, y)) if (*x - 9.0).abs() < 0.01 && (*y - 10.76).abs() < 0.01)
        );
        assert!(matches!(pin.last(), Some(SvgSeg::Close)));

        let moon = parse_svg_path(LUCIDE_MOON);
        assert!(moon.iter().any(|s| matches!(
            s,
            SvgSeg::ArcTo {
                large_arc: true,
                ..
            }
        )));
    }

    #[test]
    fn parses_compact_arc_flags_and_adjacent_decimals() {
        let segs = parse_svg_path("M10 10a2 2 0 01-1.5.5l-.5-.5z");
        assert_eq!(segs.len(), 4);
        assert!(matches!(
            segs[1],
            SvgSeg::ArcTo {
                rx,
                ry,
                large_arc: false,
                sweep_cw: true,
                x,
                y,
                ..
            } if (rx - 2.0).abs() < 1e-4 && (ry - 2.0).abs() < 1e-4 && (x - 8.5).abs() < 1e-4 && (y - 10.5).abs() < 1e-4
        ));
        assert!(
            matches!(segs[2], SvgSeg::LineTo(x, y) if (x - 8.0).abs() < 1e-4 && (y - 10.0).abs() < 1e-4)
        );
        assert!(matches!(segs[3], SvgSeg::Close));
    }
}
