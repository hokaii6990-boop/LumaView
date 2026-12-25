use crate::{
    export::{Action, Panel},
    gpu::WindowSurface,
    settings_ui::{SettingsTextStyle as Style, draw_action_button, draw_backdrop, draw_text},
    ui::{HitButton, ThemePalette, UiAction, draw_surface, rect_f},
};
use lumaview_editor::export::{Format, Size};
use windows::Win32::Graphics::Direct2D::{
    Common::{D2D_RECT_F, D2D1_COLOR_F},
    D2D1_ROUNDED_RECT,
};

struct Card<'a> {
    surface: &'a WindowSurface,
    th: &'a ThemePalette,
    buttons: &'a mut Vec<HitButton>,
    focus: UiAction,
    hover: UiAction,
    s: f32,
    left: f32,
    top: f32,
    width: f32,
    pitch: f32,
}

impl Card<'_> {
    fn rect(&self, x: f32, row: f32, width: f32) -> D2D_RECT_F {
        let center = self.top + (row + 0.5) * self.pitch;
        let h = (self.pitch - 5.).min(31.) / 2.;
        rect_f(
            (self.left + x) * self.s,
            (center - h) * self.s,
            (self.left + x + width) * self.s,
            (center + h) * self.s,
        )
    }
    fn label(&self, x: f32, row: f32, width: f32, text: &str, color: D2D1_COLOR_F, style: Style) {
        unsafe {
            draw_text(self.surface, color, text, self.rect(x, row, width), style);
        }
    }
    fn fill(&self, r: D2D_RECT_F, color: D2D1_COLOR_F, rad: f32) {
        unsafe {
            self.surface.brush.SetColor(&color);
            self.surface.dc.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: rad * self.s,
                    radiusY: rad * self.s,
                },
                &self.surface.brush,
            );
        }
    }
    fn button(&mut self, x: f32, row: f32, w: f32, action: Action, label: &str, primary: bool) {
        let cmd = UiAction::Export(action);
        let r = self.rect(x, row, w);
        let mut palette = *self.th;
        if self.focus == cmd {
            if primary {
                self.fill(
                    rect_f(
                        r.left - 2. * self.s,
                        r.top - 2. * self.s,
                        r.right + 2. * self.s,
                        r.bottom + 2. * self.s,
                    ),
                    self.th.accent_soft_bg,
                    8.,
                );
            } else {
                palette.surface_border = self.th.accent;
            }
        }
        unsafe {
            draw_action_button(
                self.surface,
                &palette,
                r,
                self.s,
                cmd,
                label,
                primary,
                self.hover,
                self.buttons,
            );
        }
    }
    fn segment(&mut self, x: f32, row: f32, w: f32, action: Action, label: &str, active: bool) {
        let cmd = UiAction::Export(action);
        let r = self.rect(x, row, w);
        if active || self.hover == cmd || self.focus == cmd {
            self.fill(
                r,
                if active {
                    self.th.accent_soft_bg
                } else {
                    self.th.hover_bg
                },
                6.,
            );
        }
        if self.focus == cmd {
            self.fill(
                rect_f(
                    r.left + 9. * self.s,
                    r.bottom - 2. * self.s,
                    r.right - 9. * self.s,
                    r.bottom,
                ),
                self.th.accent,
                1.,
            );
        }
        unsafe {
            draw_text(
                self.surface,
                if active {
                    self.th.accent_text
                } else {
                    self.th.text_primary
                },
                label,
                r,
                Style::Badge,
            );
        }
        self.buttons.push(HitButton {
            action: cmd,
            rect: r,
            is_bottom: false,
        });
    }
    fn setup(&mut self, p: &Panel) {
        let th = self.th;
        let width = self.width;
        let col = if width < 380. { 42. } else { 62. };
        let wide = width > 400.;
        self.label(0., 0., 160., "导出副本", th.text_primary, Style::Heading);
        self.label(
            width - 148.,
            0.,
            148.,
            "等比缩放  ·  不覆盖原图",
            th.text_secondary,
            Style::Badge,
        );
        let batch = !p.files.is_empty();
        let label = if let Some(c) = &p.current {
            if batch {
                "切换到当前图片".into()
            } else {
                format!("{}  {} × {}", c.label, c.width, c.height)
            }
        } else if batch {
            "来自磁盘".into()
        } else {
            "请选择一张或多张图片".into()
        };
        let right = if wide { 145. } else { 116. };
        if p.current.is_some() {
            self.segment(0., 1., width - right - 6., Action::Current, &label, !batch);
        } else {
            self.label(
                0.,
                1.,
                if batch { width - right } else { width },
                &label,
                th.text_secondary,
                Style::Body,
            );
        }
        let files = if batch {
            format!("已选 {} 张 · 重选", p.count())
        } else {
            "选择多张…".into()
        };
        if p.count() > 0 {
            self.button(width - right, 1., right, Action::Files, &files, batch);
        }
        for (row, title) in [(2., "格式"), (3., "尺寸"), (5., "目录")] {
            self.label(0., row, col, title, th.text_secondary, Style::Body);
        }
        let jpeg = p.options.format == Format::Jpeg;
        let fw = (width - col - if jpeg { 58. } else { 0. }) / 4.;
        for (i, (fmt, name)) in [
            (Format::Png, "PNG"),
            (Format::Jpeg, "JPEG"),
            (Format::Webp, "WebP"),
            (Format::Bmp, "BMP"),
        ]
        .into_iter()
        .enumerate()
        {
            self.segment(
                col + i as f32 * fw,
                2.,
                fw - 2.,
                Action::Format(fmt),
                name,
                p.options.format == fmt,
            );
        }
        if jpeg {
            self.button(
                width - 56.,
                2.,
                56.,
                Action::Quality,
                &format!("{}% ↻", p.options.quality),
                false,
            );
        }
        let sw = (width - col) / 5.;
        for (i, (mode, name)) in [
            (Size::Original, "原图"),
            (Size::Longest, "长边"),
            (Size::Width, "宽度"),
            (Size::Height, "高度"),
            (Size::Percent, "比例"),
        ]
        .into_iter()
        .enumerate()
        {
            self.segment(
                col + i as f32 * sw,
                3.,
                sw - 2.,
                Action::Size(mode),
                name,
                p.options.size == mode,
            );
        }
        let mut x = col;
        if p.options.size != Size::Original {
            let unit = if p.options.size == Size::Percent {
                "%"
            } else {
                "px"
            };
            let cursor = if self.focus == UiAction::Export(Action::Value) && !p.replace_value {
                "│"
            } else {
                ""
            };
            self.button(
                x,
                4.,
                90.,
                Action::Value,
                &format!("{}{cursor} {unit}", p.value),
                false,
            );
            x += 100.;
        }
        let (desc, color) = match p.checked() {
            Err(_)
                if p.options.size == Size::Percent
                    && !matches!(p.value.parse::<u32>(), Ok(1..=400)) =>
            {
                ("请输入 1 至 400%".into(), th.danger_text())
            }
            Err(_)
                if p.options.size != Size::Original
                    && !matches!(p.value.parse::<u32>(), Ok(1..=32768)) =>
            {
                ("请输入 1 至 32768 px".into(), th.danger_text())
            }
            Err(_) => ("请减小目标尺寸".into(), th.danger_text()),
            Ok(o) if !batch => {
                if let Some(c) = p.current.as_ref()
                    && let Ok((w, h)) = o.dimensions(c.width, c.height)
                {
                    (format!("输出  {w} × {h}"), th.accent_text)
                } else {
                    ("请减小目标尺寸".into(), th.danger_text())
                }
            }
            _ if p.options.size == Size::Longest => ("长边不超过设定值".into(), th.text_secondary),
            _ if p.options.size == Size::Original => {
                ("保留每张图片的尺寸".into(), th.text_secondary)
            }
            _ => ("按原比例逐张缩放".into(), th.text_secondary),
        };
        self.label(x, 4., width - x, &desc, color, Style::Body);
        let dir = p.folder.as_ref().map_or_else(
            || "请选择导出目录".into(),
            |d| d.to_string_lossy().into_owned(),
        );
        let max = ((width - col - 68.) / 11.).floor() as usize;
        let label = if dir.chars().count() > max {
            format!(
                "…{}",
                dir.chars()
                    .skip(dir.chars().count() - max + 1)
                    .collect::<String>()
            )
        } else {
            dir
        };
        self.label(
            col,
            5.,
            width - col - 68.,
            &label,
            th.text_primary,
            Style::Body,
        );
        self.button(width - 60., 5., 60., Action::Folder, "选择…", false);
        let hint = match (batch, jpeg) {
            (true, true) => "从磁盘读取 · 跳过动图 · 透明处铺白",
            (true, false) => "从磁盘读取 · 跳过动图 · 重名自动编号",
            (false, true) => "JPEG 透明处铺白 · 点击百分比切换质量",
            _ => "文件名追加 _export，重名自动编号",
        };
        self.label(
            0.,
            6.,
            width,
            p.error.as_deref().unwrap_or(hint),
            if p.error.is_some() {
                th.danger_text()
            } else {
                th.text_secondary
            },
            Style::Body,
        );
        self.button(width - 202., 7., 74., Action::Close, "取消", false);
        let start = if p.count() == 0 {
            "选择图片…".into()
        } else {
            format!("导出 {} 张", p.count())
        };
        self.button(
            width - 118.,
            7.,
            118.,
            if p.count() == 0 {
                Action::Files
            } else {
                Action::Start
            },
            &start,
            true,
        );
    }

    fn progress(&mut self, p: &Panel) {
        let th = self.th;
        let w = self.width;
        let r = &p.report;
        let done = r.processed();
        let n = p.count();
        let title = if p.stopping() {
            "正在停止…"
        } else if p.busy() {
            "正在导出…"
        } else if p.error.is_some() && done < n {
            "导出中断"
        } else if done < n {
            "导出已停止"
        } else if r.successes == 0 {
            "未导出图片"
        } else if !r.errors.is_empty() {
            "部分导出成功"
        } else {
            "导出完成"
        };
        self.label(0., 0., w - 85., title, th.text_primary, Style::Heading);
        self.label(
            w - 85.,
            0.,
            85.,
            &format!("{done} / {n}"),
            th.text_secondary,
            Style::Badge,
        );
        let bar = self.rect(0., 0.95, w);
        let t = (bar.top + bar.bottom) * 0.5;
        self.fill(
            rect_f(bar.left, t - 3. * self.s, bar.right, t + 3. * self.s),
            th.track_bg,
            3.,
        );
        if done > 0 {
            self.fill(
                rect_f(
                    bar.left,
                    t - 3. * self.s,
                    bar.left + (bar.right - bar.left) * done as f32 / n.max(1) as f32,
                    t + 3. * self.s,
                ),
                th.accent,
                3.,
            );
        }
        self.label(
            0.,
            1.8,
            w,
            &format!(
                "成功 {} 张    跳过或失败 {} 张    {}",
                r.successes,
                r.errors.len(),
                lumaview_image::loader::format_file_size(r.bytes)
            ),
            th.text_primary,
            Style::Body,
        );
        if let Some((path, reason)) = r.errors.get(p.failure_index) {
            self.label(
                0.,
                2.9,
                w,
                &format!(
                    "{} / {}  ·  {}",
                    p.failure_index + 1,
                    r.errors.len(),
                    path.file_name().unwrap_or_default().to_string_lossy()
                ),
                th.danger_text(),
                Style::Body,
            );
            self.label(0., 3.8, w, reason, th.text_secondary, Style::Body);
        } else {
            let name = r
                .last
                .as_ref()
                .and_then(|p| p.file_name())
                .unwrap_or_default()
                .to_string_lossy();
            self.label(0., 2.9, w, &name, th.text_secondary, Style::Body);
            if p.busy() {
                self.label(
                    0.,
                    3.8,
                    w,
                    "停止后保留已完成的文件",
                    th.text_secondary,
                    Style::Body,
                );
            }
        }
        if let Some(msg) = &p.error {
            self.label(0., 4.7, w, msg, th.danger_text(), Style::Body);
        }
        if p.finished {
            if r.errors.len() > 1 {
                self.button(0., 5.6, 86., Action::NextError, "下一条问题", false);
            }
            if r.last.is_some() {
                self.button(w - 196., 5.6, 108., Action::Reveal, "查看导出文件", false);
            }
        }
        self.button(
            w - 80.,
            5.6,
            80.,
            Action::Close,
            if p.finished { "完成" } else { "停止" },
            p.finished,
        );
    }
}

pub fn draw(
    surface: &WindowSurface,
    th: &ThemePalette,
    p: &Panel,
    focus: UiAction,
    hover: UiAction,
    buttons: &mut Vec<HitButton>,
) {
    let s = surface.dpi_scale;
    let (w, h) = (surface.width as f32 / s, surface.height as f32 / s);
    let running = p.busy() || p.finished;
    let rows = if running { 6.6 } else { 8. };
    let width = (w - 20.).min(488.);
    let pitch = ((h - 32.) / rows).min(41.);
    let height = pitch * rows + 16.;
    let (l, t) = ((w - width) / 2., (h - height) / 2.);
    draw_backdrop(surface, th);
    draw_surface(
        surface,
        th,
        rect_f(l * s, t * s, (l + width) * s, (t + height) * s),
        14. * s,
    );
    let pad = if w >= 480. { 22. } else { 12. };
    let mut card = Card {
        surface,
        th,
        focus,
        hover,
        buttons,
        s,
        left: l + pad,
        top: t + 8.,
        width: width - 2. * pad,
        pitch,
    };
    if running {
        card.progress(p);
    } else {
        card.setup(p);
    }
}
