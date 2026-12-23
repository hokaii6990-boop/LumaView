use crate::gpu::{SharedGpu, WindowSurface};
use crate::studio::{ASPECTS, CanvasHover, Field, PRESETS, Panel, SliderRect, Studio, TOOLS};
use crate::ui::{HitButton, ThemePalette, UiAction, draw_surface, pt2, rect_f, rgba};
use UiAction::{
    Copy, EditAlign, EditBold, EditCropApply, EditCropAspect, EditCropCancel, EditDelete,
    EditDuplicate, EditExit, EditFieldInput, EditFlipH, EditJpegQuality, EditLayer, EditListPage,
    EditPanel, EditPreset, EditRedo, EditReorder, EditReset, EditRotateLeft, EditRotateRight,
    EditSave, EditSaveOverwrite, EditSet, EditSwatch, EditTransparent, EditUndo, ZoomIn, ZoomOut,
    ZoomToggle,
};
use lumaview_editor::{EditTool::*, PALETTE};
use windows::Win32::Graphics::Direct2D::{Common::*, *};
use windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL;

pub unsafe fn draw_edit_canvas_overlay(
    gpu: &SharedGpu,
    surface: &WindowSurface,
    session: &Studio,
    zoom: f32,
    hovered: UiAction,
) {
    let dc = &surface.dc;
    let brush = &surface.brush;
    let unit = surface.dpi_scale / zoom;
    let painter = crate::edit_render::Painter {
        dc,
        brush,
        factory: &gpu.d2d_factory,
        dw: &gpu.dwrite,
        round: &gpu.round_stroke,
    };
    let mut cache = session.cache.borrow_mut();
    unsafe {
        for a in &session.annotations {
            let typing = session
                .typing
                .as_ref()
                .filter(|_| Some(a.id) == session.selected);
            let _ = painter.draw(&mut cache, a, typing, session.caret_visible, unit);
            // Retaining the points of a live brush would force a copy on every sample.
            if a.tool.brush()
                && Some(a.id) == session.selected
                && matches!(session.drag, Some(lumaview_editor::Drag::Draw(_)))
            {
                cache.forget_draft(a.id)
            }
        }
        // Locate a list entry without mutating selection or exported pixels.
        if session.panel == Some(Panel::Objects)
            && let EditLayer(id) = hovered
            && session.selected != Some(id)
            && let Some(a) = session.annotations.iter().find(|a| a.id == id)
        {
            let r = a.rect.bounds();
            let pad = 4. * unit;
            let frame = rect_f(r.x0 - pad, r.y0 - pad, r.x1 + pad, r.y1 + pad);
            brush.SetColor(&rgba(48, 148, 240, 0.13));
            dc.FillRectangle(&frame, brush);
            brush.SetColor(&rgba(255, 255, 255, 0.9));
            dc.DrawRectangle(&frame, brush, 3. * unit, None);
            brush.SetColor(&rgba(38, 126, 215, 1.));
            dc.DrawRectangle(&frame, brush, 1.5 * unit, None);
        }
        // Subtle hover highlight for canvas objects so the user sees what a click will grab.
        if session.drag.is_none()
            && session.typing.is_none()
            && !matches!(session.panel, Some(Panel::Pick(_)))
            && let CanvasHover::Object(id) = session.hover
            && session.selected != Some(id)
            && let Some(a) = session.annotations.iter().find(|a| a.id == id)
        {
            let r = a.rect.bounds();
            let pad = if a.tool.pixels() { 0. } else { 3. * unit };
            let frame = rect_f(r.x0 - pad, r.y0 - pad, r.x1 + pad, r.y1 + pad);
            brush.SetColor(&rgba(255, 255, 255, 0.72));
            dc.DrawRectangle(&frame, brush, 2.6 * unit, None);
            brush.SetColor(&rgba(56, 189, 248, 0.9));
            dc.DrawRectangle(&frame, brush, 1.3 * unit, None);
        }
        if let Some(a) = session.object()
            && session.typing.is_none()
            && !matches!(session.panel, Some(Panel::Pick(_)))
        {
            let r = a.rect.bounds();
            let box_rect = rect_f(r.x0, r.y0, r.x1, r.y1);
            if a.tool.pixels() && session.drag.is_some() {
                brush.SetColor(&rgba(66, 109, 202, 0.3));
                dc.FillRectangle(&box_rect, brush)
            }
            if !a.tool.line() && !(a.tool.brush() && session.drag.is_some()) {
                let pad = if a.tool.pixels() { 0. } else { 3. * unit };
                for (c, l) in [
                    (rgba(255, 255, 255, 0.8), 2.5),
                    (rgba(54, 105, 208, 0.95), 1.),
                ] {
                    brush.SetColor(&c);
                    dc.DrawRectangle(
                        &rect_f(r.x0 - pad, r.y0 - pad, r.x1 + pad, r.y1 + pad),
                        brush,
                        l * unit,
                        None,
                    );
                }
            }
            let active_resize = match session.drag {
                Some(lumaview_editor::Drag::Resize(idx, _)) => Some(idx),
                _ => None,
            };
            if session.drag.is_none() || active_resize.is_some() {
                for (idx, (x, y)) in a.handles().into_iter().enumerate() {
                    let hot = active_resize == Some(idx)
                        || (session.drag.is_none() && session.hover == CanvasHover::Handle(idx));
                    let rad = if hot { 5.6 * unit } else { 4.2 * unit };
                    let dot = D2D1_ELLIPSE {
                        point: pt2(x, y),
                        radiusX: rad,
                        radiusY: rad,
                    };
                    if hot {
                        brush.SetColor(&rgba(37, 132, 245, 1.));
                        dc.FillEllipse(&dot, brush);
                        brush.SetColor(&rgba(255, 255, 255, 1.));
                        dc.DrawEllipse(&dot, brush, 2.0 * unit, None);
                    } else {
                        brush.SetColor(&rgba(255, 255, 255, 1.));
                        dc.FillEllipse(&dot, brush);
                        brush.SetColor(&rgba(51, 98, 199, 1.));
                        dc.DrawEllipse(&dot, brush, 1.5 * unit, None);
                    }
                }
            }
        }
        // Interactive Crop Overlay with 8 resize handles and live dimension badge
        if let Some(crop) = session.crop_draft {
            let c = crop.normalized(session.width as f32, session.height as f32);
            let iw = session.width as f32;
            let ih = session.height as f32;

            brush.SetColor(&rgba(0, 0, 0, 0.58));
            dc.FillRectangle(&rect_f(0.0, 0.0, iw, c.y0), brush);
            dc.FillRectangle(&rect_f(0.0, c.y1, iw, ih), brush);
            dc.FillRectangle(&rect_f(0.0, c.y0, c.x0, c.y1), brush);
            dc.FillRectangle(&rect_f(c.x1, c.y0, iw, c.y1), brush);

            let inv_z = unit;
            brush.SetColor(&rgba(255, 255, 255, 0.28));
            let cw = c.x1 - c.x0;
            let ch = c.y1 - c.y0;
            for i in 1..=2 {
                let f = i as f32 / 3.0;
                dc.DrawLine(
                    pt2(c.x0 + cw * f, c.y0),
                    pt2(c.x0 + cw * f, c.y1),
                    brush,
                    1.0 * inv_z,
                    None,
                );
                dc.DrawLine(
                    pt2(c.x0, c.y0 + ch * f),
                    pt2(c.x1, c.y0 + ch * f),
                    brush,
                    1.0 * inv_z,
                    None,
                );
            }

            brush.SetColor(&rgba(56, 189, 248, 0.98));
            dc.DrawRectangle(&rect_f(c.x0, c.y0, c.x1, c.y1), brush, 2.0 * inv_z, None);

            // 8 Interactive Drag Handles (4 corners + 4 mid-edges)
            let mid_x = (c.x0 + c.x1) * 0.5;
            let mid_y = (c.y0 + c.y1) * 0.5;
            let active_crop = match session.drag {
                Some(lumaview_editor::Drag::CropHandle(h, _, _)) => Some(h),
                None => match session.hover {
                    CanvasHover::Crop(h) => Some(h),
                    _ => None,
                },
                _ => None,
            };
            let handle_pts = [
                (lumaview_editor::CropHandle::TopLeft, c.x0, c.y0),
                (lumaview_editor::CropHandle::Top, mid_x, c.y0),
                (lumaview_editor::CropHandle::TopRight, c.x1, c.y0),
                (lumaview_editor::CropHandle::Right, c.x1, mid_y),
                (lumaview_editor::CropHandle::BottomRight, c.x1, c.y1),
                (lumaview_editor::CropHandle::Bottom, mid_x, c.y1),
                (lumaview_editor::CropHandle::BottomLeft, c.x0, c.y1),
                (lumaview_editor::CropHandle::Left, c.x0, mid_y),
            ];
            for (h, hx, hy) in handle_pts {
                let hot = active_crop == Some(h);
                let hr = if hot { 6.6 * inv_z } else { 5.0 * inv_z };
                let dot = D2D1_ELLIPSE {
                    point: pt2(hx, hy),
                    radiusX: hr,
                    radiusY: hr,
                };
                if hot {
                    brush.SetColor(&rgba(2, 132, 199, 1.0));
                    dc.FillEllipse(&dot, brush);
                    brush.SetColor(&rgba(255, 255, 255, 0.98));
                    dc.DrawEllipse(&dot, brush, 2.0 * inv_z, None);
                } else {
                    brush.SetColor(&rgba(255, 255, 255, 0.98));
                    dc.FillEllipse(&dot, brush);
                    brush.SetColor(&rgba(2, 132, 199, 1.0));
                    dc.DrawEllipse(&dot, brush, 1.6 * inv_z, None);
                }
            }

            // Live crop size readout pill
            let dim_txt = format!("{} × {}", cw.round() as u32, ch.round() as u32);
            if let Ok(fmt) =
                gpu.create_text_format(12.0 * inv_z, crate::gpu::FontWeight::SemiBold, true)
            {
                let tw = (dim_txt.len() as f32) * 7.2 * inv_z + 14.0 * inv_z;
                let th = 22.0 * inv_z;
                let bx = (c.x0 + 6.0 * inv_z).min((iw - tw - 4.0 * inv_z).max(0.0));
                let by = if c.y0 >= th + 8.0 * inv_z {
                    c.y0 - th - 6.0 * inv_z
                } else {
                    (c.y0 + 6.0 * inv_z).min((ih - th).max(0.0))
                };
                let br = rect_f(bx, by, bx + tw, by + th);
                brush.SetColor(&rgba(15, 23, 42, 0.86));
                dc.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: br,
                        radiusX: 5.0 * inv_z,
                        radiusY: 5.0 * inv_z,
                    },
                    brush,
                );
                let wide: Vec<u16> = dim_txt.encode_utf16().collect();
                brush.SetColor(&rgba(248, 250, 252, 0.98));
                dc.DrawText(
                    &wide,
                    &fmt,
                    &br,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
    }
}

fn popup_height(p: Panel) -> Option<f32> {
    Some(match p {
        Panel::More => 174.,
        Panel::Tools => 52.,
        Panel::Color(_) => 194.,
        Panel::Number(_) => 110.,
        Panel::Adjust => 160.,
        Panel::Pick(_) | Panel::Objects => return None,
    })
}

struct Hud<'a> {
    gpu: &'a SharedGpu,
    surface: &'a WindowSurface,
    theme: &'a ThemePalette,
    s: f32,
    buttons: &'a mut Vec<HitButton>,
    sliders: &'a mut Vec<SliderRect>,
    rects: &'a mut Vec<D2D_RECT_F>,
    hovered: UiAction,
    ed: &'a Studio,
}
impl Hud<'_> {
    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
        let s = self.s;
        rect_f(x * s, y * s, (x + w) * s, (y + h) * s)
    }
    fn fill(&self, r: D2D_RECT_F, color: D2D1_COLOR_F, radius: f32) {
        let b = &self.surface.brush;
        unsafe {
            b.SetColor(&color);
            self.surface.dc.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: radius * self.s,
                    radiusY: radius * self.s,
                },
                b,
            )
        }
    }
    fn label(&self, r: D2D_RECT_F, label: &str, c: D2D1_COLOR_F) {
        let b = &self.surface.brush;
        let wide: Vec<_> = label.encode_utf16().collect();
        unsafe {
            b.SetColor(&c);
            self.surface.dc.DrawText(
                &wide,
                &self.surface.font_badge,
                &r,
                b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            )
        }
    }
    fn hit(&mut self, r: D2D_RECT_F, action: UiAction) {
        self.buttons.push(HitButton {
            action,
            rect: r,
            is_bottom: r.top > 48. * self.s,
        });
    }
    fn panel(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let r = self.rect(x, y, w, h);
        self.rects.push(r);
        draw_surface(self.surface, self.theme, r, 11. * self.s);
    }
    fn button(&mut self, x: f32, y: f32, w: f32, cmd: UiAction, label: &str, active: bool) {
        let r = self.rect(x, y, w, 28.);
        let dim = (cmd == EditUndo && !self.ed.can_undo() && self.ed.typing.is_none())
            || (cmd == EditRedo && !self.ed.can_redo())
            || (matches!(cmd, EditDuplicate | EditDelete) && self.ed.selected.is_none())
            || matches!(cmd, EditReorder(up) if !self.ed.can_reorder(up))
            || matches!(cmd, EditPanel(Panel::Objects) if self.ed.crop_draft.is_some())
            || matches!(cmd, EditListPage(next) if !self.ed.can_page(next));
        let over = !dim && self.hovered == cmd;
        let theme = self.theme;
        let primary = cmd == EditSaveOverwrite;
        if primary || active || over || matches!(cmd, EditFieldInput | EditSet(..) | ZoomToggle) {
            let bg = if primary {
                if over {
                    theme.accent_hover
                } else {
                    theme.accent
                }
            } else if over {
                theme.hover_bg
            } else if active {
                theme.accent_soft_bg
            } else {
                theme.chip_bg
            };
            self.fill(r, bg, 6.);
        }
        if cmd == EditFieldInput {
            let b = &self.surface.brush;
            unsafe {
                b.SetColor(&if active {
                    theme.accent
                } else {
                    theme.surface_border
                });
                self.surface.dc.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: r,
                        radiusX: 6. * self.s,
                        radiusY: 6. * self.s,
                    },
                    b,
                    if active { 1.6 * self.s } else { 1.0 * self.s },
                    None,
                );
            }
        }
        let fg = if primary {
            theme.primary_btn_fg
        } else if active {
            theme.accent_text
        } else if dim {
            D2D1_COLOR_F {
                a: 0.4,
                ..theme.text_secondary
            }
        } else {
            theme.text_primary
        };
        self.label(r, label, fg);
        if !dim {
            self.hit(r, cmd)
        }
    }
    fn swatch(&mut self, x: f32, y: f32, c: [u8; 3], alpha: u8, action: UiAction, selected: bool) {
        let (dc, b) = (&self.surface.dc, &self.surface.brush);
        let r = self.rect(x - 12., y - 12., 24., 24.);
        if selected || self.hovered == action {
            self.fill(r, self.theme.accent_soft_bg, 6.)
        }
        unsafe {
            let dot = D2D1_ELLIPSE {
                point: pt2(x * self.s, y * self.s),
                radiusX: 8. * self.s,
                radiusY: 8. * self.s,
            };
            b.SetColor(&rgba(c[0], c[1], c[2], alpha as f32 / 100.));
            dc.FillEllipse(&dot, b);
            b.SetColor(&if selected {
                self.theme.accent
            } else {
                self.theme.surface_border
            });
            dc.DrawEllipse(&dot, b, if selected { 1.6 * self.s } else { self.s }, None);
            if alpha == 0 {
                b.SetColor(&rgba(233, 55, 73, 1.));
                dc.DrawLine(
                    pt2((x - 6.) * self.s, (y + 6.) * self.s),
                    pt2((x + 6.) * self.s, (y - 6.) * self.s),
                    b,
                    1.5 * self.s,
                    None,
                )
            }
        }
        self.hit(r, action);
    }
    fn tool(&mut self, index: usize, x: f32, y: f32) {
        let (tool, cmd) = TOOLS[index];
        let r = self.rect(x, y, 36., 34.);
        let active = self.ed.tool == tool;
        let th = self.theme;
        if active || self.hovered == cmd {
            self.fill(
                r,
                if active {
                    th.accent_soft_bg
                } else {
                    th.hover_bg
                },
                7.,
            )
        }
        unsafe {
            self.surface.brush.SetColor(&if active {
                th.accent_text
            } else {
                th.icon_default
            });
            crate::icons::draw_edit_icon(
                self.gpu,
                self.surface,
                tool,
                (x + 18.) * self.s,
                (y + 17.) * self.s,
                self.s,
            );
        }
        self.hit(r, cmd)
    }
    fn slider(&mut self, x: f32, y: f32, w: f32, f: Field, label: &str) {
        let (lo, hi) = self.ed.range(f);
        let val = self.ed.value(f);
        let t = (val - lo) / (hi - lo).max(1.);
        self.label(self.rect(x, y, 49., 24.), label, self.theme.text_secondary);
        let percent = matches!(f, Field::Alpha | Field::FillAlpha);
        let value = if percent {
            format!("{val:.0}%")
        } else {
            format!("{val:.0}")
        };
        let vr = self.rect(x + w - 38., y + 1., 38., 22.);
        if percent && matches!(self.ed.panel, Some(Panel::Color(_))) {
            self.fill(vr, self.theme.chip_bg, 5.);
            self.hit(vr, EditPanel(Panel::Number(f)));
        }
        self.label(vr, &value, self.theme.text_primary);
        let l = x + 54.;
        let len = w - 104.;
        self.fill(self.rect(l, y + 10.5, len, 3.), self.theme.track_bg, 1.5);
        let accent = match f {
            Field::Red => rgba(230, 68, 84, 1.),
            Field::Green => rgba(19, 167, 108, 1.),
            Field::Blue => rgba(57, 132, 237, 1.),
            _ => self.theme.accent,
        };
        self.fill(self.rect(l, y + 10.5, len * t, 3.), accent, 1.5);
        self.fill(self.rect(l + len * t - 6., y + 6., 12., 12.), accent, 6.);
        self.fill(
            self.rect(l + len * t - 3.5, y + 8.5, 7., 7.),
            self.theme.knob_bg,
            3.5,
        );
        self.sliders.push(SliderRect {
            kind: f,
            track: self.rect(l, y, len, 24.),
        });
    }
    fn properties(&mut self, w: f32, y: f32) {
        use Field::*;
        let ed = self.ed;
        let t = ed.active();
        let s = ed.style();
        if t == Crop {
            let has = ed.crop_draft.is_some();
            let bw = ((w - 32. - if has { 92. } else { 0. }) / 5.).min(52.);
            let x = (w - bw * 5. - if has { 92. } else { 0. }) * 0.5;
            for (i, &a) in ASPECTS.iter().enumerate() {
                self.button(
                    x + i as f32 * bw,
                    y,
                    bw,
                    EditCropAspect(i as u8),
                    a.label(),
                    a == ed.crop_aspect,
                )
            }
            if has {
                self.button(x + 5. * bw, y, 46., EditCropCancel, "取消", false);
                self.button(x + 5. * bw + 46., y, 46., EditCropApply, "应用", true)
            }
            return;
        }
        if t == Select {
            self.label(
                self.rect(0., y, w, 28.),
                if w >= 420. {
                    "单击选择标注，拖动端点调整大小　·　空格 + 拖动平移画布"
                } else {
                    "单击选择标注，拖动端点调整大小"
                },
                self.theme.text_secondary,
            );
            return;
        }
        if t == Adjust {
            self.button(
                w / 2. - 46.,
                y,
                92.,
                EditPanel(Panel::Adjust),
                "调色参数",
                ed.panel == Some(Panel::Adjust),
            );
            return;
        }
        let mut controls = vec![];
        let color = |fill| EditPanel(Panel::Color(fill));
        let field = |f| EditPanel(Panel::Number(f));
        let compact = w < 480.;
        if !t.pixels() {
            controls.push((
                color(false),
                if compact {
                    String::new()
                } else {
                    if t == Text {
                        "字色"
                    } else if t.shape() {
                        "描边"
                    } else {
                        "颜色"
                    }
                    .into()
                },
                if compact { 28. } else { 62. },
            ));
        }
        let name = match t {
            Text => "字号",
            Step => "直径",
            Mosaic => "方块",
            Blur => "强度",
            _ => "线宽",
        };
        controls.push((field(Size), format!("{} {:.0}", name, s.size), 72.));
        if t.shape() || t == Text {
            controls.push((
                color(true),
                if t == Text {
                    "底色".into()
                } else {
                    "填充".into()
                },
                60.,
            ));
        }
        if t == Text {
            controls.push((EditBold, "B".into(), 28.));
            controls.push((
                EditAlign,
                ["左对齐", "居中", "右对齐"][s.align as usize].into(),
                54.,
            ));
        }
        if t == Step {
            controls.push((
                field(Number),
                format!(
                    "{} {:.0}",
                    if ed.selected.is_some() {
                        "编号"
                    } else {
                        "起始"
                    },
                    ed.value(Number)
                ),
                72.,
            ))
        }
        if ed.selected.is_some() {
            if t.shape() || t.pixels() {
                for (f, n) in [(Width, "宽"), (Height, "高")] {
                    controls.push((
                        field(f),
                        format!("{n} {:.0}", ed.value(f)),
                        if compact { 55. } else { 66. },
                    ));
                }
            }
            if w >= 520. && ed.panel != Some(Panel::Objects) {
                controls.push((EditDuplicate, "副本".into(), 42.))
            }
            if ed.panel != Some(Panel::Objects) {
                controls.push((EditDelete, "删除".into(), 42.))
            }
        }
        controls.push((EditReset, "↺".into(), 28.));
        let total = controls.iter().map(|i| i.2).sum::<f32>();
        let scale = ((w - 24.) / total).min(1.);
        let mut x = (w - total * scale) / 2.;
        for (act, label, bw) in controls {
            let bw = bw * scale;
            let active = match act {
                EditPanel(p) => ed.panel == Some(p),
                EditBold => s.bold,
                _ => false,
            };
            if let EditPanel(Panel::Color(fill)) = act {
                self.button(x, y, bw, act, "", active);
                self.swatch(
                    x + 14.,
                    y + 14.,
                    if fill { s.fill } else { s.color },
                    if fill { s.fill_alpha } else { s.alpha },
                    act,
                    false,
                );
                if !label.is_empty() {
                    self.label(
                        self.rect(x + 25., y, bw - 25., 28.),
                        &label,
                        self.theme.text_primary,
                    )
                }
            } else {
                self.button(x, y, bw, act, &label, active)
            }
            x += bw;
        }
    }
    fn objects(&mut self, list: crate::layout::ObjectList) {
        use crate::layout::{LIST_ROW, LIST_TOP, LIST_WIDTH};
        let (x, y) = (list.left, LIST_TOP);
        let th = self.theme;
        let ed = self.ed;
        let count = ed.annotations.len();
        let start = ed.first_object;
        self.panel(x, y, LIST_WIDTH, list.height);
        self.label(
            self.rect(x + 9., y + 7., 60., 28.),
            "标注列表",
            th.text_primary,
        );
        let range = if count == 0 {
            "0".into()
        } else if count <= list.rows {
            format!("{count} 项")
        } else {
            format!("{}–{} / {}", start + 1, start + list.rows, count)
        };
        self.label(
            self.rect(x + 69., y + 7., 92., 28.),
            &range,
            th.text_secondary,
        );
        self.button(x + 163., y + 7., 25., EditListPage(false), "‹", false);
        self.button(x + 189., y + 7., 25., EditListPage(true), "›", false);
        self.button(x + 217., y + 7., 26., UiAction::EditListClose, "×", false);
        self.fill(
            self.rect(x + 12., y + 41., LIST_WIDTH - 24., 1.),
            th.sep_line,
            0.,
        );
        if count == 0 {
            self.label(
                self.rect(x, y + 46., LIST_WIDTH, 36.),
                "在画布上添加标注后会显示在这里",
                th.text_secondary,
            );
        }
        for (row, a) in ed.stack().skip(start).take(list.rows).enumerate() {
            let top = y + 45. + row as f32 * LIST_ROW;
            let cmd = EditLayer(a.id);
            let active = ed.selected == Some(a.id);
            let r = self.rect(x + 7., top, LIST_WIDTH - 14., LIST_ROW - 2.);
            self.hit(r, cmd);
            if active || self.hovered == cmd {
                self.fill(
                    r,
                    if active {
                        th.accent_soft_bg
                    } else {
                        th.hover_bg
                    },
                    7.,
                );
            }
            if active {
                self.fill(self.rect(x + 7., top + 9., 3., 18.), th.accent, 1.5);
            }
            let fg = if active {
                th.accent_text
            } else {
                th.text_primary
            };
            let label = match a.tool {
                Text => {
                    let mut name = String::new();
                    let mut space = 22;
                    for c in a.text.chars() {
                        let units = if c.is_ascii() { 1 } else { 2 };
                        if c == '\n' || units > space {
                            name.push('…');
                            break;
                        }
                        name.push(c);
                        space -= units;
                    }
                    if name.trim().is_empty() {
                        "文字".into()
                    } else {
                        name
                    }
                }
                Step => format!("序号  {}", a.number),
                Arrow => "箭头".into(),
                Line => "直线".into(),
                Rect => "矩形".into(),
                Ellipse => "椭圆".into(),
                Pen => "画笔".into(),
                Highlighter => "荧光笔".into(),
                Blur => "模糊".into(),
                Mosaic => "马赛克".into(),
                _ => continue,
            };
            unsafe {
                self.surface.brush.SetColor(&fg);
                crate::icons::draw_edit_icon(
                    self.gpu,
                    self.surface,
                    a.tool,
                    (x + 29.) * self.s,
                    (top + 18.) * self.s,
                    self.s * 0.9,
                );
                self.surface.dc.DrawText(
                    &label.encode_utf16().collect::<Vec<_>>(),
                    &self.surface.font_body,
                    &self.rect(x + 48., top, 166., 36.),
                    &self.surface.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            if !matches!(a.tool, Text | Step) {
                let b = a.rect.bounds();
                let size = format!("{:.0} × {:.0}", b.width(), b.height());
                self.label(self.rect(x + 98., top, 94., 36.), &size, th.text_secondary);
            }
            if a.tool.pixels() {
                self.label(
                    self.rect(x + 192., top, 46., 36.),
                    "底图",
                    th.text_secondary,
                );
            } else {
                let [red, green, blue] = if a.style.alpha == 0 {
                    a.style.fill
                } else {
                    a.style.color
                };
                self.fill(
                    self.rect(x + 221., top + 12., 12., 12.),
                    th.surface_border,
                    6.,
                );
                self.fill(
                    self.rect(x + 222., top + 13., 10., 10.),
                    rgba(red, green, blue, 1.),
                    5.,
                );
            }
        }
        let footer = y + list.height - 43.;
        self.fill(
            self.rect(x + 12., footer, LIST_WIDTH - 24., 1.),
            th.sep_line,
            0.,
        );
        for (i, (cmd, label)) in [
            (EditDuplicate, "创建副本"),
            (EditReorder(true), "上移"),
            (EditReorder(false), "下移"),
            (EditDelete, "删除"),
        ]
        .into_iter()
        .enumerate()
        {
            self.button(x + 8. + i as f32 * 59., footer + 7., 58., cmd, label, false);
        }
    }

    fn popup(&mut self, p: Panel, w: f32, h: f32, count: usize) {
        use Field::*;
        let ed = self.ed;
        let th = self.theme;
        let Some(height) = popup_height(p) else {
            return;
        };
        let width = 320.;
        let left = if p == Panel::More {
            w - width - 10.
        } else {
            (w - width) * 0.5
        };
        let top = if p == Panel::More {
            50.
        } else if height + 154. > h {
            h - height - 12.
        } else {
            h - height - 104.
        };

        if height + 154. > h
            && matches!(p, Panel::Color(_) | Panel::Adjust)
            && let Some(kind) = ed.active_slider
        {
            let y = h - 43.;
            self.panel(left, y, width, 36.);
            let label = match kind {
                Red => "红",
                Green => "绿",
                Blue => "蓝",
                Brightness => "亮度",
                Contrast => "对比度",
                Saturation => "饱和度",
                Warmth => "色温",
                _ => "不透明度",
            };
            self.slider(left + 10., y + 6., 300., kind, label);
            return;
        }
        self.panel(left, top, width, height);
        let (x, y) = (left + 10., top + 9.);
        match p {
            Panel::More => {
                for (i, (cmd, label)) in [
                    (EditRotateLeft, "向左旋转"),
                    (EditRotateRight, "向右旋转"),
                    (EditFlipH, "水平翻转"),
                    (ZoomOut, "缩小"),
                    (ZoomToggle, "适配 / 1:1"),
                    (ZoomIn, "放大"),
                ]
                .into_iter()
                .enumerate()
                {
                    self.button(
                        x + 100. * (i % 3) as f32,
                        y + 31. * (i / 3) as f32,
                        98.,
                        cmd,
                        label,
                        false,
                    );
                }
                self.button(
                    x,
                    y + 65.,
                    149.,
                    EditJpegQuality,
                    &format!("JPEG 质量  {}%", ed.jpeg_quality),
                    false,
                );
                self.button(x + 150., y + 65., 150., EditSave, "另存为…", false);
                self.button(
                    x,
                    y + 97.,
                    210.,
                    crate::ui::UiAction::CopyAndReturn,
                    "复制并返回（不保存）",
                    false,
                );
                self.button(
                    x + 215.,
                    y + 97.,
                    85.,
                    EditPanel(Panel::Objects),
                    "标注列表",
                    false,
                );
                self.button(
                    x,
                    y + 129.,
                    300.,
                    UiAction::Export(crate::export::Action::Open),
                    "调整尺寸与批量导出  Ctrl+E",
                    false,
                );
            }
            Panel::Tools => {
                let start = x + (300. - (TOOLS.len() - count) as f32 * 43.) / 2.;
                for i in count..TOOLS.len() {
                    self.tool(i, start + 43. * (i - count) as f32, y);
                }
            }
            Panel::Number(f) => {
                let value = ed
                    .input
                    .as_ref()
                    .map_or_else(|| format!("{:.0}", ed.value(f)), |v| format!("{v}│"));
                self.button(x, y, 68., EditFieldInput, &value, ed.input.is_some());
                let presets = match f {
                    Size if ed.active() == Text => [12, 18, 24, 32, 48, 64],
                    Size if ed.active() == Step => [16, 24, 32, 44, 56, 80],
                    Width | Height => [32, 64, 128, 256, 512, 1024],
                    Number => [1, 2, 3, 5, 10, 20],
                    Alpha | FillAlpha => [0, 10, 25, 50, 75, 100],
                    _ => [1, 3, 5, 8, 16, 32],
                };
                for (i, n) in presets.into_iter().enumerate() {
                    self.button(
                        x + 73. + 38. * i as f32,
                        y,
                        36.,
                        EditSet(f, n),
                        &n.to_string(),
                        ed.value(f) == n as f32,
                    );
                }
                self.slider(
                    x,
                    y + 34.,
                    300.,
                    f,
                    match f {
                        Number => "编号",
                        Width => "宽度",
                        Height => "高度",
                        Alpha | FillAlpha => "不透明度",
                        _ => "像素",
                    },
                );
                self.button(x + 100., y + 63., 100., EditPanel(p), "完成", true);
            }
            Panel::Color(fill) => {
                let rgb = ed.rgb();
                for (i, c) in PALETTE
                    .into_iter()
                    .chain([[255, 228, 0], [139, 92, 246], [0, 0, 0], [255, 255, 255]])
                    .enumerate()
                {
                    self.swatch(
                        x + 15. + 30. * i as f32,
                        y + 12.,
                        c,
                        100,
                        EditSwatch(c),
                        rgb == c,
                    )
                }
                if ed.prefs.recent.is_empty() {
                    self.label(
                        self.rect(x, y + 27., 300., 24.),
                        "点击色值输入 HEX，点击百分比调节不透明度",
                        th.text_secondary,
                    );
                } else {
                    self.label(self.rect(x, y + 27., 48., 24.), "最近", th.text_secondary);
                }
                for (i, &c) in ed.prefs.recent.iter().take(8).enumerate() {
                    self.swatch(
                        x + 65. + 30. * i as f32,
                        y + 39.,
                        c,
                        100,
                        EditSwatch(c),
                        rgb == c,
                    )
                }
                let hex = ed.input.as_ref().map_or_else(
                    || format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]),
                    |v| format!("{v}│"),
                );
                self.button(x, y + 54., 86., EditFieldInput, &hex, ed.input.is_some());
                self.button(
                    x + 90.,
                    y + 54.,
                    62.,
                    EditPanel(Panel::Pick(fill)),
                    "吸管",
                    false,
                );
                self.button(
                    x + 155.,
                    y + 54.,
                    81.,
                    EditTransparent,
                    if fill {
                        "无填充"
                    } else if ed.active().shape() {
                        "无描边"
                    } else {
                        "透明"
                    },
                    false,
                );
                self.button(x + 238., y + 54., 62., EditPanel(p), "完成", true);
                for (i, (f, n)) in [
                    (Red, "红"),
                    (Green, "绿"),
                    (Blue, "蓝"),
                    (if fill { FillAlpha } else { Alpha }, "不透明度"),
                ]
                .into_iter()
                .enumerate()
                {
                    self.slider(x, y + 83. + 24. * i as f32, 300., f, n)
                }
            }
            Panel::Adjust => {
                for (i, preset) in PRESETS.iter().enumerate() {
                    self.button(
                        x + i as f32 * 60.,
                        y,
                        59.,
                        EditPreset(i as u8),
                        preset.label(),
                        ed.adjust.preset == *preset,
                    )
                }
                for (i, (f, n)) in [
                    (Brightness, "亮度"),
                    (Contrast, "对比度"),
                    (Saturation, "饱和度"),
                    (Warmth, "色温"),
                ]
                .into_iter()
                .enumerate()
                {
                    self.slider(x, y + 34. + 27. * i as f32, 300., f, n)
                }
            }
            _ => {}
        }
    }
}
#[allow(clippy::too_many_arguments)]
pub unsafe fn draw_edit_hud(
    gpu: &SharedGpu,
    surface: &WindowSurface,
    theme: &ThemePalette,
    w: f32,
    h: f32,
    s: f32,
    zoom: f32,
    ed: &Studio,
    hovered: UiAction,
    buttons: &mut Vec<HitButton>,
    sliders: &mut Vec<SliderRect>,
    rects: &mut Vec<D2D_RECT_F>,
) {
    let (w, h) = (w / s, h / s);
    let mut ui = Hud {
        gpu,
        surface,
        theme,
        s,
        buttons,
        sliders,
        rects,
        hovered,
        ed,
    };
    let top = ui.rect(0., 0., w, 46.);
    ui.rects.push(top);
    ui.fill(top, theme.top_bar_bg, 0.);
    ui.fill(ui.rect(0., 45., w, 1.), theme.top_bar_border, 0.);
    ui.button(10., 9., 60., EditExit, "‹  返回", false);
    ui.button(76., 9., 42., EditUndo, "撤销", false);
    ui.button(120., 9., 42., EditRedo, "重做", false);
    ui.fill(ui.rect(169., 14., 1., 18.), theme.sep_line, 0.);
    if w >= 436. {
        ui.button(
            176.,
            9.,
            78.,
            EditPanel(Panel::Objects),
            &format!("标注  {}", ed.annotations.len()),
            ed.panel == Some(Panel::Objects),
        );
    } else if w >= 360. {
        ui.button(
            171.,
            9.,
            24.,
            EditPanel(Panel::Objects),
            "≡",
            ed.panel == Some(Panel::Objects),
        );
    }
    if w >= 920. && ed.modified() {
        ui.fill(ui.rect(268., 20., 6., 6.), theme.accent, 3.);
        ui.label(ui.rect(278., 9., 44., 28.), "未保存", theme.text_secondary);
    }
    if w >= 596. {
        let text = if matches!(ed.panel, Some(Panel::Pick(_))) {
            "点击画布取色，Esc 取消".into()
        } else {
            format!(
                "{} × {}     {}",
                ed.width,
                ed.height,
                crate::ui::zoom_label(zoom)
            )
        };
        ui.button((w / 2. - 80.).max(260.), 9., 160., ZoomToggle, &text, false)
    }
    if matches!(ed.panel, Some(Panel::Pick(_))) && w <= 520. && ed.pick_at.get().is_none() {
        ui.fill(
            ui.rect(w / 2. - 78., h - 77., 156., 28.),
            theme.surface_bg,
            6.,
        );
        ui.label(
            ui.rect(w / 2. - 78., h - 77., 156., 28.),
            "点击画布取色，Esc 取消",
            theme.text_primary,
        );
    }
    if w >= 760. {
        ui.button(
            w - 244.,
            9.,
            58.,
            UiAction::Export(crate::export::Action::Open),
            "导出",
            false,
        );
    }
    ui.button(w - 182., 9., 46., Copy, "复制", false);
    ui.fill(ui.rect(w - 131., 14., 1., 18.), theme.sep_line, 0.);
    let save_label = if ed.source_path.as_os_str().is_empty() {
        "另存为"
    } else {
        "覆盖原图"
    };
    ui.button(w - 124., 9., 78., EditSaveOverwrite, save_label, false);
    ui.button(
        w - 42.,
        9.,
        32.,
        EditPanel(Panel::More),
        "•••",
        ed.panel == Some(Panel::More),
    );
    let count = crate::layout::dock_count(w);
    let objects = (ed.panel == Some(Panel::Objects))
        .then(|| crate::layout::ObjectList::layout(w, h, ed.annotations.len()));
    let hide_dock = objects.is_some_and(|list| list.height + crate::layout::LIST_TOP + 104. > h)
        || matches!(ed.panel, Some(Panel::Pick(_)))
        || ed
            .panel
            .and_then(popup_height)
            .is_some_and(|height| height + 154. > h);
    if !hide_dock {
        let n = count + usize::from(count < 13);
        let width = (40. * n as f32 + 20.).max(420.).min(w - 20.);
        let left = (w - width) * 0.5;
        ui.panel(left, h - 94., width, 82.);
        ui.properties(w, h - 88.);
        ui.fill(
            ui.rect(left + 12., h - 55., width - 24., 1.),
            theme.sep_line,
            0.,
        );
        let x = (w - n as f32 * 40.) / 2. + 2.;
        for i in 0..count {
            ui.tool(i, x + 40. * i as f32, h - 51.)
        }
        if count < 13 {
            let x = x + count as f32 * 40.;
            ui.button(
                x,
                h - 48.,
                36.,
                EditPanel(Panel::Tools),
                "•••",
                ed.panel == Some(Panel::Tools) || TOOLS[count..].iter().any(|(t, _)| *t == ed.tool),
            );
        }
    }
    if let Some(list) = objects {
        ui.objects(list)
    } else if let Some(p) = ed.panel {
        ui.popup(p, w, h, count)
    }
}
