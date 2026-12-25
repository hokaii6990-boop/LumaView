//! Viewer-only actions. Never hold the APP borrow across modal Win32 calls.
use crate::app::{APP, AppState, render_window, spawn_viewer_window};
use std::sync::Arc;
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        },
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

pub fn shortcuts(hwnd: HWND) {
    unsafe {
        let _ = MessageBoxW(
            Some(hwnd),
            w!(
                "看图\nCtrl+O  打开文件　 Ctrl+V  粘贴位图　 Ctrl+N  新窗口\n← / →  切图　 G  胶片栏　 I  照片信息　 K  播放 / 暂停\nR / L  旋转　 H  水平翻转　 Alt + 移动鼠标  取色\n0  适配　 1  原始尺寸　 F5  刷新　 F2  重命名\nTab  极简模式　 F11  全屏　 T  置顶　 D  主题　 ,  设置\nCtrl+B  选择另一张图片并排对比，再按一次解除同步\n\n标注\nE  进入编辑　 V  选择　 A  箭头　 R  矩形　 T  文字\nP  画笔　 M  马赛克　 B  模糊　 C  裁剪　 J  调色\n空格 + 拖动  临时平移画布\nCtrl+L  标注列表　 Tab / Shift+Tab  切换标注\nCtrl+D  创建副本　 Ctrl+] / Ctrl+[  上移 / 下移一层\nEnter  编辑选中的文字　 Delete  删除所选标注\nCtrl+Z / Ctrl+Y  撤销 / 重做　 Ctrl+C  复制\nCtrl+E  调整尺寸与批量导出\nCtrl+S  覆盖原图　 Ctrl+Shift+S  另存为\nCtrl+Shift+C  复制并返回（不保存）　 Esc  返回"
            ),
            w!("LumaView 快捷键"),
            MB_OK,
        );
    }
}

fn notify(hwnd: HWND, msg: impl Into<String>) {
    APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let Some(s) = b.as_mut() else { return };
        let k = hwnd.0 as isize;
        if let Some(win) = s.windows.get_mut(&k) {
            win.show_toast(msg);
            render_window(s, k);
        }
    });
}

pub fn paste(hwnd: HWND) {
    let image = match lumaview_image::read_clipboard_image(hwnd) {
        Ok(img) => Arc::new(img),
        Err(e) => return notify(hwnd, e.to_string()),
    };
    let occupied = APP.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|s| s.windows.get(&(hwnd.0 as isize)))
            .is_none_or(|w| w.meta.is_some() || w.loading_path.is_some())
    });
    let dest = if occupied {
        let Ok(h) = spawn_viewer_window(None) else {
            return notify(hwnd, "新建窗口失败");
        };
        h
    } else {
        hwnd
    };
    APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let Some(s) = b.as_mut() else { return };
        let key = dest.0 as isize;
        if let Some(win) = s.windows.get_mut(&key) {
            win.nav = Default::default();
            win.apply_decoded(&image, &s.config);
            win.pasted = Some(image);
            win.show_toast("剪贴板图片 · 按 E 编辑");
            render_window(s, key);
        }
    });
}

pub fn unpair(s: &mut AppState, key: isize) -> bool {
    if let Some(other) = s.windows.get_mut(&key).and_then(|w| w.paired.take()) {
        if let Some(w) = s.windows.get_mut(&other) {
            w.paired = None;
        }
        return true;
    }
    false
}

pub fn compare(hwnd: HWND) {
    let key = hwnd.0 as isize;
    if APP.with(|cell| cell.borrow_mut().as_mut().is_some_and(|s| unpair(s, key))) {
        return notify(hwnd, "已解除同步");
    }
    if !APP.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|s| s.windows.get(&key))
            .is_some_and(|w| w.meta.is_some() && !w.fullscreen)
    }) {
        return notify(hwnd, "请先打开图片并退出全屏");
    }
    let Some(path) = crate::shell_ops::open_file_dialog(hwnd) else {
        return;
    };
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return;
    }
    let Ok(other) = spawn_viewer_window(Some(path)) else {
        return notify(hwnd, "无法打开对比窗口");
    };
    let other_key = other.0 as isize;
    APP.with(|cell| {
        if let Some(s) = cell.borrow_mut().as_mut()
            && s.windows.contains_key(&key)
            && s.windows.contains_key(&other_key)
        {
            if let Some(w) = s.windows.get_mut(&key) {
                w.paired = Some(other_key);
            }
            if let Some(w) = s.windows.get_mut(&other_key) {
                w.paired = Some(key);
            }
        }
    });
    let mut monitor = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mut half =
        ((rect.right - rect.left) / 2).max((360. * crate::app::window_dpi_scale(hwnd)) as i32);
    let mut height = rect.bottom - rect.top;
    if unsafe {
        GetMonitorInfoW(
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        )
    }
    .as_bool()
    {
        let work = monitor.rcWork;
        half = half.min((work.right - work.left) / 2);
        height = height.min(work.bottom - work.top);
        rect.left = rect.left.clamp(work.left, work.right - 2 * half);
        rect.top = rect.top.clamp(work.top, work.bottom - height);
    }
    for (i, h) in [hwnd, other].into_iter().enumerate() {
        unsafe {
            if IsZoomed(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            let _ = SetWindowPos(
                h,
                None,
                rect.left + i as i32 * half,
                rect.top,
                half,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
    notify(other, "双图同步 · Ctrl+B 解除");
}

/// Share magnification and the normalized image point at the viewport center.
pub fn sync(s: &mut AppState, key: isize) {
    let Some(w) = s.windows.get(&key) else { return };
    let Some(peer) = w.paired else { return };
    let Some((width, height)) = w.effective_image_size() else {
        return;
    };
    if w.editor.is_some() || w.loading_path.is_some() {
        return;
    }
    let (fit, zoom, x, y) = (w.fit_mode, w.zoom, w.pan_x / width, w.pan_y / height);
    let Some(p) = s.windows.get_mut(&peer) else {
        return;
    };
    if p.editor.is_some() || p.loading_path.is_some() || p.dialog.is_some() {
        return;
    }
    let Some((pw, ph)) = p.effective_image_size() else {
        return;
    };
    if fit {
        p.compute_fit_zoom(s.config.fit_small_images);
    } else {
        p.cancel_wheel_zoom();
        p.fit_mode = false;
        p.zoom = zoom;
        p.pan_x = x * pw;
        p.pan_y = y * ph;
        p.schedule_hq_refine();
    }
    render_window(s, peer);
}
