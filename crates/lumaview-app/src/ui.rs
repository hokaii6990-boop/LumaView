use crate::edit_ui::{draw_edit_canvas_overlay, draw_edit_hud};
use crate::gpu::{SharedGpu, WindowSurface};
use crate::settings_ui::{SettingsViewParams, draw_settings_modal};
use crate::studio::{Field, Panel, SliderRect, Studio as EditorSession};

use lumaview_core::config::{FolderSort, SortField};
use lumaview_image::ImageMeta;
use lumaview_image::loader::format_file_size;
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_BRUSH_PROPERTIES1, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, ID2D1Bitmap1,
};
use windows_numerics::{Matrix3x2, Vector2};

#[inline]
pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

#[inline]
pub const fn rect_f(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: l,
        top: t,
        right: r,
        bottom: b,
    }
}

#[inline]
pub const fn pt2(x: f32, y: f32) -> Vector2 {
    Vector2 { x, y }
}

/// Shared neutral surfaces, typography colors, and interaction states for Light & Dark modes.
#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub dark: bool,
    pub canvas_bg: D2D1_COLOR_F,
    pub editor_canvas_bg: D2D1_COLOR_F,
    pub top_bar_bg: D2D1_COLOR_F,
    pub top_bar_border: D2D1_COLOR_F,
    pub surface_bg: D2D1_COLOR_F,
    pub surface_border: D2D1_COLOR_F,
    pub side_nav_bg: D2D1_COLOR_F,
    pub side_nav_hover_bg: D2D1_COLOR_F,
    pub side_nav_border: D2D1_COLOR_F,
    pub text_primary: D2D1_COLOR_F,
    pub text_secondary: D2D1_COLOR_F,
    pub icon_default: D2D1_COLOR_F,
    pub icon_hover: D2D1_COLOR_F,
    pub chip_bg: D2D1_COLOR_F,
    pub hover_bg: D2D1_COLOR_F,
    pub sep_line: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub accent_hover: D2D1_COLOR_F,
    pub accent_soft_bg: D2D1_COLOR_F,
    pub accent_text: D2D1_COLOR_F,
    pub primary_btn_fg: D2D1_COLOR_F,
    pub outer_border: D2D1_COLOR_F,
    pub track_bg: D2D1_COLOR_F,
    pub knob_bg: D2D1_COLOR_F,
}

impl ThemePalette {
    pub const fn danger_text(&self) -> D2D1_COLOR_F {
        if self.dark {
            rgba(255, 146, 157, 1.)
        } else {
            rgba(183, 35, 54, 1.)
        }
    }

    pub const fn for_mode(dark: bool) -> Self {
        if dark {
            Self {
                dark: true,
                canvas_bg: rgba(21, 26, 30, 1.0),
                editor_canvas_bg: rgba(16, 20, 24, 1.0),
                top_bar_bg: rgba(29, 34, 39, 0.98),
                top_bar_border: rgba(255, 255, 255, 0.08),
                surface_bg: rgba(32, 38, 43, 1.0),
                surface_border: rgba(255, 255, 255, 0.11),
                side_nav_bg: rgba(27, 33, 38, 0.82),
                side_nav_hover_bg: rgba(46, 54, 61, 0.98),
                side_nav_border: rgba(255, 255, 255, 0.13),
                text_primary: rgba(240, 243, 246, 1.0),
                text_secondary: rgba(164, 175, 184, 1.0),
                icon_default: rgba(202, 211, 218, 0.96),
                icon_hover: rgba(255, 255, 255, 1.0),
                chip_bg: rgba(255, 255, 255, 0.065),
                hover_bg: rgba(255, 255, 255, 0.10),
                sep_line: rgba(255, 255, 255, 0.11),
                accent: rgba(146, 169, 228, 1.0),
                accent_hover: rgba(173, 192, 240, 1.0),
                accent_soft_bg: rgba(146, 169, 228, 0.14),
                accent_text: rgba(188, 206, 250, 1.0),
                primary_btn_fg: rgba(19, 27, 45, 1.0),
                outer_border: rgba(255, 255, 255, 0.09),
                track_bg: rgba(255, 255, 255, 0.16),
                knob_bg: rgba(248, 250, 252, 1.0),
            }
        } else {
            Self {
                dark: false,
                canvas_bg: rgba(242, 244, 247, 1.0),
                editor_canvas_bg: rgba(232, 236, 241, 1.0),
                top_bar_bg: rgba(250, 251, 252, 0.98),
                top_bar_border: rgba(15, 23, 42, 0.085),
                surface_bg: rgba(255, 255, 255, 1.0),
                surface_border: rgba(15, 23, 42, 0.10),
                side_nav_bg: rgba(255, 255, 255, 0.88),
                side_nav_hover_bg: rgba(255, 255, 255, 0.99),
                side_nav_border: rgba(15, 23, 42, 0.11),
                text_primary: rgba(24, 31, 38, 1.0),
                text_secondary: rgba(92, 104, 116, 1.0),
                icon_default: rgba(58, 70, 82, 1.0),
                icon_hover: rgba(15, 23, 42, 1.0),
                chip_bg: rgba(15, 23, 42, 0.052),
                hover_bg: rgba(15, 23, 42, 0.078),
                sep_line: rgba(15, 23, 42, 0.095),
                accent: rgba(74, 102, 178, 1.0),
                accent_hover: rgba(58, 84, 156, 1.0),
                accent_soft_bg: rgba(74, 102, 178, 0.10),
                accent_text: rgba(55, 80, 152, 1.0),
                primary_btn_fg: rgba(255, 255, 255, 1.0),
                outer_border: rgba(15, 23, 42, 0.13),
                track_bg: rgba(15, 23, 42, 0.15),
                knob_bg: rgba(74, 102, 178, 1.0),
            }
        }
    }
}

/// Keep the outline inside the panel, with its outer edge on whole pixels,
/// and cast a subtle two-layer drop shadow for clean elevation.
pub(crate) fn draw_surface(
    surface: &WindowSurface,
    theme: &ThemePalette,
    bounds: D2D_RECT_F,
    radius: f32,
) {
    let dc = &surface.dc;
    let brush = &surface.brush;
    let s = surface.dpi_scale;
    let stroke = s;
    let inset = stroke * 0.5;
    let base = rect_f(
        bounds.left.round(),
        bounds.top.round(),
        bounds.right.round(),
        bounds.bottom.round(),
    );
    let mut panel = D2D1_ROUNDED_RECT {
        rect: base,
        radiusX: radius,
        radiusY: radius,
    };
    unsafe {
        let (outer_shadow, inner_shadow) = if theme.dark {
            (rgba(0, 0, 0, 0.14), rgba(0, 0, 0, 0.24))
        } else {
            (rgba(15, 23, 42, 0.035), rgba(15, 23, 42, 0.065))
        };
        brush.SetColor(&outer_shadow);
        dc.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: rect_f(
                    base.left - 1.0 * s,
                    base.top + 2.0 * s,
                    base.right + 1.0 * s,
                    base.bottom + 3.5 * s,
                ),
                radiusX: radius + 1.0 * s,
                radiusY: radius + 1.0 * s,
            },
            brush,
        );
        brush.SetColor(&inner_shadow);
        dc.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: rect_f(
                    base.left,
                    base.top + 1.0 * s,
                    base.right,
                    base.bottom + 1.5 * s,
                ),
                radiusX: radius,
                radiusY: radius,
            },
            brush,
        );
        brush.SetColor(&theme.surface_bg);
        dc.FillRoundedRectangle(&panel, brush);
        panel.rect.left += inset;
        panel.rect.top += inset;
        panel.rect.right -= inset;
        panel.rect.bottom -= inset;
        panel.radiusX -= inset;
        panel.radiusY -= inset;
        brush.SetColor(&theme.surface_border);
        dc.DrawRoundedRectangle(&panel, brush, stroke, None);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiAction {
    Export(crate::export::Action),
    None,
    InstallUpdate,
    OpenSettings,
    CloseSettings,
    CloseSettingsBtn,
    SettingsNoop,
    SettingsTabGeneral,
    SettingsTabAbout,
    ToggleCheckerboard,
    SetDarkMode(bool),
    SetWheelZoom(bool),
    ToggleFitSmall,
    ToggleIcc,
    ToggleAnimations,
    ToggleRememberBounds,
    ToggleAutoUpdate,
    ResetWindowBounds,
    OpenDefaultApps,
    OpenConfigDir,
    CheckUpdates,
    OpenChangelog,
    OpenChangelogWeb,
    OpenRepo,
    ToggleInfoPanel,
    ToggleFilmstrip,
    ResizeFilmstrip,
    ScrollFilmstrip,
    OpenSort,
    CloseSort,
    ReverseSort,
    SortBy(SortField),
    SortDirection(bool),
    FilmstripName(usize),
    ToggleAnimPlay,
    SelectFilmstrip(usize),
    CloseContextMenu,
    CtxCopyImage,
    CtxCopyPath,
    CtxRevealExplorer,
    CtxSetWallpaper,
    CtxRefreshFolder,
    CtxRename,
    CtxDeleteRecycle,
    DialogInput,
    DialogCancel,
    DialogConfirm,
    DialogClose,
    ToggleTheme,
    Pin,
    Minimize,
    Maximize,
    Close,
    Prev,
    Next,
    ZoomOut,
    ZoomToggle,
    ZoomIn,
    RotateLeft,
    RotateRight,
    FlipH,
    Copy,
    CopyAndReturn,
    Compare,
    Minimal,
    PasteImage,
    Shortcuts,
    OpenFile,
    EnterEdit,
    EditExit,
    EditSave,
    EditSaveOverwrite,
    EditJpegQuality,
    EditUndo,
    EditRedo,
    EditRotateLeft,
    EditRotateRight,
    EditFlipH,
    EditToolCrop,
    EditToolArrow,
    EditToolLine,
    EditToolRect,
    EditToolEllipse,
    EditToolPen,
    EditToolHighlighter,
    EditToolStep,
    EditToolMosaic,
    EditToolBlur,
    EditToolText,
    EditToolAdjust,
    EditCropApply,
    EditCropCancel,
    EditCropAspect(u8),
    EditSelect,
    EditPanel(Panel),
    EditSet(Field, u16),
    EditSwatch([u8; 3]),
    EditFieldInput,
    EditBold,
    EditAlign,
    EditTransparent,
    EditReset,
    EditDelete,
    EditDuplicate,
    EditLayer(u64),
    EditCycle(bool),
    EditReorder(bool),
    EditListPage(bool),
    EditListClose,

    EditPreset(u8),
}

impl UiAction {
    pub fn tooltip(self) -> Option<&'static str> {
        match self {
            Self::InstallUpdate => Some("安装更新"),
            Self::OpenSettings => Some("设置 (,)"),
            Self::ToggleInfoPanel => Some("照片信息 (I)"),
            Self::OpenSort => Some("排序方式"),
            Self::ReverseSort => Some("切换升序 / 降序"),
            Self::ToggleFilmstrip => Some("胶片栏 (G)"),
            Self::ToggleAnimPlay => Some("播放 / 暂停 (K)"),
            Self::ToggleTheme => Some("切换主题 (D)"),
            Self::Pin => Some("置顶 (T)"),
            Self::Minimize => Some("最小化"),
            Self::Maximize => Some("最大化 / 还原"),
            Self::Close => Some("关闭 (Esc)"),
            Self::Prev => Some("上一张 (←)"),
            Self::Next => Some("下一张 (→)"),
            Self::ZoomOut => Some("缩小 (-)"),
            Self::ZoomToggle => Some("1:1 / 适配窗口 (1 / 0)"),
            Self::ZoomIn => Some("放大 (+)"),
            Self::RotateLeft => Some("向左旋转 (L)"),
            Self::RotateRight => Some("向右旋转 (R)"),
            Self::FlipH => Some("水平翻转 (H)"),
            Self::Copy => Some("复制 (Ctrl+C)"),
            Self::CopyAndReturn => Some("复制并返回，不保存 (Ctrl+Shift+C)"),
            Self::Export(crate::export::Action::Open) => Some("调整尺寸与批量导出 (Ctrl+E)"),
            Self::OpenFile => Some("打开图片 (Ctrl+O)"),
            Self::EnterEdit => Some("编辑 (E)"),
            Self::EditSelect => Some("选择 (V)"),
            Self::EditDelete => Some("删除标注 (Delete)"),
            Self::EditDuplicate => Some("创建标注副本 (Ctrl+D)"),
            Self::EditReorder(true) => Some("上移一层 (Ctrl+])"),
            Self::EditReorder(false) => Some("下移一层 (Ctrl+[)"),
            Self::EditPanel(Panel::Objects) => Some("标注列表 (Ctrl+L)"),
            Self::EditListClose => Some("关闭列表 (Esc)"),
            Self::EditListPage(true) => Some("下一页"),
            Self::EditListPage(false) => Some("上一页"),
            Self::EditReset => Some("恢复当前工具默认样式"),
            Self::EditBold => Some("粗体"),
            Self::EditAlign => Some("切换对齐方式"),
            Self::EditPanel(Panel::More) => Some("更多操作"),
            Self::EditPanel(Panel::Tools) => Some("更多工具"),
            Self::EditUndo => Some("撤销 (Ctrl+Z)"),
            Self::EditRedo => Some("重做 (Ctrl+Y)"),
            Self::EditSave => Some("另存为 (Ctrl+Shift+S)"),
            Self::EditSaveOverwrite => Some("覆盖原图 (Ctrl+S)"),
            Self::EditExit => Some("退出编辑 (Esc)"),
            Self::EditToolCrop => Some("裁剪 (C)"),
            Self::EditToolArrow => Some("箭头 (A)"),
            Self::EditToolLine => Some("直线 (N)"),
            Self::EditToolRect => Some("矩形 (R)"),
            Self::EditToolEllipse => Some("椭圆 (O)"),
            Self::EditToolPen => Some("画笔 (P)"),
            Self::EditToolHighlighter => Some("荧光笔 (U)"),
            Self::EditToolStep => Some("序号 (S)"),
            Self::EditToolMosaic => Some("马赛克 (M)"),
            Self::EditToolBlur => Some("模糊 (B)"),
            Self::EditToolText => Some("文字 (T)"),
            Self::EditToolAdjust => Some("调色 (J)"),
            Self::EditCropApply => Some("确认裁剪 (Enter)"),
            Self::EditCropCancel => Some("取消裁剪 (Esc)"),
            _ => None,
        }
    }
}

pub struct RenderOutput {
    pub buttons: Vec<HitButton>,
    pub sliders: Vec<SliderRect>,
    pub hud_rects: Vec<D2D_RECT_F>,
    pub present_ok: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct HitButton {
    pub action: UiAction,
    pub rect: D2D_RECT_F,
    pub is_bottom: bool,
}

pub struct FilmstripItem<'a> {
    pub name: &'a str,
    pub index: usize,
    pub bmp: Option<&'a ID2D1Bitmap1>,
    pub bmp_size: (u32, u32),
    pub active: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct PixelProbe {
    pub screen: (i32, i32),
    pub ix: i32,
    pub iy: i32,
    pub rgb: [u8; 3],
}

pub struct RenderParams<'a> {
    pub dark_mode: bool,
    pub show_checkerboard: bool,
    pub high_quality: bool,
    pub loading_name: Option<&'a str>,
    pub meta: Option<&'a ImageMeta>,
    pub nav_index: usize,
    pub nav_total: usize,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub image_viewport: (f32, f32, f32, f32),
    pub rotation_deg: i32,
    pub flip_h: bool,
    pub flip_v: bool,
    pub pinned: bool,
    pub maximized: bool,
    pub show_chrome: bool,
    pub show_title: bool,
    pub hovered: UiAction,
    pub toast: Option<&'a str>,
    pub error_msg: Option<&'a str>,
    pub update_notice: Option<&'a str>,
    pub anim_playing: bool,
    pub anim_frame: usize,
    pub show_info_panel: bool,
    pub show_filmstrip: bool,
    pub resizing_rail: bool,
    pub scrolling_rail: bool,
    pub filmstrip_offset: f32,
    pub folder_sort: FolderSort,
    pub sort_menu: bool,
    pub sorting: bool,
    pub filmstrip: &'a [FilmstripItem<'a>],
    pub context_menu: Option<(f32, f32)>,
    pub pixel_probe: Option<PixelProbe>,
    pub settings: Option<SettingsViewParams<'a>>,
    pub dialog: Option<&'a crate::dialog::Dialog>,
    pub editor: Option<&'a EditorSession>,
}

pub fn zoom_label(zoom: f32) -> String {
    let pct = zoom * 100.;
    if pct < 0.1 {
        "<0.1%".into()
    } else if pct < 10. && (pct - pct.round()).abs() > 0.049 {
        format!("{pct:.1}%")
    } else {
        format!("{pct:.0}%")
    }
}

/// Draws the photo canvas and contextual native UI in one Direct2D pass.
pub fn render_frame(
    gpu: &SharedGpu,
    surface: &WindowSurface,
    params: &RenderParams<'_>,
) -> RenderOutput {
    let theme = ThemePalette::for_mode(params.dark_mode);
    let mut buttons = Vec::with_capacity(48);
    let mut sliders = Vec::with_capacity(6);
    let mut hud_rects = Vec::with_capacity(12);
    let dc = &surface.dc;
    let brush = &surface.brush;
    let w = surface.width as f32;
    let h = surface.height as f32;
    let s = surface.dpi_scale;
    let browsing = params.meta.is_some() || params.loading_name.is_some();
    let stage_l = if params.editor.is_none() && params.show_filmstrip && browsing {
        params.image_viewport.0
    } else {
        0.0
    };
    let stage_r = w;

    let end_hr = unsafe {
        dc.BeginDraw();
        dc.SetTransform(&Matrix3x2::identity());
        dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

        dc.Clear(Some(if params.editor.is_some() {
            &theme.editor_canvas_bg
        } else {
            &theme.canvas_bg
        }));

        // 1. Draw the image directly on the canvas, or show the empty/loading state
        let mut image_rect: Option<D2D_RECT_F> = None;
        if let (Some(bmp), Some(meta)) = (&surface.image_bmp, params.meta) {
            let (iw, ih) = if let Some(ed) = params.editor {
                (ed.width as f32, ed.height as f32)
            } else {
                (meta.width as f32, meta.height as f32)
            };
            let (view_l, view_t, view_r, view_b) = params.image_viewport;
            let cx = (view_l + view_r) * 0.5 + params.pan_x;
            let cy = (view_t + view_b) * 0.5 + params.pan_y;

            let (sx, sy, rad) = if params.editor.is_some() {
                (params.zoom, params.zoom, 0.0f32)
            } else {
                (
                    if params.flip_h {
                        -params.zoom
                    } else {
                        params.zoom
                    },
                    if params.flip_v {
                        -params.zoom
                    } else {
                        params.zoom
                    },
                    (params.rotation_deg as f32).to_radians(),
                )
            };
            let cos_r = rad.cos();
            let sin_r = rad.sin();

            let m11 = sx * cos_r;
            let m12 = sx * sin_r;
            let m21 = -sy * sin_r;
            let m22 = sy * cos_r;
            let m31 = cx - (iw * 0.5) * m11 - (ih * 0.5) * m21;
            let m32 = cy - (iw * 0.5) * m12 - (ih * 0.5) * m22;
            let half_w = (iw * 0.5 * m11).abs() + (ih * 0.5 * m21).abs();
            let half_h = (iw * 0.5 * m12).abs() + (ih * 0.5 * m22).abs();
            image_rect = Some(rect_f(
                (cx - half_w).max(view_l),
                (cy - half_h).max(view_t),
                (cx + half_w).min(view_r),
                (cy + half_h).min(view_b),
            ));

            let mat = Matrix3x2 {
                m11,
                m12,
                m21,
                m22,
                m31,
                m32,
            };
            dc.PushAxisAlignedClip(
                &rect_f(view_l, view_t, view_r, view_b),
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
            dc.SetTransform(&mat);

            if meta.has_alpha && params.show_checkerboard {
                let tile = (12.0 / params.zoom).clamp(4.0, 48.0);
                let cb = if theme.dark {
                    &surface.checker_dark
                } else {
                    &surface.checker_light
                };
                cb.SetTransform(&Matrix3x2 {
                    m11: tile,
                    m12: 0.0,
                    m21: 0.0,
                    m22: tile,
                    m31: 0.0,
                    m32: 0.0,
                });
                dc.FillRectangle(&rect_f(0.0, 0.0, iw, ih), cb);
            }

            let interp = if params.zoom >= 3.0 {
                D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR
            } else if !params.high_quality || (params.zoom - 1.0).abs() < 0.002 {
                D2D1_INTERPOLATION_MODE_LINEAR
            } else {
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC
            };

            let matrix_opt = params
                .editor
                .filter(|ed| !ed.adjust.is_neutral())
                .map(|ed| ed.adjust.to_matrix_5x4());

            let (bw, bh) = surface.image_bmp_size;
            if bw > 0 && bh > 0 && ((bw as f32 - iw).abs() > 0.5 || (bh as f32 - ih).abs() > 0.5) {
                let sx_bmp = iw / bw as f32;
                let sy_bmp = ih / bh as f32;
                let sub_mat = Matrix3x2 {
                    m11: sx_bmp * mat.m11,
                    m12: sx_bmp * mat.m12,
                    m21: sy_bmp * mat.m21,
                    m22: sy_bmp * mat.m22,
                    m31: mat.m31,
                    m32: mat.m32,
                };
                dc.SetTransform(&sub_mat);
                surface.draw_bitmap_filtered(bmp, matrix_opt.as_ref(), interp);
                dc.SetTransform(&mat);
            } else {
                surface.draw_bitmap_filtered(bmp, matrix_opt.as_ref(), interp);
            }

            // Crisp Pixel Grid overlay when deeply zoomed (>= 800%)
            if params.zoom >= 8.0
                && params.rotation_deg.rem_euclid(180) == 0
                && !params
                    .editor
                    .is_some_and(|e| matches!(e.panel, Some(Panel::Pick(_))))
            {
                let vis_l = (((view_l - cx) / params.zoom) + iw * 0.5)
                    .floor()
                    .clamp(0.0, iw) as i32;
                let vis_r = (((view_r - cx) / params.zoom) + iw * 0.5)
                    .ceil()
                    .clamp(0.0, iw) as i32;
                let vis_t = (((view_t - cy) / params.zoom) + ih * 0.5)
                    .floor()
                    .clamp(0.0, ih) as i32;
                let vis_b = (((view_b - cy) / params.zoom) + ih * 0.5)
                    .ceil()
                    .clamp(0.0, ih) as i32;
                if vis_r - vis_l <= 240 && vis_b - vis_t <= 240 {
                    brush.SetColor(&if theme.dark {
                        rgba(255, 255, 255, 0.14)
                    } else {
                        rgba(15, 23, 42, 0.14)
                    });
                    let gw = 1.0 / params.zoom;
                    for gx in vis_l..=vis_r {
                        let fx = gx as f32;
                        dc.DrawLine(
                            pt2(fx, vis_t as f32),
                            pt2(fx, vis_b as f32),
                            brush,
                            gw,
                            None,
                        );
                    }
                    for gy in vis_t..=vis_b {
                        let fy = gy as f32;
                        dc.DrawLine(
                            pt2(vis_l as f32, fy),
                            pt2(vis_r as f32, fy),
                            brush,
                            gw,
                            None,
                        );
                    }
                }
            }

            brush.SetColor(&if theme.dark {
                rgba(255, 255, 255, 0.08)
            } else {
                rgba(15, 23, 42, 0.09)
            });
            dc.DrawRectangle(&rect_f(0.0, 0.0, iw, ih), brush, 1.0 / params.zoom, None);

            if let Some(ed) = params.editor {
                dc.PushAxisAlignedClip(&rect_f(0., 0., iw, ih), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                draw_edit_canvas_overlay(gpu, surface, ed, params.zoom, params.hovered);
                dc.PopAxisAlignedClip();
            }

            dc.SetTransform(&Matrix3x2::identity());
            dc.PopAxisAlignedClip();
        } else if params.settings.is_none()
            && let Some(loading_name) = params.loading_name
        {
            if let Some(bmp) = &surface.image_bmp {
                let (iw, ih) = surface.image_bmp_size;
                let (l, t, r, b) = params.image_viewport;
                let (scale, offset) = crate::layout::fit_image(
                    params.image_viewport,
                    (iw as f32, ih as f32),
                    s,
                    true,
                );
                let m31 = (l + r - iw as f32 * scale) * 0.5;
                let m32 = (t + b - ih as f32 * scale) * 0.5 + offset;
                image_rect = Some(rect_f(
                    m31.max(l),
                    m32.max(t),
                    (m31 + iw as f32 * scale).min(r),
                    (m32 + ih as f32 * scale).min(b),
                ));
                dc.SetTransform(&Matrix3x2 {
                    m11: scale,
                    m12: 0.,
                    m21: 0.,
                    m22: scale,
                    m31,
                    m32,
                });
                surface.draw_bitmap_filtered(bmp, None, D2D1_INTERPOLATION_MODE_LINEAR);
                dc.SetTransform(&Matrix3x2::identity());
                if params.toast.is_none() && params.dialog.is_none() {
                    draw_toast(
                        gpu,
                        surface,
                        &theme,
                        stage_l,
                        stage_r,
                        s,
                        "预览 · 正在加载原图",
                    );
                }
            } else {
                draw_loading_state(surface, &theme, w, h, s, loading_name);
            }
        } else if params.settings.is_none() {
            draw_empty_state(
                gpu,
                surface,
                &theme,
                w,
                h,
                s,
                params.hovered,
                params.error_msg,
                &mut buttons,
            );
        }

        // Read the displayed canvas before toolbar overlays and flip-discard Present.
        if let Some(mut probe) = params.pixel_probe
            && params.editor.is_none()
            && params.settings.is_none()
        {
            let result = dc.EndDraw(None, None);
            if let Err(e) = result {
                return RenderOutput {
                    buttons,
                    sliders,
                    hud_rects,
                    present_ok: surface.present(e.code()),
                };
            }
            let sample = surface.sample_backbuffer_pixel(gpu, probe.screen.0, probe.screen.1);
            dc.BeginDraw();
            if let Some(rgb) = sample {
                probe.rgb = rgb;
                draw_pixel_probe_pill(gpu, surface, &theme, stage_l, h, s, probe);
            }
        }
        // Settings owns the input surface while open.
        if let Some(sv) = &params.settings {
            hud_rects.push(rect_f(0., 0., w, h));
            draw_settings_modal(gpu, surface, &theme, sv, &mut buttons);
        } else if let Some(ed) = params.editor {
            draw_edit_hud(
                gpu,
                surface,
                &theme,
                w,
                h,
                s,
                params.zoom,
                ed,
                params.hovered,
                &mut buttons,
                &mut sliders,
                &mut hud_rects,
            );
        } else {
            if params.show_filmstrip && !params.filmstrip.is_empty() && browsing {
                draw_filmstrip_bar(
                    surface,
                    &theme,
                    h,
                    s,
                    params,
                    stage_l,
                    &mut buttons,
                    &mut hud_rects,
                );
            }

            if params.show_title || !browsing {
                draw_top_chrome(
                    gpu,
                    surface,
                    &theme,
                    stage_l,
                    w,
                    s,
                    image_rect,
                    params,
                    &mut buttons,
                    &mut hud_rects,
                );
            }

            if params.show_chrome
                && browsing
                && params.nav_total > 1
                && (stage_r - stage_l) >= 420.0 * s
            {
                draw_side_nav(
                    gpu,
                    surface,
                    &theme,
                    stage_l,
                    stage_r,
                    h,
                    s,
                    params.hovered,
                    &mut buttons,
                    &mut hud_rects,
                );
            }

            if params.show_info_panel
                && let Some(meta) = params.meta
                && (stage_r - stage_l) >= 460.0 * s
            {
                draw_info_drawer(gpu, surface, &theme, w, h, s, meta, &mut hud_rects);
            }

            if params.show_chrome && params.meta.is_some() {
                draw_bottom_dock(
                    gpu,
                    surface,
                    &theme,
                    stage_l,
                    stage_r,
                    h,
                    s,
                    params,
                    &mut buttons,
                    &mut hud_rects,
                );
            }

            if params.sort_menu {
                draw_sort_menu(surface, &theme, params, &mut buttons, &mut hud_rects);
            } else if let Some((cmx, cmy)) = params.context_menu {
                draw_context_menu(
                    surface,
                    &theme,
                    w,
                    h,
                    s,
                    cmx,
                    cmy,
                    params.meta,
                    params.hovered,
                    &mut buttons,
                    &mut hud_rects,
                );
            }
        }

        // 3. Hover Tooltip
        if params.hovered != UiAction::None
            && params.settings.is_none()
            && params.dialog.is_none()
            && params.context_menu.is_none()
            && !params.sort_menu
            && let Some(tip) = (match params.hovered {
                UiAction::FilmstripName(idx) => params
                    .filmstrip
                    .iter()
                    .find(|it| it.index == idx)
                    .map(|it| it.name),
                _ => params.hovered.tooltip(),
            })
            && let Some(hit) = buttons.iter().rev().find(|b| b.action == params.hovered)
        {
            let mut anchor = *hit;
            if params.editor.is_some() && hit.rect.top >= h - 54. * s {
                anchor.rect.top = h - 94. * s;
            }
            draw_tooltip(gpu, surface, &theme, w, h, s, &anchor, tip);
        }

        // 4. Toast Notification Pill
        if let Some(msg) = params.toast
            && params.dialog.is_none()
            && !params
                .editor
                .is_some_and(|e| matches!(e.panel, Some(Panel::Pick(_))))
        {
            draw_toast(gpu, surface, &theme, stage_l, stage_r, s, msg);
        }

        if let Some(dialog) = params.dialog {
            buttons.clear();
            sliders.clear();
            hud_rects.clear();
            hud_rects.push(rect_f(0., 0., w, h));
            crate::dialog_ui::draw_dialog(
                gpu,
                surface,
                &theme,
                dialog,
                params.hovered,
                &mut buttons,
            );
        }

        // 5. Crisp subtle outer border when windowed
        if !params.maximized {
            brush.SetColor(&theme.outer_border);
            dc.DrawRectangle(&rect_f(0.5, 0.5, w - 0.5, h - 0.5), brush, 1.0, None);
        }

        match dc.EndDraw(None, None) {
            Ok(()) => windows::core::HRESULT(0),
            Err(e) => e.code(),
        }
    };

    // A flip-discard swapchain does not preserve its front buffer after Present.
    if let Some(ed) = params.editor
        && let Some((x, y)) = ed.pick_at.take()
    {
        ed.picked.set(surface.sample_backbuffer_pixel(gpu, x, y));
    }
    #[cfg(test)]
    crate::edit_test::capture(gpu, surface);
    let present_ok = surface.present(end_hr);
    RenderOutput {
        buttons,
        sliders,
        hud_rects,
        present_ok,
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_info_drawer(
    _gpu: &SharedGpu,
    surface: &WindowSurface,
    theme: &ThemePalette,
    w: f32,
    h: f32,
    s: f32,
    meta: &ImageMeta,
    hud_rects: &mut Vec<D2D_RECT_F>,
) {
    let dc = &surface.dc;
    let brush = &surface.brush;

    let dw = 264.0 * s;
    let l = w - dw - 12.0 * s;
    let t = (crate::layout::VIEWER_TOP + 10.0) * s;
    let max_b = h - 86.0 * s;

    let mut rows: Vec<(&str, String)> = vec![
        ("尺寸", format!("{} × {} px", meta.width, meta.height)),
        (
            "格式",
            if meta.frame_count == 0 {
                "动图（流式播放）".into()
            } else if meta.frame_count > 1 {
                format!("{} ({} 帧)", meta.format_name, meta.frame_count)
            } else {
                meta.format_name.clone()
            },
        ),
        ("大小", format_file_size(meta.file_size)),
        (
            "透明",
            if meta.has_alpha {
                "含 Alpha 通道".into()
            } else {
                "不透明".into()
            },
        ),
    ];
    if let Some(cs) = &meta.exif.color_space {
        rows.push(("色彩", cs.clone()));
    }
    if let Some(cam) = &meta.exif.camera {
        rows.push(("相机", cam.clone()));
    }
    if let Some(lens) = &meta.exif.lens {
        rows.push(("镜头", lens.clone()));
    }
    if let Some(exp) = &meta.exif.exposure {
        rows.push(("参数", exp.clone()));
    }
    if let Some(dt) = &meta.exif.taken_at {
        rows.push(("时间", dt.clone()));
    }
    if let Some(sw) = &meta.exif.software {
        rows.push(("软件", sw.clone()));
    }

    let row_h = 26.0 * s;
    let has_exif = rows.len() > 4;
    let group_gap = if has_exif { 12.0 * s } else { 0.0 };
    let dh = (48.0 * s + (rows.len() as f32) * row_h + group_gap + 10.0 * s)
        .min((max_b - t).max(140.0 * s));
    let r = rect_f(l, t, l + dw, t + dh);
    hud_rects.push(r);

    unsafe {
        draw_surface(surface, theme, r, 14.0 * s);

        let hdr: Vec<u16> = "照片信息".encode_utf16().collect();
        brush.SetColor(&theme.text_primary);
        dc.DrawText(
            &hdr,
            &surface.font_title,
            &rect_f(l + 16.0 * s, t + 11.0 * s, l + dw - 16.0 * s, t + 36.0 * s),
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        );
        brush.SetColor(&theme.sep_line);
        dc.DrawLine(
            pt2(l + 14.0 * s, t + 42.0 * s),
            pt2(l + dw - 14.0 * s, t + 42.0 * s),
            brush,
            1.0 * s,
            None,
        );

        let mut ry = t + 48.0 * s;
        for (idx, (k, v)) in rows.into_iter().enumerate() {
            if idx == 4 {
                if ry + group_gap + row_h > r.bottom - 6.0 * s {
                    break;
                }
                brush.SetColor(&theme.sep_line);
                dc.DrawLine(
                    pt2(l + 16.0 * s, ry + group_gap * 0.5),
                    pt2(l + dw - 16.0 * s, ry + group_gap * 0.5),
                    brush,
                    0.75 * s,
                    None,
                );
                ry += group_gap;
            }
            if ry + row_h > r.bottom - 6.0 * s {
                break;
            }
            let kw: Vec<u16> = k.encode_utf16().collect();
            brush.SetColor(&theme.text_secondary);
            dc.DrawText(
                &kw,
                &surface.font_body,
                &rect_f(l + 16.0 * s, ry, l + 64.0 * s, ry + row_h),
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
            let vw: Vec<u16> = v.encode_utf16().collect();
            brush.SetColor(&theme.text_primary);
            dc.DrawText(
                &vw,
                &surface.font_body_right,
                &rect_f(l + 68.0 * s, ry, l + dw - 16.0 * s, ry + row_h),
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
            ry += row_h;
        }
    }
}

fn sort_label(field: SortField) -> &'static str {
    match field {
        SortField::Name => "文件名",
        SortField::Modified => "修改时间",
        SortField::Created => "创建时间",
        SortField::Taken => "拍摄时间",
        SortField::Size => "文件大小",
        SortField::Extension => "文件类型",
    }
}

fn draw_sort_menu(
    surface: &WindowSurface,
    theme: &ThemePalette,
    params: &RenderParams<'_>,
    buttons: &mut Vec<HitButton>,
    hud: &mut Vec<D2D_RECT_F>,
) {
    let s = surface.dpi_scale;
    let h = surface.height as f32;
    let sort = params.folder_sort;
    let row = (31. * s).min((h - 66. * s).max(0.) / 8.);
    let menu_top = (crate::layout::VIEWER_TOP + 2.0) * s;
    let menu = rect_f(8. * s, menu_top, 172. * s, menu_top + 19. * s + 8. * row);
    let dc = &surface.dc;
    let brush = &surface.brush;
    hud.push(menu);
    buttons.push(HitButton {
        action: UiAction::CloseSort,
        rect: rect_f(0., 0., surface.width as f32, h),
        is_bottom: false,
    });
    draw_surface(surface, theme, menu, 10. * s);
    let fields = [
        SortField::Name,
        SortField::Modified,
        SortField::Created,
        SortField::Taken,
        SortField::Size,
        SortField::Extension,
    ];
    let mut top = menu.top + 6. * s;
    for i in 0..8 {
        let (value, label) = if let Some(&field) = fields.get(i) {
            (FolderSort { field, ..sort }, sort_label(field))
        } else {
            (
                FolderSort {
                    descending: i == 7,
                    ..sort
                },
                if i == 6 { "升序" } else { "降序" },
            )
        };
        if i == 6 {
            top += 7. * s;
        }
        let rect = rect_f(menu.left + 6. * s, top, menu.right - 6. * s, top + row);
        let action = if i < 6 {
            UiAction::SortBy(value.field)
        } else {
            UiAction::SortDirection(value.descending)
        };
        unsafe {
            if params.hovered == action {
                brush.SetColor(&theme.hover_bg);
                dc.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect,
                        radiusX: 6. * s,
                        radiusY: 6. * s,
                    },
                    brush,
                );
            }
            brush.SetColor(if sort == value {
                &theme.accent
            } else {
                &theme.text_primary
            });
            if sort == value {
                let x = rect.left + 14. * s;
                let y = top + row * 0.5;
                dc.DrawLine(
                    pt2(x - 5. * s, y),
                    pt2(x - 1. * s, y + 4. * s),
                    brush,
                    1.6 * s,
                    None,
                );
                dc.DrawLine(
                    pt2(x - 1. * s, y + 4. * s),
                    pt2(x + 6. * s, y - 4. * s),
                    brush,
                    1.6 * s,
                    None,
                );
            }
            dc.DrawText(
                &label.encode_utf16().collect::<Vec<_>>(),
                &surface.font_body,
                &rect_f(rect.left + 30. * s, top, rect.right, top + row),
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        buttons.push(HitButton {
            action,
            rect,
            is_bottom: false,
        });
        top += row;
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_filmstrip_bar(
    surface: &WindowSurface,
    theme: &ThemePalette,
    h: f32,
    s: f32,
    params: &RenderParams<'_>,
    rail_width: f32,
    buttons: &mut Vec<HitButton>,
    hud_rects: &mut Vec<D2D_RECT_F>,
) {
    let dc = &surface.dc;
    let brush = &surface.brush;

    let rail = rect_f(0.0, 0.0, rail_width, h);
    let layout = crate::layout::FilmstripLayout::new(rail_width, h, s);
    let scrollbar = crate::layout::filmstrip_scrollbar(
        h,
        s,
        params.nav_total,
        params.filmstrip_offset,
        layout.capacity,
    );
    let thumb_l = 8.0 * s;
    let thumb_r_pad = if scrollbar.is_some() && rail_width >= 84.0 * s {
        11.0 * s
    } else {
        8.0 * s
    };
    let thumb_w = (rail_width - thumb_l - thumb_r_pad).max(48.0 * s);
    let thumb_h = layout.thumb;
    let hovered = params.hovered;
    let items = params.filmstrip;
    hud_rects.push(rail);

    unsafe {
        brush.SetColor(&theme.top_bar_bg);
        dc.FillRectangle(&rail, brush);
        let top_h = crate::layout::VIEWER_TOP * s;
        brush.SetColor(&theme.top_bar_border);
        dc.DrawLine(
            pt2(rail_width - 0.5 * s, 0.0),
            pt2(rail_width - 0.5 * s, h),
            brush,
            1.0 * s,
            None,
        );
        dc.DrawLine(
            pt2(0.0, top_h - 0.5 * s),
            pt2(rail_width, top_h - 0.5 * s),
            brush,
            1.0 * s,
            None,
        );
        if params.resizing_rail || hovered == UiAction::ResizeFilmstrip {
            let x = rail_width - 2. * s;
            brush.SetColor(if params.resizing_rail {
                &theme.accent
            } else {
                &theme.text_secondary
            });
            dc.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rect_f(
                        x - 1.5 * s,
                        h * 0.5 - 17. * s,
                        x + 1.5 * s,
                        h * 0.5 + 17. * s,
                    ),
                    radiusX: 1.5 * s,
                    radiusY: 1.5 * s,
                },
                brush,
            );
        }
        buttons.push(HitButton {
            action: UiAction::ResizeFilmstrip,
            rect: rect_f(rail_width - 3. * s, 0., rail_width + 4. * s, h),
            is_bottom: false,
        });
        if let Some((track_t, track_b, thumb_t, thumb_h)) = scrollbar {
            let active = params.scrolling_rail || hovered == UiAction::ScrollFilmstrip;
            let bar_w = if active { 4.5 * s } else { 3.0 * s };
            let bar_r = rail_width - 3.5 * s;
            let bar_l = bar_r - bar_w;
            if active {
                brush.SetColor(&theme.chip_bg);
                dc.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rect_f(bar_l, track_t, bar_r, track_b),
                        radiusX: bar_w * 0.5,
                        radiusY: bar_w * 0.5,
                    },
                    brush,
                );
            }
            let mut thumb_color = if params.scrolling_rail {
                theme.accent
            } else {
                theme.text_secondary
            };
            if !params.scrolling_rail {
                thumb_color.a *= if active { 0.72 } else { 0.36 };
            }
            brush.SetColor(&thumb_color);
            dc.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rect_f(bar_l, thumb_t, bar_r, thumb_t + thumb_h),
                    radiusX: bar_w * 0.5,
                    radiusY: bar_w * 0.5,
                },
                brush,
            );
            buttons.push(HitButton {
                action: UiAction::ScrollFilmstrip,
                rect: rect_f(
                    rail_width - 11.0 * s,
                    track_t,
                    rail_width - 3.0 * s,
                    track_b,
                ),
                is_bottom: false,
            });
        }

        let split = rail_width - 29. * s;
        let field = rect_f(7. * s, 5. * s, split, top_h - 5. * s);
        let direction = rect_f(split, field.top, rail_width - 5. * s, field.bottom);
        for (action, rect) in [
            (UiAction::OpenSort, field),
            (UiAction::ReverseSort, direction),
        ] {
            if hovered == action || (params.sort_menu && action == UiAction::OpenSort) {
                brush.SetColor(&theme.hover_bg);
                dc.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect,
                        radiusX: 6. * s,
                        radiusY: 6. * s,
                    },
                    brush,
                );
            }
            buttons.push(HitButton {
                action,
                rect,
                is_bottom: false,
            });
        }
        brush.SetColor(&theme.text_primary);
        let y = (field.top + field.bottom) * 0.5;
        let x = split - 7. * s;
        let line = |x1, y1, x2, y2| dc.DrawLine(pt2(x1, y1), pt2(x2, y2), brush, 1.4 * s, None);
        if rail_width >= 96. * s {
            let title: Vec<u16> = sort_label(params.folder_sort.field)
                .encode_utf16()
                .collect();
            dc.DrawText(
                &title,
                &surface.font_section,
                &rect_f(9. * s, field.top, x - 3. * s, field.bottom),
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        } else {
            for i in 0..3 {
                let top = y + (i as f32 - 1.) * 4. * s;
                line(11. * s, top, (23. - i as f32 * 3.) * s, top);
            }
        }
        line(x - 3. * s, y - 1.5 * s, x, y + 1.5 * s);
        line(x, y + 1.5 * s, x + 3. * s, y - 1.5 * s);
        let x = (direction.left + direction.right) * 0.5;
        let d = if params.folder_sort.descending { s } else { -s };
        line(x, y - 5. * d, x, y + 5. * d);
        line(x - 4. * s, y + d, x, y + 5. * d);
        line(x + 4. * s, y + d, x, y + 5. * d);

        let mut ty = crate::layout::FILMSTRIP_TOP * s;
        let bottom_limit = h - crate::layout::FILMSTRIP_BOTTOM * s;
        let thumb_rad = 6.0 * s;
        let brush_props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
            extendModeX: D2D1_EXTEND_MODE_CLAMP,
            extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
        };
        for it in items {
            if ty + thumb_h > bottom_limit + 0.5 {
                break;
            }
            let action = UiAction::SelectFilmstrip(it.index);
            let is_hover = hovered == action || hovered == UiAction::FilmstripName(it.index);
            let tr = rect_f(thumb_l, ty, thumb_l + thumb_w, ty + thumb_h);
            let rr = D2D1_ROUNDED_RECT {
                rect: tr,
                radiusX: thumb_rad,
                radiusY: thumb_rad,
            };

            brush.SetColor(&theme.chip_bg);
            dc.FillRoundedRectangle(&rr, brush);

            if let Some(bmp) = it.bmp {
                let (bw, bh) = it.bmp_size;
                if bw > 0
                    && bh > 0
                    && let Ok(bmp_brush) = dc.CreateBitmapBrush(bmp, Some(&brush_props), None)
                {
                    let scale = (thumb_w / bw as f32).max(thumb_h / bh as f32);
                    let dx = tr.left + (thumb_w - bw as f32 * scale) * 0.5;
                    let dy = tr.top + (thumb_h - bh as f32 * scale) * 0.5;
                    bmp_brush.SetTransform(&Matrix3x2 {
                        m11: scale,
                        m12: 0.0,
                        m21: 0.0,
                        m22: scale,
                        m31: dx,
                        m32: dy,
                    });
                    bmp_brush.SetOpacity(if it.active || is_hover || !theme.dark {
                        1.0
                    } else {
                        0.86
                    });
                    dc.FillRoundedRectangle(&rr, &bmp_brush);
                }
            }

            if it.active || is_hover {
                let index_label: Vec<u16> = format!("{:02}", it.index + 1).encode_utf16().collect();
                let badge_r = rect_f(
                    tr.left + 4.0 * s,
                    tr.bottom - 18.0 * s,
                    (tr.left + (12.0 + index_label.len() as f32 * 7.0) * s).min(tr.right - 4.0 * s),
                    tr.bottom - 4.0 * s,
                );
                brush.SetColor(&rgba(15, 20, 26, if it.active { 0.82 } else { 0.68 }));
                dc.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: badge_r,
                        radiusX: 3.5 * s,
                        radiusY: 3.5 * s,
                    },
                    brush,
                );
                brush.SetColor(&rgba(255, 255, 255, 0.96));
                dc.DrawText(
                    &index_label,
                    &surface.font_small,
                    &badge_r,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            if it.active || is_hover {
                brush.SetColor(&if it.active {
                    theme.accent
                } else {
                    theme.surface_border
                });
                dc.DrawRoundedRectangle(
                    &rr,
                    brush,
                    if it.active { 2.0 * s } else { 1.2 * s },
                    None,
                );
            } else {
                brush.SetColor(&theme.surface_border);
                dc.DrawRoundedRectangle(&rr, brush, 0.75 * s, None);
            }

            buttons.push(HitButton {
                action,
                rect: tr,
                is_bottom: false,
            });
            if layout.label > 0. {
                let rect = rect_f(tr.left, tr.bottom, tr.right, tr.bottom + layout.label);
                brush.SetColor(if it.active {
                    &theme.accent
                } else {
                    &theme.text_primary
                });
                dc.DrawText(
                    &it.name.encode_utf16().collect::<Vec<_>>(),
                    &surface.font_filename,
                    &rect,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                );
                buttons.push(HitButton {
                    action: UiAction::FilmstripName(it.index),
                    rect,
                    is_bottom: false,
                });
            }
            ty += layout.stride;
        }
    }
}

unsafe fn draw_pixel_probe_pill(
    gpu: &SharedGpu,
    surface: &WindowSurface,
    theme: &ThemePalette,
    stage_l: f32,
    _h: f32,
    s: f32,
    probe: PixelProbe,
) {
    let dc = &surface.dc;
    let brush = &surface.brush;
    let hex = format!(
        "({}, {})  #{:02X}{:02X}{:02X}",
        probe.ix, probe.iy, probe.rgb[0], probe.rgb[1], probe.rgb[2]
    );
    let tw = gpu.measure_text_width(&surface.font_badge, &hex) + 34.0 * s;
    let th = 28.0 * s;
    let l = stage_l + 14.0 * s;
    let t = (crate::layout::VIEWER_TOP + 10.0) * s;
    let r = rect_f(l, t, l + tw, t + th);

    unsafe {
        draw_surface(surface, theme, r, 8.0 * s);

        let sw_r = rect_f(l + 7.0 * s, t + 7.0 * s, l + 21.0 * s, t + 21.0 * s);
        brush.SetColor(&rgba(probe.rgb[0], probe.rgb[1], probe.rgb[2], 1.0));
        dc.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: sw_r,
                radiusX: 4.0 * s,
                radiusY: 4.0 * s,
            },
            brush,
        );
        brush.SetColor(&theme.surface_border);
        dc.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: sw_r,
                radiusX: 4.0 * s,
                radiusY: 4.0 * s,
            },
            brush,
            1.0 * s,
            None,
        );

        let wide: Vec<u16> = hex.encode_utf16().collect();
        brush.SetColor(&theme.text_primary);
        dc.DrawText(
            &wide,
            &surface.font_badge,
            &rect_f(l + 24.0 * s, t, l + tw - 6.0 * s, t + th),
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_context_menu(
    surface: &WindowSurface,
    theme: &ThemePalette,
    w: f32,
    h: f32,
    s: f32,
    mx: f32,
    my: f32,
    image: Option<&ImageMeta>,
    hovered: UiAction,
    buttons: &mut Vec<HitButton>,
    hud_rects: &mut Vec<D2D_RECT_F>,
) {
    let dc = &surface.dc;
    let brush = &surface.brush;

    unsafe {
        // Click outside dismisses context menu
        buttons.push(HitButton {
            action: UiAction::CloseContextMenu,
            rect: rect_f(0.0, 0.0, w, h),
            is_bottom: false,
        });

        let mut items: Vec<(UiAction, &str, &str)> = Vec::new();
        let file = image.is_some_and(|m| !m.path.as_os_str().is_empty());
        if image.is_some() {
            items.push((UiAction::CtxCopyImage, "复制图片", "Ctrl+C"));
            items.push((UiAction::Compare, "双图对比 / 解除同步", "Ctrl+B"));
            items.push((UiAction::Minimal, "切换极简模式", "Tab"));
            items.push((UiAction::EnterEdit, "进入轻编辑模式", "E"));
            if file {
                items.push((UiAction::CtxCopyPath, "复制文件路径", "Ctrl+Shift+C"));
                items.push((UiAction::CtxRevealExplorer, "在资源管理器中显示", ""));
                items.push((UiAction::CtxSetWallpaper, "设为桌面壁纸", ""));
                items.push((UiAction::CtxRefreshFolder, "刷新文件夹目录", "F5"));
                items.push((UiAction::CtxRename, "重命名", "F2"));
            }
        } else {
            items.push((UiAction::OpenFile, "打开图片", "Ctrl+O"));
            items.push((UiAction::OpenSettings, "设置与关于", ","));
        }

        items.push((
            UiAction::Export(crate::export::Action::Open),
            "调整尺寸与批量导出",
            "Ctrl+E",
        ));
        items.push((UiAction::PasteImage, "打开剪贴板图片", "Ctrl+V"));
        items.push((
            UiAction::ToggleTheme,
            if theme.dark {
                "切换浅色主题"
            } else {
                "切换深色主题"
            },
            "D",
        ));
        items.push((UiAction::Shortcuts, "快捷键", "F1"));
        let mw = 236.0 * s;
        if file {
            items.push((UiAction::CtxDeleteRecycle, "移至回收站", "Del"));
        }
        let extra_sep = if file { 9.0 * s } else { 0.0 };
        let row_h = (32.0 * s).min((h - 28.0 * s - extra_sep).max(0.) / items.len() as f32);
        let mh = 12.0 * s + (items.len() as f32) * row_h + extra_sep;
        let ml = mx.clamp(8.0 * s, (w - mw - 8.0 * s).max(8.0 * s));
        let mt = my.clamp(8.0 * s, (h - mh - 8.0 * s).max(8.0 * s));
        let mr = rect_f(ml, mt, ml + mw, mt + mh);
        hud_rects.push(mr);

        draw_surface(surface, theme, mr, 12.0 * s);

        let mut ry = mt + 6.0 * s;
        for (action, label, shortcut) in items {
            let is_danger = action == UiAction::CtxDeleteRecycle;
            if is_danger {
                brush.SetColor(&theme.sep_line);
                dc.DrawLine(
                    pt2(ml + 12.0 * s, ry + 4.0 * s),
                    pt2(ml + mw - 12.0 * s, ry + 4.0 * s),
                    brush,
                    1.0 * s,
                    None,
                );
                ry += 9.0 * s;
            }
            let rr = rect_f(ml + 6.0 * s, ry, ml + mw - 6.0 * s, ry + row_h);
            let is_hover = hovered == action;
            if is_hover {
                brush.SetColor(&if is_danger {
                    rgba(225, 29, 72, 0.14)
                } else {
                    theme.hover_bg
                });
                dc.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rr,
                        radiusX: 7.0 * s,
                        radiusY: 7.0 * s,
                    },
                    brush,
                );
            }
            let lw: Vec<u16> = label.encode_utf16().collect();
            brush.SetColor(&if is_danger {
                theme.danger_text()
            } else {
                theme.text_primary
            });
            dc.DrawText(
                &lw,
                &surface.font_body,
                &rect_f(rr.left + 10.0 * s, rr.top, rr.right - 74.0 * s, rr.bottom),
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
            if !shortcut.is_empty() {
                let sw: Vec<u16> = shortcut.encode_utf16().collect();
                brush.SetColor(&theme.text_secondary);
                dc.DrawText(
                    &sw,
                    &surface.font_body_right,
                    &rect_f(rr.right - 84.0 * s, rr.top, rr.right - 10.0 * s, rr.bottom),
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            buttons.push(HitButton {
                action,
                rect: rr,
                is_bottom: false,
            });
            ry += row_h;
        }
    }
}

unsafe fn draw_loading_state(
    surface: &WindowSurface,
    theme: &ThemePalette,
    w: f32,
    h: f32,
    s: f32,
    file_name: &str,
) {
    let dc = &surface.dc;
    let brush = &surface.brush;

    let card_w = (360.0 * s).min(w - 48.0 * s);
    let card_h = 76.0 * s;
    let l = (w - card_w) * 0.5;
    let t = (h - card_h) * 0.5;
    let r = l + card_w;
    let b = t + card_h;

    unsafe {
        draw_surface(surface, theme, rect_f(l, t, r, b), 16.0 * s);

        let title_w: Vec<u16> = format!("正在打开  {file_name}").encode_utf16().collect();
        brush.SetColor(&theme.text_primary);
        dc.DrawText(
            &title_w,
            &surface.font_hint,
            &rect_f(l + 20.0 * s, t + 18.0 * s, r - 20.0 * s, b - 18.0 * s),
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_empty_state(
    gpu: &SharedGpu,
    surface: &WindowSurface,
    theme: &ThemePalette,
    w: f32,
    h: f32,
    s: f32,
    hovered: UiAction,
    error_msg: Option<&str>,
    buttons: &mut Vec<HitButton>,
) {
    let dc = &surface.dc;
    let brush = &surface.brush;

    let card_w = (448.0 * s).min(w - 40.0 * s);
    let compact = h < 332.0 * s;
    let card_h = if compact { 184.0 } else { 264.0 } * s;
    let l = (w - card_w) * 0.5;
    let t = ((h - card_h) * 0.5 + 12.0 * s).max(56.0 * s);
    let r = l + card_w;
    let b = t + card_h;

    unsafe {
        draw_surface(surface, theme, rect_f(l, t, r, b), 20.0 * s);

        if !compact {
            let cx = w * 0.5;
            let cy = t + 62.0 * s;
            brush.SetColor(&theme.accent_soft_bg);
            dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt2(cx, cy),
                    radiusX: 28.0 * s,
                    radiusY: 28.0 * s,
                },
                brush,
            );
            brush.SetColor(&theme.accent);
            crate::icons::draw_empty_image_icon(gpu, dc, brush, cx, cy, s);
        }

        let text_top = t + if compact { 20.0 } else { 100.0 } * s;
        let title = error_msg.unwrap_or("把照片拖到此处打开");
        let title_w: Vec<u16> = title.encode_utf16().collect();
        brush.SetColor(&theme.text_primary);
        if error_msg.is_some() {
            dc.DrawText(
                &title_w,
                &surface.font_error,
                &rect_f(l + 24.0 * s, text_top, r - 24.0 * s, text_top + 58.0 * s),
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        } else {
            dc.DrawText(
                &title_w,
                &surface.font_hint,
                &rect_f(
                    l + 24.0 * s,
                    text_top + 2.0 * s,
                    r - 24.0 * s,
                    text_top + 28.0 * s,
                ),
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
            let sub: Vec<u16> = "JPEG · PNG · WebP · GIF · SVG · TIFF · QOI"
                .encode_utf16()
                .collect();
            brush.SetColor(&theme.text_secondary);
            dc.DrawText(
                &sub,
                &surface.font_badge,
                &rect_f(
                    l + 24.0 * s,
                    text_top + 32.0 * s,
                    r - 24.0 * s,
                    text_top + 54.0 * s,
                ),
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        let btn_w = 148.0 * s;
        let btn_h = 38.0 * s;
        let bl = (w - btn_w) * 0.5;
        let bt = text_top + 74.0 * s;
        let brect = rect_f(bl, bt, bl + btn_w, bt + btn_h);
        brush.SetColor(&if hovered == UiAction::OpenFile {
            theme.accent_hover
        } else {
            theme.accent
        });
        dc.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: brect,
                radiusX: 10.0 * s,
                radiusY: 10.0 * s,
            },
            brush,
        );
        let lbl: Vec<u16> = "选择照片".encode_utf16().collect();
        brush.SetColor(&theme.primary_btn_fg);
        dc.DrawText(
            &lbl,
            &surface.font_badge,
            &brect,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        );
        buttons.push(HitButton {
            action: UiAction::OpenFile,
            rect: brect,
            is_bottom: false,
        });

        let hints: Vec<u16> = "Ctrl+O 打开  ·  Ctrl+V 粘贴  ·  F1 快捷键"
            .encode_utf16()
            .collect();
        brush.SetColor(&theme.text_secondary);
        dc.DrawText(
            &hints,
            &surface.font_small,
            &rect_f(
                l + 20.0 * s,
                bt + btn_h + 14.0 * s,
                r - 20.0 * s,
                b - 12.0 * s,
            ),
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

#[inline]
fn rects_overlap(a: D2D_RECT_F, b: D2D_RECT_F) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_top_chrome(
    gpu: &SharedGpu,
    surface: &WindowSurface,
    theme: &ThemePalette,
    stage_l: f32,
    w: f32,
    s: f32,
    image_rect: Option<D2D_RECT_F>,
    params: &RenderParams<'_>,
    buttons: &mut Vec<HitButton>,
    hud_rects: &mut Vec<D2D_RECT_F>,
) {
    let dc = &surface.dc;
    let brush = &surface.brush;
    let stage_w = (w - stage_l).max(1.0);
    let h = crate::layout::VIEWER_TOP * s;
    let cy = h * 0.5;
    let margin = 14. * s;
    let (system_w, tool_w, group_gap) = if stage_w < 320. * s {
        (32., 26., 9.)
    } else if stage_w < 620. * s {
        (38., 29., 13.)
    } else {
        (46., 32., 17.)
    };
    let actions = [
        UiAction::Close,
        UiAction::Maximize,
        UiAction::Minimize,
        UiAction::Pin,
        UiAction::OpenSettings,
        UiAction::ToggleFilmstrip,
        UiAction::ToggleInfoPanel,
    ];
    let controls_w = 3.0 * system_w * s + group_gap * s + 4.0 * tool_w * s;
    let controls_scrim = rect_f((w - controls_w - 6.0 * s).max(stage_l), 0., w, h);
    let right_overlaps = image_rect.is_some_and(|img| rects_overlap(img, controls_scrim));

    // Canvas-blended floating title bar: photos fill the full window height and
    // show cleanly through the center; symmetric translucent scrims appear only
    // behind whichever cluster the photo actually reaches underneath.
    let bar = rect_f(stage_l, 0., w, h);
    hud_rects.push(bar);
    unsafe {
        if right_overlaps {
            let rad = 10.0 * s;
            let mut fill = theme.top_bar_bg;
            fill.a = if theme.dark { 0.76 } else { 0.78 };
            dc.PushAxisAlignedClip(&bar, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let pill = D2D1_ROUNDED_RECT {
                rect: rect_f(controls_scrim.left, -rad, w + rad, h - 0.5 * s),
                radiusX: rad,
                radiusY: rad,
            };
            brush.SetColor(&fill);
            dc.FillRoundedRectangle(&pill, brush);
            brush.SetColor(&theme.top_bar_border);
            dc.DrawRoundedRectangle(&pill, brush, 1.0 * s, None);
            dc.PopAxisAlignedClip();
        }
        let mut rx = w;
        for action in actions {
            let system = matches!(
                action,
                UiAction::Close | UiAction::Maximize | UiAction::Minimize
            );
            if action == UiAction::Pin {
                let sep_x = rx - group_gap * 0.5 * s;
                brush.SetColor(&theme.sep_line);
                dc.DrawLine(
                    pt2(sep_x, cy - 7.0 * s),
                    pt2(sep_x, cy + 7.0 * s),
                    brush,
                    1.0 * s,
                    None,
                );
                rx -= group_gap * s;
            }
            let bx = rx - if system { system_w } else { tool_w } * s;
            let button = rect_f(bx, 0., rx, h);
            let cx = (bx + rx) * 0.5;
            let is_hover = params.hovered == action;
            let is_active = (action == UiAction::Pin && params.pinned)
                || (action == UiAction::ToggleInfoPanel && params.show_info_panel)
                || (action == UiAction::ToggleFilmstrip && params.show_filmstrip);

            if is_hover || is_active {
                let fill = if action == UiAction::Close && is_hover {
                    rgba(190, 56, 63, 0.94)
                } else if is_hover {
                    theme.hover_bg
                } else {
                    theme.accent_soft_bg
                };
                brush.SetColor(&fill);
                if system {
                    dc.FillRectangle(&button, brush);
                } else {
                    let rw = (tool_w - 4.).min(28.) * s * 0.5;
                    let rh = 13.0 * s;
                    dc.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: rect_f(cx - rw, cy - rh, cx + rw, cy + rh),
                            radiusX: 7. * s,
                            radiusY: 7. * s,
                        },
                        brush,
                    );
                }
            }
            let fg = if action == UiAction::Close && is_hover {
                rgba(255, 255, 255, 1.0)
            } else if is_active {
                theme.accent_text
            } else if is_hover {
                theme.icon_hover
            } else {
                theme.icon_default
            };
            brush.SetColor(&fg);
            crate::icons::draw_ui_icon(
                gpu,
                dc,
                brush,
                action,
                cx,
                cy,
                s,
                params.maximized,
                theme.dark,
                params.pinned,
            );
            buttons.push(HitButton {
                action,
                rect: button,
                is_bottom: false,
            });
            rx = bx;
        }
        let mut left_bound = rx - 10. * s;
        if let Some(notice) = params.update_notice {
            let nw = (gpu.measure_text_width(&surface.font_badge, notice) + 18.0 * s)
                .clamp(80.0 * s, 144.0 * s);
            let right = rx - 8.0 * s;
            if right - nw >= stage_l + margin {
                let update = rect_f(right - nw, cy - 13. * s, right, cy + 13. * s);
                let is_hover = params.hovered == UiAction::InstallUpdate;
                brush.SetColor(&if is_hover {
                    theme.accent
                } else {
                    theme.accent_soft_bg
                });
                dc.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: update,
                        radiusX: 7.0 * s,
                        radiusY: 7.0 * s,
                    },
                    brush,
                );
                brush.SetColor(&if is_hover {
                    theme.primary_btn_fg
                } else {
                    theme.accent_text
                });
                let wide: Vec<u16> = notice.encode_utf16().collect();
                dc.DrawText(
                    &wide,
                    &surface.font_badge,
                    &update,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                );
                buttons.push(HitButton {
                    action: UiAction::InstallUpdate,
                    rect: update,
                    is_bottom: false,
                });
                hud_rects.push(update);
                left_bound = update.left - 8.0 * s;
            }
        }

        let left = stage_l + margin;
        if left_bound - left < 84.0 * s {
            return;
        }

        let file_label = params
            .meta
            .map(|meta| meta.file_name.as_str())
            .or(params.loading_name)
            .unwrap_or("LumaView");
        let show_count = (params.nav_total > 1 || params.sorting) && left_bound - left >= 170.0 * s;
        let count_str = if !show_count {
            String::new()
        } else if params.sorting {
            "排序中…".to_owned()
        } else {
            format!("{} / {}", params.nav_index + 1, params.nav_total)
        };
        let count_w = if show_count {
            (gpu.measure_text_width(&surface.font_small, &count_str) + 14.0 * s)
                .clamp(38.0 * s, 84.0 * s)
        } else {
            0.0
        };
        let count_gap = if show_count { 8.0 * s } else { 0.0 };
        let show_dot = left_bound - left >= 132. * s;
        let text_left = if show_dot { left + 14. * s } else { left };
        let name_right = if show_count {
            (text_left + gpu.measure_text_width(&surface.font_title, file_label) + 2.0 * s)
                .min(left_bound - count_w - count_gap)
        } else {
            (text_left + gpu.measure_text_width(&surface.font_title, file_label) + 2.0 * s)
                .min(left_bound)
        };
        let content_right = if show_count {
            name_right + count_gap + count_w
        } else {
            name_right
        };
        let title_right = (content_right + 12.0 * s).min(left_bound + 4.0 * s);
        let title_scrim = rect_f(stage_l, 0.0, title_right, h);
        let left_overlaps = image_rect.is_some_and(|img| rects_overlap(img, title_scrim));
        if left_overlaps {
            let rad = 10.0 * s;
            let mut fill = theme.top_bar_bg;
            fill.a = if theme.dark { 0.76 } else { 0.78 };
            dc.PushAxisAlignedClip(&bar, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let pill = D2D1_ROUNDED_RECT {
                rect: rect_f(stage_l - rad, -rad, title_right, h - 0.5 * s),
                radiusX: rad,
                radiusY: rad,
            };
            brush.SetColor(&fill);
            dc.FillRoundedRectangle(&pill, brush);
            brush.SetColor(&theme.top_bar_border);
            dc.DrawRoundedRectangle(&pill, brush, 1.0 * s, None);
            dc.PopAxisAlignedClip();
        }
        if show_dot {
            brush.SetColor(&theme.accent);
            dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt2(left + 3.0 * s, cy),
                    radiusX: 3.0 * s,
                    radiusY: 3.0 * s,
                },
                brush,
            );
        }
        let file_wide: Vec<u16> = file_label.encode_utf16().collect();
        brush.SetColor(&theme.text_primary);
        dc.DrawText(
            &file_wide,
            &surface.font_title,
            &rect_f(text_left, 0., name_right, h),
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        );
        if show_count {
            let pill = rect_f(
                name_right + count_gap,
                cy - 9.5 * s,
                name_right + count_gap + count_w,
                cy + 9.5 * s,
            );
            brush.SetColor(&theme.chip_bg);
            dc.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: pill,
                    radiusX: 6.0 * s,
                    radiusY: 6.0 * s,
                },
                brush,
            );
            let count_wide: Vec<u16> = count_str.encode_utf16().collect();
            brush.SetColor(&theme.text_secondary);
            dc.DrawText(
                &count_wide,
                &surface.font_small,
                &pill,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_side_nav(
    gpu: &SharedGpu,
    surface: &WindowSurface,
    theme: &ThemePalette,
    stage_l: f32,
    stage_r: f32,
    h: f32,
    s: f32,
    hovered: UiAction,
    buttons: &mut Vec<HitButton>,
    hud_rects: &mut Vec<D2D_RECT_F>,
) {
    let dc = &surface.dc;
    let brush = &surface.brush;
    let r = 20.0 * s;
    let cy = h * 0.5;
    let margin = 16.0 * s;

    let sides = [
        (UiAction::Prev, stage_l + margin + r),
        (UiAction::Next, stage_r - margin - r),
    ];

    unsafe {
        for (action, cx) in sides {
            let is_hover = hovered == action;
            brush.SetColor(&if is_hover {
                theme.side_nav_hover_bg
            } else {
                theme.side_nav_bg
            });
            dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt2(cx, cy),
                    radiusX: r,
                    radiusY: r,
                },
                brush,
            );
            brush.SetColor(&theme.side_nav_border);
            dc.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: pt2(cx, cy),
                    radiusX: r,
                    radiusY: r,
                },
                brush,
                1.0 * s,
                None,
            );
            brush.SetColor(&if is_hover {
                theme.icon_hover
            } else {
                theme.icon_default
            });
            crate::icons::draw_ui_icon(gpu, dc, brush, action, cx, cy, s, false, theme.dark, false);

            let hit_r = rect_f(cx - r, cy - r, cx + r, cy + r);
            hud_rects.push(hit_r);
            buttons.push(HitButton {
                action,
                rect: hit_r,
                is_bottom: false,
            });
        }
    }
}

enum DockItem {
    Btn(UiAction, f32),
    Sep,
}

struct DockLayout {
    items: Vec<DockItem>,
    pad_x: f32,
    gap: f32,
    sep_w: f32,
    width: f32,
    show_frame_count: bool,
}

fn dock_layout(stage_w: f32, s: f32, animated: bool) -> DockLayout {
    use DockItem::{Btn, Sep};

    // Reserve 8 logical pixels on each side of the dock after the filmstrip.
    let available = stage_w / s - 16.0;
    let compact = available < if animated { 520.0 } else { 484.0 };
    let narrow = available < if animated { 329.0 } else { 250.0 };
    let (icon_w, zoom_w, edit_w, pad_x, gap, sep_w) = if animated && available < 234. {
        // At the minimum window width a 35% rail leaves 218 DIPs for the dock.
        (24.0, 44.0, 38.0, 5.0, 1.0, 0.0)
    } else if narrow {
        (26.0, 48.0, 40.0, 5.0, 1.0, 0.0)
    } else if compact {
        (28.0, 48.0, 48.0, 7.0, 2.0, 9.0)
    } else {
        (34.0, 58.0, 56.0, 10.0, 3.0, 13.0)
    };
    let mut items = vec![
        Btn(UiAction::ZoomOut, icon_w),
        Btn(UiAction::ZoomToggle, zoom_w),
        Btn(UiAction::ZoomIn, icon_w),
        Sep,
        Btn(UiAction::RotateLeft, icon_w),
        Btn(UiAction::RotateRight, icon_w),
    ];
    if !compact {
        items.push(Btn(UiAction::FlipH, icon_w));
        items.push(Sep);
        items.push(Btn(UiAction::Copy, icon_w));
        items.push(Btn(UiAction::OpenFile, icon_w));
    }
    if animated {
        items.push(Sep);
        let play_w = if narrow { icon_w } else { 68.0 };
        items.push(Btn(UiAction::ToggleAnimPlay, play_w));
    }
    items.push(Sep);
    items.push(Btn(UiAction::EnterEdit, edit_w));

    let width = pad_x * 2.0
        + items
            .iter()
            .map(|item| match item {
                Btn(_, bw) => bw + gap,
                Sep => sep_w,
            })
            .sum::<f32>()
        - gap;
    DockLayout {
        items,
        pad_x: pad_x * s,
        gap: gap * s,
        sep_w: sep_w * s,
        width: width * s,
        show_frame_count: !narrow,
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_bottom_dock(
    gpu: &SharedGpu,
    surface: &WindowSurface,
    theme: &ThemePalette,
    stage_l: f32,
    stage_r: f32,
    h: f32,
    s: f32,
    params: &RenderParams<'_>,
    buttons: &mut Vec<HitButton>,
    hud_rects: &mut Vec<D2D_RECT_F>,
) {
    let dc = &surface.dc;
    let brush = &surface.brush;

    let stage_w = stage_r - stage_l;
    let is_anim = params.meta.is_some_and(|m| m.frame_count != 1);
    let DockLayout {
        items,
        pad_x,
        gap,
        sep_w,
        width: total_w,
        show_frame_count,
    } = dock_layout(stage_w, s, is_anim);

    let pill_h = 42.0 * s;
    let pill_l = stage_l + (stage_w - total_w) * 0.5;
    let pill_t = h - pill_h - 16.0 * s;
    let pill_rect = rect_f(pill_l, pill_t, pill_l + total_w, pill_t + pill_h);
    hud_rects.push(pill_rect);

    unsafe {
        draw_surface(surface, theme, pill_rect, 13.0 * s);

        let mut x = pill_l + pad_x;
        let btn_t = pill_t + 5.0 * s;
        let btn_b = pill_t + pill_h - 5.0 * s;
        let cy = (btn_t + btn_b) * 0.5;

        for it in items {
            match it {
                DockItem::Sep => {
                    if sep_w >= 8.0 * s {
                        let sx = (x - gap * 0.5 + sep_w * 0.5).round() + 0.5 * s;
                        brush.SetColor(&theme.sep_line);
                        dc.DrawLine(
                            pt2(sx, cy - 8.0 * s),
                            pt2(sx, cy + 8.0 * s),
                            brush,
                            1.0 * s,
                            None,
                        );
                    }
                    x += sep_w;
                }
                DockItem::Btn(action, bw) => {
                    let w_px = bw * s;
                    let brect = rect_f(x, btn_t, x + w_px, btn_b);
                    let is_hover = params.hovered == action;
                    if is_hover && action != UiAction::EnterEdit {
                        brush.SetColor(&theme.hover_bg);
                        dc.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: brect,
                                radiusX: 8.0 * s,
                                radiusY: 8.0 * s,
                            },
                            brush,
                        );
                    } else if action == UiAction::ZoomToggle {
                        brush.SetColor(&theme.chip_bg);
                        dc.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: rect_f(
                                    brect.left + 1.0 * s,
                                    brect.top + 2.0 * s,
                                    brect.right - 1.0 * s,
                                    brect.bottom - 2.0 * s,
                                ),
                                radiusX: 7.0 * s,
                                radiusY: 7.0 * s,
                            },
                            brush,
                        );
                    }

                    if action == UiAction::ZoomToggle {
                        let txt = zoom_label(params.zoom);
                        let wide: Vec<u16> = txt.encode_utf16().collect();
                        brush.SetColor(&if is_hover {
                            theme.accent_text
                        } else {
                            theme.text_primary
                        });
                        dc.DrawText(
                            &wide,
                            &surface.font_badge,
                            &brect,
                            brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                        );
                    } else if action == UiAction::ToggleAnimPlay {
                        brush.SetColor(&if is_hover {
                            theme.accent_text
                        } else {
                            theme.text_primary
                        });
                        let icon_x = if show_frame_count {
                            13.0 * s
                        } else {
                            w_px * 0.5
                        };
                        crate::icons::draw_anim_toggle_icon(
                            gpu,
                            dc,
                            brush,
                            brect.left + icon_x,
                            cy,
                            s,
                            params.anim_playing,
                        );
                        if show_frame_count {
                            let total_f = params.meta.map(|m| m.frame_count).unwrap_or(1);
                            let txt = if total_f == 0 {
                                format!("{}", params.anim_frame + 1)
                            } else {
                                format!("{}/{}", params.anim_frame + 1, total_f)
                            };
                            let wide: Vec<u16> = txt.encode_utf16().collect();
                            dc.DrawText(
                                &wide,
                                &surface.font_badge,
                                &rect_f(
                                    brect.left + 19.0 * s,
                                    brect.top,
                                    brect.right - 4.0 * s,
                                    brect.bottom,
                                ),
                                brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    } else if action == UiAction::EnterEdit {
                        brush.SetColor(&if is_hover {
                            theme.accent
                        } else {
                            theme.accent_soft_bg
                        });
                        dc.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: brect,
                                radiusX: 9.0 * s,
                                radiusY: 9.0 * s,
                            },
                            brush,
                        );
                        let wide: Vec<u16> = "编辑".encode_utf16().collect();
                        brush.SetColor(&if is_hover {
                            theme.primary_btn_fg
                        } else {
                            theme.accent_text
                        });
                        dc.DrawText(
                            &wide,
                            &surface.font_badge,
                            &brect,
                            brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                        );
                    } else {
                        brush.SetColor(&if is_hover {
                            theme.icon_hover
                        } else {
                            theme.icon_default
                        });
                        crate::icons::draw_ui_icon(
                            gpu,
                            dc,
                            brush,
                            action,
                            x + w_px * 0.5,
                            cy,
                            s,
                            false,
                            theme.dark,
                            false,
                        );
                    }

                    buttons.push(HitButton {
                        action,
                        rect: brect,
                        is_bottom: true,
                    });
                    x += w_px + gap;
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_tooltip(
    gpu: &SharedGpu,
    surface: &WindowSurface,
    theme: &ThemePalette,
    w: f32,
    h: f32,
    s: f32,
    hit: &HitButton,
    tip: &str,
) {
    let dc = &surface.dc;
    let brush = &surface.brush;

    let measured = gpu.measure_text_width(&surface.font_badge, tip) + 22.0 * s;
    let tw = measured.min(w - 20. * s);
    let wide: Vec<u16> = tip.encode_utf16().collect();
    let mut th = 26. * s;
    let wrapped = measured > tw;
    if wrapped {
        unsafe {
            if let Ok(layout) =
                gpu.dwrite
                    .CreateTextLayout(&wide, &surface.font_body_wrap, tw - 20. * s, h)
            {
                let mut metrics =
                    windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut metrics).is_ok() {
                    th = (metrics.height.ceil() + 14. * s).min(h - 16. * s);
                }
            }
        }
    }
    let max_l = (w - tw - 10.0 * s).max(10.0 * s);
    let max_t = (h - th - 8.0 * s).max(8.0 * s);
    let (tl, tt) = {
        let cx = (hit.rect.left + hit.rect.right) * 0.5;
        let tl = (cx - tw * 0.5).clamp(10.0 * s, max_l);
        let raw_t = if hit.is_bottom {
            hit.rect.top - th - 10.0 * s
        } else if hit.rect.bottom + 8.0 * s + th > h - 8.0 * s {
            hit.rect.top - th - 8.0 * s
        } else {
            hit.rect.bottom + 8.0 * s
        };
        (tl, raw_t.clamp(8.0 * s, max_t))
    };
    let r = rect_f(tl, tt, tl + tw, tt + th);

    unsafe {
        let (bg, border, fg) = if theme.dark {
            (
                rgba(18, 22, 27, 0.96),
                rgba(255, 255, 255, 0.14),
                rgba(248, 250, 252, 0.98),
            )
        } else {
            (
                rgba(28, 35, 43, 0.94),
                rgba(255, 255, 255, 0.10),
                rgba(248, 250, 252, 0.98),
            )
        };
        brush.SetColor(&bg);
        dc.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: 7.0 * s,
                radiusY: 7.0 * s,
            },
            brush,
        );
        brush.SetColor(&border);
        dc.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: 7.0 * s,
                radiusY: 7.0 * s,
            },
            brush,
            0.75 * s,
            None,
        );
        let (fmt, text_rect) = if wrapped {
            (
                &surface.font_body_wrap,
                rect_f(
                    r.left + 10. * s,
                    r.top + 7. * s,
                    r.right - 10. * s,
                    r.bottom - 7. * s,
                ),
            )
        } else {
            (&surface.font_badge, r)
        };
        brush.SetColor(&fg);
        dc.DrawText(
            &wide,
            fmt,
            &text_rect,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_toast(
    gpu: &SharedGpu,
    surface: &WindowSurface,
    theme: &ThemePalette,
    stage_l: f32,
    stage_r: f32,
    s: f32,
    msg: &str,
) {
    let dc = &surface.dc;
    let brush = &surface.brush;
    let stage_w = (stage_r - stage_l).max(160.0 * s);
    let tw = (gpu.measure_text_width(&surface.font_badge, msg) + 32.0 * s)
        .clamp(110.0 * s, (stage_w - 32.0 * s).max(110.0 * s));
    let th = 32.0 * s;
    let tl = stage_l + (stage_w - tw) * 0.5;
    let tt = (crate::layout::VIEWER_TOP + 10.0) * s;
    let r = rect_f(tl, tt, tl + tw, tt + th);

    unsafe {
        let (bg, border) = if theme.dark {
            (rgba(18, 22, 27, 0.95), rgba(255, 255, 255, 0.14))
        } else {
            (rgba(28, 35, 43, 0.92), rgba(255, 255, 255, 0.10))
        };
        brush.SetColor(&bg);
        dc.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: 16.0 * s,
                radiusY: 16.0 * s,
            },
            brush,
        );
        brush.SetColor(&border);
        dc.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: 16.0 * s,
                radiusY: 16.0 * s,
            },
            brush,
            0.75 * s,
            None,
        );
        let wide: Vec<u16> = msg.encode_utf16().collect();
        brush.SetColor(&rgba(248, 250, 252, 0.98));
        dc.DrawText(
            &wide,
            &surface.font_badge,
            &r,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_fits_beside_filmstrip_and_keeps_edit_and_play_reachable() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for (width, rail) in
                (360..=900).flat_map(|w| [72., 108., 160., 280.].map(|rail| (w, rail)))
            {
                let w = width as f32 * scale;
                let stage_w = w - crate::layout::filmstrip_width(w, scale, rail);
                for animated in [false, true] {
                    let dock = dock_layout(stage_w, scale, animated);
                    assert!(dock.width + 16.0 * scale <= stage_w);
                    let has_button = |action| {
                        dock.items
                            .iter()
                            .any(|item| matches!(item, DockItem::Btn(a, _) if *a == action))
                    };
                    assert!(has_button(UiAction::EnterEdit));
                    assert_eq!(has_button(UiAction::ToggleAnimPlay), animated);
                }
            }
        }
    }

    fn srgb_to_linear(c: f32) -> f32 {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    fn luma(c: D2D1_COLOR_F) -> f32 {
        0.2126 * srgb_to_linear(c.r) + 0.7152 * srgb_to_linear(c.g) + 0.0722 * srgb_to_linear(c.b)
    }

    fn contrast_ratio(a: D2D1_COLOR_F, b: D2D1_COLOR_F) -> f32 {
        let la = luma(a);
        let lb = luma(b);
        let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn light_and_dark_themes_have_distinct_surfaces_and_readable_contrast() {
        let light = ThemePalette::for_mode(false);
        let dark = ThemePalette::for_mode(true);

        assert!(!light.dark);
        assert!(dark.dark);

        // Light mode actually stays light on both viewer and editor stages
        assert!(luma(light.canvas_bg) > 0.80);
        assert!(luma(light.editor_canvas_bg) > 0.70);
        assert!(luma(light.surface_bg) > 0.90);

        // Dark mode stays comfortably dark
        assert!(luma(dark.canvas_bg) < 0.04);
        assert!(luma(dark.editor_canvas_bg) < 0.03);
        assert!(luma(dark.surface_bg) < 0.05);

        // Primary text vs surface contrast exceeds WCAG AAA (>= 7:1)
        assert!(contrast_ratio(light.text_primary, light.surface_bg) >= 7.0);
        assert!(contrast_ratio(dark.text_primary, dark.surface_bg) >= 7.0);

        // Secondary text vs surface contrast exceeds WCAG AA (>= 4.5:1)
        assert!(contrast_ratio(light.text_secondary, light.surface_bg) >= 4.5);
        assert!(contrast_ratio(dark.text_secondary, dark.surface_bg) >= 4.5);

        // Primary CTA button foreground vs accent background is WCAG AA readable (>= 4.5:1)
        assert!(contrast_ratio(light.primary_btn_fg, light.accent) >= 4.5);
        assert!(contrast_ratio(dark.primary_btn_fg, dark.accent) >= 4.5);
    }
}
