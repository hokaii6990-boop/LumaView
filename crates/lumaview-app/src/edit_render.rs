//! One vector drawing path for live Direct2D and the offscreen WIC export surface.
use crate::ui::{pt2, rect_f, rgba};
use anyhow::Result;
use lumaview_editor::{
    Annotation, EditTool::*, EditorSession, Point, Snapshot, TextEdit, pipeline,
};
use std::{collections::HashMap, sync::Arc};
use windows::{
    Win32::{
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Imaging::*,
        },
        System::Com::*,
    },
    core::w,
};

pub fn hit_text_index(layout: &IDWriteTextLayout, text: &str, x: f32, y: f32) -> usize {
    let (mut trailing, mut inside, mut m) = (
        Default::default(),
        Default::default(),
        DWRITE_HIT_TEST_METRICS::default(),
    );
    unsafe {
        let _ = layout.HitTestPoint(x, y, &mut trailing, &mut inside, &mut m);
    }
    let mut n = m.textPosition + if trailing.as_bool() { m.length } else { 0 };
    for (i, c) in text.char_indices() {
        if n < c.len_utf16() as u32 {
            return i;
        }
        n -= c.len_utf16() as u32;
    }
    text.len()
}

#[derive(Default)]
pub struct Cache {
    paths: HashMap<u64, (Arc<Vec<Point>>, ID2D1PathGeometry)>,
    text: HashMap<u64, Layout>,
}
struct Layout {
    content: String,
    size: f32,
    bold: bool,
    align: u8,
    raw: IDWriteTextLayout,
    width: f32,
    height: f32,
}
impl Cache {
    pub fn prepare(&mut self, ed: &mut EditorSession, dw: &IDWriteFactory) {
        if let Some(a) = ed.object_mut()
            && a.tool == Text
            && let Ok(l) = self.layout(a, dw)
        {
            a.rect.x1 = a.rect.x0 + l.width;
            a.rect.y1 = a.rect.y0 + l.height;
        }
        if self.text.len() + self.paths.len() > ed.annotations.len() + 8 {
            self.text
                .retain(|id, _| ed.annotations.iter().any(|a| a.id == *id));
            self.paths
                .retain(|id, _| ed.annotations.iter().any(|a| a.id == *id));
        }
    }
    fn layout(&mut self, a: &Annotation, dw: &IDWriteFactory) -> Result<&Layout> {
        let stamp = a.tool == Step;
        let st = a.style;
        let size = if stamp {
            st.size * if a.number >= 100 { 0.41 } else { 0.54 }
        } else {
            st.size
        };
        let label;
        let content = if stamp {
            label = a.number.to_string();
            &label
        } else {
            &a.text
        };
        if !self.text.get(&a.id).is_some_and(|l| {
            l.content == *content && l.size == size && l.bold == st.bold && l.align == st.align
        }) {
            unsafe {
                let fmt = dw.CreateTextFormat(
                    w!("Segoe UI Variable Text"),
                    None,
                    if st.bold || stamp {
                        DWRITE_FONT_WEIGHT_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_NORMAL
                    },
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("zh-CN"),
                )?;
                fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let wide: Vec<_> = content.encode_utf16().collect();
                let raw = dw.CreateTextLayout(&wide, &fmt, 65536., 65536.)?;
                let mut m = DWRITE_TEXT_METRICS::default();
                raw.GetMetrics(&mut m)?;
                let width = if stamp {
                    st.size
                } else {
                    m.widthIncludingTrailingWhitespace.ceil().max(size * 0.35)
                };
                let height = if stamp {
                    st.size
                } else {
                    m.height.ceil().max(size)
                };
                raw.SetMaxWidth(width)?;
                raw.SetMaxHeight(height)?;
                if stamp {
                    raw.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?
                }
                raw.SetTextAlignment(match if stamp { 1 } else { st.align } {
                    1 => DWRITE_TEXT_ALIGNMENT_CENTER,
                    2 => DWRITE_TEXT_ALIGNMENT_TRAILING,
                    _ => DWRITE_TEXT_ALIGNMENT_LEADING,
                })?;
                self.text.insert(
                    a.id,
                    Layout {
                        content: content.clone(),
                        size,
                        bold: st.bold,
                        align: st.align,
                        raw,
                        width,
                        height,
                    },
                );
            }
        }
        Ok(&self.text[&a.id])
    }
    pub fn hit_text(&self, a: &Annotation, p: Point) -> usize {
        let Some(l) = self.text.get(&a.id) else {
            return a.text.len();
        };
        hit_text_index(&l.raw, &a.text, p.0 - a.rect.x0, p.1 - a.rect.y0)
    }
    pub fn caret(&self, a: &Annotation, offset: usize) -> Option<(f32, f32, f32)> {
        let l = self.text.get(&a.id)?;
        let pos = a.text.get(..offset)?.encode_utf16().count();
        let (mut x, mut y, mut m) = (0., 0., DWRITE_HIT_TEST_METRICS::default());
        unsafe {
            l.raw
                .HitTestTextPosition(pos as u32, false, &mut x, &mut y, &mut m)
                .ok()?;
        }
        Some((a.rect.x0 + x, a.rect.y0 + y, m.height.max(l.size)))
    }
    pub fn forget_draft(&mut self, id: u64) {
        self.paths.remove(&id);
    }
    fn path(&mut self, a: &Annotation, factory: &ID2D1Factory) -> Result<&ID2D1PathGeometry> {
        if !self
            .paths
            .get(&a.id)
            .is_some_and(|(p, _)| Arc::ptr_eq(p, &a.points))
        {
            unsafe {
                let g = factory.CreatePathGeometry()?;
                let sink = g.Open()?;
                let points = &a.points;
                sink.BeginFigure(pt2(points[0].0, points[0].1), D2D1_FIGURE_BEGIN_HOLLOW);
                for pair in points[1..].windows(2) {
                    let ((x, y), (u, v)) = (pair[0], pair[1]);
                    sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                        point1: pt2(x, y),
                        point2: pt2((x + u) / 2., (y + v) / 2.),
                    });
                }
                let end = points.last().unwrap();
                sink.AddLine(pt2(end.0, end.1));
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                self.paths.insert(a.id, (a.points.clone(), g));
            }
        }
        Ok(&self.paths[&a.id].1)
    }
}
pub struct Painter<'a> {
    pub dc: &'a ID2D1RenderTarget,
    pub brush: &'a ID2D1SolidColorBrush,
    pub factory: &'a ID2D1Factory,
    pub dw: &'a IDWriteFactory,
    pub round: &'a ID2D1StrokeStyle,
}
impl Painter<'_> {
    pub fn draw(
        &self,
        cache: &mut Cache,
        a: &Annotation,
        edit: Option<&TextEdit>,
        caret_visible: bool,
        unit: f32,
    ) -> Result<()> {
        let r = a.rect.bounds();
        let (dc, b) = (self.dc, self.brush);
        let box_rect = rect_f(r.x0, r.y0, r.x1, r.y1);
        let ellipse = D2D1_ELLIPSE {
            point: pt2((r.x0 + r.x1) * 0.5, (r.y0 + r.y1) * 0.5),
            radiusX: r.width() / 2.,
            radiusY: r.height() / 2.,
        };
        let s = a.style;
        let [red, g, blue] = s.color;
        let ink = rgba(red, g, blue, s.alpha as f32 / 100.);
        let fill = rgba(s.fill[0], s.fill[1], s.fill[2], s.fill_alpha as f32 / 100.);
        let stroke = Some(self.round);
        unsafe {
            b.SetColor(&ink);
            match a.tool {
                Rect | Ellipse => {
                    if s.fill_alpha != 0 {
                        b.SetColor(&fill);
                        if a.tool == Rect {
                            dc.FillRectangle(&box_rect, b)
                        } else {
                            dc.FillEllipse(&ellipse, b)
                        }
                    }
                    if s.alpha != 0 {
                        b.SetColor(&ink);
                        if a.tool == Rect {
                            dc.DrawRectangle(&box_rect, b, s.size, stroke)
                        } else {
                            dc.DrawEllipse(&ellipse, b, s.size, stroke)
                        }
                    }
                }
                Line | Arrow => {
                    let r = a.rect;
                    let end = pt2(r.x1, r.y1);
                    dc.DrawLine(pt2(r.x0, r.y0), end, b, s.size, stroke);
                    if a.tool == Arrow {
                        for (x, y) in a.arrow_head() {
                            dc.DrawLine(end, pt2(x, y), b, s.size, stroke)
                        }
                    }
                }
                Pen | Highlighter if a.points.len() >= 2 => {
                    let path = cache.path(a, self.factory)?;
                    let mut old = windows_numerics::Matrix3x2::identity();
                    dc.GetTransform(&mut old);
                    dc.SetTransform(
                        &(windows_numerics::Matrix3x2 {
                            m31: r.x0,
                            m32: r.y0,
                            ..windows_numerics::Matrix3x2::identity()
                        } * old),
                    );
                    dc.DrawGeometry(path, b, s.size, stroke);
                    dc.SetTransform(&old);
                }
                Step | Text => {
                    let l = cache.layout(a, self.dw)?;
                    if a.tool == Step {
                        dc.FillEllipse(&ellipse, b);
                        let light =
                            (red as i32 * 299 + g as i32 * 587 + blue as i32 * 114) > 168000;
                        b.SetColor(&if light {
                            rgba(19, 25, 31, ink.a)
                        } else {
                            rgba(255, 255, 255, ink.a)
                        });
                    } else {
                        let light_ink =
                            (red as i32 * 299 + g as i32 * 587 + blue as i32 * 114) > 155000;
                        if edit.is_some() {
                            let b_rect = crate::studio::text_edit_box(a, unit);
                            let box_rr = D2D1_ROUNDED_RECT {
                                rect: rect_f(b_rect.x0, b_rect.y0, b_rect.x1, b_rect.y1),
                                radiusX: (5. * unit).min(s.size * 0.28),
                                radiusY: (5. * unit).min(s.size * 0.28),
                            };
                            if s.fill_alpha == 0 {
                                b.SetColor(&if light_ink {
                                    rgba(15, 23, 42, 0.52)
                                } else {
                                    rgba(255, 255, 255, 0.66)
                                });
                                dc.FillRoundedRectangle(&box_rr, b);
                            }
                        }
                        if s.fill_alpha != 0 {
                            let pad = s.size * 0.12;
                            b.SetColor(&fill);
                            dc.FillRectangle(
                                &rect_f(
                                    r.x0 - pad,
                                    r.y0 - pad,
                                    r.x0 + l.width + pad,
                                    r.y0 + l.height + pad,
                                ),
                                b,
                            );
                        }
                        if let Some(e) = edit
                            && e.cursor != e.anchor
                        {
                            let range = e.range();
                            let start = a.text[..range.start].encode_utf16().count() as u32;
                            let len = a.text[range].encode_utf16().count() as u32;
                            let mut count = 0;
                            let _ = l
                                .raw
                                .HitTestTextRange(start, len, r.x0, r.y0, None, &mut count);
                            let mut metrics =
                                vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
                            l.raw.HitTestTextRange(
                                start,
                                len,
                                r.x0,
                                r.y0,
                                Some(&mut metrics),
                                &mut count,
                            )?;
                            b.SetColor(&rgba(56, 139, 253, 0.42));
                            for m in metrics {
                                dc.FillRectangle(
                                    &rect_f(m.left, m.top, m.left + m.width, m.top + m.height),
                                    b,
                                )
                            }
                        }
                        if edit.is_some()
                            && a.text.is_empty()
                            && let Ok(fmt) = self.dw.CreateTextFormat(
                                w!("Segoe UI Variable Text"),
                                None,
                                DWRITE_FONT_WEIGHT_NORMAL,
                                DWRITE_FONT_STYLE_NORMAL,
                                DWRITE_FONT_STRETCH_NORMAL,
                                s.size,
                                w!("zh-CN"),
                            )
                        {
                            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                            let ph: Vec<u16> = "输入文字".encode_utf16().collect();
                            let b_rect = crate::studio::text_edit_box(a, unit);
                            b.SetColor(&if light_ink {
                                rgba(248, 250, 252, 0.56)
                            } else {
                                rgba(15, 23, 42, 0.48)
                            });
                            dc.DrawText(
                                &ph,
                                &fmt,
                                &rect_f(r.x0, r.y0, b_rect.x1, b_rect.y1),
                                b,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        b.SetColor(&ink);
                    }
                    dc.DrawTextLayout(pt2(r.x0, r.y0), &l.raw, b, D2D1_DRAW_TEXT_OPTIONS_NONE);
                    if let Some(e) = edit {
                        let b_rect = crate::studio::text_edit_box(a, unit);
                        let box_rr = D2D1_ROUNDED_RECT {
                            rect: rect_f(b_rect.x0, b_rect.y0, b_rect.x1, b_rect.y1),
                            radiusX: (5. * unit).min(s.size * 0.28),
                            radiusY: (5. * unit).min(s.size * 0.28),
                        };
                        b.SetColor(&rgba(255, 255, 255, 0.92));
                        dc.DrawRoundedRectangle(&box_rr, b, 3.2 * unit, None);
                        b.SetColor(&rgba(37, 132, 245, 1.));
                        dc.DrawRoundedRectangle(&box_rr, b, 1.6 * unit, None);

                        if caret_visible && let Some((x, y, h)) = cache.caret(a, e.cursor) {
                            let light_ink =
                                (red as i32 * 299 + g as i32 * 587 + blue as i32 * 114) > 155000;
                            let (halo, core) = if light_ink {
                                (rgba(15, 23, 42, 0.9), rgba(56, 189, 248, 1.))
                            } else {
                                (rgba(255, 255, 255, 0.95), rgba(29, 78, 216, 1.))
                            };
                            for (color, sw) in [(halo, 3.6), (core, 2.0)] {
                                b.SetColor(&color);
                                dc.DrawLine(pt2(x, y), pt2(x, y + h), b, sw * unit, None)
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

pub fn bake(snapshot: &Snapshot) -> Result<Vec<u8>> {
    let mut pixels = pipeline::export_base_rgba(snapshot);
    let p = &snapshot.doc;
    if snapshot.doc.annotations.iter().any(|a| !a.tool.pixels()) {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let result = (|| -> Result<()> {
                let wic: IWICImagingFactory =
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
                let bitmap = wic.CreateBitmap(
                    p.width,
                    p.height,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapCacheOnLoad,
                )?;
                let factory: ID2D1Factory =
                    D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
                let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
                let dc = factory.CreateWicBitmapRenderTarget(
                    &bitmap,
                    &D2D1_RENDER_TARGET_PROPERTIES {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        dpiX: 96.,
                        dpiY: 96.,
                        ..Default::default()
                    },
                )?;
                let brush = dc.CreateSolidColorBrush(&rgba(0, 0, 0, 1.), None)?;
                let round = factory.CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES {
                        startCap: D2D1_CAP_STYLE_ROUND,
                        endCap: D2D1_CAP_STYLE_ROUND,
                        dashCap: D2D1_CAP_STYLE_ROUND,
                        lineJoin: D2D1_LINE_JOIN_ROUND,
                        miterLimit: 4.,
                        ..Default::default()
                    },
                    None,
                )?;
                let painter = Painter {
                    dc: &dc,
                    brush: &brush,
                    factory: &factory,
                    dw: &dw,
                    round: &round,
                };
                dc.BeginDraw();
                dc.Clear(Some(&rgba(0, 0, 0, 0.)));
                dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                let mut cache = Cache::default();
                for a in &snapshot.doc.annotations {
                    painter.draw(&mut cache, a, None, false, 1.)?;
                }
                dc.EndDraw(None, None)?;
                drop(dc);
                let pitch = p.width as usize * 4;
                let mut strip = vec![0u8; pitch * 128.min(p.height as usize)];
                for (row, chunk) in pixels.chunks_mut(strip.len()).enumerate() {
                    let rect = WICRect {
                        X: 0,
                        Y: (row * 128) as i32,
                        Width: p.width as i32,
                        Height: (chunk.len() / pitch) as i32,
                    };
                    bitmap.CopyPixels(&rect, pitch as u32, &mut strip[..chunk.len()])?;
                    pipeline::composite_bgra(chunk, &strip[..chunk.len()]);
                }
                Ok(())
            })();
            CoUninitialize();
            result?;
        }
    }
    Ok(pixels)
}
