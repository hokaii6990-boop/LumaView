use crate::decode_pool::path_cache_key;
use crate::gpu::{SharedGpu, WindowSurface};
use crate::settings_ui::{AboutUpdateStatus, SettingsTab, SettingsViewParams};
use crate::studio::{Field as SliderKind, SliderRect, Studio};
use crate::ui::{FilmstripItem, HitButton, PixelProbe, RenderParams, UiAction, render_frame};
use anyhow::Result;
use lumaview_core::AppConfig;

use lumaview_image::{AnimFrame, DecodedImage, FolderNav, ImageMeta};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, HWND_NOTOPMOST, HWND_TOPMOST, IsZoomed, KillTimer, SW_MAXIMIZE, SW_RESTORE,
    SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SetTimer, SetWindowPos, SetWindowTextW, ShowWindow,
};
use windows::core::HSTRING;

pub const TIMER_HIDE_CHROME: usize = 1;
pub const TIMER_HIDE_TOAST: usize = 2;
pub const TIMER_HQ_SETTLE: usize = 3;
pub const TIMER_ANIM_FRAME: usize = 4;
pub const TIMER_LOAD_HINT: usize = 5;
pub const TIMER_WHEEL: usize = 6;
pub const TIMER_CARET_BLINK: usize = 7;

#[derive(Default)]
pub struct WheelPages {
    remainder: i32,
    last: Option<std::time::Instant>,
}

impl WheelPages {
    pub fn push(&mut self, units: i32, now: std::time::Instant) -> i32 {
        if self
            .last
            .is_some_and(|at| now.duration_since(at).as_millis() > 350)
            || self.remainder.signum() != units.signum()
        {
            self.remainder = 0;
        }
        self.last = Some(now);
        self.remainder += units;
        let direction = (self.remainder / 120).signum();
        self.remainder %= 120;
        -direction
    }
}

struct WheelZoom {
    start: std::time::Instant,
    from: f32,
    target: f32,
    anchor: (f32, f32),
}

impl WheelZoom {
    fn sample(&self, now: std::time::Instant) -> f32 {
        let t = (now.duration_since(self.start).as_secs_f32() / 0.080).min(1.);
        // Respond on the input frame, easing out over the next few frames.
        self.target + (self.from - self.target) * 0.65 * (1. - t).powi(3)
    }
}

pub struct ViewerWindow {
    pub hwnd: HWND,
    pub surface: WindowSurface,
    pub nav: FolderNav,
    pub meta: Option<ImageMeta>,
    pub failed_path: Option<PathBuf>,
    pub error_msg: Option<String>,
    pub zoom: f32,
    pub wheel_pages: WheelPages,
    wheel_zoom: Option<WheelZoom>,
    pub fit_mode: bool,
    pub pan_x: f32,
    pub pan_y: f32,
    pub rotation_deg: i32,
    pub flip_h: bool,
    pub flip_v: bool,
    pub pinned: bool,
    pub fullscreen: bool,
    pub saved_pre_fs_rect: Option<RECT>,
    pub saved_pre_fs_maximized: bool,
    pub show_chrome: bool,
    /// Keeps the current image fitted to the remaining canvas while the review rail is open.
    pub filmstrip_visible: bool,
    pub rail_width: f32,
    /// Pointer offset from the divider and pending preferred width, in DIPs.
    pub rail_drag: Option<(f32, f32)>,
    /// Independent top slot offset of the filmstrip viewport.
    pub filmstrip_offset: f32,
    /// Pointer grab offset from the scrollbar thumb top while dragging.
    pub filmstrip_scroll_drag: Option<f32>,
    pub sort_menu: bool,
    pub sorting: bool,
    pub objects_docked: bool,
    pub hovered: UiAction,
    pub buttons: Vec<HitButton>,
    pub sliders: Vec<SliderRect>,
    pub hud_rects: Vec<D2D_RECT_F>,
    pub dragging_pan: bool,
    pub right_down_pos: Option<(i32, i32)>,
    pub right_dragged: bool,
    pub dragging_slider: Option<SliderKind>,
    pub jobs: crate::edit_jobs::Jobs,
    pub last_mouse: (i32, i32),
    pub toast: Option<String>,
    pub pending_surrogate: Option<u16>,

    pub settings_tab: Option<SettingsTab>,
    pub dialog: Option<crate::dialog::Dialog>,
    pub settings_scroll_y: f32,
    pub settings_focus: UiAction,
    pub context_menu: Option<(f32, f32)>,
    pub pixel_probe: Option<PixelProbe>,
    pub loading_path: Option<PathBuf>,
    pub defer_load_hint: bool,
    pub load_gen: u64,
    pub high_quality: bool,
    pub has_painted: bool,
    pub anim_frames: Vec<AnimFrame>,
    pub stream: Option<lumaview_image::loader::AnimationSource>,
    stream_rx: Option<std::sync::mpsc::Receiver<(usize, AnimFrame)>>,
    pub file_version: Option<lumaview_image::loader::FileVersion>,
    pub icc: bool,
    pub pasted: Option<std::sync::Arc<lumaview_image::DecodedImage>>,
    pub minimal: bool,
    pub paired: Option<isize>,
    pub anim_index: usize,
    pub anim_playing: bool,
    pub thumb_bmps: HashMap<String, (ID2D1Bitmap1, (u32, u32))>,
    /// On-demand edit session: `None` in viewer mode (0 bytes overhead!).
    pub editor: Option<Studio>,
}

impl ViewerWindow {
    pub fn new(
        gpu: &SharedGpu,
        hwnd: HWND,
        width: u32,
        height: u32,
        dpi_scale: f32,
    ) -> Result<Self> {
        let surface = WindowSurface::new(gpu, hwnd, width, height, dpi_scale)?;
        Ok(Self {
            hwnd,
            surface,
            nav: FolderNav::default(),
            meta: None,
            failed_path: None,
            error_msg: None,
            zoom: 1.0,
            wheel_pages: WheelPages::default(),
            wheel_zoom: None,
            fit_mode: true,
            pan_x: 0.0,
            pan_y: 0.0,
            rotation_deg: 0,
            flip_h: false,
            flip_v: false,
            pinned: false,
            fullscreen: false,
            saved_pre_fs_rect: None,
            saved_pre_fs_maximized: false,
            show_chrome: true,
            filmstrip_visible: false,
            rail_width: 0.,
            rail_drag: None,
            filmstrip_offset: 0.0,
            filmstrip_scroll_drag: None,
            sort_menu: false,
            sorting: false,
            objects_docked: false,
            hovered: UiAction::None,
            buttons: Vec::new(),
            sliders: Vec::new(),
            hud_rects: Vec::new(),
            dragging_pan: false,
            right_down_pos: None,
            right_dragged: false,
            dragging_slider: None,
            jobs: Default::default(),
            last_mouse: (0, 0),
            toast: None,
            pending_surrogate: None,

            settings_tab: None,
            dialog: None,
            settings_scroll_y: 0.0,
            settings_focus: UiAction::None,
            context_menu: None,
            pixel_probe: None,
            loading_path: None,
            defer_load_hint: false,
            load_gen: 0,
            high_quality: true,
            has_painted: false,
            anim_frames: Vec::new(),
            stream: None,
            stream_rx: None,
            file_version: None,
            icc: true,
            pasted: None,
            minimal: false,
            paired: None,
            anim_index: 0,
            anim_playing: false,
            thumb_bmps: HashMap::new(),
            editor: None,
        })
    }

    pub fn stop_animation(&mut self) {
        self.anim_playing = false;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_ANIM_FRAME);
        }
    }

    pub fn animated(&self) -> bool {
        self.stream.is_some() || self.anim_frames.len() > 1
    }
    pub fn clear_animation(&mut self) {
        self.stop_animation();
        self.anim_frames.clear();
        self.stream = None;
        self.stream_rx = None;
    }
    pub fn schedule_next_anim_frame(&mut self) {
        if !self.anim_playing || !self.animated() || self.editor.is_some() {
            return;
        }
        if self.stream_rx.is_none()
            && let Some(src) = &self.stream
        {
            self.stream_rx = Some(src.play());
        }
        let delay = self
            .anim_frames
            .get(if self.stream.is_some() {
                0
            } else {
                self.anim_index
            })
            .map(|f| f.delay_ms.max(16))
            .unwrap_or(100);
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_ANIM_FRAME, delay, None);
        }
    }

    pub fn advance_anim_frame(&mut self) {
        if !self.animated() || !self.anim_playing {
            return;
        }
        if let Some(rx) = &self.stream_rx {
            match rx.try_recv() {
                Ok((index, f)) => {
                    if index == 0
                        && let Some(m) = &mut self.meta
                    {
                        m.frame_count = self.anim_index + 1;
                    }
                    self.anim_index = index;
                    self.anim_frames[0] = f;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    unsafe {
                        SetTimer(Some(self.hwnd), TIMER_ANIM_FRAME, 10, None);
                    }
                    return;
                }
                Err(_) => {
                    self.stop_animation();
                    self.show_toast("动图解码中断");
                    return;
                }
            }
        } else {
            self.anim_index = (self.anim_index + 1) % self.anim_frames.len();
        }
        if let (Some(meta), Some(frame)) = (
            &self.meta,
            self.anim_frames.get(if self.stream.is_some() {
                0
            } else {
                self.anim_index
            }),
        ) {
            if let Some(bmp) = &self.surface.image_bmp
                && self.surface.image_bmp_size == (meta.width, meta.height)
            {
                let res = unsafe {
                    bmp.CopyFromMemory(
                        None,
                        frame.bgra_premul.as_ptr() as *const std::ffi::c_void,
                        meta.width * 4,
                    )
                };
                if res.is_err() {
                    let _ = self
                        .surface
                        .upload_image(meta.width, meta.height, &frame.bgra_premul);
                }
            } else {
                let _ = self
                    .surface
                    .upload_image(meta.width, meta.height, &frame.bgra_premul);
            }
        }
        self.schedule_next_anim_frame();
    }

    pub fn begin_load(&mut self, path: &Path) {
        // Keep the last presented frame for brief cache hits without exposing
        // its path or pixels to commands targeting the new selection.
        self.defer_load_hint = self.meta.is_some() || self.defer_load_hint;
        if self.defer_load_hint {
            unsafe {
                self.defer_load_hint = SetTimer(Some(self.hwnd), TIMER_LOAD_HINT, 150, None) != 0;
            }
        }
        self.cancel_wheel_zoom();
        self.loading_path = Some(path.to_owned());
        self.meta = None;
        self.failed_path = None;
        self.file_version = None;
        self.surface.clear_image();
    }

    pub fn apply_preview(&mut self, ev: &crate::decode_pool::PreviewEvent) -> bool {
        if self.loading_path.is_none() || ev.generation != self.load_gen {
            return false;
        }
        let img = &ev.image;
        if self
            .surface
            .upload_image(img.width, img.height, &img.pixels)
            .is_err()
        {
            return false;
        }
        self.defer_load_hint = false;
        true
    }

    pub fn apply_decoded(&mut self, decoded: &DecodedImage, config: &AppConfig) {
        self.clear_animation();
        self.file_version = decoded.version;
        self.icc = decoded.icc;
        self.loading_path = None;
        self.defer_load_hint = false;
        self.error_msg = None;
        self.context_menu = None;
        self.pixel_probe = None;
        self.rotation_deg = 0;
        self.flip_h = false;
        self.flip_v = false;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.fit_mode = true;
        self.high_quality = true;

        if self
            .surface
            .upload_image(decoded.meta.width, decoded.meta.height, decoded.pixels())
            .is_err()
        {
            self.surface.clear_image();
            self.meta = None;
            self.failed_path = Some(decoded.meta.path.clone());
            self.anim_frames.clear();
            self.error_msg = Some("无法显示这张照片".to_string());
        } else {
            let title = format!("{} - LumaView", decoded.meta.file_name);
            unsafe {
                let _ = SetWindowTextW(self.hwnd, &HSTRING::from(title));
            }
            self.meta = Some(decoded.meta.clone());
            self.failed_path = None;
            self.anim_frames = decoded.frames.clone();
            self.stream = decoded.stream.clone();
            self.anim_index = 0;
            self.anim_playing = config.play_animations && self.animated();
            self.compute_fit_zoom(config.fit_small_images);
            if self.anim_playing {
                self.schedule_next_anim_frame();
            }
        }
    }

    pub fn apply_load_error(&mut self, path: &Path, err: &str) {
        self.clear_animation();
        self.loading_path = None;
        self.defer_load_hint = false;
        self.surface.clear_image();
        self.meta = None;
        self.failed_path = Some(path.to_path_buf());
        self.pixel_probe = None;
        self.error_msg = Some(err.to_string());
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("LumaView");
        let title = format!("{fname} (无法打开) - LumaView");
        unsafe {
            let _ = SetWindowTextW(self.hwnd, &HSTRING::from(title));
        }
    }

    pub fn schedule_hq_refine(&mut self) {
        self.high_quality = false;
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_HQ_SETTLE, 110, None);
        }
    }

    pub fn effective_image_size(&self) -> Option<(f32, f32)> {
        if let Some(ed) = &self.editor {
            return Some((ed.width as f32, ed.height as f32));
        }
        let meta = self.meta.as_ref()?;
        let swap = (self.rotation_deg.rem_euclid(180)) == 90;
        if swap {
            Some((meta.height as f32, meta.width as f32))
        } else {
            Some((meta.width as f32, meta.height as f32))
        }
    }

    pub fn screen_to_image(&self, mx: f32, my: f32) -> Option<(f32, f32)> {
        let (iw, ih) = self.effective_image_size()?;
        let (left, top, right, bottom) = self.image_viewport();
        let cx = (left + right) * 0.5 + self.pan_x;
        let cy = (top + bottom) * 0.5 + self.pan_y;
        let ix = (mx - cx) / self.zoom + iw * 0.5;
        let iy = (my - cy) / self.zoom + ih * 0.5;
        Some((ix, iy))
    }

    /// Image drawing and pointer transforms share this viewport so navigation chrome never
    /// changes the image's apparent zoom center.
    pub fn image_viewport(&self) -> (f32, f32, f32, f32) {
        let inset = if self.objects_docked {
            crate::layout::LIST_INSET * self.surface.dpi_scale
        } else {
            0.
        };
        crate::layout::image_viewport(
            self.surface.width as f32 - inset,
            self.surface.height as f32,
            self.surface.dpi_scale,
            self.editor.is_some(),
            self.rail_width,
        )
    }

    pub fn sync_layout(&mut self, config: &AppConfig) {
        let visible =
            !self.minimal && config.show_filmstrip && self.editor.is_none() && self.nav.len() > 1;
        let docked = if let Some(ed) = self
            .editor
            .as_mut()
            .filter(|ed| ed.panel == Some(crate::studio::Panel::Objects))
        {
            let list = crate::layout::ObjectList::layout(
                self.surface.width as f32 / self.surface.dpi_scale,
                self.surface.height as f32 / self.surface.dpi_scale,
                ed.annotations.len(),
            );
            ed.layout_objects(list.rows);
            list.docked
        } else {
            false
        };
        if !visible
            || self.settings_tab.is_some()
            || self.dialog.is_some()
            || self.context_menu.is_some()
        {
            self.sort_menu = false;
        }
        let width = if visible {
            crate::layout::filmstrip_width(
                self.surface.width as f32,
                self.surface.dpi_scale,
                self.rail_drag.map_or(config.filmstrip_width, |(_, w)| w),
            )
        } else {
            0.
        };
        let was_visible = self.filmstrip_visible;
        if self.rail_width != width || self.objects_docked != docked {
            self.rail_width = width;
            self.filmstrip_visible = visible;
            self.objects_docked = docked;
            if self.fit_mode {
                self.compute_fit_zoom(config.fit_small_images);
            }
        }
        if !was_visible && self.filmstrip_visible {
            self.center_current_in_filmstrip();
        } else {
            self.clamp_filmstrip_offset();
        }
    }

    pub fn exit_edit_mode(&mut self, reload_path: Option<PathBuf>) -> Option<PathBuf> {
        self.editor.as_ref()?;
        let target_path = reload_path.or_else(|| self.meta.as_ref().map(|m| m.path.clone()));
        self.editor = None;
        self.jobs = Default::default();
        self.dragging_slider = None;

        self.pending_surrogate = None;
        self.sliders.clear();
        self.reset_chrome_timer();
        self.toast = None;
        if let Some(img) = self.pasted.clone() {
            self.apply_decoded(&img, &AppConfig::default());
            return None;
        }
        target_path
    }

    pub fn hit_test_slider(&self, x: f32, y: f32) -> Option<(SliderKind, f32)> {
        for sl in &self.sliders {
            if x >= sl.track.left - 8.0
                && x <= sl.track.right + 8.0
                && y >= sl.track.top
                && y <= sl.track.bottom
            {
                let frac = ((x - sl.track.left) / (sl.track.right - sl.track.left)).clamp(0.0, 1.0);
                return Some((sl.kind, frac * 2.0 - 1.0));
            }
        }
        None
    }

    /// Color sliders update `ColorAdjust` and lets GPU `CLSID_D2D1ColorMatrix` render!
    pub fn apply_slider_drag(&mut self, kind: SliderKind, mx: f32) -> bool {
        let Some(sl) = self.sliders.iter().find(|s| s.kind == kind) else {
            return false;
        };
        let frac = ((mx - sl.track.left) / (sl.track.right - sl.track.left)).clamp(0.0, 1.0);
        if let Some(ed) = self.editor.as_mut() {
            let (lo, hi) = ed.range(kind);
            ed.update(kind, lo + frac * (hi - lo));
            return true;
        }
        false
    }

    pub fn compute_fit_zoom(&mut self, fit_small: bool) {
        self.cancel_wheel_zoom();
        let Some((iw, ih)) = self.effective_image_size() else {
            self.zoom = 1.0;
            return;
        };
        (self.zoom, self.pan_y) = crate::layout::fit_image(
            self.image_viewport(),
            (iw, ih),
            self.surface.dpi_scale,
            fit_small,
        );
        self.pan_x = 0.;
        self.fit_mode = true;
    }

    pub fn cancel_wheel_zoom(&mut self) {
        self.wheel_zoom = None;
    }

    pub fn wheel_at(&mut self, delta: f32, anchor: (f32, f32)) {
        let base = self.wheel_zoom.as_ref().map_or(self.zoom, |z| z.target);
        let target = (base * 1.18f32.powf(delta)).clamp(0.005_f32.min(base), 32.);
        self.wheel_pages = Default::default();
        self.pixel_probe = None;
        // Precision trackpads already deliver sub-notch steps. Drawing tools
        // also need an immediate, stationary canvas for the next stroke.
        if delta.abs() < 1. || self.editor.is_some() || target == self.zoom {
            self.cancel_wheel_zoom();
            self.set_zoom_at(target, anchor.0, anchor.1);
            self.schedule_hq_refine();
            return;
        }
        let now = std::time::Instant::now();
        self.wheel_zoom = Some(WheelZoom {
            start: now,
            from: self.zoom,
            target,
            anchor,
        });
        self.advance_wheel(now);
    }

    pub fn advance_wheel(&mut self, now: std::time::Instant) -> bool {
        let Some(motion) = self.wheel_zoom.take() else {
            return false;
        };
        if self.dragging_pan
            || self.dialog.is_some()
            || self.settings_tab.is_some()
            || self.context_menu.is_some()
            || self.editor.is_some()
        {
            return false;
        }
        let mut next = motion.sample(now);
        let (x, y) = motion.anchor;
        if next != motion.target {
            if unsafe { SetTimer(Some(self.hwnd), TIMER_WHEEL, 15, None) } != 0 {
                self.wheel_zoom = Some(motion);
            } else {
                next = motion.target;
            }
        }
        self.set_zoom_at(next, x, y);
        self.schedule_hq_refine();
        true
    }

    pub fn zoom_at(&mut self, factor: f32, cursor_x: f32, cursor_y: f32) {
        self.cancel_wheel_zoom();
        self.set_zoom_at(
            (self.zoom * factor).clamp(0.005_f32.min(self.zoom), 32.),
            cursor_x,
            cursor_y,
        );
    }

    fn set_zoom_at(&mut self, new_zoom: f32, cursor_x: f32, cursor_y: f32) {
        let old_zoom = self.zoom;
        if old_zoom == new_zoom {
            return;
        }
        let (left, top, right, bottom) = self.image_viewport();
        let cx = (left + right) * 0.5;
        let cy = (top + bottom) * 0.5;
        let dx = cursor_x - cx - self.pan_x;
        let dy = cursor_y - cy - self.pan_y;
        let ratio = new_zoom / old_zoom;
        self.pan_x = cursor_x - cx - dx * ratio;
        self.pan_y = cursor_y - cy - dy * ratio;
        self.zoom = new_zoom;
        self.fit_mode = false;
    }

    pub fn toggle_fit_or_actual(&mut self, fit_small: bool) {
        self.cancel_wheel_zoom();
        if self.fit_mode || (self.zoom - 1.0).abs() > 0.03 {
            if (self.zoom - 1.0).abs() <= 0.03 {
                self.compute_fit_zoom(fit_small);
                self.show_toast("适配窗口");
            } else {
                self.zoom = 1.0;
                self.pan_x = 0.0;
                self.pan_y = 0.0;
                self.fit_mode = false;
                self.show_toast("1:1 原始像素");
            }
        } else {
            self.compute_fit_zoom(fit_small);
            self.show_toast("适配窗口");
        }
    }

    pub fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some(msg.into());
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_HIDE_TOAST, 1500, None);
        }
    }

    pub fn reset_chrome_timer(&mut self) {
        self.show_chrome = true;
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_HIDE_CHROME, 2200, None);
        }
    }

    pub fn sync_caret_blink(&mut self) {
        if let Some(ed) = self.editor.as_mut()
            && ed.typing.is_some()
        {
            ed.caret_visible = true;
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_CARET_BLINK, 530, None);
            }
        } else {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_CARET_BLINK);
            }
        }
    }

    pub fn resolve_cursor(
        &self,
        mx: f32,
        my: f32,
        alt_held: bool,
        space_held: bool,
    ) -> crate::studio::CursorKind {
        use crate::studio::CursorKind;
        let hit_btn = self.hit_test_button(mx, my);
        if matches!(
            hit_btn,
            UiAction::DialogInput
                | UiAction::EditFieldInput
                | UiAction::Export(crate::export::Action::Value)
        ) {
            return CursorKind::IBeam;
        }
        if self.rail_drag.is_some()
            || hit_btn == UiAction::ResizeFilmstrip
            || self.dragging_slider.is_some()
        {
            return CursorKind::SizeWE;
        }
        if self.hit_test_slider(mx, my).is_some() {
            return CursorKind::Hand;
        }
        if self.dragging_pan {
            return CursorKind::Move;
        }
        let hover_action = hit_btn != UiAction::None
            && !matches!(
                hit_btn,
                UiAction::SettingsNoop
                    | UiAction::CloseSettings
                    | UiAction::CloseContextMenu
                    | UiAction::CloseSort
            );
        if hover_action {
            return CursorKind::Hand;
        }
        if self.settings_tab.is_none()
            && self.dialog.is_none()
            && self.context_menu.is_none()
            && !self.is_over_hud(mx, my)
            && let Some(ed) = self.editor.as_ref()
        {
            let tol = 5. * self.surface.dpi_scale / self.zoom.max(0.01);
            let img_pt = self.screen_to_image(mx, my);
            let panning = space_held && ed.can_pan_canvas();
            return ed.canvas_cursor(img_pt, tol, alt_held, panning);
        }
        CursorKind::Arrow
    }

    pub fn hit_test_button(&self, x: f32, y: f32) -> UiAction {
        for b in self.buttons.iter().rev() {
            if x >= b.rect.left && x <= b.rect.right && y >= b.rect.top && y <= b.rect.bottom {
                return b.action;
            }
        }
        UiAction::None
    }

    pub fn is_over_hud(&self, x: f32, y: f32) -> bool {
        self.hud_rects
            .iter()
            .any(|r| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom)
    }

    pub fn rail_layout(&self) -> crate::layout::FilmstripLayout {
        crate::layout::FilmstripLayout::new(
            self.rail_width,
            self.surface.height as f32,
            self.surface.dpi_scale,
        )
    }

    pub fn max_filmstrip_offset(&self) -> f32 {
        let cap = self.rail_layout().capacity.max(1);
        self.nav.len().saturating_sub(cap) as f32
    }

    pub fn clamp_filmstrip_offset(&mut self) {
        self.filmstrip_offset = self
            .filmstrip_offset
            .clamp(0.0, self.max_filmstrip_offset());
    }

    pub fn center_current_in_filmstrip(&mut self) {
        let total = self.nav.len();
        let cap = self.rail_layout().capacity.max(1);
        let range = crate::layout::filmstrip_range(total, self.nav.index(), cap);
        self.filmstrip_offset = range.start as f32;
    }

    /// Reveals the current photo only when it has moved outside the visible strip.
    pub fn ensure_current_in_filmstrip(&mut self) {
        let total = self.nav.len();
        if total == 0 {
            self.filmstrip_offset = 0.0;
            return;
        }
        let cap = self.rail_layout().capacity.max(1);
        let cur = self.nav.index().min(total - 1);
        let max_off = total.saturating_sub(cap) as f32;
        self.filmstrip_offset = self.filmstrip_offset.clamp(0.0, max_off);
        let start = self.filmstrip_offset.round() as usize;
        if cur < start {
            self.filmstrip_offset = cur as f32;
        } else if cur >= start + cap {
            self.filmstrip_offset = (cur + 1 - cap) as f32;
        }
        self.filmstrip_offset = self.filmstrip_offset.clamp(0.0, max_off);
    }

    pub fn scroll_filmstrip_by(&mut self, delta_slots: f32) -> bool {
        let prev_start = self.filmstrip_offset.round() as usize;
        let next = (self.filmstrip_offset + delta_slots).clamp(0.0, self.max_filmstrip_offset());
        let changed = (next - self.filmstrip_offset).abs() > 1e-4;
        self.filmstrip_offset = next;
        changed || self.filmstrip_offset.round() as usize != prev_start
    }

    pub fn set_filmstrip_scroll_from_y(&mut self, y: f32, grab_offset: f32) -> bool {
        let cap = self.rail_layout().capacity.max(1);
        let Some((track_t, track_b, _, thumb_h)) = crate::layout::filmstrip_scrollbar(
            self.surface.height as f32,
            self.surface.dpi_scale,
            self.nav.len(),
            self.filmstrip_offset,
            cap,
        ) else {
            return false;
        };
        let travel = (track_b - track_t - thumb_h).max(1.0);
        let ratio = ((y - grab_offset - track_t) / travel).clamp(0.0, 1.0);
        let next = ratio * self.max_filmstrip_offset();
        let changed = (next - self.filmstrip_offset).abs() > 1e-4;
        self.filmstrip_offset = next;
        changed
    }

    pub fn visible_filmstrip_range(&self) -> Vec<(usize, PathBuf)> {
        let total = self.nav.len();
        if total <= 1 || !self.filmstrip_visible {
            return Vec::new();
        }
        let max_slots = self.rail_layout().capacity;
        let files = self.nav.files();
        crate::layout::filmstrip_window(total, self.filmstrip_offset, max_slots)
            .map(|i| (i, files[i].clone()))
            .collect()
    }

    pub fn render(
        &mut self,
        gpu: &SharedGpu,
        config: &AppConfig,
        update_notice: Option<&str>,
        about_status: &AboutUpdateStatus,
    ) -> bool {
        if self.defer_load_hint && self.dialog.is_none() && self.settings_tab.is_none() {
            return true;
        }
        self.has_painted = true;
        if let Some(ed) = self.editor.as_mut() {
            ed.cache.get_mut().prepare(&mut ed.session, &gpu.dwrite);
        }
        self.update_preview();
        self.sync_layout(config);
        if let Some(tab) = self.settings_tab {
            self.settings_scroll_y = self.settings_scroll_y.clamp(
                0.0,
                crate::settings_ui::settings_max_scroll(
                    self.surface.width as f32,
                    self.surface.height as f32,
                    self.surface.dpi_scale,
                    tab,
                ),
            );
        }
        if let Some(ed) = &mut self.editor {
            ed.active_slider = self.dragging_slider;
        }
        let maximized = unsafe { IsZoomed(self.hwnd).as_bool() };
        let loading_owned = self
            .loading_path
            .as_deref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(str::to_owned);
        let settings = self.settings_tab.map(|tab| SettingsViewParams {
            tab,
            config,
            update_status: about_status,
            hovered: self.hovered,
            scroll_y: self.settings_scroll_y,
            focus: self.settings_focus,
        });

        let visible_range =
            if self.filmstrip_visible && (self.meta.is_some() || self.loading_path.is_some()) {
                self.visible_filmstrip_range()
            } else {
                Vec::new()
            };
        let filmstrip: Vec<FilmstripItem<'_>> = visible_range
            .iter()
            .map(|(idx, p)| {
                let k = path_cache_key(p);
                let hit = self.thumb_bmps.get(&k);
                FilmstripItem {
                    index: *idx,
                    name: p.file_name().and_then(|v| v.to_str()).unwrap_or(""),
                    bmp: hit.map(|(b, _)| b),
                    bmp_size: hit.map(|(_, s)| *s).unwrap_or((0, 0)),
                    active: *idx == self.nav.index(),
                }
            })
            .collect();

        let params = RenderParams {
            dark_mode: config.dark_mode,
            show_checkerboard: config.show_checkerboard_for_alpha,
            high_quality: self.high_quality && self.rail_drag.is_none(),
            loading_name: loading_owned.as_deref(),
            meta: self.meta.as_ref(),
            nav_index: self.nav.index(),
            nav_total: self.nav.len(),
            zoom: self.zoom,
            pan_x: self.pan_x,
            pan_y: self.pan_y,
            image_viewport: self.image_viewport(),
            rotation_deg: self.rotation_deg,
            flip_h: self.flip_h,
            flip_v: self.flip_v,
            pinned: self.pinned,
            maximized,
            show_chrome: !self.minimal && self.show_chrome,
            show_title: !self.minimal,
            hovered: self.hovered,
            toast: self.toast.as_deref(),
            error_msg: self.error_msg.as_deref(),
            update_notice,
            anim_playing: self.anim_playing,
            anim_frame: self.anim_index,
            show_info_panel: !self.minimal && config.show_info_panel,
            show_filmstrip: self.filmstrip_visible,
            filmstrip: &filmstrip,
            filmstrip_offset: self.filmstrip_offset,
            resizing_rail: self.rail_drag.is_some(),
            scrolling_rail: self.filmstrip_scroll_drag.is_some(),
            folder_sort: config.folder_sort,
            sort_menu: self.sort_menu,
            sorting: self.sorting,
            context_menu: self.context_menu,
            pixel_probe: self.pixel_probe,
            settings,
            dialog: self.dialog.as_ref(),
            editor: self.editor.as_ref(),
        };
        let out = render_frame(gpu, &self.surface, &params);
        self.buttons = out.buttons;
        self.sliders = out.sliders;
        self.hud_rects = out.hud_rects;
        out.present_ok
    }

    pub fn toggle_pin_state(&mut self) -> bool {
        self.pinned = !self.pinned;
        self.show_toast(if self.pinned {
            "已置顶窗口"
        } else {
            "已取消置顶"
        });
        self.pinned
    }

    /// Updates fullscreen state and returns the window transition to apply via Win32
    /// *after* releasing any `APP` borrow (since `ShowWindow` / `SetWindowPos` synchronously
    /// dispatch `WM_SIZE`).
    pub fn prepare_fullscreen_toggle(&mut self) -> Option<FullscreenTransition> {
        unsafe {
            if !self.fullscreen {
                let was_maximized = IsZoomed(self.hwnd).as_bool();
                if !was_maximized {
                    let mut rc = RECT::default();
                    if GetWindowRect(self.hwnd, &mut rc).is_ok() {
                        self.saved_pre_fs_rect = Some(rc);
                    }
                }
                let hmon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    self.fullscreen = true;
                    self.saved_pre_fs_maximized = was_maximized;
                    return Some(FullscreenTransition::Enter {
                        rect: mi.rcMonitor,
                        was_maximized,
                    });
                }
                None
            } else {
                self.fullscreen = false;
                let restore_maximized = std::mem::take(&mut self.saved_pre_fs_maximized);
                let rect = self.saved_pre_fs_rect.take();
                Some(FullscreenTransition::Exit {
                    rect,
                    restore_maximized,
                })
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum FullscreenTransition {
    Enter {
        rect: RECT,
        was_maximized: bool,
    },
    Exit {
        rect: Option<RECT>,
        restore_maximized: bool,
    },
}

pub fn apply_pin_state(hwnd: HWND, pinned: bool) {
    unsafe {
        let insert_after = if pinned { HWND_TOPMOST } else { HWND_NOTOPMOST };
        let _ = SetWindowPos(
            hwnd,
            Some(insert_after),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE,
        );
    }
}

pub fn apply_fullscreen_transition(hwnd: HWND, transition: FullscreenTransition) {
    unsafe {
        match transition {
            FullscreenTransition::Enter {
                rect,
                was_maximized,
            } => {
                if was_maximized {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_FRAMECHANGED,
                );
            }
            FullscreenTransition::Exit {
                rect,
                restore_maximized,
            } => {
                if let Some(rc) = rect {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        rc.left,
                        rc.top,
                        rc.right - rc.left,
                        rc.bottom - rc.top,
                        SWP_FRAMECHANGED,
                    );
                }
                if restore_maximized {
                    let _ = ShowWindow(hwnd, SW_MAXIMIZE);
                }
            }
        }
    }
}

#[test]
fn trackpad_page_threshold_resets_on_reversal_and_idle() {
    use std::time::{Duration, Instant};
    let now = Instant::now();
    let mut p = WheelPages::default();
    for _ in 0..3 {
        assert_eq!(p.push(-30, now), 0);
    }
    assert_eq!(p.push(-30, now), 1);
    assert_eq!(p.push(100, now), 0);
    assert_eq!(p.push(-60, now), 0);
    assert_eq!(p.push(-60, now), 1);
    assert_eq!(p.push(90, now), 0);
    assert_eq!(p.push(40, now + Duration::from_secs(1)), 0);
    assert_eq!(p.push(80, now + Duration::from_secs(1)), -1);
}
