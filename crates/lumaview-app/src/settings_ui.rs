mod changelog;
mod layout;
use crate::gpu::{SharedGpu, WindowSurface};
use crate::ui::{HitButton, ThemePalette, UiAction, draw_surface, pt2, rect_f, rgba};
use SettingsTextStyle as Style;
use changelog::ChangeKind;
pub use layout::Layout;
use layout::{GROUPS, bounds, scope_badge_width};
use lumaview_core::AppConfig;
use lumaview_core::updater::{current_version, is_updater_configured};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_BRUSH_PROPERTIES1, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_ROUNDED_RECT,
    ID2D1BitmapBrush1,
};
use windows_numerics::Matrix3x2;
type Rect = D2D_RECT_F;
type Color = D2D1_COLOR_F;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    About,
    Changelog,
}

#[derive(Debug, Clone)]
pub enum AboutUpdateStatus {
    Idle,
    Checking,
    UpToDate,
    Available {
        version: String,
        notes: Option<String>,
    },
    Updating(String),
    Unavailable,
    Error(String),
}

pub struct SettingsViewParams<'a> {
    pub tab: SettingsTab,
    pub config: &'a AppConfig,
    pub update_status: &'a AboutUpdateStatus,
    pub hovered: UiAction,
    pub scroll_y: f32,
    pub focus: UiAction,
}

pub(crate) fn draw_backdrop(surface: &WindowSurface, theme: &ThemePalette) {
    unsafe {
        surface.brush.SetColor(&if theme.dark {
            crate::ui::rgba(0, 0, 0, 0.54)
        } else {
            crate::ui::rgba(17, 24, 30, 0.36)
        });
        surface.dc.FillRectangle(
            &rect_f(0., 0., surface.width as f32, surface.height as f32),
            &surface.brush,
        );
    }
}

pub(crate) unsafe fn draw_close(
    surface: &WindowSurface,
    theme: &ThemePalette,
    x: f32,
    y: f32,
    action: UiAction,
    hovered: UiAction,
    buttons: &mut Vec<HitButton>,
) {
    let s = surface.dpi_scale;
    let rect = rect_f(x, y, x + 28.0 * s, y + 28.0 * s);
    let over = hovered == action;
    unsafe {
        if over {
            surface.brush.SetColor(&theme.hover_bg);
            surface.dc.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect,
                    radiusX: 6.0 * s,
                    radiusY: 6.0 * s,
                },
                &surface.brush,
            );
        }
        let cx = (rect.left + rect.right) * 0.5;
        let cy = (rect.top + rect.bottom) * 0.5;
        let d = 4.0 * s;
        surface.brush.SetColor(&theme.icon_default);
        surface.dc.DrawLine(
            pt2(cx - d, cy - d),
            pt2(cx + d, cy + d),
            &surface.brush,
            1.4 * s,
            None,
        );
        surface.dc.DrawLine(
            pt2(cx + d, cy - d),
            pt2(cx - d, cy + d),
            &surface.brush,
            1.4 * s,
            None,
        );
    }
    buttons.push(HitButton {
        action,
        rect,
        is_bottom: false,
    });
}

pub(crate) enum SettingsTextStyle {
    Title,
    Heading,
    Section,
    Body,
    BodyRight,
    BodyWrap,
    Badge,
    Small,
}

pub(crate) unsafe fn draw_text(
    surface: &WindowSurface,
    color: D2D1_COLOR_F,
    text: &str,
    rect: D2D_RECT_F,
    style: SettingsTextStyle,
) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    let fmt = match style {
        SettingsTextStyle::Title => &surface.font_title,
        SettingsTextStyle::Heading => &surface.font_heading,
        SettingsTextStyle::Section => &surface.font_section,
        SettingsTextStyle::Body => &surface.font_body,
        SettingsTextStyle::BodyRight => &surface.font_body_right,
        SettingsTextStyle::BodyWrap => &surface.font_body_wrap,
        SettingsTextStyle::Badge => &surface.font_badge,
        SettingsTextStyle::Small => &surface.font_small,
    };
    unsafe {
        surface.brush.SetColor(&color);
        surface.dc.DrawText(
            &wide,
            fmt,
            &rect,
            &surface.brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn draw_action_button(
    surface: &WindowSurface,
    theme: &ThemePalette,
    rect: D2D_RECT_F,
    s: f32,
    action: UiAction,
    label: &str,
    primary: bool,
    hovered: UiAction,
    buttons: &mut Vec<HitButton>,
) {
    let over = hovered == action;
    let fill = if primary {
        if over {
            theme.accent_hover
        } else {
            theme.accent
        }
    } else if over {
        theme.hover_bg
    } else {
        theme.chip_bg
    };
    unsafe {
        surface.brush.SetColor(&fill);
        surface.dc.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect,
                radiusX: 6.0 * s,
                radiusY: 6.0 * s,
            },
            &surface.brush,
        );
        if !primary {
            surface.brush.SetColor(&theme.surface_border);
            surface.dc.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect,
                    radiusX: 6.0 * s,
                    radiusY: 6.0 * s,
                },
                &surface.brush,
                s,
                None,
            );
        }
        draw_text(
            surface,
            if primary {
                theme.primary_btn_fg
            } else {
                theme.text_primary
            },
            label,
            rect,
            SettingsTextStyle::Badge,
        );
    }
    buttons.push(HitButton {
        action,
        rect,
        is_bottom: false,
    });
}

fn intersect_rect(a: D2D_RECT_F, b: D2D_RECT_F) -> Option<D2D_RECT_F> {
    let rect = D2D_RECT_F {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    (rect.right > rect.left && rect.bottom > rect.top).then_some(rect)
}

impl AboutUpdateStatus {
    fn action(&self) -> Option<(UiAction, &'static str)> {
        match self {
            Self::Idle if is_updater_configured() => Some((UiAction::CheckUpdates, "检查更新")),
            Self::UpToDate => Some((UiAction::CheckUpdates, "重新检查")),
            Self::Available { .. } => Some((UiAction::InstallUpdate, "立即安装")),
            Self::Error(_) => Some((UiAction::CheckUpdates, "重试")),
            _ => None,
        }
    }
}

pub fn settings_max_scroll(w: f32, h: f32, s: f32, tab: SettingsTab) -> f32 {
    Layout::new(w, h, s, tab).max_scroll
}

struct Artwork {
    brush: ID2D1BitmapBrush1,
    w: f32,
    h: f32,
}

impl Artwork {
    fn new(surface: &WindowSurface, data: &[u8]) -> Option<Self> {
        let (w, h, px) = lumaview_image::loader::decode_asset(data).ok()?;
        let (bitmap, _) = surface.create_gpu_bitmap(w, h, &px).ok()?;
        let props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
            extendModeX: D2D1_EXTEND_MODE_CLAMP,
            extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
        };
        let brush = unsafe {
            surface
                .dc
                .CreateBitmapBrush(&bitmap, Some(&props), None)
                .ok()?
        };
        Some(Self {
            brush,
            w: w as f32,
            h: h as f32,
        })
    }
}

/// Device-dependent brushes, decoded once on first opening Settings.
pub struct SettingsArt {
    logo: Option<Artwork>,
    landscape: Option<Artwork>,
}

impl SettingsArt {
    fn new(surface: &WindowSurface) -> Self {
        Self {
            logo: Artwork::new(surface, include_bytes!("../../../assets/logo-128.png")),
            landscape: Artwork::new(
                surface,
                include_bytes!("../../../assets/theme-landscape.jpg"),
            ),
        }
    }
}

fn rounded(rect: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    }
}

fn inset(r: Rect, d: f32) -> Rect {
    rect_f(r.left + d, r.top + d, r.right - d, r.bottom - d)
}

struct Painter<'a> {
    gpu: &'a SharedGpu,
    surface: &'a WindowSurface,
    art: &'a SettingsArt,
    theme: ThemePalette,
    layout: &'a Layout,
    hover: UiAction,
    focus: UiAction,
    x: f32,
    y: f32,
    s: f32,
}

impl Painter<'_> {
    fn screen(&self, r: Rect) -> Rect {
        rect_f(
            self.x + r.left * self.s,
            self.y + r.top * self.s,
            self.x + r.right * self.s,
            self.y + r.bottom * self.s,
        )
    }

    fn fill(&self, rect: Rect, radius: f32, color: Color) {
        let surface = self.surface;
        unsafe {
            surface.brush.SetColor(&color);
            surface
                .dc
                .FillRoundedRectangle(&rounded(self.screen(rect), radius * self.s), &surface.brush);
        }
    }

    fn stroke(&self, rect: Rect, radius: f32, color: Color, weight: f32) {
        let surface = self.surface;
        unsafe {
            surface.brush.SetColor(&color);
            surface.dc.DrawRoundedRectangle(
                &rounded(self.screen(rect), radius * self.s),
                &surface.brush,
                weight * self.s,
                None,
            );
        }
    }

    fn line(&self, left: f32, right: f32, y: f32) {
        let y = (self.y + y * self.s).round();
        unsafe {
            self.surface.brush.SetColor(&self.theme.sep_line);
            self.surface.dc.FillRectangle(
                &rect_f(
                    self.x + left * self.s,
                    y,
                    self.x + right * self.s,
                    y + self.s,
                ),
                &self.surface.brush,
            );
        }
    }

    fn text(&self, rect: Rect, label: &str, style: Style, color: Color) {
        unsafe {
            draw_text(self.surface, color, label, self.screen(rect), style);
        }
    }

    fn icon(&self, action: UiAction, cx: f32, cy: f32, size: f32, color: Color) {
        unsafe {
            self.surface.brush.SetColor(&color);
            crate::icons::draw_ui_icon(
                self.gpu,
                &self.surface.dc,
                &self.surface.brush,
                action,
                self.x + cx * self.s,
                self.y + cy * self.s,
                self.s * size,
                false,
                self.theme.dark,
                false,
            );
        }
    }

    fn circle(&self, x: f32, y: f32, radius: f32, color: Color) {
        let r = radius * self.s;
        unsafe {
            self.surface.brush.SetColor(&color);
            self.surface.dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt2(self.x + x * self.s, self.y + y * self.s),
                    radiusX: r,
                    radiusY: r,
                },
                &self.surface.brush,
            );
        }
    }

    fn focus_ring(&self, b: &HitButton) {
        if self.focus == b.action {
            self.stroke(inset(b.rect, -2.), 9., self.theme.accent, 1.5);
        }
    }

    // Fit a complete logo, or sample one half of the vertically stacked day/night print.
    fn artwork(&self, rect: Rect, radius: f32, night: Option<bool>) {
        let Some(art) = (if night.is_some() {
            &self.art.landscape
        } else {
            &self.art.logo
        }) else {
            return;
        };
        let dst = self.screen(rect);
        let (w, h) = (dst.right - dst.left, dst.bottom - dst.top);
        let src_h = if night.is_some() {
            art.h * 0.5 - 4.
        } else {
            art.h
        };
        let scale = (w / art.w).max(h / src_h);
        // In a shallow banner keep the sky, including the sun or moon, in view.
        let y = match night {
            Some(dark) => {
                let start = if dark { art.h * 0.5 + 2. } else { 2. };
                dst.top - start * scale - (src_h * scale - h) * 0.14
            }
            None => dst.top + (h - art.h * scale) * 0.5,
        };
        unsafe {
            art.brush.SetTransform(&Matrix3x2 {
                m11: scale,
                m12: 0.,
                m21: 0.,
                m22: scale,
                m31: dst.left + (w - art.w * scale) * 0.5,
                m32: y,
            });
            self.surface
                .dc
                .FillRoundedRectangle(&rounded(dst, radius * self.s), &art.brush);
        }
    }

    fn header(&self, tab: SettingsTab, buttons: &mut Vec<HitButton>) {
        let l = self.layout;
        let t = &self.theme;
        let cy = l.header * 0.5;
        self.line(1., l.width - 1., l.header - 1.);
        if tab == SettingsTab::Changelog {
            let head = l.header_buttons(tab);
            for b in head {
                let r = b.rect;
                let over = self.hover == b.action;
                if over {
                    self.fill(r, 8., t.hover_bg);
                }
                if b.action == UiAction::CloseSettingsBtn {
                    self.icon(
                        UiAction::Close,
                        (r.left + r.right) * 0.5,
                        cy,
                        1.2,
                        t.icon_default,
                    );
                } else {
                    let color = if over { t.text_primary } else { t.icon_default };
                    self.icon(UiAction::Prev, r.left + 14., cy, 0.96, color);
                    self.text(
                        bounds(r.left + 25., r.top, r.right - r.left - 28., 30.),
                        if l.narrow { "返回" } else { "返回关于" },
                        Style::Body,
                        color,
                    );
                }
                self.focus_ring(&b);
                buttons.push(HitButton {
                    rect: self.screen(r),
                    ..b
                });
            }
            let mid = l.width * 0.5;
            self.icon(UiAction::OpenChangelog, mid - 38., cy, 1.0, t.text_primary);
            self.text(
                bounds(mid - 24., 0., 80., l.header),
                "更新日志",
                Style::Title,
                t.text_primary,
            );
            return;
        }
        let size = if l.narrow { 28. } else { 34. };
        self.artwork(bounds(l.pad - 2., cy - size * 0.5, size, size), 0., None);
        self.text(
            bounds(
                l.pad + size + 7.,
                0.,
                if l.narrow { 46. } else { 164. },
                l.header,
            ),
            if l.stacked {
                "设置"
            } else {
                "LumaView 设置"
            },
            Style::Heading,
            t.text_primary,
        );
        for b in l.tabs() {
            let r = b.rect;
            let cx = (r.left + r.right) * 0.5;
            let selected = matches!(
                (tab, b.action),
                (SettingsTab::General, UiAction::SettingsTabGeneral)
                    | (SettingsTab::About, UiAction::SettingsTabAbout)
            );
            let over = self.hover == b.action;
            if over {
                self.fill(r, 8., t.hover_bg);
            }
            if b.action == UiAction::CloseSettingsBtn {
                self.icon(UiAction::Close, cx, cy, 1.2, t.icon_default);
            } else {
                let color = if selected {
                    t.accent_text
                } else if over {
                    t.text_primary
                } else {
                    t.text_secondary
                };
                self.icon(b.action, cx - 18., cy, 0.97, color);
                self.text(
                    bounds(cx - 2., r.top, 34., 34.),
                    if b.action == UiAction::SettingsTabGeneral {
                        "常规"
                    } else {
                        "关于"
                    },
                    if selected { Style::Title } else { Style::Body },
                    color,
                );
                if selected {
                    self.fill(bounds(cx - 26., l.header - 3., 52., 3.), 1.5, t.accent);
                }
            }
            self.focus_ring(&b);
            buttons.push(HitButton {
                rect: self.screen(r),
                ..b
            });
        }
    }

    fn preview(&self, r: Rect, dark: bool) {
        let t = &self.theme;
        let selected = dark == t.dark;
        let over = self.hover == UiAction::SetDarkMode(dark);
        let strip = self.layout.label_h + 8.;
        let cy = r.bottom - strip * 0.5;
        let border = if selected {
            t.accent
        } else if over {
            t.accent_hover
        } else {
            t.surface_border
        };
        self.fill(
            r,
            11.,
            if selected {
                t.accent_soft_bg
            } else if over {
                t.hover_bg
            } else {
                t.surface_bg
            },
        );
        let photo = rect_f(r.left, r.top, r.right, r.bottom - strip);
        unsafe {
            self.surface
                .dc
                .PushAxisAlignedClip(&self.screen(photo), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        self.artwork(
            rect_f(r.left, r.top, r.right, photo.bottom + 11.),
            11.,
            Some(dark),
        );
        unsafe {
            self.surface.dc.PopAxisAlignedClip();
        }
        self.stroke(r, 11., border, if selected { 2. } else { 1. });
        let color = if selected {
            t.accent_text
        } else {
            t.text_primary
        };
        self.icon(UiAction::SetDarkMode(dark), r.left + 23., cy, 1., color);
        self.text(
            bounds(r.left + 40., cy - 15., 76., 30.),
            if dark { "深色" } else { "浅色" },
            Style::Title,
            color,
        );
        let x = r.right - 22.;
        if selected {
            self.circle(x, cy, 8.5, t.accent);
            unsafe {
                let brush = &self.surface.brush;
                brush.SetColor(&t.primary_btn_fg);
                let at =
                    |dx: f32, dy: f32| pt2(self.x + (x + dx) * self.s, self.y + (cy + dy) * self.s);
                let stroke = Some(&self.gpu.round_stroke);
                self.surface
                    .dc
                    .DrawLine(at(-3.6, 0.), at(-1.1, 2.6), brush, 1.7 * self.s, stroke);
                self.surface
                    .dc
                    .DrawLine(at(-1.1, 2.6), at(3.8, -2.5), brush, 1.7 * self.s, stroke);
            }
        } else {
            self.stroke(
                bounds(x - 7.5, cy - 7.5, 15., 15.),
                7.5,
                if over { t.accent } else { t.track_bg },
                1.5,
            );
        }
    }

    fn general(&self, config: &AppConfig, controls: &[HitButton]) {
        let l = self.layout;
        let t = &self.theme;
        self.text(
            bounds(l.pad, 0., 150., l.preview_y),
            "界面主题",
            Style::Title,
            t.text_primary,
        );

        let y = l.wheel_y;
        self.icon(
            UiAction::SetWheelZoom(true),
            l.pad + 10.,
            y + 18.,
            1.08,
            t.icon_default,
        );
        self.text(
            bounds(l.pad + 29., y, 95., 36.),
            "鼠标滚轮",
            Style::Title,
            t.text_primary,
        );
        if !l.stacked {
            self.text(
                bounds(l.pad + 98., y, 250., 36.),
                "按住 Ctrl 滚动可随时缩放",
                Style::Body,
                t.text_secondary,
            );
        }
        let segment = l.segment;
        self.fill(
            bounds(
                l.width - l.pad - segment * 2. - 6.,
                y,
                segment * 2. + 6.,
                36.,
            ),
            9.,
            t.chip_bg,
        );
        for (i, (title, _)) in GROUPS.iter().enumerate() {
            let g = l.group(i);
            self.text(
                bounds(g.left, g.top, 150., 20.),
                title,
                Style::Title,
                t.text_primary,
            );
            let panel = rect_f(g.left, g.top + l.label_h, g.right, g.bottom);
            self.fill(panel, 12., t.top_bar_bg);
            self.stroke(panel, 12., t.surface_border, 0.85);
            for k in [1., 2.] {
                self.line(g.left + 43., g.right - 16., panel.top + k * l.row);
            }
        }
        self.line(l.pad, l.width - l.pad, l.footer_y);
        for b in controls {
            let r = b.rect;
            let over = b.action == self.hover;
            match b.action {
                UiAction::SetDarkMode(dark) => self.preview(r, dark),
                UiAction::SetWheelZoom(zoom) => {
                    let selected = zoom == config.wheel_zoom;
                    if selected {
                        self.fill(
                            r,
                            7.,
                            if t.dark {
                                t.accent_soft_bg
                            } else {
                                t.surface_bg
                            },
                        );
                        self.stroke(r, 7., t.surface_border, 0.8);
                    } else if over {
                        self.fill(r, 7., t.hover_bg);
                    }
                    self.text(
                        r,
                        if zoom { "缩放图片" } else { "切换图片" },
                        Style::Badge,
                        if selected {
                            t.accent_text
                        } else {
                            t.text_secondary
                        },
                    );
                }
                UiAction::OpenDefaultApps => self.link(b, "默认应用"),
                UiAction::OpenConfigDir => self.link(b, "配置目录"),
                UiAction::ResetWindowBounds => self.link(b, "重置窗口"),
                _ => self.toggle(b, config),
            }
        }
    }

    fn toggle(&self, b: &HitButton, cfg: &AppConfig) {
        use UiAction::*;
        let (label, description, on) = match b.action {
            ToggleCheckerboard => (
                "透明背景棋盘格",
                "用方格区分透明和纯色区域",
                cfg.show_checkerboard_for_alpha,
            ),
            ToggleFitSmall => (
                "小图适配窗口",
                "按窗口大小等比放大小图",
                cfg.fit_small_images,
            ),
            ToggleIcc => ("色彩管理", "按内嵌 ICC 配置转换为 sRGB", cfg.enable_icc),
            ToggleAnimations => (
                "自动播放动图",
                "打开 GIF 等动图时自动播放",
                cfg.play_animations,
            ),
            ToggleRememberBounds => (
                "记住窗口位置",
                "下次打开时恢复位置和大小",
                cfg.remember_window_bounds,
            ),
            ToggleAutoUpdate => (
                "自动检查更新",
                "启动时检查是否有新版本",
                cfg.auto_check_updates,
            ),
            _ => return,
        };
        let t = &self.theme;
        let r = b.rect;
        let cy = (r.top + r.bottom) * 0.5;
        let over = self.hover == b.action;
        if over {
            self.fill(r, 8., t.hover_bg);
        }
        self.icon(
            b.action,
            r.left + 19.,
            cy,
            1.06,
            if over { t.accent_text } else { t.icon_default },
        );
        self.text(
            rect_f(r.left + 39., cy - 21., r.right - 58., cy),
            label,
            Style::Body,
            t.text_primary,
        );
        self.text(
            rect_f(r.left + 39., cy + 1., r.right - 58., cy + 21.),
            description,
            Style::BodyWrap,
            t.text_secondary,
        );
        let x = r.right - 49.;
        let track = if on {
            if over { t.accent_hover } else { t.accent }
        } else {
            t.track_bg
        };
        self.fill(bounds(x, cy - 10., 36., 20.), 10., track);
        self.circle(
            x + if on { 26. } else { 10. },
            cy,
            if over { 7.75 } else { 7. },
            rgba(255, 255, 255, 1.),
        );
    }

    fn link(&self, b: &HitButton, label: &str) {
        let t = &self.theme;
        let r = b.rect;
        let cx = (r.left + r.right) * 0.5;
        let cy = (r.top + r.bottom) * 0.5;
        let over = self.hover == b.action;
        let color = if over { t.accent_text } else { t.icon_default };
        if over {
            self.fill(r, 8., t.hover_bg);
        }
        self.icon(b.action, cx - 29., cy, 0.95, color);
        self.text(
            bounds(cx - 16., cy - 14., 64., 28.),
            label,
            Style::Body,
            color,
        );
    }

    fn about(&self, status: &AboutUpdateStatus, controls: &[HitButton]) {
        use AboutUpdateStatus::*;
        let t = &self.theme;
        let l = self.layout;
        let left = l.pad;
        let inner = l.width - 2. * left;
        let panel = l.update_panel();
        let top = panel.top;
        let size = if l.narrow { 50. } else { 56. };
        self.artwork(bounds(left, 16., inner, top - 98.), 12., Some(t.dark));
        let x = left + size + 8.;
        self.artwork(
            bounds(left - 3., top - 41. - size * 0.5, size, size),
            0.,
            None,
        );
        self.text(
            bounds(x, top - 67., 170., 30.),
            "LumaView",
            Style::Heading,
            t.text_primary,
        );
        self.text(
            bounds(x, top - 41., inner - size - 10., 24.),
            &format!("版本 {}    Windows 图片查看器", current_version()),
            Style::Body,
            t.text_secondary,
        );

        self.fill(panel, 12., t.top_bar_bg);
        self.stroke(panel, 12., t.surface_border, 1.);
        let (title, detail, color) = match status {
            Idle if is_updater_configured() => {
                ("软件更新".into(), "可手动检查是否有新版本", t.accent)
            }
            Idle | Unavailable => (
                "在线更新未启用".into(),
                "此版本未配置更新服务",
                t.text_secondary,
            ),
            Checking => ("正在检查更新…".into(), "正在连接更新服务器", t.accent),
            UpToDate => (
                "已是最新版本".into(),
                "当前版本无需更新",
                rgba(28, 174, 123, 1.),
            ),
            Available { version, notes } => (
                format!("发现新版本 v{version}"),
                notes
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("安装后将自动重启 LumaView"),
                t.accent,
            ),
            Updating(msg) => ("正在更新…".into(), msg.as_str(), t.accent),
            Error(err) => ("检查更新失败".into(), err.as_str(), t.danger_text()),
        };
        let text_r = panel.right
            - if l.narrow {
                16.
            } else if status.action().is_some() {
                238.
            } else {
                132.
            };
        self.circle(left + 21., top + 30., 4., color);
        self.text(
            rect_f(left + 34., top + 15., text_r, top + 44.),
            &title,
            Style::Title,
            t.text_primary,
        );
        self.text(
            rect_f(
                left + 17.,
                top + 49.,
                text_r,
                if l.narrow && status.action().is_some() {
                    panel.bottom - 48.
                } else {
                    panel.bottom - 8.
                },
            ),
            detail,
            Style::BodyWrap,
            t.text_secondary,
        );
        let fy = panel.bottom + 18.;
        self.text(
            bounds(left, fy, 100., 23.),
            "支持的图片格式",
            Style::Title,
            t.text_primary,
        );
        self.text(
            bounds(left, fy + 28., inner, 44.),
            "JPEG、PNG、WebP、GIF、SVG、TIFF、BMP、ICO、QOI 等\nHEIC、AVIF 等格式需要系统安装相应的解码器",
            Style::BodyWrap,
            t.text_secondary,
        );
        self.line(left, l.width - left, l.content_h - 66.);
        for b in controls {
            if b.action == UiAction::OpenRepo {
                self.link(b, "项目主页");
            } else if b.action == UiAction::OpenChangelog {
                let over = self.hover == b.action;
                self.fill(b.rect, 8., if over { t.hover_bg } else { t.surface_bg });
                self.stroke(b.rect, 8., t.surface_border, 1.);
                let cx = (b.rect.left + b.rect.right) * 0.5;
                let cy = (b.rect.top + b.rect.bottom) * 0.5;
                let color = if over { t.accent_text } else { t.text_primary };
                self.icon(UiAction::OpenChangelog, cx - 28., cy, 0.9, color);
                self.text(
                    bounds(cx - 14., b.rect.top, 60., b.rect.bottom - b.rect.top),
                    "更新日志",
                    Style::Badge,
                    color,
                );
            } else if let Some((_, label)) = status.action() {
                self.fill(
                    b.rect,
                    8.,
                    if self.hover == b.action {
                        t.accent_hover
                    } else {
                        t.accent
                    },
                );
                self.text(b.rect, label, Style::Badge, t.primary_btn_fg);
            }
        }
    }

    fn kind_color(&self, kind: ChangeKind) -> Color {
        let t = &self.theme;
        match kind {
            ChangeKind::Feat => t.accent,
            ChangeKind::Fix => rgba(28, 174, 123, 1.),
            ChangeKind::Perf => {
                if t.dark {
                    rgba(251, 191, 36, 1.)
                } else {
                    rgba(217, 119, 6, 1.)
                }
            }
            ChangeKind::Refactor => {
                if t.dark {
                    rgba(196, 181, 253, 1.)
                } else {
                    rgba(124, 58, 237, 1.)
                }
            }
            ChangeKind::Docs | ChangeKind::Chore | ChangeKind::Other => t.text_secondary,
        }
    }

    fn changelog(&self, controls: &[HitButton]) {
        let t = &self.theme;
        let l = self.layout;
        let cl = l.changelog();
        let data = changelog::releases();
        let left = l.pad;
        let right = l.width - left;
        let cur = current_version();

        // Sub-bar background + divider
        unsafe {
            self.surface.brush.SetColor(&t.top_bar_bg);
            self.surface.dc.FillRectangle(
                &self.screen(bounds(1., 0., l.width - 2., cl.subbar_h)),
                &self.surface.brush,
            );
        }
        self.line(1., l.width - 1., cl.subbar_h);
        self.text(
            bounds(left, 0., (right - left).min(280.), cl.subbar_h),
            &format!("当前版本 v{cur}  ·  共 {} 个版本", data.len()),
            Style::Body,
            t.text_secondary,
        );
        if !l.stacked {
            let tag = "内置 CHANGELOG.md · 离线可读";
            self.fill(bounds(right - 168., 8., 168., 20.), 10., t.chip_bg);
            self.text(
                bounds(right - 168., 8., 168., 20.),
                tag,
                Style::Small,
                t.text_secondary,
            );
        }

        if data.is_empty() {
            self.text(
                bounds(left, cl.subbar_h + 24., right - left, 32.),
                "暂无更新日志记录",
                Style::Body,
                t.text_secondary,
            );
        }

        for (idx, (rel, rl)) in data.iter().zip(cl.releases.iter()).enumerate() {
            let is_cur = rel.version == cur;
            let dot_color = if is_cur { t.accent } else { t.track_bg };
            if !l.stacked {
                let vy = rl.card.top + 12.;
                if is_cur {
                    self.circle(left + 4., vy, 6.5, t.accent_soft_bg);
                }
                self.circle(left + 4., vy, 3.8, dot_color);
                self.text(
                    bounds(left + 15., rl.card.top + 1., 120., 22.),
                    &format!("v{}", rel.version),
                    Style::Title,
                    t.text_primary,
                );
                if !rel.date.is_empty() {
                    self.text(
                        bounds(left + 15., rl.card.top + 25., 82., 18.),
                        &rel.date,
                        Style::Body,
                        t.text_secondary,
                    );
                }
                if is_cur {
                    let bx = left + if rel.date.is_empty() { 15. } else { 90. };
                    self.fill(
                        bounds(bx, rl.card.top + 25., 34., 18.),
                        9.,
                        t.accent_soft_bg,
                    );
                    self.text(
                        bounds(bx, rl.card.top + 25., 34., 18.),
                        "当前",
                        Style::Small,
                        t.accent_text,
                    );
                }
            } else {
                self.circle(left + 4., rl.y + 11., 3.5, dot_color);
                self.text(
                    bounds(left + 14., rl.y, 92., 22.),
                    &format!("v{}", rel.version),
                    Style::Title,
                    t.text_primary,
                );
                if is_cur {
                    self.fill(
                        bounds(left + 84., rl.y + 2., 34., 18.),
                        9.,
                        t.accent_soft_bg,
                    );
                    self.text(
                        bounds(left + 84., rl.y + 2., 34., 18.),
                        "当前",
                        Style::Small,
                        t.accent_text,
                    );
                }
                if !rel.date.is_empty() {
                    self.text(
                        bounds(right - 90., rl.y + 1., 90., 20.),
                        &rel.date,
                        Style::BodyRight,
                        t.text_secondary,
                    );
                }
            }

            // Release notes card
            self.fill(rl.card, 10., t.top_bar_bg);
            self.stroke(
                rl.card,
                10.,
                if is_cur { t.accent } else { t.surface_border },
                if is_cur { 1. } else { 0.85 },
            );

            let pad_x = if l.stacked { 12. } else { 15. };
            for (g, gl) in rel.groups.iter().zip(rl.groups.iter()) {
                let gcol = self.kind_color(g.kind);
                self.circle(rl.card.left + pad_x + 3., gl.y + 8., 2.8, gcol);
                self.text(
                    bounds(
                        rl.card.left + pad_x + 12.,
                        gl.y - 1.,
                        rl.card.right - rl.card.left - pad_x * 2. - 12.,
                        18.,
                    ),
                    &g.label,
                    Style::Section,
                    if g.kind == ChangeKind::Feat {
                        t.accent_text
                    } else {
                        t.text_secondary
                    },
                );
                for (item, &(iy, ih)) in g.items.iter().zip(gl.items.iter()) {
                    let mut tx = rl.card.left + pad_x;
                    if let Some(sc) = &item.scope {
                        let sw = scope_badge_width(sc);
                        self.fill(bounds(tx, iy + 1., sw, 17.), 4., t.chip_bg);
                        self.text(
                            bounds(tx, iy + 1., sw, 17.),
                            sc,
                            Style::Small,
                            t.accent_text,
                        );
                        tx += sw + 7.;
                    }
                    let show_hash = !l.narrow && item.hash.is_some();
                    let tr =
                        rl.card.right - pad_x - if show_hash { layout::HASH_W + 6. } else { 0. };
                    self.text(
                        rect_f(tx, iy + 1.5, tr, iy + ih + 2.),
                        &item.text,
                        Style::BodyWrap,
                        t.text_primary,
                    );
                    if show_hash && let Some(h) = &item.hash {
                        self.text(
                            rect_f(
                                rl.card.right - pad_x - layout::HASH_W,
                                iy,
                                rl.card.right - pad_x,
                                iy + 18.,
                            ),
                            h,
                            Style::BodyRight,
                            t.text_secondary,
                        );
                    }
                }
            }

            if idx + 1 < data.len() && !l.stacked {
                self.line(left, right, rl.card.bottom + 7.);
            }
        }

        // Footer
        let fy = if l.stacked {
            cl.footer_y
        } else {
            l.content_h - 46.
        };
        self.line(left, right, fy);
        if !l.stacked {
            self.text(
                bounds(left, fy + 7., 220., 32.),
                "按 Esc 返回「关于」",
                Style::Body,
                t.text_secondary,
            );
        } else if l.narrow {
            self.text(
                bounds(left, fy + 7., 100., 32.),
                "Esc 返回",
                Style::Body,
                t.text_secondary,
            );
        }
        for b in controls {
            if b.action == UiAction::OpenChangelogWeb {
                let over = self.hover == b.action;
                let color = if over { t.text_primary } else { t.accent_text };
                if over {
                    self.fill(b.rect, 8., t.hover_bg);
                }
                let label = if l.narrow {
                    "GitHub 记录"
                } else {
                    "在 GitHub 查看完整记录"
                };
                self.text(
                    bounds(
                        b.rect.left + 8.,
                        b.rect.top,
                        b.rect.right - b.rect.left - 28.,
                        b.rect.bottom - b.rect.top,
                    ),
                    label,
                    Style::Badge,
                    color,
                );
                self.icon(
                    UiAction::OpenChangelogWeb,
                    b.rect.right - 14.,
                    (b.rect.top + b.rect.bottom) * 0.5,
                    0.82,
                    color,
                );
            }
        }
    }
}

pub fn draw_settings_modal(
    gpu: &SharedGpu,
    surface: &WindowSurface,
    base: &ThemePalette,
    params: &SettingsViewParams<'_>,
    buttons: &mut Vec<HitButton>,
) {
    let (w, h, s) = (
        surface.width as f32,
        surface.height as f32,
        surface.dpi_scale,
    );
    let layout = Layout::new(w, h, s, params.tab);
    let l = &layout;
    let theme = if base.dark {
        ThemePalette {
            surface_bg: rgba(26, 30, 39, 1.),
            top_bar_bg: rgba(34, 40, 51, 1.),
            accent: rgba(113, 159, 255, 1.),
            accent_text: rgba(159, 192, 255, 1.),
            ..*base
        }
    } else {
        ThemePalette {
            accent: rgba(51, 105, 228, 1.),
            accent_hover: rgba(36, 86, 200, 1.),
            accent_text: rgba(37, 87, 199, 1.),
            accent_soft_bg: rgba(52, 110, 240, 0.07),
            top_bar_bg: rgba(248, 250, 253, 1.),
            ..*base
        }
    };
    let mut p = Painter {
        gpu,
        surface,
        theme,
        layout: l,
        art: surface
            .settings_art
            .get_or_init(|| SettingsArt::new(surface)),
        hover: params.hovered,
        focus: params.focus,
        s,
        x: ((w - l.width * s) * 0.5).round(),
        y: ((h - l.height * s) * 0.5).round(),
    };
    draw_backdrop(surface, &theme);
    let frame = p.screen(bounds(0., 0., l.width, l.height));
    draw_surface(surface, &theme, frame, 16. * s);
    buttons.push(HitButton {
        action: UiAction::CloseSettings,
        rect: rect_f(0., 0., w, h),
        is_bottom: false,
    });
    buttons.push(HitButton {
        action: UiAction::SettingsNoop,
        rect: frame,
        is_bottom: false,
    });
    p.header(params.tab, buttons);
    let clip = p.screen(rect_f(1., l.header, l.width - 1., l.height - 6.));
    if clip.bottom <= clip.top {
        return;
    }
    let scroll = params.scroll_y.clamp(0., l.max_scroll);
    p.y = clip.top - scroll;
    let controls = l.controls(params.tab, params.update_status);
    unsafe {
        surface
            .dc
            .PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }
    match params.tab {
        SettingsTab::General => p.general(params.config, &controls),
        SettingsTab::About => p.about(params.update_status, &controls),
        SettingsTab::Changelog => p.changelog(&controls),
    }
    for b in controls {
        if let Some(rect) = intersect_rect(p.screen(b.rect), clip) {
            p.focus_ring(&b);
            buttons.push(HitButton { rect, ..b });
        }
    }
    if l.max_scroll > 0. {
        p.y = clip.top;
        let vh = (clip.bottom - clip.top) / s;
        let track = (vh - 16.).max(1.);
        let thumb = (track * vh / l.content_h).max(24.).min(track);
        let top = 6. + (track - thumb) * scroll / l.max_scroll;
        p.fill(bounds(l.width - 7., top, 3., thumb), 1.5, theme.track_bg);
    }
    unsafe {
        surface.dc.PopAxisAlignedClip();
    }
}
