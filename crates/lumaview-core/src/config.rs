use crate::paths::config_path;
use serde::{Deserialize, Serialize};
use std::fs;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct WindowBounds {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    #[serde(default)]
    pub maximized: bool,
}

impl Default for WindowBounds {
    fn default() -> Self {
        Self {
            left: 160,
            top: 100,
            width: 1120,
            height: 740,
            maximized: false,
        }
    }
}

impl WindowBounds {
    /// Ensures the remembered position is still reachable on a connected monitor.
    /// If the window intersects any monitor (primary or secondary) with at least 80x80 px,
    /// returns the EXACT remembered position untouched (never forces back to primary monitor).
    pub fn clamp_to_visible_monitor(self) -> Self {
        let width = self.width.clamp(360, 7680);
        let height = self.height.clamp(260, 4320);
        let rect = RECT {
            left: self.left,
            top: self.top,
            right: self.left + width,
            bottom: self.top + height,
        };

        unsafe {
            let hmon = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                let work = mi.rcWork;
                let inter_l = rect.left.max(work.left);
                let inter_t = rect.top.max(work.top);
                let inter_r = rect.right.min(work.right);
                let inter_b = rect.bottom.min(work.bottom);

                // Keep exact remembered coordinates whenever reasonably visible on that monitor.
                if inter_r - inter_l >= 80 && inter_b - inter_t >= 80 {
                    return Self {
                        left: self.left,
                        top: self.top,
                        width,
                        height,
                        maximized: self.maximized,
                    };
                }

                // Monitor was likely disconnected: clamp safely into nearest work area.
                let work_w = (work.right - work.left).max(400);
                let work_h = (work.bottom - work.top).max(300);
                let w = width.min(work_w);
                let h = height.min(work_h);
                let left = self.left.clamp(work.left, work.right - w);
                let top = self.top.clamp(work.top, work.bottom - h);
                return Self {
                    left,
                    top,
                    width: w,
                    height: h,
                    maximized: self.maximized,
                };
            }
        }

        Self {
            width,
            height,
            ..self
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorPreferences {
    pub tools: std::collections::BTreeMap<String, ToolStyle>,
    pub recent: Vec<[u8; 3]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolStyle {
    pub color: [u8; 3],
    pub alpha: u8,
    pub fill: [u8; 3],
    pub fill_alpha: u8,
    pub size: f32,
    pub bold: bool,
    pub align: u8,
    pub start: u32,
}

impl Default for ToolStyle {
    fn default() -> Self {
        Self {
            color: [244, 63, 94],
            alpha: 100,
            fill: [244, 63, 94],
            fill_alpha: 0,
            size: 4.,
            bold: false,
            align: 0,
            start: 1,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortField {
    #[default]
    Name,
    Modified,
    Created,
    Taken,
    Size,
    Extension,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FolderSort {
    pub field: SortField,
    pub descending: bool,
}

pub const DEFAULT_FILMSTRIP_WIDTH: f32 = 108.;
fn default_filmstrip_width() -> f32 {
    DEFAULT_FILMSTRIP_WIDTH
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub editor: EditorPreferences,
    #[serde(default)]
    pub window: WindowBounds,
    #[serde(default = "default_true")]
    pub show_checkerboard_for_alpha: bool,
    #[serde(default = "default_true")]
    pub wheel_zoom: bool,
    /// Defaults to `false` (modern Fluent Light theme).
    #[serde(default)]
    pub dark_mode: bool,
    #[serde(default = "default_true")]
    pub remember_window_bounds: bool,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    /// Scale images smaller than the viewport up to fit the window in Fit mode.
    #[serde(default)]
    pub fit_small_images: bool,
    /// Show the left folder thumbnail rail.
    #[serde(default)]
    pub show_filmstrip: bool,
    #[serde(default = "default_filmstrip_width")]
    pub filmstrip_width: f32,
    #[serde(default)]
    pub folder_sort: FolderSort,
    /// Show the right-side EXIF & metadata inspector drawer.
    #[serde(default)]
    pub show_info_panel: bool,
    /// Apply embedded ICC profiles (Display P3 / Adobe RGB -> sRGB) via moxcms.
    #[serde(default = "default_true")]
    pub enable_icc: bool,
    /// Automatically play animated GIF / WebP / APNG images.
    #[serde(default = "default_true")]
    pub play_animations: bool,
}

fn default_true() -> bool {
    true
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            editor: EditorPreferences::default(),
            window: WindowBounds::default(),
            show_checkerboard_for_alpha: true,
            wheel_zoom: true,
            dark_mode: false,
            remember_window_bounds: true,
            auto_check_updates: true,
            fit_small_images: false,
            show_filmstrip: false,
            filmstrip_width: DEFAULT_FILMSTRIP_WIDTH,
            folder_sort: FolderSort::default(),
            show_info_panel: false,
            enable_icc: true,
            play_animations: true,
        }
    }
}

impl AppConfig {
    pub fn load() -> Self {
        let path = config_path();
        let Ok(text) = fs::read_to_string(&path) else {
            return Self::default();
        };
        toml::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self) {
        let path = config_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(text) = toml::to_string_pretty(self) {
            let tmp = path.with_extension("toml.tmp");
            if fs::write(&tmp, text).is_ok() {
                let _ = fs::rename(&tmp, &path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_uses_light_theme() {
        let cfg = AppConfig::default();
        assert!(!cfg.dark_mode);
        assert!(cfg.show_checkerboard_for_alpha);
        assert!(cfg.wheel_zoom);
        assert!(cfg.remember_window_bounds);
        assert!(cfg.auto_check_updates);
        assert!(!cfg.fit_small_images);
        assert!(!cfg.show_filmstrip);
        assert!(!cfg.show_info_panel);
        assert!(cfg.enable_icc);
        assert!(cfg.play_animations);
        let toml_str = toml::to_string_pretty(&cfg).unwrap();
        let decoded: AppConfig = toml::from_str(&toml_str).unwrap();
        assert_eq!(decoded.dark_mode, cfg.dark_mode);
        assert_eq!(decoded.window, cfg.window);
        assert!(decoded.remember_window_bounds);
        assert!(decoded.auto_check_updates);
        assert!(decoded.enable_icc);
        assert!(decoded.play_animations);
    }

    #[test]
    fn filmstrip_preferences_survive_roundtrip() {
        let cfg = AppConfig {
            filmstrip_width: 201.5,
            folder_sort: FolderSort {
                field: SortField::Taken,
                descending: true,
            },
            ..Default::default()
        };
        let restored: AppConfig = toml::from_str(&toml::to_string_pretty(&cfg).unwrap()).unwrap();
        assert_eq!(restored.filmstrip_width, cfg.filmstrip_width);
        assert_eq!(restored.folder_sort, cfg.folder_sort);
    }

    #[test]
    fn editor_preferences_survive_roundtrip() {
        let mut cfg = AppConfig::default();
        cfg.editor.tools.insert(
            "Text".into(),
            ToolStyle {
                size: 72.,
                color: [108, 58, 255],
                fill_alpha: 35,
                bold: true,
                ..Default::default()
            },
        );
        cfg.editor.recent = vec![[108, 58, 255]];
        let saved = toml::to_string_pretty(&cfg).unwrap();
        let restored: AppConfig = toml::from_str(&saved).unwrap();
        assert_eq!(cfg.editor, restored.editor);
    }

    #[test]
    fn legacy_config_deserializes_with_new_defaults() {
        let legacy = "dark_mode = false\nwheel_zoom = false\n";
        let decoded: AppConfig = toml::from_str(legacy).unwrap();
        assert_eq!(decoded.editor, EditorPreferences::default());
        assert!(!decoded.wheel_zoom);
        assert!(decoded.show_checkerboard_for_alpha);
        assert!(decoded.remember_window_bounds);
        assert!(decoded.auto_check_updates);
        assert!(!decoded.fit_small_images);
        assert!(!decoded.show_filmstrip);
        assert_eq!(decoded.filmstrip_width, 108.);
        assert_eq!(decoded.folder_sort, FolderSort::default());
        assert!(!decoded.show_info_panel);
        assert!(decoded.enable_icc);
        assert!(decoded.play_animations);
    }
}
