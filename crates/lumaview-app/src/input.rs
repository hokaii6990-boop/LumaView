use crate::app::{
    APP, UpdateEvent, ensure_visible_thumbs, render_all_windows, render_window, spawn_update_check,
    spawn_viewer_window, start_load_in_state,
};
use crate::decode_pool::path_cache_key;
use crate::dialog::{Dialog, Leave, NameField, Prompt};
use crate::dialog_input::{dialog_key, dialog_open, finish_dialog, request_leave, request_save};
use crate::settings_ui::{AboutUpdateStatus, SettingsTab};
use crate::shell_ops::{
    copy_text_to_clipboard, open_file_dialog, open_shell_target, read_clipboard_text,
    reveal_in_explorer, set_desktop_wallpaper,
};
use crate::studio::{Field, Panel};
use crate::ui::{PixelProbe, UiAction};
use lumaview_core::WindowBounds;
use lumaview_core::paths::app_data_dir;
use lumaview_core::updater::{is_updater_configured, prepare_update};
use lumaview_editor::EditTool;
use lumaview_image::is_supported_image;
use std::path::PathBuf;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{InvalidateRect, ScreenToClient};
use windows::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_CANDIDATEPOS, CFS_POINT, COMPOSITIONFORM, ImmGetContext, ImmReleaseContext,
    ImmSetCandidateWindow, ImmSetCompositionWindow,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VIRTUAL_KEY, VK_ADD, VK_CONTROL, VK_DELETE, VK_ESCAPE, VK_F2, VK_F5, VK_F11, VK_LEFT, VK_MENU,
    VK_OEM_MINUS, VK_OEM_PLUS, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_SUBTRACT,
};
use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    IsZoomed, PostMessageW, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, ShowWindow, WM_CLOSE,
};

pub fn handle_mouse_move(hwnd: HWND, lparam: LPARAM) {
    let mx = (lparam.0 & 0xFFFF) as i16 as i32;
    let my = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;

    unsafe {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        let _ = TrackMouseEvent(&mut tme);
    }

    let alt_held = unsafe { GetKeyState(VK_MENU.0 as i32) < 0 };

    APP.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut() {
            let mut need_render = false;

            if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                let was_hidden = !win.show_chrome;
                win.reset_chrome_timer();

                if let Some(grab) = win.filmstrip_scroll_drag {
                    let prev_start = win.filmstrip_offset.round() as usize;
                    if win.set_filmstrip_scroll_from_y(my as f32, grab) {
                        if win.filmstrip_offset.round() as usize != prev_start {
                            ensure_visible_thumbs(state, hwnd);
                        }
                        unsafe {
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                    }
                    return;
                }
                if let Some((offset, _)) = win.rail_drag {
                    let scale = win.surface.dpi_scale;
                    let width = crate::layout::filmstrip_width(
                        win.surface.width as f32,
                        scale,
                        mx as f32 / scale - offset,
                    );
                    if width != win.rail_width {
                        let previous = win.rail_layout().capacity;
                        win.rail_drag = Some((offset, width / scale));
                        win.sync_layout(&state.config);
                        if win.rail_layout().capacity > previous {
                            ensure_visible_thumbs(state, hwnd);
                        }
                        // WM_PAINT coalesces input samples; no synchronous present per mouse event.
                        unsafe {
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                    }
                    return;
                }
                if let Some(dialog) = &mut win.dialog {
                    if let Some(field) = dialog.input()
                        && field.selecting
                    {
                        field.select_at(mx as f32, true);
                        need_render = true;
                    }
                    let hover = win.hit_test_button(mx as f32, my as f32);
                    need_render |= hover != win.hovered || was_hidden;
                    win.hovered = hover;
                } else if let Some(sk) = win.dragging_slider {
                    if win.apply_slider_drag(sk, mx as f32) {
                        need_render = true;
                    }
                } else if win.editor.as_ref().is_some_and(|ed| ed.drag.is_some()) {
                    if let Some(p) = win.screen_to_image(mx as f32, my as f32)
                        && let Some(ed) = win.editor.as_mut()
                    {
                        ed.move_pointer(p, unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 });
                        need_render = true;
                    }
                } else if win.dragging_pan {
                    let dx = (mx - win.last_mouse.0) as f32;
                    let dy = (my - win.last_mouse.1) as f32;
                    if let Some((rx, ry)) = win.right_down_pos
                        && ((mx - rx).abs() > 5 || (my - ry).abs() > 5)
                    {
                        win.right_dragged = true;
                    }
                    win.last_mouse = (mx, my);
                    win.pan_x += dx;
                    win.pan_y += dy;
                    win.fit_mode = false;
                    win.schedule_hq_refine();
                    need_render = true;
                } else {
                    let new_hover = win.hit_test_button(mx as f32, my as f32);
                    let probe_active = !win.sort_menu
                        && win.editor.is_none()
                        && win.settings_tab.is_none()
                        && win.context_menu.is_none()
                        && win.meta.is_some()
                        && !win.is_over_hud(mx as f32, my as f32)
                        && (alt_held || win.zoom >= 4.0);
                    let mut new_probe: Option<PixelProbe> = None;
                    if probe_active
                        && let Some((ix, iy)) = win.screen_to_image(mx as f32, my as f32)
                        && let Some((iw, ih)) = win.effective_image_size()
                        && ix >= 0.0
                        && iy >= 0.0
                        && ix < iw
                        && iy < ih
                    {
                        new_probe = Some(PixelProbe {
                            ix: ix.floor() as i32,
                            iy: iy.floor() as i32,
                            rgb: [0; 3],
                            screen: (mx, my),
                        });
                    }
                    let probe_changed = match (win.pixel_probe, new_probe) {
                        (None, None) => false,
                        (Some(a), Some(b)) => a.ix != b.ix || a.iy != b.iy || a.screen != b.screen,
                        _ => true,
                    };
                    if probe_changed {
                        win.pixel_probe = new_probe;
                        need_render = true;
                    }
                    let over_hud = win.is_over_hud(mx as f32, my as f32);
                    let tol = 5. * win.surface.dpi_scale / win.zoom.max(0.01);
                    let img_pt = (!over_hud
                        && win.settings_tab.is_none()
                        && win.context_menu.is_none()
                        && win.dialog.is_none())
                    .then(|| win.screen_to_image(mx as f32, my as f32))
                    .flatten();
                    if let Some(ed) = win.editor.as_mut() {
                        let new_canvas_hover = if let Some(p) = img_pt
                            && !space_pan(ed)
                        {
                            ed.probe_canvas(p, tol, alt_held)
                        } else {
                            crate::studio::CanvasHover::None
                        };
                        if ed.hover != new_canvas_hover {
                            ed.hover = new_canvas_hover;
                            need_render = true;
                        }
                    }
                    if new_hover != win.hovered || was_hidden {
                        win.hovered = new_hover;
                        need_render = true;
                    }
                }
            }
            if need_render {
                if state.windows[&(hwnd.0 as isize)].dragging_pan {
                    crate::review::sync(state, hwnd.0 as isize);
                }
                render_window(state, hwnd.0 as isize);
            }
        }
    });
}

pub fn refresh_editor_hover(hwnd: HWND) {
    let mut pt = windows::Win32::Foundation::POINT::default();
    let alt_held = unsafe {
        if windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt).is_err()
            || !windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt).as_bool()
        {
            return;
        }
        GetKeyState(VK_MENU.0 as i32) < 0
    };
    APP.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut() {
            let key = hwnd.0 as isize;
            let mut need_render = false;
            if let Some(win) = state.windows.get_mut(&key) {
                let over_hud = win.is_over_hud(pt.x as f32, pt.y as f32);
                let tol = 5. * win.surface.dpi_scale / win.zoom.max(0.01);
                let img_pt = (!over_hud
                    && win.settings_tab.is_none()
                    && win.context_menu.is_none()
                    && win.dialog.is_none())
                .then(|| win.screen_to_image(pt.x as f32, pt.y as f32))
                .flatten();
                if let Some(ed) = win.editor.as_mut()
                    && ed.drag.is_none()
                {
                    let next = if let Some(p) = img_pt
                        && !space_pan(ed)
                    {
                        ed.probe_canvas(p, tol, alt_held)
                    } else {
                        crate::studio::CanvasHover::None
                    };
                    if ed.hover != next {
                        ed.hover = next;
                        need_render = true;
                    }
                }
            }
            if need_render {
                render_window(state, key);
            }
        }
    });
}

pub fn handle_mouse_leave(hwnd: HWND) {
    APP.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut() {
            let need = state
                .windows
                .get_mut(&(hwnd.0 as isize))
                .is_some_and(|win| {
                    let hover_changed = win.editor.as_mut().is_some_and(|ed| {
                        let c = ed.hover != crate::studio::CanvasHover::None;
                        ed.hover = crate::studio::CanvasHover::None;
                        c
                    });
                    let changed =
                        win.hovered != UiAction::None || win.pixel_probe.is_some() || hover_changed;
                    win.hovered = UiAction::None;
                    win.pixel_probe = None;
                    changed
                });
            if need {
                render_window(state, hwnd.0 as isize);
            }
        }
    });
}

pub fn space_pan(ed: &crate::studio::Studio) -> bool {
    ed.can_pan_canvas() && unsafe { GetKeyState(VK_SPACE.0 as i32) < 0 }
}

pub fn handle_lbutton_down(hwnd: HWND, lparam: LPARAM) {
    let mx = (lparam.0 & 0xFFFF) as i16 as i32;
    let my = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    let hit = APP.with(|cell| {
        let mut app = cell.borrow_mut();
        let key = hwnd.0 as isize;
        let Some(state) = app.as_mut() else {
            return UiAction::None;
        };
        let Some(win) = state.windows.get_mut(&key) else {
            return UiAction::None;
        };
        let hit = win.hit_test_button(mx as f32, my as f32);
        if win.settings_focus != UiAction::None {
            win.settings_focus = UiAction::None;
            render_window(state, key);
        }
        hit
    });

    if dialog_open(hwnd) {
        if hit == UiAction::DialogInput {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut()
                    && let Some(dialog) = state
                        .windows
                        .get_mut(&(hwnd.0 as isize))
                        .and_then(|w| w.dialog.as_mut())
                {
                    dialog.focus = UiAction::DialogInput;
                    if let Some(field) = dialog.input() {
                        field.select_at(mx as f32, unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 });
                        field.selecting = true;
                        unsafe {
                            SetCapture(hwnd);
                        }
                    }
                    render_window(state, hwnd.0 as isize);
                }
            });
        } else {
            execute_action(hwnd, hit);
        }
        return;
    }
    if hit == UiAction::ScrollFilmstrip {
        APP.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut()
                && let Some(win) = state.windows.get_mut(&(hwnd.0 as isize))
            {
                let cap = win.rail_layout().capacity.max(1);
                if let Some((_, _, thumb_t, thumb_h)) = crate::layout::filmstrip_scrollbar(
                    win.surface.height as f32,
                    win.surface.dpi_scale,
                    win.nav.len(),
                    win.filmstrip_offset,
                    cap,
                ) {
                    let y = my as f32;
                    let grab = if y >= thumb_t && y <= thumb_t + thumb_h {
                        y - thumb_t
                    } else {
                        let half = thumb_h * 0.5;
                        win.set_filmstrip_scroll_from_y(y, half);
                        half
                    };
                    win.filmstrip_scroll_drag = Some(grab);
                    win.hovered = hit;
                    win.pixel_probe = None;
                    win.cancel_wheel_zoom();
                    unsafe {
                        SetCapture(hwnd);
                    }
                    ensure_visible_thumbs(state, hwnd);
                    render_window(state, hwnd.0 as isize);
                }
            }
        });
        return;
    }
    if hit == UiAction::ResizeFilmstrip {
        APP.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut()
                && let Some(win) = state.windows.get_mut(&(hwnd.0 as isize))
            {
                let offset = (mx as f32 - win.rail_width) / win.surface.dpi_scale;
                win.rail_drag = Some((offset, state.config.filmstrip_width));
                win.hovered = hit;
                win.pixel_probe = None;
                win.cancel_wheel_zoom();
                unsafe {
                    SetCapture(hwnd);
                }
                render_window(state, hwnd.0 as isize);
            }
        });
        return;
    }
    if hit != UiAction::None {
        execute_action(hwnd, hit);
        return;
    }
    let picked = APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let key = hwnd.0 as isize;
        let Some(state) = b.as_mut() else {
            return false;
        };
        let Some(win) = state.windows.get(&key) else {
            return false;
        };
        let Some(ed) = win
            .editor
            .as_ref()
            .filter(|e| matches!(e.panel, Some(Panel::Pick(_))))
        else {
            return false;
        };
        if let Some((x, y)) = win.screen_to_image(mx as f32, my as f32)
            && x >= 0.
            && y >= 0.
            && x < ed.width as f32
            && y < ed.height as f32
            && !win.is_over_hud(mx as f32, my as f32)
        {
            ed.pick_at.set(Some((mx, my)));
            render_window(state, key);
            if let Some(ed) = state.windows.get_mut(&key).and_then(|w| w.editor.as_mut())
                && let Some(rgb) = ed.picked.take()
            {
                ed.action(UiAction::EditSwatch(rgb));
                render_window(state, key);
            }
        }
        true
    });
    if picked {
        return;
    }

    APP.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut() {
            let mut need_render = false;
            if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                if win.context_menu.is_some() {
                    win.context_menu = None;
                    need_render = true;
                } else if let Some((sk, _)) = win.hit_test_slider(mx as f32, my as f32) {
                    if let Some(ed) = win.editor.as_mut() {
                        ed.input = None;
                        ed.dragging = Some((ed.prefs.clone(), ed.style()));
                    }
                    win.dragging_slider = Some(sk);
                    win.apply_slider_drag(sk, mx as f32);
                    need_render = true;
                    unsafe {
                        SetCapture(hwnd);
                    }
                } else if win
                    .editor
                    .as_ref()
                    .is_some_and(|e| e.panel == Some(Panel::Objects))
                    && win.is_over_hud(mx as f32, my as f32)
                {
                    // Padding and unavailable layer actions are inert.
                    return;
                } else if win.editor.as_ref().is_some_and(|e| match e.panel {
                    None | Some(Panel::Pick(_)) => false,
                    Some(Panel::Objects) => !win.objects_docked,
                    _ => true,
                }) {
                    if let Some(e) = win.editor.as_mut()
                        && e.confirm_input()
                    {
                        e.panel = None
                    }
                    need_render = true;
                } else if !win.is_over_hud(mx as f32, my as f32) {
                    if win.editor.is_some() {
                        let tol = 5. * win.surface.dpi_scale / win.zoom;
                        if let Some(p) = win.screen_to_image(mx as f32, my as f32)
                            && let Some(ed) = win.editor.as_mut()
                        {
                            if ed.tool == EditTool::Adjust || space_pan(ed) {
                                win.dragging_pan = true;
                                win.last_mouse = (mx, my);
                            } else {
                                ed.pointer(p, tol, unsafe { GetKeyState(VK_MENU.0 as i32) < 0 });
                            }
                            if ed.drag.is_some() || win.dragging_pan {
                                unsafe {
                                    SetCapture(hwnd);
                                }
                            }
                            win.sync_caret_blink();
                            need_render = true;
                        }
                    } else if win.meta.is_some() {
                        win.cancel_wheel_zoom();
                        win.dragging_pan = true;
                        win.last_mouse = (mx, my);
                        unsafe {
                            SetCapture(hwnd);
                        }
                    }
                }
            }
            if need_render {
                render_window(state, hwnd.0 as isize);
            }
        }
    });
    crate::app::refresh_cursor(hwnd);
}

fn save_rail_width(state: &mut crate::app::AppState, width: f32) {
    if state.config.filmstrip_width != width {
        state.config.filmstrip_width = width;
        state.config.save();
    }
    let windows: Vec<_> = state.windows.values().map(|w| w.hwnd).collect();
    for hwnd in windows {
        ensure_visible_thumbs(state, hwnd);
    }
    render_all_windows(state);
}

pub fn handle_lbutton_up(hwnd: HWND) {
    APP.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut() {
            let mut need_render = false;
            if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                if win.filmstrip_scroll_drag.take().is_some() {
                    win.hovered = UiAction::None;
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    ensure_visible_thumbs(state, hwnd);
                    render_window(state, hwnd.0 as isize);
                    return;
                } else if let Some((_, width)) = win.rail_drag.take() {
                    win.high_quality = true;
                    win.hovered = UiAction::None;
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    save_rail_width(state, width);
                    return;
                } else if let Some(dialog) = &mut win.dialog {
                    dialog.end_selection();
                } else if let Some(kind) = win.dragging_slider.take() {
                    if let Some(ed) = win.editor.as_mut() {
                        ed.dragging = None;
                        if matches!(kind, Field::Red | Field::Green | Field::Blue) {
                            ed.remember()
                        }
                        ed.finish();
                    }
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    need_render = true;
                } else if let Some(ed) = win.editor.as_mut()
                    && ed.drag.is_some()
                {
                    ed.pointer_up();
                    win.sync_caret_blink();
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    need_render = true;
                } else if win.dragging_pan {
                    win.dragging_pan = false;
                    if !win.high_quality {
                        win.schedule_hq_refine();
                    }
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
            }
            if need_render {
                render_window(state, hwnd.0 as isize);
            }
        }
    });
    refresh_editor_hover(hwnd);
    crate::app::refresh_cursor(hwnd);
}

pub fn cancel_capture(hwnd: HWND) {
    APP.with(|cell| {
        // ReleaseCapture also reports this synchronously on normal button up.
        let Ok(mut app) = cell.try_borrow_mut() else {
            return;
        };
        let Some(state) = app.as_mut() else { return };
        let key = hwnd.0 as isize;
        let Some(win) = state.windows.get_mut(&key) else {
            return;
        };
        if win.filmstrip_scroll_drag.take().is_some() {
            win.hovered = UiAction::None;
            ensure_visible_thumbs(state, hwnd);
            render_window(state, key);
            return;
        }
        if win.rail_drag.take().is_some() {
            win.hovered = UiAction::None;
            ensure_visible_thumbs(state, hwnd);
            render_window(state, key);
            return;
        }
        win.dragging_pan = false;
        win.right_down_pos = None;
        if let Some(field) = win.dialog.as_mut().and_then(Dialog::input) {
            field.selecting = false;
        }
        if let Some(ed) = win.editor.as_mut()
            && (ed.drag.is_some() || ed.dragging.is_some())
        {
            if matches!(ed.drag, Some(lumaview_editor::Drag::TextSelect)) {
                ed.drag = None
            } else {
                ed.cancel_input();
            }
            win.dragging_slider = None;
            render_window(state, key);
        }
    });
}

pub fn handle_rbutton_down(hwnd: HWND, lparam: LPARAM) {
    let mx = (lparam.0 & 0xFFFF) as i16 as i32;
    let my = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    APP.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut()
            && let Some(win) = state.windows.get_mut(&(hwnd.0 as isize))
            && win.settings_tab.is_none()
            && win.dialog.is_none()
        {
            if win.rail_drag.is_some() || win.filmstrip_scroll_drag.is_some() {
                return;
            }
            if win.sort_menu {
                win.sort_menu = false;
                win.hovered = UiAction::None;
                render_window(state, hwnd.0 as isize);
                return;
            }
            win.right_down_pos = Some((mx, my));
            win.right_dragged = false;
            if win.meta.is_some() {
                win.cancel_wheel_zoom();
                win.dragging_pan = true;
                win.last_mouse = (mx, my);
                unsafe {
                    SetCapture(hwnd);
                }
            }
        }
    });
}

pub fn handle_rbutton_up(hwnd: HWND, lparam: LPARAM) {
    let mx = (lparam.0 & 0xFFFF) as i16 as i32;
    let my = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    APP.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut() {
            let mut need_render = false;
            if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                if win.dragging_pan {
                    win.dragging_pan = false;
                    if !win.high_quality {
                        win.schedule_hq_refine();
                    }
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
                let was_click = win.right_down_pos.take().is_some() && !win.right_dragged;
                if was_click
                    && win.editor.is_none()
                    && win.settings_tab.is_none()
                    && win.dialog.is_none()
                {
                    win.context_menu = Some((mx as f32, my as f32));
                    win.show_chrome = true;
                    need_render = true;
                }
                win.right_dragged = false;
            }
            if need_render {
                render_window(state, hwnd.0 as isize);
            }
        }
    });
}

pub fn handle_lbutton_dblclk(hwnd: HWND, lparam: LPARAM) {
    let mx = (lparam.0 & 0xFFFF) as i16 as i32;
    let my = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    if APP.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut()
            && let Some(win) = state.windows.get_mut(&(hwnd.0 as isize))
            && win.hit_test_button(mx as f32, my as f32) == UiAction::ResizeFilmstrip
        {
            win.hovered = UiAction::None;
            save_rail_width(state, lumaview_core::config::DEFAULT_FILMSTRIP_WIDTH);
            return true;
        }
        false
    }) {
        crate::app::refresh_cursor(hwnd);
        return;
    }
    if dialog_open(hwnd) {
        APP.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut()
                && let Some(win) = state.windows.get_mut(&(hwnd.0 as isize))
                && win.hit_test_button(mx as f32, my as f32) == UiAction::DialogInput
                && let Some(field) = win.dialog.as_mut().and_then(Dialog::input)
            {
                field.navigate(65, false, true);
                render_window(state, hwnd.0 as isize);
            }
        });
        return;
    }
    if APP.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|s| s.windows.get(&(hwnd.0 as isize)))
            .and_then(|w| w.editor.as_ref())
            .is_some_and(space_pan)
    }) {
        handle_lbutton_down(hwnd, lparam);
        return;
    }
    let edited = APP.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut()
            && let Some(win) = state.windows.get_mut(&(hwnd.0 as isize))
            && let Some(p) = win.screen_to_image(mx as f32, my as f32)
            && !win.is_over_hud(mx as f32, my as f32)
            && let Some(ed) = win.editor.as_mut()
            && ed.tool != EditTool::Adjust
        {
            ed.double_click(p, 5. * win.surface.dpi_scale / win.zoom);
            win.sync_caret_blink();
            render_window(state, hwnd.0 as isize);
            return true;
        }
        false
    });
    if edited {
        crate::app::refresh_cursor(hwnd);
        return;
    }
    let should_zoom = APP.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|s| s.windows.get(&(hwnd.0 as isize)))
            .is_some_and(|w| {
                let in_active_draw = w
                    .editor
                    .as_ref()
                    .is_some_and(|e| e.tool != EditTool::Adjust);
                !in_active_draw
                    && w.context_menu.is_none()
                    && !w.is_over_hud(mx as f32, my as f32)
                    && w.hit_test_button(mx as f32, my as f32) == UiAction::None
            })
    });
    if should_zoom {
        execute_action(hwnd, UiAction::ZoomToggle);
    }
}

pub fn handle_mouse_wheel(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) {
    let units = (wparam.0 >> 16) as i16 as i32;
    if units == 0 {
        return;
    }
    let delta = units as f32 / 120.0;
    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 };
    let sx = (lparam.0 & 0xFFFF) as i16 as i32;
    let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    let mut pt = POINT { x: sx, y: sy };
    unsafe {
        let _ = ScreenToClient(hwnd, &mut pt);
    }

    let mut did_zoom = false;
    let nav_dir = APP.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut()
            && let Some(win) = state.windows.get_mut(&(hwnd.0 as isize))
        {
            if let Some(tab) = win.settings_tab {
                win.settings_focus = UiAction::None;
                win.hovered = UiAction::None;
                let max_scroll = crate::settings_ui::settings_max_scroll(
                    win.surface.width as f32,
                    win.surface.height as f32,
                    win.surface.dpi_scale,
                    tab,
                );
                win.settings_scroll_y = (win.settings_scroll_y
                    - delta * 40.0 * win.surface.dpi_scale)
                    .clamp(0.0, max_scroll);
                return 2;
            }
            if win.sort_menu
                || win.rail_drag.is_some()
                || win.filmstrip_scroll_drag.is_some()
                || win.context_menu.is_some()
                || win.dialog.is_some()
            {
                return 0;
            }
            if win.dragging_pan
                || win.dragging_slider.is_some()
                || win.editor.as_ref().is_some_and(|ed| ed.drag.is_some())
            {
                return 0;
            }
            if let Some(ed) = win
                .editor
                .as_mut()
                .filter(|ed| ed.panel == Some(Panel::Objects))
            {
                let s = win.surface.dpi_scale;
                let list = crate::layout::ObjectList::layout(
                    win.surface.width as f32 / s,
                    win.surface.height as f32 / s,
                    ed.annotations.len(),
                );
                if list.contains(pt.x as f32 / s, pt.y as f32 / s) {
                    ed.scroll_objects(-delta * 2.);
                    if matches!(win.hovered, UiAction::EditLayer(_)) {
                        let row = ((pt.y as f32 / s - crate::layout::LIST_TOP - 45.)
                            / crate::layout::LIST_ROW)
                            .floor();
                        win.hovered = ed
                            .stack()
                            .nth(ed.first_object + row as usize)
                            .map_or(UiAction::None, |a| UiAction::EditLayer(a.id));
                    }
                    return 2;
                }
            }
            let (l, t, r, b) = win.image_viewport();
            let over_strip = win.filmstrip_visible && (0.0..l).contains(&(pt.x as f32));
            if over_strip && !ctrl && win.editor.is_none() && win.nav.len() > 1 {
                if win.scroll_filmstrip_by(-delta * 3.0) {
                    return 3;
                }
                return 0;
            }
            if (state.config.wheel_zoom && !over_strip) || ctrl || win.editor.is_some() {
                if win.meta.is_some() {
                    let anchor = if over_strip {
                        ((l + r) * 0.5, (t + b) * 0.5)
                    } else {
                        (pt.x as f32, pt.y as f32)
                    };
                    win.wheel_at(delta, anchor);
                    did_zoom = true;
                }
            } else if win.nav.len() > 1 {
                return win.wheel_pages.push(units, std::time::Instant::now());
            }
        }
        0
    });
    if nav_dir == 3 {
        APP.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                ensure_visible_thumbs(state, hwnd);
                render_window(state, hwnd.0 as isize);
            }
        });
    } else if nav_dir == 2 {
        APP.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                render_window(state, hwnd.0 as isize);
            }
        });
    } else if did_zoom {
        APP.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                crate::review::sync(state, hwnd.0 as isize);
                render_window(state, hwnd.0 as isize);
            }
        });
    } else if nav_dir < 0 {
        execute_action(hwnd, UiAction::Prev);
    } else if nav_dir > 0 {
        execute_action(hwnd, UiAction::Next);
    }
}

pub fn handle_mouse_hwheel(hwnd: HWND, wparam: WPARAM) {
    let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
    APP.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut() {
            let moved = state
                .windows
                .get_mut(&(hwnd.0 as isize))
                .is_some_and(|win| {
                    if win.dialog.is_none()
                        && win.settings_tab.is_none()
                        && win.context_menu.is_none()
                        && win.meta.is_some()
                        && !win.fit_mode
                        && !win.sort_menu
                        && win.rail_drag.is_none()
                        && win.dragging_slider.is_none()
                        && !win.editor.as_ref().is_some_and(|ed| ed.drag.is_some())
                    {
                        win.cancel_wheel_zoom();
                        win.pan_x -= delta * 60.0 * win.surface.dpi_scale;
                        win.schedule_hq_refine();
                        true
                    } else {
                        false
                    }
                });
            if moved {
                crate::review::sync(state, hwnd.0 as isize);
                render_window(state, hwnd.0 as isize);
            }
        }
    });
}

/// Positions the Windows IME beside the active text cursor.
pub fn position_ime_window(hwnd: HWND) {
    let screen_pos = APP.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|s| s.windows.get(&(hwnd.0 as isize)))
            .and_then(|win| {
                if let Some(dialog) = &win.dialog {
                    if let Prompt::Rename(field) = &dialog.prompt
                        && dialog.focus == UiAction::DialogInput
                    {
                        return field.layout.borrow().as_ref().map(|l| l.caret);
                    }
                    return None;
                }
                let ed = win.editor.as_ref()?;
                let edit = ed.typing.as_ref()?;
                let (ix, iy, line) = ed.cache.borrow().caret(ed.object()?, edit.cursor)?;
                let (iw, ih) = win.effective_image_size()?;
                let (left, top, right, bottom) = win.image_viewport();
                let cx = (left + right) * 0.5 + win.pan_x;
                let cy = (top + bottom) * 0.5 + win.pan_y;
                let sx = cx + (ix - iw * 0.5) * win.zoom;
                let sy = cy + (iy - ih * 0.5) * win.zoom + line * win.zoom;
                Some((sx.round() as i32, sy.round() as i32))
            })
    });
    if let Some((px, py)) = screen_pos {
        unsafe {
            let himc = ImmGetContext(hwnd);
            if !himc.is_invalid() && !himc.0.is_null() {
                let cf = COMPOSITIONFORM {
                    dwStyle: CFS_POINT,
                    ptCurrentPos: POINT { x: px, y: py },
                    ..Default::default()
                };
                let _ = ImmSetCompositionWindow(himc, &cf);
                let _ = ImmSetCandidateWindow(
                    himc,
                    &CANDIDATEFORM {
                        dwStyle: CFS_CANDIDATEPOS,
                        ptCurrentPos: cf.ptCurrentPos,
                        ..Default::default()
                    },
                );
                let _ = ImmReleaseContext(hwnd, himc);
            }
        }
    }
}

pub fn handle_char(hwnd: HWND, wparam: WPARAM) {
    let code = wparam.0 as u32;
    APP.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut() {
            let mut need_render = false;
            if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                let editor = win.editor.as_mut().filter(|ed| {
                    win.dialog.is_none() && (ed.typing.is_some() || ed.input.is_some())
                });
                let field = win.dialog.as_mut().and_then(Dialog::input);
                if field.is_some() || editor.is_some() {
                    let ch_opt = if (0xD800..=0xDBFF).contains(&code) {
                        win.pending_surrogate = Some(code as u16);
                        None
                    } else if (0xDC00..=0xDFFF).contains(&code) {
                        win.pending_surrogate.take().and_then(|hi| {
                            let cp = 0x10000 + (((hi as u32 - 0xD800) << 10) | (code - 0xDC00));
                            char::from_u32(cp)
                        })
                    } else {
                        win.pending_surrogate = None;
                        char::from_u32(code).filter(|c| !c.is_control())
                    };
                    if let Some(ch) = ch_opt {
                        if let Some(field) = field {
                            field.insert(&ch.to_string());
                        } else if let Some(ed) = editor {
                            let hex = matches!(ed.panel, Some(Panel::Color(_)));
                            if let Some(raw) = ed.input.as_mut() {
                                if raw.len() < 7
                                    && (ch.is_ascii_digit()
                                        || (hex && (ch.is_ascii_hexdigit() || ch == '#')))
                                {
                                    raw.push(ch)
                                }
                            } else {
                                ed.insert_text(&ch.to_string());
                                win.sync_caret_blink();
                            }
                        }
                        need_render = true;
                    }
                } else {
                    win.pending_surrogate = None;
                }
            }
            if need_render {
                render_window(state, hwnd.0 as isize);
            }
        }
    });
}

pub fn handle_key_down(hwnd: HWND, wparam: WPARAM) {
    let vk = VIRTUAL_KEY(wparam.0 as u16);
    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 };
    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 };

    let (drag, menu) = APP.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|s| s.windows.get(&(hwnd.0 as isize)))
            .map_or((false, false), |w| {
                (
                    w.rail_drag.is_some() || w.filmstrip_scroll_drag.is_some(),
                    w.sort_menu,
                )
            })
    });
    if drag {
        if vk == VK_ESCAPE {
            cancel_capture(hwnd);
            unsafe {
                let _ = ReleaseCapture();
            }
            crate::app::refresh_cursor(hwnd);
        }
        return;
    }
    if menu {
        execute_action(hwnd, UiAction::CloseSort);
        if vk == VK_ESCAPE {
            return;
        }
    }
    if dialog_open(hwnd) {
        if !crate::export::key(hwnd, vk.0, ctrl, shift) {
            dialog_key(hwnd, vk.0, ctrl, shift);
        }
        return;
    }

    let settings_tab = APP.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|s| s.windows.get(&(hwnd.0 as isize)))
            .and_then(|w| w.settings_tab)
    });
    if let Some(cur_tab) = settings_tab {
        if vk == VK_ESCAPE {
            let act = if cur_tab == SettingsTab::Changelog {
                UiAction::SettingsTabAbout
            } else {
                UiAction::CloseSettings
            };
            execute_action(hwnd, act);
        } else if vk == VIRTUAL_KEY(0xBC) || vk == VIRTUAL_KEY(0x70) {
            execute_action(hwnd, UiAction::CloseSettings);
        } else if vk == VK_RETURN || vk == VK_SPACE {
            let action = APP.with(|cell| {
                let state = cell.borrow();
                let win = state.as_ref()?.windows.get(&(hwnd.0 as isize))?;
                win.buttons
                    .iter()
                    .find(|b| b.action == win.settings_focus)
                    .map(|b| b.action)
            });
            if let Some(action) = action {
                execute_action(hwnd, action);
            }
        } else if vk == VIRTUAL_KEY(9) {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut()
                    && let Some(win) = state.windows.get_mut(&(hwnd.0 as isize))
                    && let Some(tab) = win.settings_tab
                {
                    let s = &win.surface;
                    let layout = crate::settings_ui::Layout::new(
                        s.width as f32,
                        s.height as f32,
                        s.dpi_scale,
                        tab,
                    );
                    win.settings_focus = layout.step_focus(
                        tab,
                        &state.about_status,
                        win.settings_focus,
                        shift,
                        s.dpi_scale,
                        &mut win.settings_scroll_y,
                    );
                    win.hovered = UiAction::None;
                    render_window(state, hwnd.0 as isize);
                }
            });
        }
        return;
    }

    let in_ctx = APP.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|s| s.windows.get(&(hwnd.0 as isize)))
            .is_some_and(|w| w.context_menu.is_some())
    });
    if in_ctx && vk == VK_ESCAPE {
        execute_action(hwnd, UiAction::CloseContextMenu);
        return;
    }

    let in_edit = APP.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|s| s.windows.get(&(hwnd.0 as isize)))
            .is_some_and(|w| w.editor.is_some())
    });
    if ctrl && vk.0 == 0x45 {
        crate::export::dispatch(hwnd, crate::export::Action::Open);
        return;
    }
    if in_edit {
        if editor_key(hwnd, vk.0, ctrl, shift) {
            return;
        }
        match vk {
            VK_ESCAPE => execute_action(hwnd, UiAction::EditExit),
            VIRTUAL_KEY(0x09) if !ctrl => execute_action(hwnd, UiAction::EditCycle(shift)),
            VIRTUAL_KEY(0x44) if ctrl => execute_action(hwnd, UiAction::EditDuplicate),
            VIRTUAL_KEY(0x4C) if ctrl => execute_action(hwnd, UiAction::EditPanel(Panel::Objects)),
            VIRTUAL_KEY(0xDB) if ctrl => execute_action(hwnd, UiAction::EditReorder(false)),
            VIRTUAL_KEY(0xDD) if ctrl => execute_action(hwnd, UiAction::EditReorder(true)),
            VIRTUAL_KEY(0x56) if !ctrl => execute_action(hwnd, UiAction::EditSelect),
            VK_RETURN => execute_action(hwnd, UiAction::EditCropApply),
            VK_OEM_PLUS | VK_ADD => execute_action(hwnd, UiAction::ZoomIn),
            VK_OEM_MINUS | VK_SUBTRACT => execute_action(hwnd, UiAction::ZoomOut),
            VIRTUAL_KEY(0x5A) if ctrl && shift => execute_action(hwnd, UiAction::EditRedo),
            VIRTUAL_KEY(0x5A) if ctrl => execute_action(hwnd, UiAction::EditUndo),
            VIRTUAL_KEY(0x59) if ctrl => execute_action(hwnd, UiAction::EditRedo),
            VIRTUAL_KEY(0x53) if ctrl && shift => execute_action(hwnd, UiAction::EditSave),
            VIRTUAL_KEY(0x53) if ctrl => execute_action(hwnd, UiAction::EditSaveOverwrite),
            VIRTUAL_KEY(0x43) if ctrl && shift => execute_action(hwnd, UiAction::CopyAndReturn),
            VIRTUAL_KEY(0x43) if ctrl => execute_action(hwnd, UiAction::Copy),
            VIRTUAL_KEY(0x43) => execute_action(hwnd, UiAction::EditToolCrop),
            VIRTUAL_KEY(0x41) => execute_action(hwnd, UiAction::EditToolArrow),
            VIRTUAL_KEY(0x4E) => execute_action(hwnd, UiAction::EditToolLine),
            VIRTUAL_KEY(0x52) => execute_action(hwnd, UiAction::EditToolRect),
            VIRTUAL_KEY(0x4F) => execute_action(hwnd, UiAction::EditToolEllipse),
            VIRTUAL_KEY(0x50) => execute_action(hwnd, UiAction::EditToolPen),
            VIRTUAL_KEY(0x55) => execute_action(hwnd, UiAction::EditToolHighlighter),
            VIRTUAL_KEY(0x53) => execute_action(hwnd, UiAction::EditToolStep),
            VIRTUAL_KEY(0x4D) => execute_action(hwnd, UiAction::EditToolMosaic),
            VIRTUAL_KEY(0x42) => execute_action(hwnd, UiAction::EditToolBlur),
            VIRTUAL_KEY(0x54) => execute_action(hwnd, UiAction::EditToolText),
            VIRTUAL_KEY(0x4A) => execute_action(hwnd, UiAction::EditToolAdjust),
            VIRTUAL_KEY(0x30) | VIRTUAL_KEY(0x46) => {
                APP.with(|cell| {
                    if let Some(state) = cell.borrow_mut().as_mut() {
                        let fit_small = state.config.fit_small_images;
                        if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                            win.compute_fit_zoom(fit_small);
                            win.show_toast("适配窗口");
                        }
                        render_window(state, hwnd.0 as isize);
                    }
                });
            }
            VIRTUAL_KEY(0x31) => {
                APP.with(|cell| {
                    if let Some(state) = cell.borrow_mut().as_mut() {
                        if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                            win.cancel_wheel_zoom();
                            win.zoom = 1.0;
                            win.pan_x = 0.0;
                            win.pan_y = 0.0;
                            win.fit_mode = false;
                            win.show_toast("1:1 原始像素");
                        }
                        render_window(state, hwnd.0 as isize);
                    }
                });
            }
            _ => {}
        }
        return;
    }

    match vk {
        VK_ESCAPE => {
            let is_fs = APP.with(|cell| {
                cell.borrow()
                    .as_ref()
                    .and_then(|s| s.windows.get(&(hwnd.0 as isize)))
                    .map(|w| w.fullscreen)
                    .unwrap_or(false)
            });
            if is_fs {
                toggle_fullscreen(hwnd);
            } else {
                execute_action(hwnd, UiAction::Close);
            }
        }
        VK_LEFT => execute_action(hwnd, UiAction::Prev),
        VK_RIGHT | VK_SPACE => execute_action(hwnd, UiAction::Next),
        VK_OEM_PLUS | VK_ADD => execute_action(hwnd, UiAction::ZoomIn),
        VK_OEM_MINUS | VK_SUBTRACT => execute_action(hwnd, UiAction::ZoomOut),
        VK_DELETE => execute_action(hwnd, UiAction::CtxDeleteRecycle),
        VK_F2 if !ctrl && !shift => execute_action(hwnd, UiAction::CtxRename),
        VK_F5 => execute_action(hwnd, UiAction::CtxRefreshFolder),
        VK_F11 => toggle_fullscreen(hwnd),
        VIRTUAL_KEY(0x45) => execute_action(hwnd, UiAction::EnterEdit),
        VIRTUAL_KEY(0x44) => execute_action(hwnd, UiAction::ToggleTheme),
        VIRTUAL_KEY(0x49) => execute_action(hwnd, UiAction::ToggleInfoPanel),
        VIRTUAL_KEY(0x47) => execute_action(hwnd, UiAction::ToggleFilmstrip),
        VIRTUAL_KEY(0x4B) => execute_action(hwnd, UiAction::ToggleAnimPlay),
        VIRTUAL_KEY(0xBC) => execute_action(hwnd, UiAction::OpenSettings),
        VIRTUAL_KEY(0x70) => execute_action(hwnd, UiAction::Shortcuts),
        VIRTUAL_KEY(0x09) => execute_action(hwnd, UiAction::Minimal),
        VIRTUAL_KEY(0x56) if ctrl => execute_action(hwnd, UiAction::PasteImage),
        VIRTUAL_KEY(0x42) if ctrl => execute_action(hwnd, UiAction::Compare),
        VIRTUAL_KEY(0x4F) if ctrl => execute_action(hwnd, UiAction::OpenFile),
        VIRTUAL_KEY(0x4E) if ctrl => {
            let _ = spawn_viewer_window(None);
        }
        VIRTUAL_KEY(0x43) if ctrl && shift => execute_action(hwnd, UiAction::CtxCopyPath),
        VIRTUAL_KEY(0x43) if ctrl => execute_action(hwnd, UiAction::Copy),
        VIRTUAL_KEY(0x54) => execute_action(hwnd, UiAction::Pin),
        VIRTUAL_KEY(0x52) => execute_action(hwnd, UiAction::RotateRight),
        VIRTUAL_KEY(0x4C) => execute_action(hwnd, UiAction::RotateLeft),
        VIRTUAL_KEY(0x48) => execute_action(hwnd, UiAction::FlipH),
        VIRTUAL_KEY(0x30) | VIRTUAL_KEY(0x46) => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    let fit_small = state.config.fit_small_images;
                    if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                        win.compute_fit_zoom(fit_small);
                        win.show_toast("适配窗口");
                    }
                    render_window(state, hwnd.0 as isize);
                }
            });
        }
        VIRTUAL_KEY(0x31) => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                        win.cancel_wheel_zoom();
                        win.zoom = 1.0;
                        win.pan_x = 0.0;
                        win.pan_y = 0.0;
                        win.fit_mode = false;
                        win.show_toast("1:1 原始像素");
                    }
                    render_window(state, hwnd.0 as isize);
                }
            });
        }
        _ => {}
    }
    if matches!(vk.0, 0x30 | 0x46 | 0x31) {
        APP.with(|cell| {
            if let Some(s) = cell.borrow_mut().as_mut() {
                crate::review::sync(s, hwnd.0 as isize)
            }
        });
    }
}

pub fn handle_drop_files(hwnd: HWND, wparam: WPARAM) {
    let hdrop = HDROP(wparam.0 as *mut _);
    let count = unsafe { DragQueryFileW(hdrop, 0xFFFF_FFFF, None) };
    let mut dropped = Vec::new();
    for i in 0..count {
        let len = unsafe { DragQueryFileW(hdrop, i, None) };
        if len > 0 {
            let mut buf = vec![0u16; (len + 1) as usize];
            unsafe {
                DragQueryFileW(hdrop, i, Some(&mut buf));
            }
            let path = PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]));
            if is_supported_image(&path) {
                dropped.push(path);
            }
        }
    }
    unsafe {
        DragFinish(hdrop);
    }

    if !dropped.is_empty() && !dialog_open(hwnd) {
        request_leave(hwnd, Leave::OpenDropped(dropped));
    }
}

fn editor_key(hwnd: HWND, vk: u16, ctrl: bool, shift: bool) -> bool {
    let key = hwnd.0 as isize;
    let paste = if ctrl
        && vk == 86
        && APP.with(|cell| {
            cell.borrow()
                .as_ref()
                .and_then(|s| s.windows.get(&key)?.editor.as_ref())
                .is_some_and(|e| e.typing.is_some() || e.input.is_some())
        }) {
        read_clipboard_text(hwnd)
    } else {
        None
    };
    let mut copy = None;
    let handled = APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let Some(state) = b.as_mut() else {
            return false;
        };
        let Some(win) = state.windows.get_mut(&key) else {
            return false;
        };
        let Some(ed) = win.editor.as_mut() else {
            return false;
        };
        if vk == 27 {
            if !ed.cancel_input() {
                return false;
            }
            win.dragging_slider = None;
            win.pending_surrogate = None;
            unsafe {
                let _ = ReleaseCapture();
            }
        } else if ed.drag.is_some() || ed.dragging.is_some() {
            return true;
        } else if let Some(input) = ed.input.as_mut() {
            match vk {
                8 => {
                    input.pop();
                }
                13 => {
                    if ed.confirm_input() {
                        ed.panel = None
                    } else {
                        win.show_toast("请输入有效数值或六位 HEX 颜色")
                    }
                }
                65 if ctrl => input.clear(),
                86 if ctrl => {
                    if let Some(v) = paste {
                        *input = v.trim().chars().take(7).collect()
                    }
                }
                _ => {}
            }
        } else if let Some(edit) = ed.typing.clone() {
            match vk {
                13 if shift => ed.insert_text("\n"),
                13 => ed.commit_typing(),
                83 | 89 | 90 if ctrl => return false,
                66 if ctrl => ed.action(UiAction::EditBold),
                86 if ctrl => {
                    if let Some(v) = paste {
                        ed.insert_text(&v.replace("\r\n", "\n").replace('\r', "\n"))
                    }
                }
                67 | 88 if ctrl => {
                    if !edit.range().is_empty()
                        && let Some(obj) = ed.object()
                    {
                        copy = Some(obj.text[edit.range()].to_owned());
                        if vk == 88 {
                            ed.insert_text("")
                        }
                    }
                }
                _ => ed.text_nav(vk, shift, ctrl),
            }
        } else if vk == VK_RETURN.0 && !ctrl && !shift && ed.edit_selected_text() {
            win.pending_surrogate = None;
        } else if ed.selected.is_some() && matches!(vk, 37..=40 | 46) {
            let n = if shift { 10. } else { 1. };
            match vk {
                37 => ed.nudge(-n, 0.),
                38 => ed.nudge(0., -n),
                39 => ed.nudge(n, 0.),
                40 => ed.nudge(0., n),
                _ => ed.delete(),
            }
            if ed.panel != Some(Panel::Objects) {
                ed.panel = None;
            }
        } else {
            return false;
        }
        win.sync_caret_blink();
        render_window(state, key);
        true
    });
    if let Some(text) = copy {
        let _ = copy_text_to_clipboard(hwnd, &text);
    }
    if handled {
        crate::app::refresh_cursor(hwnd);
    }
    handled
}
fn toggle_fullscreen(hwnd: HWND) {
    let transition = APP.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let state = borrow.as_mut()?;
        let win = state.windows.get_mut(&(hwnd.0 as isize))?;
        win.prepare_fullscreen_toggle()
    });
    if let Some(t) = transition {
        crate::window::apply_fullscreen_transition(hwnd, t);
    }
    APP.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut() {
            render_window(state, hwnd.0 as isize);
        }
    });
}

pub fn execute_action(hwnd: HWND, action: UiAction) {
    if let UiAction::Export(cmd) = action {
        crate::export::dispatch(hwnd, cmd);
        return;
    }
    if dialog_open(hwnd) {
        match action {
            UiAction::DialogClose | UiAction::DialogCancel => finish_dialog(hwnd, false),
            UiAction::DialogConfirm => finish_dialog(hwnd, true),
            _ => {}
        }
        return;
    }
    if matches!(
        action,
        UiAction::Shortcuts | UiAction::PasteImage | UiAction::Compare | UiAction::Minimal
    ) {
        APP.with(|cell| {
            let mut b = cell.borrow_mut();
            let Some(s) = b.as_mut() else { return };
            let key = hwnd.0 as isize;
            if let Some(win) = s.windows.get_mut(&key) {
                win.context_menu = None;
                if action == UiAction::Minimal {
                    win.minimal = !win.minimal;
                    if win.fit_mode {
                        win.compute_fit_zoom(s.config.fit_small_images);
                    }
                    win.reset_chrome_timer();
                    if win.minimal {
                        win.show_toast("极简模式 · 按 Tab 恢复");
                    }
                    ensure_visible_thumbs(s, hwnd);
                }
                render_window(s, key);
            }
        });
        match action {
            UiAction::Shortcuts => crate::review::shortcuts(hwnd),
            UiAction::Compare => crate::review::compare(hwnd),
            UiAction::PasteImage => crate::review::paste(hwnd),
            _ => {}
        }
        return;
    }
    if matches!(
        action,
        UiAction::CtxRename
            | UiAction::CtxDeleteRecycle
            | UiAction::CtxRefreshFolder
            | UiAction::CtxCopyPath
            | UiAction::CtxSetWallpaper
            | UiAction::CtxRevealExplorer
    ) {
        let pasted = APP.with(|cell| {
            let mut b = cell.borrow_mut();
            let Some(s) = b.as_mut() else { return false };
            let key = hwnd.0 as isize;
            if let Some(w) = s.windows.get_mut(&key)
                && w.pasted.is_some()
            {
                w.context_menu = None;
                w.show_toast("请先进入编辑并另存为文件");
                render_window(s, key);
                return true;
            }
            false
        });
        if pasted {
            return;
        }
    }
    if action == UiAction::EditExit {
        request_leave(hwnd, Leave::ExitEditor);
        return;
    }
    if matches!(action, UiAction::Prev | UiAction::Next)
        && APP.with(|cell| {
            cell.borrow()
                .as_ref()
                .and_then(|s| s.windows.get(&(hwnd.0 as isize)))
                .is_some_and(|w| w.editor.is_some())
        })
    {
        return;
    }

    match action {
        UiAction::None | UiAction::SettingsNoop => {}
        UiAction::CloseContextMenu => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                        win.context_menu = None;
                        win.hovered = UiAction::None;
                    }
                    render_window(state, hwnd.0 as isize);
                }
            });
        }
        UiAction::OpenSettings => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                        win.context_menu = None;
                        win.settings_tab = Some(SettingsTab::General);
                        win.settings_focus = UiAction::None;
                        win.settings_scroll_y = 0.0;
                        win.hovered = UiAction::None;
                    }
                    render_window(state, hwnd.0 as isize);
                }
            });
        }
        UiAction::CloseSettings | UiAction::CloseSettingsBtn => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                        win.settings_tab = None;
                        win.settings_focus = UiAction::None;
                        win.settings_scroll_y = 0.0;
                        win.hovered = UiAction::None;
                    }
                    render_window(state, hwnd.0 as isize);
                }
            });
        }
        UiAction::SettingsTabGeneral => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                        win.settings_tab = Some(SettingsTab::General);
                        win.settings_scroll_y = 0.0;
                    }
                    render_window(state, hwnd.0 as isize);
                }
            });
        }
        UiAction::SettingsTabAbout => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                        win.settings_tab = Some(SettingsTab::About);
                        win.settings_focus = UiAction::None;
                        win.settings_scroll_y = 0.0;
                    }
                    render_window(state, hwnd.0 as isize);
                }
            });
        }
        UiAction::OpenChangelog => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                        win.settings_tab = Some(SettingsTab::Changelog);
                        win.settings_focus = UiAction::None;
                        win.settings_scroll_y = 0.0;
                    }
                    render_window(state, hwnd.0 as isize);
                }
            });
        }
        UiAction::ToggleCheckerboard => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    state.config.show_checkerboard_for_alpha =
                        !state.config.show_checkerboard_for_alpha;
                    state.config.save();
                    render_all_windows(state);
                }
            });
        }
        UiAction::SetWheelZoom(zoom) => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    if state.config.wheel_zoom != zoom {
                        state.config.wheel_zoom = zoom;
                        state.config.save();
                    }
                    render_all_windows(state);
                }
            });
        }
        UiAction::ToggleFitSmall => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    state.config.fit_small_images = !state.config.fit_small_images;
                    state.config.save();
                    let fit_small = state.config.fit_small_images;
                    for win in state.windows.values_mut() {
                        if win.fit_mode {
                            win.compute_fit_zoom(fit_small);
                        }
                    }
                    render_all_windows(state);
                }
            });
        }
        UiAction::ToggleIcc => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    state.config.enable_icc = !state.config.enable_icc;
                    state.config.save();
                    state.decoded_cache.clear();
                    state.prefetch_in_flight.clear();
                    state.thumb_in_flight.clear();
                    state.thumb_cache.clear();
                    for w in state.windows.values_mut() {
                        w.thumb_bmps.clear();
                    }
                    let reloads: Vec<(HWND, PathBuf)> = state
                        .windows
                        .values()
                        .filter(|w| w.editor.is_none() && w.dialog.is_none() && w.pasted.is_none())
                        .filter_map(|w| {
                            w.loading_path
                                .clone()
                                .or_else(|| w.meta.as_ref().map(|m| m.path.clone()))
                                .map(|p| (w.hwnd, p))
                        })
                        .collect();
                    for (h, p) in reloads {
                        start_load_in_state(state, h, &p, false);
                    }
                    render_all_windows(state);
                }
            });
        }
        UiAction::ToggleAnimations => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    state.config.play_animations = !state.config.play_animations;
                    state.config.save();
                    let play = state.config.play_animations;
                    for win in state.windows.values_mut() {
                        if win.animated() && win.editor.is_none() && win.loading_path.is_none() {
                            if play {
                                win.anim_playing = true;
                                win.schedule_next_anim_frame();
                            } else {
                                win.stop_animation();
                            }
                        }
                    }
                    render_all_windows(state);
                }
            });
        }
        UiAction::ToggleRememberBounds => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    state.config.remember_window_bounds = !state.config.remember_window_bounds;
                    state.config.save();
                    render_all_windows(state);
                }
            });
        }
        UiAction::ToggleAutoUpdate => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    state.config.auto_check_updates = !state.config.auto_check_updates;
                    state.config.save();
                    render_all_windows(state);
                }
            });
        }
        UiAction::ToggleInfoPanel => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    state.config.show_info_panel = !state.config.show_info_panel;
                    state.config.save();
                    render_all_windows(state);
                }
            });
        }
        UiAction::OpenSort
        | UiAction::CloseSort
        | UiAction::ReverseSort
        | UiAction::SortBy(_)
        | UiAction::SortDirection(_) => {
            APP.with(|cell| {
                let mut app = cell.borrow_mut();
                let Some(state) = app.as_mut() else {
                    return;
                };
                let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) else {
                    return;
                };
                win.sort_menu = action == UiAction::OpenSort;
                win.hovered = UiAction::None;
                win.pixel_probe = None;
                win.cancel_wheel_zoom();
                let mut sort = state.config.folder_sort;
                match action {
                    UiAction::ReverseSort => sort.descending = !sort.descending,
                    UiAction::SortBy(field) => sort.field = field,
                    UiAction::SortDirection(desc) => sort.descending = desc,
                    _ => {
                        render_window(state, hwnd.0 as isize);
                        return;
                    }
                }
                crate::app::change_sort(state, sort);
            });
        }
        UiAction::ToggleFilmstrip => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    state.config.show_filmstrip = !state.config.show_filmstrip;
                    state.config.save();
                    let hwnds: Vec<HWND> = state.windows.values().map(|w| w.hwnd).collect();
                    for h in hwnds {
                        ensure_visible_thumbs(state, h);
                    }
                    render_all_windows(state);
                }
            });
        }
        UiAction::ToggleAnimPlay => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize))
                        && win.animated()
                        && win.editor.is_none()
                        && win.loading_path.is_none()
                    {
                        if win.anim_playing {
                            win.stop_animation();
                            win.show_toast("已暂停动图");
                        } else {
                            win.anim_playing = true;
                            win.schedule_next_anim_frame();
                            win.show_toast("继续播放动图");
                        }
                    }
                    render_window(state, hwnd.0 as isize);
                }
            });
        }
        UiAction::SelectFilmstrip(idx) | UiAction::FilmstripName(idx) => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    let next_p = state
                        .windows
                        .get_mut(&(hwnd.0 as isize))
                        .and_then(|w| w.nav.set_index(idx).map(|p| p.to_path_buf()));
                    if let Some(p) = next_p {
                        start_load_in_state(state, hwnd, &p, false);
                    }
                    render_window(state, hwnd.0 as isize);
                }
            });
        }
        UiAction::ResetWindowBounds => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    state.config.window = WindowBounds::default();
                    state.config.save();
                    if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                        win.show_toast("已重置记忆窗口位置，下次新开窗口生效");
                    }
                    render_window(state, hwnd.0 as isize);
                }
            });
        }
        UiAction::OpenDefaultApps => {
            open_shell_target(hwnd, "ms-settings:defaultapps?registeredAppUser=LumaView");
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                        win.show_toast("请在 Windows 设置页面点击「设为默认值」");
                    }
                    render_window(state, hwnd.0 as isize);
                }
            });
        }
        UiAction::OpenConfigDir => {
            let dir = app_data_dir().to_string_lossy().into_owned();
            open_shell_target(hwnd, &dir);
        }
        UiAction::OpenChangelogWeb => {
            open_shell_target(
                hwnd,
                "https://github.com/hokaii6990-boop/LumaView/blob/main/CHANGELOG.md",
            );
        }
        UiAction::OpenRepo => {
            open_shell_target(hwnd, "https://github.com/hokaii6990-boop/LumaView");
        }
        UiAction::CheckUpdates => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    if !is_updater_configured() {
                        state.about_status = AboutUpdateStatus::Unavailable;
                        render_window(state, hwnd.0 as isize);
                        return;
                    }
                    if state.updating {
                        return;
                    }
                    state.about_status = AboutUpdateStatus::Checking;
                    let tx = state.update_tx.clone();
                    let ipc_raw = state.ipc_hwnd.0 as isize;
                    render_window(state, hwnd.0 as isize);
                    spawn_update_check(tx, ipc_raw, 0);
                }
            });
        }
        UiAction::InstallUpdate => {
            APP.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let Some(state) = borrow.as_mut() else {
                    return;
                };
                if state.restart_blocked() {
                    state.warn_all("请先完成编辑和导出，关闭剪贴板图片和对话框");
                    return;
                }
                if state.updating {
                    return;
                }
                let Some(manifest) = state.available_update.clone() else {
                    return;
                };
                state.updating = true;
                state.update_notice = Some("准备更新...".to_string());
                state.about_status = AboutUpdateStatus::Updating("准备更新...".to_string());
                let tx = state.update_tx.clone();
                let ipc_raw = state.ipc_hwnd.0 as isize;
                if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                    win.show_toast("正在安全下载并校验更新...");
                }
                render_all_windows(state);

                let worker = std::thread::Builder::new()
                    .name("lumaview-update-apply".into())
                    .spawn(move || {
                        let notify = |ev: UpdateEvent| {
                            let _ = tx.send(ev);
                            unsafe {
                                let _ = PostMessageW(
                                    Some(HWND(ipc_raw as *mut _)),
                                    crate::app::WM_APP_UPDATE_STATUS,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        };
                        let res = prepare_update(&manifest, |p| {
                            notify(UpdateEvent::Progress(format!("更新 {}%", p.percent)));
                        });
                        notify(match res {
                            Ok(update) => UpdateEvent::Prepared(update),
                            Err(err) => UpdateEvent::Failed(format!("更新失败: {err}")),
                        });
                    });
                if worker.is_err() {
                    state.updating = false;
                    state.update_notice = None;
                    state.about_status = AboutUpdateStatus::Error("无法启动更新任务".into());
                    render_all_windows(state);
                }
            });
        }
        UiAction::ToggleTheme | UiAction::SetDarkMode(_) => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    let dark = match action {
                        UiAction::SetDarkMode(dark) => dark,
                        _ => !state.config.dark_mode,
                    };
                    if dark == state.config.dark_mode {
                        render_window(state, hwnd.0 as isize);
                        return;
                    }
                    state.config.dark_mode = dark;
                    state.config.save();
                    let dwm_val: i32 = if dark { 1 } else { 0 };
                    let toast = if dark {
                        "已切换至深色主题"
                    } else {
                        "已切换至浅色主题"
                    };
                    for win in state.windows.values_mut() {
                        unsafe {
                            let _ = DwmSetWindowAttribute(
                                win.hwnd,
                                DWMWA_USE_IMMERSIVE_DARK_MODE,
                                &dwm_val as *const _ as *const _,
                                std::mem::size_of::<i32>() as u32,
                            );
                        }
                        if win.hwnd == hwnd && win.settings_tab.is_none() {
                            win.show_toast(toast);
                        }
                    }
                    render_all_windows(state);
                }
            });
        }
        UiAction::Close => unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        },
        UiAction::Minimize => unsafe {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
        },
        UiAction::Maximize => unsafe {
            if IsZoomed(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            }
            crate::app::save_window_bounds(hwnd);
        },
        UiAction::EditSave | UiAction::EditSaveOverwrite => request_save(hwnd, action),
        UiAction::OpenFile => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut()
                    && let Some(win) = state.windows.get_mut(&(hwnd.0 as isize))
                {
                    win.context_menu = None;
                }
            });
            if let Some(path) = open_file_dialog(hwnd) {
                APP.with(|cell| {
                    if let Some(state) = cell.borrow_mut().as_mut() {
                        start_load_in_state(state, hwnd, &path, true);
                        render_window(state, hwnd.0 as isize);
                    }
                });
            }
        }
        UiAction::CtxCopyImage => execute_action(hwnd, UiAction::Copy),
        UiAction::CtxCopyPath => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                        win.context_menu = None;
                        if let Some(path) = win.meta.as_ref().map(|m| m.path.clone()) {
                            let text = path.to_string_lossy().into_owned();
                            if copy_text_to_clipboard(hwnd, &text).is_ok() {
                                win.show_toast("已复制文件路径");
                            } else {
                                win.show_toast("复制路径失败");
                            }
                        }
                    }
                    render_window(state, hwnd.0 as isize);
                }
            });
        }
        UiAction::CtxRevealExplorer => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                        win.context_menu = None;
                        if let Some(path) = win.meta.as_ref().map(|m| m.path.clone())
                            && let Err(e) = reveal_in_explorer(&path)
                        {
                            win.show_toast(format!("{e}"));
                        }
                    }
                    render_window(state, hwnd.0 as isize);
                }
            });
        }
        UiAction::CtxSetWallpaper => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                        win.context_menu = None;
                        if let Some(path) = win.meta.as_ref().map(|m| m.path.clone()) {
                            match set_desktop_wallpaper(&path) {
                                Ok(()) => win.show_toast("已设为桌面壁纸"),
                                Err(e) => win.show_toast(format!("{e}")),
                            }
                        }
                    }
                    render_window(state, hwnd.0 as isize);
                }
            });
        }
        UiAction::CtxRefreshFolder => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    let cur = state.windows.get_mut(&(hwnd.0 as isize)).and_then(|w| {
                        w.context_menu = None;
                        w.meta
                            .as_ref()
                            .map(|m| m.path.clone())
                            .or_else(|| w.failed_path.clone())
                            .or_else(|| w.nav.current().map(|p| p.to_path_buf()))
                    });
                    if let Some(p) = cur {
                        let k = path_cache_key(&p);
                        state.decoded_cache.remove(&k);
                        if let Some(dir) = p.parent() {
                            crate::app::invalidate_directory(state, dir);
                        }
                        start_load_in_state(state, hwnd, &p, true);
                        if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                            win.show_toast("已刷新当前目录");
                        }
                    }
                    render_window(state, hwnd.0 as isize);
                }
            });
        }
        UiAction::Pin => {
            let pinned = APP.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let state = borrow.as_mut()?;
                let win = state.windows.get_mut(&(hwnd.0 as isize))?;
                win.context_menu = None;
                let pinned = win.toggle_pin_state();
                render_window(state, hwnd.0 as isize);
                Some(pinned)
            });
            if let Some(pinned) = pinned {
                crate::window::apply_pin_state(hwnd, pinned);
            }
        }
        UiAction::CtxRename | UiAction::CtxDeleteRecycle => {
            APP.with(|cell| {
                let key = hwnd.0 as isize;
                if let Some(state) = cell.borrow_mut().as_mut()
                    && let Some(win) = state.windows.get_mut(&key)
                {
                    win.context_menu = None;
                    if win.editor.is_none()
                        && win.settings_tab.is_none()
                        && !win.opening_editor()
                        && win.loading_path.is_none()
                        && !win.dragging_pan
                        && let Some(meta) = &win.meta
                    {
                        if action == UiAction::CtxDeleteRecycle {
                            win.show_dialog(Prompt::Recycle(meta.path.clone()));
                        } else if let Some(field) = NameField::new(&meta.path) {
                            win.show_dialog(Prompt::Rename(field));
                        } else {
                            win.show_toast("无法读取文件名");
                        }
                    }
                    render_window(state, key);
                }
            });
        }
        _ => {
            APP.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let Some(state) = borrow.as_mut() else {
                    return;
                };
                let cfg = state.config.clone();
                let mut pending_load: Option<PathBuf> = None;
                {
                    let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) else {
                        return;
                    };
                    win.context_menu = None;

                    match action {
                        UiAction::Prev => {
                            if let Some(p) = win.nav.prev().map(|p| p.to_path_buf()) {
                                pending_load = Some(p);
                            }
                        }
                        UiAction::Next => {
                            if let Some(p) = win.nav.next_image().map(|p| p.to_path_buf()) {
                                pending_load = Some(p);
                            }
                        }
                        UiAction::ZoomIn => {
                            let (left, top, right, bottom) = win.image_viewport();
                            let cx = (left + right) * 0.5;
                            let cy = (top + bottom) * 0.5;
                            win.zoom_at(1.25, cx, cy);
                            win.schedule_hq_refine();
                        }
                        UiAction::ZoomOut => {
                            let (left, top, right, bottom) = win.image_viewport();
                            let cx = (left + right) * 0.5;
                            let cy = (top + bottom) * 0.5;
                            win.zoom_at(0.8, cx, cy);
                            win.schedule_hq_refine();
                        }
                        UiAction::ZoomToggle => {
                            win.toggle_fit_or_actual(cfg.fit_small_images);
                            win.high_quality = true;
                        }
                        UiAction::RotateLeft => {
                            win.rotation_deg = (win.rotation_deg - 90).rem_euclid(360);
                            if win.fit_mode {
                                win.compute_fit_zoom(cfg.fit_small_images);
                            }
                        }
                        UiAction::RotateRight => {
                            win.rotation_deg = (win.rotation_deg + 90).rem_euclid(360);
                            if win.fit_mode {
                                win.compute_fit_zoom(cfg.fit_small_images);
                            }
                        }
                        UiAction::FlipH => {
                            win.flip_h = !win.flip_h;
                        }
                        UiAction::CopyAndReturn => {
                            win.output(crate::edit_jobs::OutputTarget::CopyAndReturn)
                        }
                        UiAction::Copy => {
                            if win.editor.is_some() {
                                win.output(crate::edit_jobs::OutputTarget::Clipboard)
                            } else {
                                win.copy_view();
                            }
                        }
                        UiAction::EnterEdit => win.enter_edit_mode(),
                        UiAction::EditJpegQuality => {
                            let new_q = win.editor.as_mut().map(|ed| {
                                ed.jpeg_quality = match ed.jpeg_quality {
                                    0..=84 => 92,
                                    85..=95 => 100,
                                    _ => 80,
                                };
                                ed.jpeg_quality
                            });
                            if let Some(q) = new_q {
                                win.show_toast(format!("JPEG 导出质量: {q}%"));
                            }
                        }
                        _ => {
                            if let Some(ed) = win.editor.as_mut() {
                                ed.action(action);
                                if ed.frame_dirty {
                                    win.compute_fit_zoom(cfg.fit_small_images)
                                }
                            }
                            win.sync_caret_blink();
                        }
                    }
                }
                if let Some(p) = pending_load {
                    start_load_in_state(state, hwnd, &p, false);
                }
                if matches!(
                    action,
                    UiAction::ZoomIn | UiAction::ZoomOut | UiAction::ZoomToggle
                ) {
                    crate::review::sync(state, hwnd.0 as isize);
                }
                if action == UiAction::EnterEdit {
                    ensure_visible_thumbs(state, hwnd);
                }
                render_window(state, hwnd.0 as isize);
            });
            crate::app::refresh_cursor(hwnd);
        }
    }
}
