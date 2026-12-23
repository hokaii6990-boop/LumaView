use crate::{
    dialog::{Dialog, Leave, NameField, Prompt},
    gpu::{SharedGpu, WindowSurface},
    settings_ui::{
        SettingsTextStyle as Style, draw_action_button, draw_backdrop, draw_close, draw_text,
    },
    ui::{
        HitButton, ThemePalette,
        UiAction::{self, DialogCancel, DialogClose, DialogConfirm, DialogInput},
        draw_surface, pt2, rect_f, rgba,
    },
};
use windows::Win32::Graphics::{
    Direct2D::{
        Common::D2D_RECT_F, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_NONE,
        D2D1_ROUNDED_RECT,
    },
    DirectWrite::{DWRITE_HIT_TEST_METRICS, IDWriteTextLayout},
};

pub struct FieldLayout {
    raw: IDWriteTextLayout,
    origin: f32,
    scroll: f32,
    pub caret: (i32, i32),
}

impl FieldLayout {
    pub fn hit(&self, text: &str, x: f32) -> usize {
        crate::edit_render::hit_text_index(&self.raw, text, x - self.origin, 0.)
    }
}

fn rounded(rect: D2D_RECT_F, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    }
}

fn draw_input(
    gpu: &SharedGpu,
    surface: &WindowSurface,
    theme: &ThemePalette,
    field: &NameField,
    rect: D2D_RECT_F,
    focused: bool,
) {
    let (dc, brush, s) = (&surface.dc, &surface.brush, surface.dpi_scale);
    let left = rect.left + 11. * s;
    let end = rect.right - 11. * s;
    let mut right = end;
    unsafe {
        let shape = rounded(rect, 7. * s);
        brush.SetColor(&theme.chip_bg);
        dc.FillRoundedRectangle(&shape, brush);
        brush.SetColor(&if focused {
            theme.accent
        } else {
            theme.surface_border
        });
        dc.DrawRoundedRectangle(&shape, brush, if focused { 1.5 * s } else { s }, None);
        if !field.suffix.is_empty() {
            let width = gpu
                .measure_text_width(&surface.font_body, &field.suffix)
                .min(80. * s);
            let sep = end - width - 10. * s;
            right = sep - 9. * s;
            brush.SetColor(&theme.sep_line);
            dc.DrawLine(
                pt2(sep, rect.top + 8. * s),
                pt2(sep, rect.bottom - 8. * s),
                brush,
                s,
                None,
            );
            draw_text(
                surface,
                theme.text_secondary,
                &field.suffix,
                rect_f(end - width, rect.top, end + s, rect.bottom),
                Style::Body,
            );
        }
        let wide: Vec<u16> = field.text.encode_utf16().collect();
        let Ok(raw) =
            gpu.dwrite
                .CreateTextLayout(&wide, &surface.font_body, 65536., rect.bottom - rect.top)
        else {
            return;
        };
        let position = |i| {
            let mut x = 0.;
            let pos = field.text[..i].encode_utf16().count() as u32;
            let _ = raw.HitTestTextPosition(
                pos,
                false,
                &mut x,
                &mut 0.,
                &mut DWRITE_HIT_TEST_METRICS::default(),
            );
            x
        };
        let x = position(field.selection.cursor);
        let visible = (right - left - 2. * s).max(0.);
        let prev = field.layout.borrow().as_ref().map_or(0., |old| old.scroll);
        let scroll = prev
            .min((position(field.text.len()) - visible).max(0.))
            .clamp((x - visible).max(0.), x.max(0.));
        let origin = left + s - scroll;
        let caret = origin + x;
        let top = rect.top + 9. * s;
        let bottom = rect.bottom - 9. * s;
        dc.PushAxisAlignedClip(
            &rect_f(left, rect.top, right, rect.bottom),
            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        );
        if focused && !field.selection.range().is_empty() {
            let anchor = origin + position(field.selection.anchor);
            brush.SetColor(&windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                a: 0.28,
                ..theme.accent
            });
            dc.FillRectangle(
                &rect_f(anchor.min(caret), top - s, anchor.max(caret), bottom + s),
                brush,
            );
        }
        brush.SetColor(&theme.text_primary);
        dc.DrawTextLayout(
            pt2(origin, rect.top),
            &raw,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
        );
        if focused {
            brush.SetColor(&theme.accent_text);
            dc.DrawLine(pt2(caret, top), pt2(caret, bottom), brush, 1.25 * s, None);
        }
        dc.PopAxisAlignedClip();
        *field.layout.borrow_mut() = Some(FieldLayout {
            raw,
            origin,
            scroll,
            caret: (caret.round() as i32, bottom.round() as i32),
        });
    }
}

fn file_label(gpu: &SharedGpu, surface: &WindowSurface, name: &str, width: f32) -> String {
    if gpu.measure_text_width(&surface.font_body, name) <= width {
        return name.to_owned();
    }
    let chars: Vec<_> = name.chars().collect();
    let label = |n: usize| -> String {
        chars[..n.div_ceil(2)]
            .iter()
            .chain([&'…'])
            .chain(&chars[chars.len() - n / 2..])
            .collect()
    };
    let (mut lo, mut hi) = (0, chars.len());
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if gpu.measure_text_width(&surface.font_body, &label(mid)) <= width {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    label(lo)
}

pub fn draw_dialog(
    gpu: &SharedGpu,
    surface: &WindowSurface,
    theme: &ThemePalette,
    dialog: &Dialog,
    hovered: UiAction,
    buttons: &mut Vec<HitButton>,
) {
    let (w, h, s) = (
        surface.width as f32,
        surface.height as f32,
        surface.dpi_scale,
    );
    let (title, message, confirm, target) = match &dialog.prompt {
        Prompt::Export(p) => {
            return crate::export_ui::draw(surface, theme, p, dialog.focus, hovered, buttons);
        }
        Prompt::Rename(f) => (
            "重命名图片",
            f.error.unwrap_or("仅修改文件名，扩展名保持不变。"),
            "重命名",
            None,
        ),
        Prompt::Replace {
            dest,
            original: true,
            ..
        } => (
            "覆盖原图？",
            "将写入静态图，不保留原始 EXIF。无法撤销。",
            "覆盖保存",
            Some(dest),
        ),
        Prompt::Replace {
            dest,
            original: false,
            ..
        } => (
            "替换已有文件？",
            "目标文件夹中已有同名文件，替换后无法撤销。",
            "替换文件",
            Some(dest),
        ),
        Prompt::Recycle(path) => (
            "移至回收站？",
            "稍后可以从回收站还原这张图片。",
            "移至回收站",
            Some(path),
        ),
        Prompt::Discard(leave) => (
            "放弃未保存的修改？",
            match leave {
                Leave::CloseWindow => "关闭窗口后，未保存的修改将丢失。",
                Leave::OpenDropped(_) => "打开其他图片后，未保存的修改将丢失。",
                Leave::ExitEditor => "退出编辑后，未保存的修改将丢失。",
            },
            "放弃修改",
            None,
        ),
    };
    let cw = (400. * s).min(w - 24. * s);
    let ch = if matches!(dialog.prompt, Prompt::Discard(_)) {
        146. * s
    } else {
        184. * s
    };
    let (l, t) = (((w - cw) * 0.5).round(), ((h - ch) * 0.5).round());
    let (r, b) = (l + cw, t + ch);
    let (left, right) = (l + 20. * s, r - 20. * s);
    draw_backdrop(surface, theme);
    draw_surface(surface, theme, rect_f(l, t, r, b), 14. * s);
    let mut primary = *theme;
    if matches!(dialog.prompt, Prompt::Recycle(_) | Prompt::Discard(_)) {
        primary.accent = rgba(190, 46, 68, 1.);
        primary.accent_hover = rgba(167, 35, 56, 1.);
        primary.primary_btn_fg = rgba(255, 255, 255, 1.);
    }
    unsafe {
        draw_text(
            surface,
            theme.text_primary,
            title,
            rect_f(left, t + 12. * s, right - 24. * s, t + 40. * s),
            Style::Title,
        );
        draw_close(
            surface,
            theme,
            r - 40. * s,
            t + 12. * s,
            DialogClose,
            hovered,
            buttons,
        );
        let row = rect_f(left, t + 51. * s, right, t + 89. * s);
        let mut color = theme.text_secondary;
        if let Prompt::Rename(field) = &dialog.prompt {
            draw_input(gpu, surface, theme, field, row, dialog.focus == DialogInput);
            buttons.push(HitButton {
                action: DialogInput,
                rect: row,
                is_bottom: false,
            });
            if field.error.is_some() {
                color = theme.danger_text();
            }
        } else if let Some(dest) = target {
            surface.brush.SetColor(&theme.chip_bg);
            surface
                .dc
                .FillRoundedRectangle(&rounded(row, 7. * s), &surface.brush);
            let file = dest.file_name().unwrap_or_default().to_string_lossy();
            let label = file_label(gpu, surface, &file, right - left - 22. * s);
            draw_text(
                surface,
                theme.text_primary,
                &label,
                rect_f(left + 11. * s, row.top, right - 10. * s, row.bottom),
                Style::Body,
            );
        }
        draw_text(
            surface,
            color,
            message,
            rect_f(left, b - 88. * s, right, b - 60. * s),
            Style::Body,
        );
        for (action, label, x, width, palette) in [
            (DialogCancel, "取消", right - 177. * s, 76., theme),
            (DialogConfirm, confirm, right - 92. * s, 92., &primary),
        ] {
            let rect = rect_f(x, b - 49. * s, x + width * s, b - 17. * s);
            draw_action_button(
                surface,
                palette,
                rect,
                s,
                action,
                label,
                action == DialogConfirm,
                hovered,
                buttons,
            );
            if dialog.focus == action {
                surface.brush.SetColor(&palette.accent);
                let ring = rect_f(
                    rect.left - 2.5 * s,
                    rect.top - 2.5 * s,
                    rect.right + 2.5 * s,
                    rect.bottom + 2.5 * s,
                );
                surface
                    .dc
                    .DrawRoundedRectangle(&rounded(ring, 8. * s), &surface.brush, s, None);
            }
        }
    }
}
