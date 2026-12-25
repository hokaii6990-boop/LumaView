use crate::{
    app::{
        APP, AppState, ensure_visible_thumbs, file_recycled, file_renamed, render_window,
        save_window_bounds, spawn_viewer_window, start_load_in_state,
    },
    decode_pool::path_cache_key,
    dialog::{Leave, Prompt},
    edit_jobs::OutputTarget,
    shell_ops::{
        copy_text_to_clipboard, move_to_recycle_bin, read_clipboard_text, save_file_dialog,
    },
    ui::UiAction,
};
use std::path::{Path, PathBuf};
use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::DestroyWindow};

pub fn dialog_open(hwnd: HWND) -> bool {
    APP.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|s| s.windows.get(&(hwnd.0 as isize)))
            .is_some_and(|w| w.dialog.is_some())
    })
}

pub fn dialog_key(hwnd: HWND, vk: u16, ctrl: bool, shift: bool) {
    let key = hwnd.0 as isize;
    if vk == 27 || vk == 13 {
        let confirm = vk == 13
            && APP.with(|cell| {
                cell.borrow()
                    .as_ref()
                    .and_then(|s| s.windows.get(&key)?.dialog.as_ref())
                    .is_some_and(|d| d.focus != UiAction::DialogCancel)
            });
        finish_dialog(hwnd, confirm);
        return;
    }
    let mut copy = None;
    let paste = if ctrl
        && vk == 86
        && APP.with(|cell| {
            cell.borrow()
                .as_ref()
                .and_then(|s| s.windows.get(&key)?.dialog.as_ref())
                .is_some_and(|d| d.focus == UiAction::DialogInput)
        }) {
        read_clipboard_text(hwnd)
    } else {
        None
    };
    APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let Some(state) = b.as_mut() else { return };
        let Some(dialog) = state.windows.get_mut(&key).and_then(|w| w.dialog.as_mut()) else {
            return;
        };
        if vk == 9 {
            dialog.tab(shift);
        } else if let Some(field) = dialog.input() {
            match vk {
                67 | 88 if ctrl && !field.selection.range().is_empty() => {
                    copy = Some(field.text[field.selection.range()].to_owned());
                    if vk == 88 {
                        field.insert("");
                    }
                }
                86 if ctrl => {
                    if let Some(value) = paste {
                        field.insert(&value);
                    }
                }
                _ => field.navigate(vk, shift, ctrl),
            }
        }
        render_window(state, key);
    });
    if let Some(value) = copy {
        let _ = copy_text_to_clipboard(hwnd, &value);
    }
}

pub fn request_leave(hwnd: HWND, leave: Leave) {
    let key = hwnd.0 as isize;
    let pending = APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let state = b.as_mut()?;
        let win = state.windows.get_mut(&key)?;
        if crate::export::cancel_running(win) {
            // The progress dialog stays open until the worker has finished.
        } else if win.dialog.is_some() {
            win.take_dialog();
        } else if win.output_busy() {
            win.show_toast("请等待导出完成");
        } else if win.editor.as_ref().is_some_and(|e| e.modified()) {
            win.show_dialog(Prompt::Discard(leave));
        } else {
            return Some(leave);
        }
        render_window(state, key);
        None
    });
    if let Some(leave) = pending {
        leave_now(hwnd, leave);
    }
}

fn leave_now(hwnd: HWND, leave: Leave) {
    if matches!(leave, Leave::CloseWindow) {
        save_window_bounds(hwnd);
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return;
    }
    let mut paths = match leave {
        Leave::OpenDropped(paths) => paths.into_iter(),
        _ => Vec::new().into_iter(),
    };
    let key = hwnd.0 as isize;
    APP.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut() {
            let path = paths
                .next()
                .or_else(|| state.windows.get_mut(&key)?.exit_edit_mode(None));
            if let Some(path) = path {
                start_load_in_state(state, hwnd, &path, true);
            }
            ensure_visible_thumbs(state, hwnd);
            render_window(state, key);
        }
    });
    for extra in paths {
        let _ = spawn_viewer_window(Some(extra));
    }
}

pub fn request_save(hwnd: HWND, action: UiAction) {
    let key = hwnd.0 as isize;
    let Some(src) = APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let state = b.as_mut()?;
        let win = state.windows.get_mut(&key)?;
        if win.output_busy() {
            win.show_toast("请等待导出完成");
            render_window(state, key);
            return None;
        }
        let ed = win.editor.as_ref()?;
        if ed.drag.is_some() || ed.dragging.is_some() || ed.crop_draft.is_some() {
            win.show_toast("请先完成标注或裁剪");
            render_window(state, key);
            return None;
        }
        Some(ed.source_path.clone())
    }) else {
        return;
    };
    let overwrite = action == UiAction::EditSaveOverwrite && !src.as_os_str().is_empty();
    let dest = if overwrite {
        src.clone()
    } else if let Some(chosen) = save_file_dialog(hwnd, &src) {
        chosen
    } else {
        return;
    };
    save_to(hwnd, &src, dest);
}

pub(crate) fn save_to(hwnd: HWND, src: &Path, dest: PathBuf) {
    let key = hwnd.0 as isize;
    let original = path_cache_key(&dest) == path_cache_key(src);
    APP.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut()
            && let Some(win) = state.windows.get_mut(&key)
        {
            if !win.editor.as_ref().is_some_and(|e| e.source_path == src) {
                return;
            }
            if original || dest.symlink_metadata().is_ok() {
                let version = if original {
                    win.editor.as_ref().and_then(|e| e.source_version)
                } else {
                    lumaview_image::loader::FileVersion::read(&dest).ok()
                };
                if original && win.animated() {
                    win.show_toast("动图仅支持另存为静态图，请选择新文件");
                } else if let Some(expected) = version {
                    win.show_dialog(Prompt::Replace {
                        dest,
                        original,
                        expected,
                    });
                } else {
                    win.show_toast("无法确认文件版本，请另存为新文件");
                }
            } else {
                win.output(OutputTarget::File {
                    path: dest,
                    expected: None,
                });
            }
            render_window(state, key);
        }
    });
}

fn file_busy(state: &AppState, key: isize, source: &Path) -> bool {
    state.windows.iter().any(|(&other, win)| {
        other != key
            && (win
                .loading_path
                .as_deref()
                .is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(source.as_os_str()))
                || (win.editor.is_some() || win.opening_editor() || win.dialog.is_some())
                    && win.meta.as_ref().is_some_and(|m| {
                        m.path.as_os_str().eq_ignore_ascii_case(source.as_os_str())
                    }))
    })
}

pub fn finish_dialog(hwnd: HWND, confirm: bool) {
    let key = hwnd.0 as isize;
    // End the APP borrow before calling Shell or destroying a window. Both can
    // dispatch more messages synchronously.
    let pending = APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let state = b.as_mut()?;
        let win = state.windows.get_mut(&key)?;
        let dialog = win.take_dialog()?;
        if !confirm {
            render_window(state, key);
            return None;
        }
        match dialog.prompt {
            Prompt::Rename(mut field) => {
                let result = if file_busy(state, key, &field.source) {
                    Err("请先完成其他窗口中对这张图片的操作")
                } else {
                    field.rename()
                };
                match result {
                    Ok(dest) if dest != field.source => {
                        state.windows.get_mut(&key)?.show_toast("已重命名");
                        file_renamed(state, &field.source, &dest);
                        return None;
                    }
                    Ok(_) => {}
                    Err(msg) => {
                        field.error = Some(msg);
                        state
                            .windows
                            .get_mut(&key)?
                            .show_dialog(Prompt::Rename(field));
                    }
                }
            }
            Prompt::Replace { dest, expected, .. } => {
                if file_busy(state, key, &dest) {
                    state
                        .windows
                        .get_mut(&key)?
                        .show_toast("其他窗口正在操作这张图片，请另存为新文件");
                } else {
                    state.windows.get_mut(&key)?.output(OutputTarget::File {
                        path: dest,
                        expected: Some(expected),
                    });
                }
            }
            Prompt::Recycle(path) if file_busy(state, key, &path) => {
                state
                    .windows
                    .get_mut(&key)?
                    .show_toast("请先完成其他窗口中对这张图片的操作");
            }
            prompt => return Some(prompt),
        }
        render_window(state, key);
        None
    });
    match pending {
        Some(Prompt::Discard(leave)) => leave_now(hwnd, leave),
        Some(Prompt::Recycle(path)) => recycle(hwnd, path),
        _ => {}
    }
}

fn recycle(hwnd: HWND, path: PathBuf) {
    let result = move_to_recycle_bin(hwnd, &path);
    APP.with(|cell| {
        let key = hwnd.0 as isize;
        let mut b = cell.borrow_mut();
        let Some(state) = b.as_mut() else { return };
        match result {
            Ok(()) => file_recycled(state, &path),
            Err(e) => {
                if let Some(win) = state.windows.get_mut(&key) {
                    win.show_toast(format!("{e}"));
                }
                render_window(state, key);
            }
        }
    });
}
