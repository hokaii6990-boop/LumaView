//! One in-flight pixel patch per window. New dirty regions accumulate until it returns.
use crate::{app::AppState, studio::Studio, window::ViewerWindow};
use anyhow::Result;
use crossbeam_channel::{Receiver, bounded};
use lumaview_editor::{
    CropRect, Document, EditorSession,
    pipeline::{self, Patch},
};
use lumaview_image::loader::FileVersion;
use std::path::PathBuf;
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    Graphics::Direct2D::Common::D2D_RECT_U,
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};
pub const READY: u32 = WM_APP + 91;
#[derive(Default)]
pub struct Jobs {
    open: Option<Receiver<Result<(EditorSession, Patch)>>>,
    preview: Option<(Option<CropRect>, Receiver<Patch>)>,
    output: Option<Receiver<Result<Output>>>,
}
enum Output {
    Saved(PathBuf, u64, u64, FileVersion),
    Copy(Document, Vec<u8>, Option<u64>),
}

pub enum OutputTarget {
    Clipboard,
    CopyAndReturn,
    File {
        path: PathBuf,
        expected: Option<FileVersion>,
    },
}
fn task<T: Send + 'static>(hwnd: HWND, f: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let raw = hwnd.0 as isize;
    let (tx, rx) = bounded(1);
    std::thread::spawn(move || {
        if tx.send(f()).is_ok() {
            unsafe {
                let _ = PostMessageW(Some(HWND(raw as *mut _)), READY, WPARAM(0), LPARAM(0));
            }
        }
    });
    rx
}
impl ViewerWindow {
    pub(crate) fn display_source(
        &self,
    ) -> impl FnOnce() -> Result<EditorSession> + Send + 'static + use<> {
        let (r, h, v, icc, version) = (
            self.rotation_deg,
            self.flip_h,
            self.flip_v,
            self.icc,
            self.file_version,
        );
        let pasted = self.pasted.clone();
        let frame = self
            .anim_frames
            .get(if self.stream.is_some() {
                0
            } else {
                self.anim_index
            })
            .cloned();
        let meta = self.meta.clone();
        move || {
            let m = meta.ok_or_else(|| anyhow::anyhow!("没有图片"))?;
            if let Some(img) = pasted {
                return EditorSession::from_display(m.width, m.height, img.pixels(), r, h, v);
            }
            if let Some(f) = frame {
                let mut ed =
                    EditorSession::from_display(m.width, m.height, &f.bgra_premul, r, h, v)?;
                ed.source_path = m.path;
                return Ok(ed);
            }
            EditorSession::open_with_options(&m.path, r, h, v, icc, version)
        }
    }
    pub fn enter_edit_mode(&mut self) {
        if self.editor.is_some() || self.jobs.open.is_some() || self.loading_path.is_some() {
            return;
        }
        if self.meta.is_none() || self.output_busy() {
            return;
        }
        let source = self.display_source();
        self.context_menu = None;
        self.jobs.open = Some(task(self.hwnd, move || {
            let ed = source()?;
            let patch = pipeline::render_region(&ed.snapshot(), None);
            Ok((ed, patch))
        }));
        self.show_toast("正在准备编辑…");
    }
    pub fn copy_view(&mut self) {
        if self.loading_path.is_some() || self.output_busy() {
            return;
        }
        let source = self.display_source();
        self.jobs.output = Some(task(self.hwnd, move || {
            let ed = source()?;
            let doc = ed.doc;
            Ok(Output::Copy(
                doc,
                std::sync::Arc::unwrap_or_clone(ed.base_rgba),
                None,
            ))
        }));
        self.show_toast("正在复制图片…");
    }
    pub fn output_busy(&self) -> bool {
        self.jobs.output.is_some()
    }
    pub fn opening_editor(&self) -> bool {
        self.jobs.open.is_some()
    }
    pub fn output(&mut self, target: OutputTarget) {
        if self.output_busy() {
            self.show_toast("正在处理上一次导出");
            return;
        }
        let Some(ed) = self.editor.as_mut() else {
            return;
        };
        if ed.drag.is_some() || ed.dragging.is_some() || ed.crop_draft.is_some() {
            self.show_toast("请先完成标注或裁剪");
            return;
        }
        if !ed.confirm_input() {
            self.show_toast("请检查输入值");
            return;
        }
        ed.commit_typing();
        ed.panel = None;
        let rev = ed.revision;
        let snapshot = ed.snapshot();
        self.jobs.output = Some(task(self.hwnd, move || {
            let pixels = crate::edit_render::bake(&snapshot)?;
            match target {
                OutputTarget::File { path, expected } => {
                    let (bytes, version) =
                        pipeline::export_checked(&snapshot, pixels, &path, expected)?;
                    Ok(Output::Saved(path, rev, bytes, version))
                }
                OutputTarget::Clipboard => Ok(Output::Copy(snapshot.doc, pixels, None)),
                OutputTarget::CopyAndReturn => Ok(Output::Copy(snapshot.doc, pixels, Some(rev))),
            }
        }));
        self.show_toast("正在生成图片…");
    }
    pub fn update_preview(&mut self) {
        if self.jobs.preview.is_some() {
            return;
        }
        let Some(ed) = self.editor.as_mut() else {
            return;
        };
        if !ed.frame_dirty && ed.dirty.is_none() {
            return;
        }
        let area = ed
            .dirty
            .take()
            .filter(|_| !ed.frame_dirty && self.surface.image_bmp_size == (ed.width, ed.height));
        ed.frame_dirty = false;
        let mut snap = ed.snapshot();
        snap.doc.annotations.retain(|a| a.tool.pixels());
        self.jobs.preview = Some((
            area,
            task(self.hwnd, move || pipeline::render_region(&snap, area)),
        ));
    }
    fn upload_patch(&mut self, p: Patch, full: bool) -> Result<()> {
        if p.width == 0 || p.height == 0 {
            return Ok(());
        }
        if !full && let Some(b) = &self.surface.image_bmp {
            let rect = D2D_RECT_U {
                left: p.x,
                top: p.y,
                right: p.x + p.width,
                bottom: p.y + p.height,
            };
            unsafe { b.CopyFromMemory(Some(&rect), p.bgra.as_ptr().cast(), p.width * 4)? }
            return Ok(());
        }
        self.surface.upload_image(p.width, p.height, &p.bgra)
    }
}
fn preview_ready(win: &mut ViewerWindow, config: &lumaview_core::AppConfig) {
    if let Some(rx) = &win.jobs.open
        && let Ok(result) = rx.try_recv()
    {
        win.jobs.open = None;
        match result.and_then(|(ed, p)| {
            win.upload_patch(p, true)?;
            Ok(ed)
        }) {
            Ok(mut ed) => {
                win.stop_animation();
                win.toast = None;
                if win.animated() {
                    win.show_toast("仅编辑当前帧，请另存为静态图");
                }
                win.pixel_probe = None;
                win.rotation_deg = 0;
                win.flip_h = false;
                win.flip_v = false;
                win.pending_surrogate = None;
                win.hovered = crate::ui::UiAction::None;
                ed.prefs = config.editor.clone();
                win.editor = Some(Studio::new(ed));
                win.compute_fit_zoom(config.fit_small_images);
            }
            Err(e) => win.show_toast(format!("进入编辑失败 {e}")),
        }
    }
    if let Some((area, rx)) = &win.jobs.preview
        && let Ok(p) = rx.try_recv()
    {
        let area = *area;
        win.jobs.preview = None;
        if let Some(ed) = win.editor.as_mut() {
            if ed.frame_dirty || ed.dirty.is_some() {
                if let Some(r) = area {
                    ed.dirty = Some(ed.dirty.map_or(r, |d| d.union(r)))
                } else {
                    ed.frame_dirty = true
                }
            } else if let Err(e) = win.upload_patch(p, area.is_none()) {
                if area.is_some()
                    && let Some(ed) = win.editor.as_mut()
                {
                    ed.frame_dirty = true
                }
                win.show_toast(format!("更新预览失败 {e}"));
            }
        }
    }
}
pub fn ready(state: &mut AppState, key: isize) {
    let Some(win) = state.windows.get_mut(&key) else {
        return;
    };
    preview_ready(win, &state.config);
    if let Some(rx) = &win.jobs.output
        && let Ok(result) = rx.try_recv()
    {
        win.jobs.output = None;
        match result {
            Ok(Output::Saved(dest, rev, bytes, version)) => {
                if let Some(ed) = win.editor.as_mut() {
                    if crate::decode_pool::path_cache_key(&ed.source_path)
                        == crate::decode_pool::path_cache_key(&dest)
                    {
                        ed.source_version = Some(version);
                    }
                    ed.mark_saved(rev)
                }
                win.show_toast(format!(
                    "已保存 {} ({})",
                    dest.file_name().unwrap_or_default().to_string_lossy(),
                    lumaview_image::loader::format_file_size(bytes)
                ));
                crate::app::saved_file(state, key, &dest);
            }
            Ok(Output::Copy(doc, pixels, return_rev)) => {
                if pipeline::copy_rgba_to_clipboard(win.hwnd, &doc, &pixels).is_ok() {
                    if let Some(rev) = return_rev
                        && win.editor.as_ref().is_some_and(|e| {
                            e.revision == rev
                                && e.typing.is_none()
                                && e.drag.is_none()
                                && e.dragging.is_none()
                                && e.crop_draft.is_none()
                        })
                        && win.dialog.is_none()
                    {
                        let hwnd = win.hwnd;
                        if let Some(p) = win.exit_edit_mode(None) {
                            crate::app::start_load_in_state(state, hwnd, &p, true);
                        }
                        if let Some(w) = state.windows.get_mut(&key) {
                            w.show_toast("已复制并返回，原图未改动");
                        }
                    } else {
                        win.show_toast("已复制图片")
                    }
                } else {
                    win.show_toast("复制失败")
                }
            }
            Err(e) => win.show_toast(format!("导出失败 {e}")),
        }
    }
    crate::app::render_window(state, key)
}

/// Test all worker paths without writing to the system clipboard or the user's preferences.
#[cfg(test)]
pub fn exercise_background_jobs(win: &mut ViewerWindow) {
    let config = lumaview_core::AppConfig::default();
    let poll = |w: &mut ViewerWindow| {
        let timeout = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while w.jobs.open.is_some() || w.jobs.preview.is_some() {
            assert!(std::time::Instant::now() < timeout);
            preview_ready(w, &config);
            w.update_preview();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    };
    win.editor = None;
    win.meta.as_mut().unwrap().path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/logo-128.png");
    win.file_version = None;
    win.enter_edit_mode();
    poll(win);
    let ed = win.editor.as_mut().unwrap();
    ed.set_tool(lumaview_editor::EditTool::Mosaic);
    ed.pointer_down((12., 18.), 1., false);
    ed.pointer_move((58., 70.), false);
    ed.pointer_up();
    win.update_preview();
    win.editor.as_mut().unwrap().nudge(8., 8.);
    poll(win);
    let current = win.editor.as_ref().unwrap().snapshot();
    let baked = crate::edit_render::bake(&current).unwrap();
    win.output(OutputTarget::Clipboard);
    let output = win.jobs.output.take().unwrap().recv().unwrap().unwrap();
    let Output::Copy(_, bytes, _) = output else {
        panic!("expected clipboard pixels")
    };
    assert_eq!(bytes, baked);
    let file =
        std::env::temp_dir().join(format!("lumaview-worker-test-{}.png", std::process::id()));
    win.output(OutputTarget::File {
        path: file.clone(),
        expected: None,
    });
    win.editor.as_mut().unwrap().undo();
    let output = win.jobs.output.take().unwrap().recv().unwrap().unwrap();
    let Output::Saved(_, rev, _, _) = output else {
        panic!("expected saved result")
    };
    let actual = lumaview_image::decode_dynamic_image(&file)
        .unwrap()
        .0
        .into_rgba8();
    std::fs::remove_file(file).unwrap();
    assert_eq!(baked, actual.into_raw());
    let ed = win.editor.as_mut().unwrap();
    ed.mark_saved(rev);
    assert!(ed.modified());
    ed.redo();
    assert!(!ed.modified());
}
