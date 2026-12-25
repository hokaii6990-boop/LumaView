use crate::decode_pool::{
    BackgroundResult, DIR_CACHE_TTL_SECS, DecodeJob, DecodePool, DecodedCache, LoadedEvent,
    MAX_DECODED_CACHE_BYTES, MAX_THUMB_CACHE_ENTRIES, WM_APP_IMAGE_LOADED, WM_APP_NAV_READY,
    WM_APP_PREFETCH_DONE, WM_APP_THUMB_DONE, path_cache_key,
};
use crate::directory;
use crate::gpu::SharedGpu;
use crate::input;
use crate::settings_ui::AboutUpdateStatus;
use crate::ui::UiAction;
use crate::window::{
    TIMER_ANIM_FRAME, TIMER_CARET_BLINK, TIMER_HIDE_CHROME, TIMER_HIDE_TOAST, TIMER_HQ_SETTLE,
    TIMER_LOAD_HINT, TIMER_WHEEL, ViewerWindow,
};
use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, Sender, unbounded};
use lumaview_core::updater::{
    UpdateCheckResult, UpdateManifest, check_for_updates, is_updater_configured,
};
use lumaview_core::{
    AppConfig, IpcCommand, PrimaryLock, WindowBounds, start_ipc_server, stop_ipc_server,
};
use lumaview_editor::render_preview_base_bgra;
use lumaview_image::{DecodedImage, FolderNav};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Relaxed},
};
use std::time::Instant;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    ScreenToClient, ValidateRect,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_MENU, VK_SPACE};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, GetClientRect, GetCursorPos, GetMessageW, GetWindowRect, HTBOTTOM,
    HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT,
    HTTOPRIGHT, HWND_MESSAGE, IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IDC_SIZEALL, IDC_SIZENESW,
    IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, IsIconic, IsZoomed, KillTimer, LoadCursorW, LoadIconW,
    MINMAXINFO, MSG, PostMessageW, PostQuitMessage, RegisterClassExW, SW_SHOW, SW_SHOWMAXIMIZED,
    SWP_FRAMECHANGED, SetCursor, SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage,
    WM_APP, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_DROPFILES, WM_ERASEBKGND,
    WM_EXITSIZEMOVE, WM_GETMINMAXINFO, WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_KEYUP,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCCALCSIZE, WM_NCHITTEST, WM_NCMOUSEMOVE, WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SETCURSOR, WM_SIZE, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WM_XBUTTONDOWN, WNDCLASSEXW,
    WS_EX_APPWINDOW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};
use windows::core::{HSTRING, PCWSTR, w};

const VIEWER_CLASS: PCWSTR = w!("LumaViewWindowClass");
const IPC_CLASS: PCWSTR = w!("LumaViewIpcHostClass");

const WM_APP_IPC_OPEN: u32 = WM_APP + 1;
pub const WM_APP_UPDATE_STATUS: u32 = WM_APP + 2;
const WM_MOUSELEAVE: u32 = 0x02A3;

pub enum UpdateEvent {
    Checking,
    UpToDate,
    Available(UpdateManifest),
    Progress(String),
    Prepared(lumaview_core::updater::PreparedUpdate),
    Failed(String),
}

pub struct AppState {
    pub gpu: SharedGpu,
    pub config: AppConfig,
    pub windows: HashMap<isize, ViewerWindow>,
    pub ipc_rx: Receiver<IpcCommand>,
    pub ipc_hwnd: HWND,
    pub hinstance: HINSTANCE,
    pub update_rx: Receiver<UpdateEvent>,
    pub update_tx: Sender<UpdateEvent>,
    pub available_update: Option<UpdateManifest>,
    pub update_notice: Option<String>,
    pub about_status: AboutUpdateStatus,
    pub updating: bool,
    pub pending_relaunch: Option<(lumaview_core::updater::CommittedUpdate, Vec<PathBuf>)>,
    ticket: u64,
    pub decode_pool: DecodePool,
    pub loaded_rx: Receiver<LoadedEvent>,
    nav_tx: Sender<directory::Ready>,
    nav_rx: Receiver<directory::Ready>,
    pub prefetch_rx: Receiver<BackgroundResult>,
    pub thumb_rx: Receiver<BackgroundResult>,
    pub decoded_cache: DecodedCache,
    pub thumb_cache: VecDeque<(String, Arc<DecodedImage>)>,
    pub thumb_in_flight: HashMap<String, u64>,
    dir_cache: HashMap<String, directory::View>,
    dir_scanning: HashMap<String, Arc<AtomicBool>>,
    pub prefetch_in_flight: HashMap<String, u64>,
}

impl AppState {
    pub fn restart_blocked(&self) -> bool {
        self.windows.values().any(|w| {
            w.pasted.is_some()
                || w.output_busy()
                || w.opening_editor()
                || w.dialog.is_some()
                || w.editor.as_ref().is_some_and(|e| e.modified())
        })
    }
    fn update_failed(&mut self, err: String) {
        self.updating = false;
        self.update_notice = self
            .available_update
            .as_ref()
            .map(|m| format!("新版 v{}", m.version));
        self.about_status = AboutUpdateStatus::Error(err.clone());
        for w in self.windows.values_mut() {
            w.show_toast(&err);
        }
    }

    pub fn warn_all(&mut self, text: &str) {
        for w in self.windows.values_mut() {
            w.show_toast(text);
        }
        render_all_windows(self);
    }
}

thread_local! {
    pub static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

pub fn render_window(state: &mut AppState, hwnd_raw: isize) {
    let ok = if let Some(win) = state.windows.get_mut(&hwnd_raw) {
        if let Some(ed) = win.editor.as_mut()
            && ed.prefs_changed
            && ed.dragging.is_none()
            && ed.typing.is_none()
        {
            ed.prefs_changed = false;
            state.config.editor = ed.prefs.clone();
            state.config.save();
        }
        win.render(
            &state.gpu,
            &state.config,
            state.update_notice.as_deref(),
            &state.about_status,
        )
    } else {
        true
    };
    if !ok {
        recover_gpu_device(state);
    }
}

pub fn render_all_windows(state: &mut AppState) {
    let keys: Vec<isize> = state.windows.keys().copied().collect();
    let mut need_recover = false;
    for k in keys {
        if let Some(win) = state.windows.get_mut(&k)
            && !win.render(
                &state.gpu,
                &state.config,
                state.update_notice.as_deref(),
                &state.about_status,
            )
        {
            need_recover = true;
            break;
        }
    }
    if need_recover {
        recover_gpu_device(state);
    }
}

/// Automatically recovers from D3D11/DXGI GPU device loss (driver reset, sleep/wake, RDP).
fn recover_gpu_device(state: &mut AppState) {
    if state.gpu.recreate().is_err() {
        return;
    }
    let keys: Vec<isize> = state.windows.keys().copied().collect();
    let mut reload_list: Vec<(HWND, PathBuf)> = Vec::new();

    for k in keys {
        if let Some(win) = state.windows.get_mut(&k) {
            win.thumb_bmps.clear();
            if win.surface.rebuild(&state.gpu).is_err() {
                continue;
            }
            if let Some(ed) = win.editor.as_mut() {
                *ed.cache.get_mut() = Default::default();
                let preview = render_preview_base_bgra(ed);
                let _ = win.surface.upload_image(ed.width, ed.height, &preview);
            } else if let Some(meta) = win.meta.as_ref() {
                let key = path_cache_key(&meta.path);
                if let Some(cached) = win.pasted.clone().or_else(|| state.decoded_cache.get(&key)) {
                    let _ = win.surface.upload_image(
                        cached.meta.width,
                        cached.meta.height,
                        cached.pixels(),
                    );
                } else {
                    reload_list.push((win.hwnd, meta.path.clone()));
                }
            }
            let _ = win.render(
                &state.gpu,
                &state.config,
                state.update_notice.as_deref(),
                &state.about_status,
            );
        }
    }

    for (hwnd, path) in reload_list {
        start_load_in_state(state, hwnd, &path, false);
    }
}

fn find_thumb_in_cache(state: &AppState, key: &str) -> Option<Arc<DecodedImage>> {
    state
        .thumb_cache
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| Arc::clone(v))
}

fn insert_thumb_cache(state: &mut AppState, key: String, img: Arc<DecodedImage>) {
    if let Some(pos) = state.thumb_cache.iter().position(|(k, _)| k == &key) {
        state.thumb_cache.remove(pos);
    }
    while state.thumb_cache.len() >= MAX_THUMB_CACHE_ENTRIES {
        state.thumb_cache.pop_front();
    }
    state.thumb_cache.push_back((key, img));
}

fn queue_thumb(state: &mut AppState, path: PathBuf, source: Option<Arc<DecodedImage>>) {
    let key = path_cache_key(&path);
    if let std::collections::hash_map::Entry::Vacant(entry) = state.thumb_in_flight.entry(key) {
        state.ticket += 1;
        entry.insert(state.ticket);
        state
            .decode_pool
            .enqueue_thumb(path, state.ticket, state.config.enable_icc, source);
    }
}

// A visible neighbor being prefetched gets its thumbnail from that same
// decode. If the prefetch failed, fall back to the regular thumbnail path.
fn offer_thumb(state: &mut AppState, path: &Path, image: Option<&Arc<DecodedImage>>) {
    if !state.config.show_filmstrip {
        return;
    }
    let key = path_cache_key(path);
    if state.thumb_in_flight.contains_key(&key) || find_thumb_in_cache(state, &key).is_some() {
        return;
    }
    if state.windows.values().any(|w| {
        w.filmstrip_visible
            && !w.thumb_bmps.contains_key(&key)
            && w.visible_filmstrip_range()
                .iter()
                .any(|(_, p)| path_cache_key(p) == key)
    }) {
        queue_thumb(state, path.to_owned(), image.cloned());
    }
}

pub fn ensure_visible_thumbs(state: &mut AppState, hwnd: HWND) {
    let hwnd_raw = hwnd.0 as isize;
    if let Some(win) = state.windows.get_mut(&hwnd_raw) {
        win.sync_layout(&state.config);
        if !win.filmstrip_visible {
            win.thumb_bmps.clear();
            return;
        }
    } else {
        return;
    }
    let visible = match state.windows.get(&hwnd_raw) {
        Some(w) => w.visible_filmstrip_range(),
        None => return,
    };

    let visible_keys: HashSet<String> = visible.iter().map(|(_, p)| path_cache_key(p)).collect();
    if let Some(win) = state.windows.get_mut(&hwnd_raw) {
        win.thumb_bmps.retain(|k, _| visible_keys.contains(k));
    }

    for (_, path) in visible {
        let key = path_cache_key(&path);
        let already_gpu = state
            .windows
            .get(&hwnd_raw)
            .is_some_and(|w| w.thumb_bmps.contains_key(&key));
        if already_gpu {
            continue;
        }
        if let Some(cached) = find_thumb_in_cache(state, &key) {
            if let Some(win) = state.windows.get_mut(&hwnd_raw)
                && let Ok((bmp, sz)) = win.surface.create_gpu_bitmap(
                    cached.meta.width,
                    cached.meta.height,
                    cached.pixels(),
                )
            {
                win.thumb_bmps.insert(key, (bmp, sz));
            }
        } else if state.windows[&hwnd_raw].loading_path.is_none()
            && !state.prefetch_in_flight.contains_key(&key)
            && !state.thumb_in_flight.contains_key(&key)
        {
            let cached = state.decoded_cache.get(&key);
            queue_thumb(state, path, cached);
        }
    }
}

fn prefetch_paths(win: &ViewerWindow) -> [Option<PathBuf>; 2] {
    let Some(meta) = &win.meta else {
        return [None, None];
    };
    if win.loading_path.is_some() {
        return [None, None];
    }
    let bytes = (meta.width as usize)
        .saturating_mul(meta.height as usize)
        .saturating_mul(4);
    neighbor_candidates(&win.nav, bytes)
}

fn neighbor_candidates(nav: &FolderNav, bytes: usize) -> [Option<PathBuf>; 2] {
    let (next, prev) = nav.neighbor_paths();
    // Estimate neighboring resolutions from the current photo. Two large
    // neighbors would compete for the only available cache slot.
    if bytes > MAX_DECODED_CACHE_BYTES {
        [None, None]
    } else if bytes > MAX_DECODED_CACHE_BYTES / 2 {
        [
            if nav.prefers_previous() {
                prev.or(next)
            } else {
                next
            },
            None,
        ]
    } else {
        [next, prev]
    }
}

#[test]
fn prefetch_follows_navigation_when_only_one_image_fits() {
    let files = ["a.jpg", "b.jpg", "c.jpg"].map(PathBuf::from);
    let mut nav = FolderNav::from_sorted_files(files.to_vec(), &files[0]);
    let one = MAX_DECODED_CACHE_BYTES;
    assert_eq!(
        neighbor_candidates(&nav, one),
        [Some(files[1].clone()), None]
    );
    nav.prev();
    assert_eq!(
        neighbor_candidates(&nav, one),
        [Some(files[1].clone()), None]
    );
    nav.next_image();
    assert_eq!(
        neighbor_candidates(&nav, one),
        [Some(files[1].clone()), None]
    );
    nav.set_index(2);
    nav.set_index(1);
    assert_eq!(
        neighbor_candidates(&nav, one),
        [Some(files[0].clone()), None]
    );
    assert_eq!(
        neighbor_candidates(&nav, one / 2),
        [Some(files[2].clone()), Some(files[0].clone())]
    );
    assert_eq!(neighbor_candidates(&nav, one + 1), [None, None]);
    nav.remove_current();
    assert!(neighbor_candidates(&nav, one)[0].is_some());
}

fn prune_background(state: &mut AppState) {
    let mut thumbs = HashSet::new();
    let mut neighbors = HashSet::new();
    for w in state.windows.values() {
        if w.filmstrip_visible {
            thumbs.extend(
                w.visible_filmstrip_range()
                    .iter()
                    .map(|(_, p)| path_cache_key(p)),
            );
        }
        neighbors.extend(
            prefetch_paths(w)
                .into_iter()
                .flatten()
                .map(|p| path_cache_key(&p)),
        );
    }
    state
        .prefetch_in_flight
        .retain(|k, _| neighbors.contains(k));
    state.thumb_in_flight.retain(|k, _| thumbs.contains(k));
    state.decode_pool.prune(&thumbs, &neighbors);
}

pub fn schedule_neighbor_prefetch_in_state(state: &mut AppState, hwnd: HWND) {
    let candidates = state
        .windows
        .get(&(hwnd.0 as isize))
        .map(prefetch_paths)
        .unwrap_or_default();
    let enable_icc = state.config.enable_icc;
    prune_background(state);
    for candidate in candidates.into_iter().flatten() {
        let key = path_cache_key(&candidate);
        if state.decoded_cache.get(&key).is_some() || state.prefetch_in_flight.contains_key(&key) {
            continue;
        }
        state.ticket += 1;
        state.prefetch_in_flight.insert(key, state.ticket);
        state.decode_pool.enqueue(
            DecodeJob {
                hwnd_raw: 0,
                load_gen: state.ticket,
                path: candidate,
                prefetch: true,
                enable_icc,
                cached: None,
            },
            None,
        );
    }
}

// Don't keep reading EXIF or retaining a potentially large index after leaving a folder.
fn prune_directories(state: &mut AppState) {
    let active: HashSet<_> = state
        .windows
        .values()
        .filter_map(|w| w.nav.current()?.parent())
        .map(path_cache_key)
        .collect();
    state.dir_scanning.retain(|key, token| {
        if active.contains(key) {
            return true;
        }
        token.store(true, Relaxed);
        false
    });
    state.dir_cache.retain(|key, _| active.contains(key));
}

pub fn invalidate_directory(state: &mut AppState, dir: &Path) {
    let key = path_cache_key(dir);
    state.dir_cache.remove(&key);
    if let Some(token) = state.dir_scanning.remove(&key) {
        token.store(true, Relaxed);
    }
}

fn request_directory(state: &mut AppState, dir: &Path) {
    let key = path_cache_key(dir);
    if let Some(old) = state.dir_scanning.remove(&key) {
        old.store(true, Relaxed);
    }
    match directory::start(
        dir.to_owned(),
        state.dir_cache.get(&key),
        state.config.folder_sort,
        state.nav_tx.clone(),
        state.ipc_hwnd.0 as isize,
    ) {
        Ok(token) => {
            for w in state.windows.values_mut() {
                if w.nav
                    .current()
                    .and_then(Path::parent)
                    .map(path_cache_key)
                    .as_ref()
                    == Some(&key)
                {
                    w.sorting = true;
                }
            }
            state.dir_scanning.insert(key, token);
        }
        Err(_) => state.warn_all("无法启动目录排序任务"),
    }
}

pub fn change_sort(state: &mut AppState, sort: lumaview_core::config::FolderSort) {
    if sort != state.config.folder_sort {
        state.config.folder_sort = sort;
        state.config.save();
        let dirs: HashMap<_, _> = state
            .windows
            .values()
            .filter_map(|w| w.nav.current()?.parent())
            .map(|dir| (path_cache_key(dir), dir.to_owned()))
            .collect();
        for dir in dirs.values() {
            request_directory(state, dir);
        }
    }
    render_all_windows(state);
}

fn apply_directory(state: &mut AppState, event: directory::Ready) {
    let directory::Ready {
        key,
        view,
        cancel,
        complete,
    } = event;
    if cancel.load(Relaxed) {
        return;
    }
    if complete {
        state.dir_scanning.remove(&key);
    }
    let mut touched = Vec::new();
    for (&raw, win) in &mut state.windows {
        if let Some(cur) = win.nav.current()
            && cur.parent().map(path_cache_key).as_ref() == Some(&key)
        {
            win.sorting = !complete;
            if let Some(nav) = view.select(cur) {
                win.nav = nav;
                win.center_current_in_filmstrip();
            }
            if matches!(
                win.hovered,
                UiAction::SelectFilmstrip(_) | UiAction::FilmstripName(_)
            ) {
                win.hovered = UiAction::None;
            }
            touched.push(raw);
        }
    }
    state.dir_cache.insert(key, view);
    for raw in touched {
        let hwnd = HWND(raw as *mut _);
        schedule_neighbor_prefetch_in_state(state, hwnd);
        ensure_visible_thumbs(state, hwnd);
        render_window(state, raw);
    }
}

pub fn saved_file(state: &mut AppState, source: isize, path: &Path) {
    invalidate_file(state, path);
    let target = path_cache_key(path);
    let mut reload = vec![];
    for (&key, w) in &mut state.windows {
        if key == source {
            continue;
        }
        let current = w
            .loading_path
            .as_ref()
            .or_else(|| w.meta.as_ref().map(|m| &m.path));
        if current.is_some_and(|p| path_cache_key(p) == target) {
            if w.editor.is_some() || w.opening_editor() || w.dialog.is_some() || w.output_busy() {
                w.show_toast("文件已在其他窗口保存，请另存当前修改");
            } else {
                reload.push(w.hwnd);
            }
        }
    }
    for hwnd in reload {
        start_load_in_state(state, hwnd, path, true);
    }
    render_all_windows(state);
}

fn invalidate_pixels(state: &mut AppState, path: &Path) {
    let key = path_cache_key(path);
    state.decoded_cache.remove(&key);
    state.thumb_cache.retain(|(k, _)| k != &key);
    state.prefetch_in_flight.remove(&key);
    state.thumb_in_flight.remove(&key);
    for win in state.windows.values_mut() {
        win.thumb_bmps.remove(&key);
    }
}

fn invalidate_file(state: &mut AppState, path: &Path) {
    invalidate_pixels(state, path);
    if let Some(dir) = path.parent() {
        let key = path_cache_key(dir);
        let refresh = state.dir_scanning.contains_key(&key)
            || (state.config.folder_sort != Default::default()
                && state.windows.values().any(|w| {
                    w.nav
                        .current()
                        .and_then(Path::parent)
                        .map(path_cache_key)
                        .as_ref()
                        == Some(&key)
                }));
        if refresh {
            if let Some(view) = state.dir_cache.get_mut(&key) {
                view.dirty = true;
            }
            request_directory(state, dir);
        } else {
            invalidate_directory(state, dir);
        }
    }
}

/// A rename doesn't change pixels. Keep zoom, transforms and animation position.
pub fn file_renamed(state: &mut AppState, old: &Path, new: &Path) {
    invalidate_pixels(state, old);
    invalidate_file(state, new);
    let dir = old.parent().map(path_cache_key);
    let mut touched = Vec::new();
    for win in state.windows.values_mut() {
        let same_photo = win
            .meta
            .as_ref()
            .is_some_and(|m| m.path.as_os_str().eq_ignore_ascii_case(old.as_os_str()));
        if !same_photo && win.nav.current().and_then(Path::parent).map(path_cache_key) != dir {
            continue;
        }
        if state.config.folder_sort == Default::default() && !win.sorting {
            win.nav.rename(old, new);
        } else {
            // Keep the current order until the background sort has the new metadata.
            win.nav.rename_in_place(old, new);
        }
        if same_photo
            && win.loading_path.is_none()
            && let Some(meta) = &mut win.meta
        {
            meta.path = new.to_owned();
            meta.file_name = new
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let title = format!("{} - LumaView", meta.file_name);
            unsafe {
                let _ = SetWindowTextW(win.hwnd, &HSTRING::from(title));
            }
        }
        touched.push(win.hwnd);
    }
    for hwnd in touched {
        ensure_visible_thumbs(state, hwnd);
        schedule_neighbor_prefetch_in_state(state, hwnd);
        render_window(state, hwnd.0 as isize);
    }
}

pub fn file_recycled(state: &mut AppState, path: &Path) {
    invalidate_file(state, path);
    let dir = path.parent().map(path_cache_key);
    let mut touched = Vec::new();
    for win in state.windows.values_mut() {
        if win.nav.current().and_then(Path::parent).map(path_cache_key) != dir
            || !win.nav.remove_path(path)
        {
            continue;
        }
        let mut next = None;
        if win.loading_path.is_none()
            && win
                .meta
                .as_ref()
                .is_some_and(|m| m.path.as_os_str().eq_ignore_ascii_case(path.as_os_str()))
        {
            win.show_toast("已移至回收站");
            next = win.nav.current().map(Path::to_owned);
            if next.is_none() {
                win.surface.clear_image();
                win.meta = None;
                win.stop_animation();
                win.clear_animation();
                unsafe {
                    let _ = SetWindowTextW(win.hwnd, w!("LumaView"));
                }
            }
        }
        touched.push((win.hwnd, next));
    }
    for (hwnd, next) in touched {
        if let Some(next) = next {
            start_load_in_state(state, hwnd, &next, false);
        } else {
            ensure_visible_thumbs(state, hwnd);
        }
        render_window(state, hwnd.0 as isize);
    }
}

pub fn start_load_in_state(state: &mut AppState, hwnd: HWND, path: &Path, rebuild_nav: bool) {
    let hwnd_raw = hwnd.0 as isize;
    let load_gen = {
        let Some(win) = state.windows.get_mut(&hwnd_raw) else {
            return;
        };
        win.pasted = None;
        win.clear_animation();
        state.ticket += 1;
        win.load_gen = state.ticket;
        win.error_msg = None;
        win.context_menu = None;
        win.sort_menu = false;
        win.dialog = None;
        win.pixel_probe = None;
        win.rotation_deg = 0;
        win.flip_h = false;
        win.flip_v = false;
        win.pan_x = 0.0;
        win.pan_y = 0.0;
        win.fit_mode = true;
        win.high_quality = true;
        win.editor = None;
        win.jobs = Default::default();
        win.dragging_slider = None;

        win.sliders.clear();
        win.load_gen
    };

    state.decode_pool.set_window_gen(hwnd_raw, load_gen);

    if rebuild_nav {
        let Some(win) = state.windows.get_mut(&hwnd_raw) else {
            return;
        };
        win.nav = FolderNav::single(path);
        win.sorting = false;
        if let Some(dir) = path.parent() {
            let key = path_cache_key(dir);
            win.sorting = state.dir_scanning.contains_key(&key);
            let cached = state.dir_cache.get(&key).filter(|v| {
                !v.dirty
                    && (v.scanned.elapsed().as_secs() < DIR_CACHE_TTL_SECS
                        || state.dir_scanning.contains_key(&key))
            });
            let selected = cached.and_then(|v| v.select(path));
            let missing = selected.is_none();
            if let Some(nav) = selected {
                win.nav = nav;
            }
            if !state.dir_scanning.contains_key(&key) {
                if missing {
                    invalidate_directory(state, dir);
                    request_directory(state, dir);
                } else if cached.is_some_and(|v| v.sort != state.config.folder_sort) {
                    request_directory(state, dir);
                }
            }
        }
        prune_directories(state);
    }

    let key = path_cache_key(path);
    let pending = state.prefetch_in_flight.remove(&key);
    let cached = if rebuild_nav {
        // Explicit opens always read a fresh copy even when timestamps are preserved.
        state.decoded_cache.remove(&key);
        state.thumb_in_flight.remove(&key);
        state.thumb_cache.retain(|(k, _)| k != &key);
        for w in state.windows.values_mut() {
            w.thumb_bmps.remove(&key);
        }
        None
    } else {
        state.decoded_cache.get(&key)
    };
    let promote = if rebuild_nav { None } else { pending };
    prune_background(state);

    if let Some(win) = state.windows.get_mut(&hwnd_raw) {
        if rebuild_nav {
            win.center_current_in_filmstrip();
        } else {
            win.ensure_current_in_filmstrip();
        }
        win.begin_load(path);
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("LumaView");
        let title = format!("{fname} (加载中) - LumaView");
        unsafe {
            let _ = SetWindowTextW(win.hwnd, &HSTRING::from(title));
        }
    }

    state.decode_pool.enqueue(
        DecodeJob {
            hwnd_raw,
            load_gen,
            path: path.to_path_buf(),
            prefetch: false,
            enable_icc: state.config.enable_icc,
            cached,
        },
        promote,
    );
    ensure_visible_thumbs(state, hwnd);
}

pub fn spawn_update_check(tx: Sender<UpdateEvent>, ipc_hwnd_raw: isize, delay_ms: u64) {
    if !is_updater_configured() {
        return;
    }
    std::thread::Builder::new()
        .name("lumaview-update-check".into())
        .spawn(move || {
            if delay_ms > 0 {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            } else {
                let _ = tx.send(UpdateEvent::Checking);
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(ipc_hwnd_raw as *mut _)),
                        WM_APP_UPDATE_STATUS,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
            let ev = match check_for_updates() {
                Ok(UpdateCheckResult::Available(manifest)) => UpdateEvent::Available(manifest),
                Ok(UpdateCheckResult::UpToDate { .. }) => {
                    if delay_ms > 0 {
                        return;
                    }
                    UpdateEvent::UpToDate
                }
                Ok(UpdateCheckResult::NotConfigured) => return,
                Err(err) => {
                    if delay_ms > 0 {
                        return;
                    }
                    UpdateEvent::Failed(format!("{err}"))
                }
            };
            let _ = tx.send(ev);
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(ipc_hwnd_raw as *mut _)),
                    WM_APP_UPDATE_STATUS,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        })
        .ok();
}

pub fn run_app(initial_paths: Vec<PathBuf>, primary_lock: PrimaryLock) -> Result<()> {
    let hinstance: HINSTANCE = unsafe { GetModuleHandleW(None)?.into() };
    register_window_classes(hinstance)?;

    let (ipc_tx, ipc_rx): (Sender<IpcCommand>, Receiver<IpcCommand>) = unbounded();
    let ipc_hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            IPC_CLASS,
            w!("LumaViewIpcHost"),
            Default::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinstance),
            None,
        )?
    };

    let ipc_hwnd_raw = ipc_hwnd.0 as isize;
    start_ipc_server(move |cmd| {
        if ipc_tx.send(cmd).is_ok() {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(ipc_hwnd_raw as *mut _)),
                    WM_APP_IPC_OPEN,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    });

    init_state(hinstance, ipc_hwnd, ipc_rx, AppConfig::load())?;

    if initial_paths.is_empty() {
        spawn_viewer_window(None)?;
    } else {
        for p in initial_paths {
            spawn_viewer_window(Some(p))?;
        }
    }

    // Retain the previous executable until GPU initialization and first window succeed.
    lumaview_core::updater::cleanup_old_update_backups();
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    let pending_relaunch = APP.with(|cell| {
        let mut slot = cell.borrow_mut();
        let pending = slot.as_mut().and_then(|state| {
            state.config.save();
            unsafe {
                let _ = DestroyWindow(state.ipc_hwnd);
            }
            state.pending_relaunch.take()
        });
        *slot = None;
        pending
    });

    stop_ipc_server();
    drop(primary_lock);

    if let Some((committed, paths)) = pending_relaunch {
        committed.relaunch(&paths)?;
    }

    Ok(())
}

pub(crate) fn init_state(
    hinstance: HINSTANCE,
    ipc_hwnd: HWND,
    ipc_rx: Receiver<IpcCommand>,
    config: AppConfig,
) -> Result<()> {
    let ipc_hwnd_raw = ipc_hwnd.0 as isize;
    let gpu = SharedGpu::new().context("初始化共享 Direct3D11/Direct2D 失败")?;
    let (update_tx, update_rx) = unbounded();
    let (loaded_tx, loaded_rx) = crossbeam_channel::bounded(2);
    let (nav_tx, nav_rx) = unbounded();
    let (prefetch_tx, prefetch_rx) = crossbeam_channel::bounded(2);
    let (thumb_tx, thumb_rx) = crossbeam_channel::bounded(16);
    let decode_pool = DecodePool::new(ipc_hwnd_raw, loaded_tx, prefetch_tx, thumb_tx);

    if config.auto_check_updates {
        spawn_update_check(update_tx.clone(), ipc_hwnd_raw, 1200);
    }

    APP.with(|cell| {
        *cell.borrow_mut() = Some(AppState {
            gpu,
            config,
            windows: HashMap::new(),
            ipc_rx,
            ipc_hwnd,
            hinstance,
            update_rx,
            update_tx,
            available_update: None,
            update_notice: None,
            about_status: AboutUpdateStatus::Idle,
            updating: false,
            pending_relaunch: None,
            ticket: 0,
            decode_pool,
            loaded_rx,
            nav_tx,
            nav_rx,
            prefetch_rx,
            thumb_rx,
            decoded_cache: DecodedCache::default(),
            thumb_cache: VecDeque::new(),
            thumb_in_flight: HashMap::new(),
            dir_cache: HashMap::new(),
            dir_scanning: HashMap::new(),
            prefetch_in_flight: HashMap::new(),
        });
    });
    Ok(())
}

fn register_window_classes(hinstance: HINSTANCE) -> Result<()> {
    unsafe {
        let bg_brush = CreateSolidBrush(COLORREF(0x00F7_F4F2));
        let cursor = LoadCursorW(None, IDC_ARROW)?;
        let app_icon =
            LoadIconW(Some(hinstance), PCWSTR(std::ptr::without_provenance(1))).unwrap_or_default();

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(viewer_wnd_proc),
            hInstance: hinstance,
            hIcon: app_icon,
            hIconSm: app_icon,
            hCursor: cursor,
            hbrBackground: bg_brush,
            lpszClassName: VIEWER_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            anyhow::bail!("RegisterClassExW(VIEWER_CLASS) failed");
        }

        let ipc_wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(ipc_wnd_proc),
            hInstance: hinstance,
            lpszClassName: IPC_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&ipc_wc) == 0 {
            anyhow::bail!("RegisterClassExW(IPC_CLASS) failed");
        }
    }
    Ok(())
}

pub fn spawn_viewer_window(path: Option<PathBuf>) -> Result<HWND> {
    let (hinstance, bounds, dark_mode) = APP.with(|cell| -> Result<_> {
        let borrow = cell.borrow();
        let state = borrow.as_ref().context("应用状态未初始化")?;
        let bounds = if state.config.remember_window_bounds {
            state.config.window.clamp_to_visible_monitor()
        } else {
            WindowBounds::default().clamp_to_visible_monitor()
        };
        Ok((state.hinstance, bounds, state.config.dark_mode))
    })?;

    let style = WS_POPUP | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU;
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_APPWINDOW,
            VIEWER_CLASS,
            w!("LumaView"),
            style,
            bounds.left,
            bounds.top,
            bounds.width,
            bounds.height,
            None,
            None,
            Some(hinstance),
            None,
        )?
    };

    unsafe {
        let dark: i32 = if dark_mode { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const _,
            std::mem::size_of::<i32>() as u32,
        );
        let corner: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        windows::Win32::UI::Shell::DragAcceptFiles(hwnd, true);
    }

    let mut cr = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut cr);
    }
    let cw = (cr.right - cr.left).max(1) as u32;
    let ch = (cr.bottom - cr.top).max(1) as u32;
    let dpi_scale = window_dpi_scale(hwnd);

    APP.with(|cell| -> Result<()> {
        let mut borrow = cell.borrow_mut();
        let state = borrow.as_mut().context("应用状态未初始化")?;
        let mut win = ViewerWindow::new(&state.gpu, hwnd, cw, ch, dpi_scale)?;
        win.reset_chrome_timer();
        state.windows.insert(hwnd.0 as isize, win);
        if let Some(p) = path.as_deref() {
            start_load_in_state(state, hwnd, p, true);
        }
        Ok(())
    })?;

    unsafe {
        let show_cmd = if bounds.maximized {
            SW_SHOWMAXIMIZED
        } else {
            SW_SHOW
        };
        let _ = ShowWindow(hwnd, show_cmd);
    }

    APP.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut() {
            let need_paint = state
                .windows
                .get(&(hwnd.0 as isize))
                .is_some_and(|w| !w.has_painted);
            if need_paint {
                render_window(state, hwnd.0 as isize);
            }
            unsafe {
                let _ = ValidateRect(Some(hwnd), None);
            }
        }
    });

    Ok(hwnd)
}

pub fn window_dpi_scale(hwnd: HWND) -> f32 {
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        if dpi == 0 {
            1.0
        } else {
            (dpi as f32 / 96.0).clamp(1.0, 4.0)
        }
    }
}

pub fn apply_cursor(hwnd: HWND) -> bool {
    use crate::studio::CursorKind;
    let mut pt = POINT::default();
    let (alt_held, space_held) = unsafe {
        let _ = GetCursorPos(&mut pt);
        let _ = ScreenToClient(hwnd, &mut pt);
        (
            GetKeyState(VK_MENU.0 as i32) < 0,
            GetKeyState(VK_SPACE.0 as i32) < 0,
        )
    };
    let kind = APP.with(|cell| {
        cell.try_borrow()
            .ok()
            .and_then(|b| {
                b.as_ref()
                    .and_then(|s| s.windows.get(&(hwnd.0 as isize)))
                    .map(|w| w.resolve_cursor(pt.x as f32, pt.y as f32, alt_held, space_held))
            })
            .unwrap_or(CursorKind::Arrow)
    });
    let cursor_id = match kind {
        CursorKind::Arrow => IDC_ARROW,
        CursorKind::Hand => IDC_HAND,
        CursorKind::Cross => IDC_CROSS,
        CursorKind::IBeam => IDC_IBEAM,
        CursorKind::Move => IDC_SIZEALL,
        CursorKind::SizeNS => IDC_SIZENS,
        CursorKind::SizeWE => IDC_SIZEWE,
        CursorKind::SizeNWSE => IDC_SIZENWSE,
        CursorKind::SizeNESW => IDC_SIZENESW,
    };
    unsafe {
        if let Ok(c) = LoadCursorW(None, cursor_id) {
            SetCursor(Some(c));
            return true;
        }
    }
    false
}

pub fn refresh_cursor(hwnd: HWND) {
    let mut pt = POINT::default();
    let mut rc = RECT::default();
    unsafe {
        if GetCursorPos(&mut pt).is_err()
            || !ScreenToClient(hwnd, &mut pt).as_bool()
            || GetClientRect(hwnd, &mut rc).is_err()
        {
            return;
        }
    }
    if pt.x >= rc.left && pt.x < rc.right && pt.y >= rc.top && pt.y < rc.bottom {
        let _ = apply_cursor(hwnd);
    }
}

pub fn save_window_bounds(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            return;
        }
        let maximized = IsZoomed(hwnd).as_bool();
        let mut rc = RECT::default();
        if GetWindowRect(hwnd, &mut rc).is_err() {
            return;
        }
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        if w < 200 || h < 150 {
            return;
        }
        APP.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                if !state.config.remember_window_bounds
                    || state
                        .windows
                        .get(&(hwnd.0 as isize))
                        .is_some_and(|w| w.fullscreen)
                {
                    return;
                }
                if maximized {
                    state.config.window.maximized = true;
                } else {
                    state.config.window = WindowBounds {
                        left: rc.left,
                        top: rc.top,
                        width: w,
                        height: h,
                        maximized: false,
                    };
                }
                state.config.save();
            }
        });
    }
}

fn handle_loaded(state: &mut AppState, ev: LoadedEvent) {
    let Some(win) = state.windows.get_mut(&ev.hwnd_raw) else {
        return;
    };
    if win.load_gen != ev.load_gen {
        return;
    }
    match ev.result {
        Ok(decoded) => {
            win.apply_decoded(&decoded, &state.config);
            let peer = win.paired;
            let hwnd = win.hwnd;
            let key = path_cache_key(&ev.path);
            state.prefetch_in_flight.remove(&key);
            if find_thumb_in_cache(state, &key)
                .is_some_and(|t| t.version != decoded.version || t.icc != decoded.icc)
            {
                state.thumb_cache.retain(|(k, _)| k != &key);
                for w in state.windows.values_mut() {
                    w.thumb_bmps.remove(&key);
                }
            }
            offer_thumb(state, &ev.path, Some(&decoded));
            state.decoded_cache.insert(key, decoded);
            schedule_neighbor_prefetch_in_state(state, hwnd);
            ensure_visible_thumbs(state, hwnd);
            if let Some(peer) = peer {
                crate::review::sync(state, peer);
            }
        }
        Err(err) => {
            let hwnd = win.hwnd;
            win.apply_load_error(&ev.path, &err);
            ensure_visible_thumbs(state, hwnd);
        }
    }
    render_window(state, ev.hwnd_raw);
}

unsafe extern "system" fn ipc_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_APP_UPDATE_STATUS {
        let mut close_for_update: Option<Vec<HWND>> = None;
        APP.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                while let Ok(ev) = state.update_rx.try_recv() {
                    match ev {
                        UpdateEvent::Prepared(update) => {
                            let msg = if state.restart_blocked() {
                                "请先完成编辑、导出，关闭剪贴板图片或对话框，再安装更新".to_owned()
                            } else {
                                let paths: Vec<_> = state
                                    .windows
                                    .values()
                                    .filter(|w| w.pasted.is_none())
                                    .filter_map(|w| {
                                        w.loading_path
                                            .clone()
                                            .or_else(|| w.meta.as_ref().map(|m| m.path.clone()))
                                    })
                                    .collect();
                                state.config.save();
                                match update.commit() {
                                    Ok(committed) => {
                                        state.pending_relaunch = Some((committed, paths));
                                        close_for_update =
                                            Some(state.windows.values().map(|w| w.hwnd).collect());
                                        break;
                                    }
                                    Err(e) => format!("更新失败 {e:#}"),
                                }
                            };
                            state.update_failed(msg);
                        }
                        UpdateEvent::Checking => {
                            state.about_status = AboutUpdateStatus::Checking;
                        }
                        UpdateEvent::UpToDate => {
                            state.about_status = AboutUpdateStatus::UpToDate;
                        }
                        UpdateEvent::Available(m) => {
                            state.update_notice = Some(format!("新版 v{}", m.version));
                            state.about_status = AboutUpdateStatus::Available {
                                version: m.version.clone(),
                                notes: (!m.notes.trim().is_empty())
                                    .then(|| m.notes.trim().to_string()),
                            };
                            state.available_update = Some(m);
                        }
                        UpdateEvent::Progress(txt) => {
                            state.update_notice = Some(txt.clone());
                            state.about_status = AboutUpdateStatus::Updating(txt);
                        }
                        UpdateEvent::Failed(err) => state.update_failed(err),
                    }
                }
                if close_for_update.is_none() {
                    render_all_windows(state);
                }
            }
        });
        if let Some(hwnds) = close_for_update {
            if hwnds.is_empty() {
                unsafe {
                    PostQuitMessage(0);
                }
            } else {
                for h in hwnds {
                    unsafe {
                        let _ = DestroyWindow(h);
                    }
                }
            }
        }
        return LRESULT(0);
    }
    if msg == WM_APP_IMAGE_LOADED {
        APP.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                while let Ok(ev) = state.loaded_rx.try_recv() {
                    handle_loaded(state, ev);
                }
                while let Ok(ev) = state.decode_pool.preview_rx.try_recv() {
                    if let Some(w) = state.windows.get_mut(&ev.hwnd)
                        && w.apply_preview(&ev)
                    {
                        render_window(state, ev.hwnd);
                    }
                }
            }
        });
        return LRESULT(0);
    }
    if msg == WM_APP_NAV_READY {
        APP.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                while let Ok(event) = state.nav_rx.try_recv() {
                    apply_directory(state, event);
                }
            }
        });
        return LRESULT(0);
    }
    if msg == WM_APP_PREFETCH_DONE {
        APP.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                let items: Vec<BackgroundResult> = state.prefetch_rx.try_iter().collect();
                for (path, ticket, img_opt) in items {
                    let key = path_cache_key(&path);
                    if state.prefetch_in_flight.get(&key) == Some(&ticket)
                        && state.prefetch_in_flight.remove(&key).is_some()
                    {
                        offer_thumb(state, &path, img_opt.as_ref());
                        if let Some(img) = img_opt {
                            state.decoded_cache.insert(key, img);
                        }
                    }
                }
            }
        });
        return LRESULT(0);
    }
    if msg == WM_APP_THUMB_DONE {
        APP.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                let items: Vec<BackgroundResult> = state.thumb_rx.try_iter().collect();
                let mut touched_keys = Vec::new();
                for (path, ticket, img_opt) in items {
                    let key = path_cache_key(&path);
                    if state.thumb_in_flight.get(&key) == Some(&ticket)
                        && state.thumb_in_flight.remove(&key).is_some()
                        && let Some(img) = img_opt
                    {
                        insert_thumb_cache(state, key.clone(), img);
                        touched_keys.push(key);
                    }
                }
                if !touched_keys.is_empty() && state.config.show_filmstrip {
                    let hwnds: Vec<HWND> = state.windows.values().map(|w| w.hwnd).collect();
                    for h in hwnds {
                        ensure_visible_thumbs(state, h);
                        render_window(state, h.0 as isize);
                    }
                }
            }
        });
        return LRESULT(0);
    }
    if msg == WM_APP_IPC_OPEN {
        let mut cmds = Vec::new();
        APP.with(|cell| {
            if let Some(state) = cell.borrow().as_ref() {
                while let Ok(cmd) = state.ipc_rx.try_recv() {
                    cmds.push(cmd);
                }
            }
        });
        for cmd in cmds {
            match cmd {
                IpcCommand::Quit => {
                    let blocked = APP.with(|cell| {
                        let mut b = cell.borrow_mut();
                        let Some(s) = b.as_mut() else { return true };
                        if s.restart_blocked() || s.updating {
                            s.warn_all("请先完成编辑、导出或更新，再退出程序");
                            return true;
                        }
                        false
                    });
                    if blocked {
                        continue;
                    }
                    let hwnds: Vec<HWND> = APP.with(|cell| {
                        cell.borrow()
                            .as_ref()
                            .map(|s| s.windows.values().map(|w| w.hwnd).collect())
                            .unwrap_or_default()
                    });
                    for h in hwnds {
                        unsafe {
                            let _ = DestroyWindow(h);
                        }
                    }
                    return LRESULT(0);
                }
                IpcCommand::Open(paths) => {
                    if paths.is_empty() {
                        let _ = spawn_viewer_window(None);
                    } else {
                        for p in paths {
                            let _ = spawn_viewer_window(Some(p));
                        }
                    }
                }
            }
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

unsafe extern "system" fn viewer_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        crate::edit_jobs::READY => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    crate::edit_jobs::ready(state, hwnd.0 as isize)
                }
            });
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),

        WM_GETMINMAXINFO => {
            let mmi = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
            let min_scale = window_dpi_scale(hwnd);
            mmi.ptMinTrackSize.x = (360.0 * min_scale).round() as i32;
            mmi.ptMinTrackSize.y = (260.0 * min_scale).round() as i32;

            unsafe {
                let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    let work = mi.rcWork;
                    let mon = mi.rcMonitor;
                    mmi.ptMaxPosition.x = work.left - mon.left;
                    mmi.ptMaxPosition.y = work.top - mon.top;
                    mmi.ptMaxSize.x = work.right - work.left;
                    mmi.ptMaxSize.y = work.bottom - work.top;
                }
            }
            LRESULT(0)
        }

        WM_NCCALCSIZE => {
            if wparam.0 != 0 {
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }

        WM_SETCURSOR => {
            let hit = (lparam.0 & 0xFFFF) as u32;
            if hit == HTCLIENT && apply_cursor(hwnd) {
                return LRESULT(1);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }

        WM_NCHITTEST => {
            let sx = (lparam.0 & 0xFFFF) as i16 as i32;
            let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut pt = POINT { x: sx, y: sy };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut pt);
            }
            let mut cr = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut cr);
            }
            let w = cr.right - cr.left;
            let h = cr.bottom - cr.top;
            let scale = window_dpi_scale(hwnd);
            let maximized = unsafe { IsZoomed(hwnd).as_bool() };
            let (in_edit, in_modal, hit) = APP.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|b| {
                        b.as_ref().map(|s| {
                            let win = s.windows.get(&(hwnd.0 as isize));
                            let ed = win.is_some_and(|w| w.editor.is_some());
                            let modal = win.is_some_and(|w| {
                                w.settings_tab.is_some()
                                    || w.context_menu.is_some()
                                    || w.dialog.is_some()
                            });
                            let hit = win.map_or(UiAction::None, |w| {
                                w.hit_test_button(pt.x as f32, pt.y as f32)
                            });
                            (ed, modal, hit)
                        })
                    })
                    .unwrap_or((false, false, UiAction::None))
            });

            // The visible close button owns the corner, including the resize border.
            if !maximized && hit != UiAction::Close {
                let b = (7.0 * scale) as i32;
                let left = pt.x < b;
                let right = pt.x >= w - b;
                let top = pt.y < b;
                let bottom = pt.y >= h - b;
                if top && left {
                    return LRESULT(HTTOPLEFT as isize);
                }
                if top && right {
                    return LRESULT(HTTOPRIGHT as isize);
                }
                if bottom && left {
                    return LRESULT(HTBOTTOMLEFT as isize);
                }
                if bottom && right {
                    return LRESULT(HTBOTTOMRIGHT as isize);
                }
                if left {
                    return LRESULT(HTLEFT as isize);
                }
                if right {
                    return LRESULT(HTRIGHT as isize);
                }
                if top {
                    return LRESULT(HTTOP as isize);
                }
                if bottom {
                    return LRESULT(HTBOTTOM as isize);
                }
            }

            if in_modal || hit != UiAction::None {
                return LRESULT(HTCLIENT as isize);
            }
            let bar_h = if in_edit {
                (crate::layout::EDITOR_TOP * scale) as i32
            } else {
                (crate::layout::VIEWER_TOP * scale) as i32
            };
            // Interactive regions have already claimed HTCLIENT. All remaining
            // title bar space, including gaps in compact layouts, drags the window.
            if pt.y >= 0 && pt.y < bar_h {
                return LRESULT(HTCAPTION as isize);
            }

            LRESULT(HTCLIENT as isize)
        }

        WM_SIZE => {
            let nw = (lparam.0 & 0xFFFF) as u32;
            let nh = ((lparam.0 >> 16) & 0xFFFF) as u32;
            if nw > 0 && nh > 0 {
                let scale = window_dpi_scale(hwnd);
                APP.with(|cell| {
                    if let Some(state) = cell.borrow_mut().as_mut() {
                        let is_fullscreen = state
                            .windows
                            .get(&(hwnd.0 as isize))
                            .is_some_and(|w| w.fullscreen);
                        if !is_fullscreen {
                            if wparam.0 == 2 {
                                state.config.window.maximized = true;
                            } else if wparam.0 == 0 {
                                state.config.window.maximized = false;
                            }
                        }
                        let fit_small = state.config.fit_small_images;
                        if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                            let _ = win.surface.resize(&state.gpu, nw, nh, scale);
                            if win.fit_mode {
                                win.compute_fit_zoom(fit_small);
                            }
                            win.schedule_hq_refine();
                        }
                        ensure_visible_thumbs(state, hwnd);
                        render_window(state, hwnd.0 as isize);
                    }
                });
            }
            LRESULT(0)
        }

        WM_DPICHANGED => {
            let suggested = unsafe { &*(lparam.0 as *const RECT) };
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_FRAMECHANGED,
                );
            }
            LRESULT(0)
        }

        WM_EXITSIZEMOVE => {
            save_window_bounds(hwnd);
            LRESULT(0)
        }

        WM_PAINT => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    render_window(state, hwnd.0 as isize);
                }
            });
            unsafe {
                let _ = ValidateRect(Some(hwnd), None);
            }
            LRESULT(0)
        }

        WM_NCMOUSEMOVE => {
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    let was_hidden = state
                        .windows
                        .get_mut(&(hwnd.0 as isize))
                        .is_some_and(|win| {
                            let hidden = !win.show_chrome;
                            win.reset_chrome_timer();
                            hidden
                        });
                    if was_hidden {
                        render_window(state, hwnd.0 as isize);
                    }
                }
            });
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }

        WM_MOUSEMOVE => {
            input::handle_mouse_move(hwnd, lparam);
            LRESULT(0)
        }

        WM_MOUSELEAVE => {
            input::handle_mouse_leave(hwnd);
            LRESULT(0)
        }

        WM_LBUTTONDOWN => {
            input::handle_lbutton_down(hwnd, lparam);
            LRESULT(0)
        }

        windows::Win32::UI::WindowsAndMessaging::WM_CAPTURECHANGED => {
            input::cancel_capture(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            input::handle_lbutton_up(hwnd);
            LRESULT(0)
        }

        WM_RBUTTONDOWN => {
            input::handle_rbutton_down(hwnd, lparam);
            LRESULT(0)
        }

        WM_RBUTTONUP => {
            input::handle_rbutton_up(hwnd, lparam);
            LRESULT(0)
        }

        WM_LBUTTONDBLCLK => {
            input::handle_lbutton_dblclk(hwnd, lparam);
            LRESULT(0)
        }

        WM_MOUSEWHEEL => {
            input::handle_mouse_wheel(hwnd, wparam, lparam);
            LRESULT(0)
        }

        WM_MOUSEHWHEEL => {
            input::handle_mouse_hwheel(hwnd, wparam);
            LRESULT(0)
        }

        WM_XBUTTONDOWN => {
            let btn = (wparam.0 >> 16) & 0xFFFF;
            if btn == 1 {
                input::execute_action(hwnd, UiAction::Prev);
            } else if btn == 2 {
                input::execute_action(hwnd, UiAction::Next);
            }
            LRESULT(1)
        }

        WM_IME_STARTCOMPOSITION | windows::Win32::UI::WindowsAndMessaging::WM_IME_COMPOSITION => {
            input::position_ime_window(hwnd);
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }

        WM_CHAR => {
            input::handle_char(hwnd, wparam);
            LRESULT(0)
        }

        WM_KEYDOWN => {
            // A held Escape must not cancel the prompt and close the viewer.
            if lparam.0 & (1 << 30) != 0 && wparam.0 == 27 {
                return LRESULT(0);
            }
            input::handle_key_down(hwnd, wparam);
            if wparam.0 == VK_SPACE.0 as usize {
                refresh_cursor(hwnd);
            }
            LRESULT(0)
        }

        WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
            if wparam.0 == VK_SPACE.0 as usize || wparam.0 == VK_MENU.0 as usize {
                input::refresh_editor_hover(hwnd);
                refresh_cursor(hwnd);
            }
            if msg == WM_KEYUP {
                LRESULT(0)
            } else {
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }

        WM_DROPFILES => {
            input::handle_drop_files(hwnd, wparam);
            LRESULT(0)
        }

        WM_TIMER => {
            let id = wparam.0;
            if id != TIMER_ANIM_FRAME && id != TIMER_CARET_BLINK && id != crate::export::TIMER {
                unsafe {
                    let _ = KillTimer(Some(hwnd), id);
                }
            }
            APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    let mut rerender = false;
                    if let Some(win) = state.windows.get_mut(&(hwnd.0 as isize)) {
                        if id == crate::export::TIMER {
                            rerender = crate::export::tick(win);
                        } else if id == TIMER_CARET_BLINK {
                            if let Some(ed) = win.editor.as_mut()
                                && ed.typing.is_some()
                            {
                                ed.caret_visible = !ed.caret_visible;
                                rerender = true;
                            } else {
                                unsafe {
                                    let _ = KillTimer(Some(hwnd), TIMER_CARET_BLINK);
                                }
                            }
                        } else if id == TIMER_WHEEL {
                            rerender = win.advance_wheel(Instant::now());
                        } else if id == TIMER_LOAD_HINT && win.defer_load_hint {
                            win.defer_load_hint = false;
                            rerender = true;
                        } else if id == TIMER_ANIM_FRAME {
                            win.advance_anim_frame();
                            rerender = true;
                        } else if id == TIMER_HIDE_CHROME
                            && win.hovered == UiAction::None
                            && win.meta.is_some()
                            && win.settings_tab.is_none()
                            && win.context_menu.is_none()
                            && !win.sort_menu
                            && win.dialog.is_none()
                        {
                            win.show_chrome = false;
                            rerender = true;
                        } else if id == TIMER_HIDE_TOAST {
                            win.toast = None;

                            rerender = true;
                        } else if id == TIMER_HQ_SETTLE && !win.dragging_pan && !win.high_quality {
                            win.high_quality = true;
                            rerender = true;
                        }
                    }
                    if rerender {
                        if id == TIMER_WHEEL {
                            crate::review::sync(state, hwnd.0 as isize);
                        }
                        render_window(state, hwnd.0 as isize);
                    }
                }
            });
            LRESULT(0)
        }

        WM_CLOSE => {
            crate::dialog_input::request_leave(hwnd, crate::dialog::Leave::CloseWindow);
            LRESULT(0)
        }

        WM_DESTROY => {
            let remaining = APP.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    state.decode_pool.remove_window(hwnd.0 as isize);
                    crate::review::unpair(state, hwnd.0 as isize);
                    state.windows.remove(&(hwnd.0 as isize));
                    prune_directories(state);
                    prune_background(state);
                    state.windows.len()
                } else {
                    0
                }
            });
            if remaining == 0 {
                unsafe {
                    PostQuitMessage(0);
                }
            }
            LRESULT(0)
        }

        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[test]
#[ignore = "requires a Windows desktop and Direct2D"]
fn native_viewer_corner_hit_test() {
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("Viewer corners"),
            WS_POPUP,
            0,
            0,
            1120,
            740,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    let key = hwnd.0 as isize;
    let config = AppConfig {
        auto_check_updates: false,
        remember_window_bounds: false,
        ..Default::default()
    };
    init_state(Default::default(), hwnd, unbounded().1, config).unwrap();
    let hit = |x: isize, y: isize| unsafe {
        viewer_wnd_proc(hwnd, WM_NCHITTEST, WPARAM(0), LPARAM(x | (y << 16))).0 as u32
    };
    for scale in [1., 1.25, 2.] {
        APP.with(|cell| {
            let mut app = cell.borrow_mut();
            let state = app.as_mut().unwrap();
            let win = ViewerWindow::new(&state.gpu, hwnd, 1120, 740, scale).unwrap();
            state.windows.insert(key, win);
            render_window(state, key);
            let win = &state.windows[&key];
            assert!(win.is_over_hud(0., 0.));
            assert_eq!(win.hit_test_button(1119., 0.), UiAction::Close);
            assert_eq!(
                win.hit_test_button(1120. - 30. * scale, 30. * scale),
                UiAction::Close
            );
            assert!(win.is_over_hud(25. * scale, 30. * scale));
        });
        assert_eq!(hit(1119, 0), HTCLIENT);
        assert_eq!(
            hit((1120. - 30. * scale) as isize, (30. * scale) as isize),
            HTCLIENT
        );
        assert_eq!(hit(1119, 100), HTRIGHT);
        assert_eq!(hit(560, 0), HTTOP);
        assert_eq!(hit(350, 20), HTCAPTION);
        assert_eq!(hit(0, 0), HTTOPLEFT);
        APP.with(|cell| cell.borrow_mut().as_mut().unwrap().windows.remove(&key));
    }
    APP.with(|cell| cell.take());
    unsafe { DestroyWindow(hwnd).unwrap() }
}

#[test]
#[ignore = "requires a Windows desktop and Direct2D"]
fn native_fullscreen_toggle_and_failed_load_f5_retry() {
    use std::{fs, time::Duration};
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_F5, VK_F11};

    let hinstance: HINSTANCE = unsafe { GetModuleHandleW(None).unwrap().into() };
    let _ = register_window_classes(hinstance);
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            VIEWER_CLASS,
            w!("Fullscreen & F5 retry"),
            WS_POPUP | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU,
            40,
            40,
            640,
            420,
            None,
            None,
            Some(hinstance),
            None,
        )
        .unwrap()
    };
    let key = hwnd.0 as isize;
    let config = AppConfig {
        auto_check_updates: false,
        remember_window_bounds: false,
        ..Default::default()
    };
    init_state(hinstance, hwnd, unbounded().1, config).unwrap();
    APP.with(|cell| {
        let mut app = cell.borrow_mut();
        let state = app.as_mut().unwrap();
        let win = ViewerWindow::new(&state.gpu, hwnd, 640, 420, 1.0).unwrap();
        state.windows.insert(key, win);
    });

    // F11 enters fullscreen and synchronously dispatches WM_SIZE via SetWindowPos;
    // Esc exits fullscreen and restores bounds without reentrant RefCell borrow panic.
    input::handle_key_down(hwnd, WPARAM(VK_F11.0 as usize));
    APP.with(|cell| assert!(cell.borrow().as_ref().unwrap().windows[&key].fullscreen));
    input::handle_key_down(hwnd, WPARAM(VK_ESCAPE.0 as usize));
    APP.with(|cell| assert!(!cell.borrow().as_ref().unwrap().windows[&key].fullscreen));

    // Corrupt file fails to load; once restored, F5 retries and succeeds.
    let dir = std::env::temp_dir().join(format!("lv-f5-retry-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).unwrap();
    let p = dir.join("recover.png");
    fs::write(&p, b"not a valid image").unwrap();

    APP.with(|cell| {
        let mut b = cell.borrow_mut();
        start_load_in_state(b.as_mut().unwrap(), hwnd, &p, true);
    });
    let ev = APP.with(|cell| {
        cell.borrow()
            .as_ref()
            .unwrap()
            .loaded_rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
    });
    assert!(ev.result.is_err());
    APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let state = b.as_mut().unwrap();
        let err = ev.result.unwrap_err();
        state
            .windows
            .get_mut(&key)
            .unwrap()
            .apply_load_error(&ev.path, &err);
        let win = &state.windows[&key];
        assert!(win.meta.is_none());
        assert_eq!(win.failed_path.as_deref(), Some(p.as_path()));
    });

    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/logo-256.png"),
        &p,
    )
    .unwrap();
    input::handle_key_down(hwnd, WPARAM(VK_F5.0 as usize));
    let ev = APP.with(|cell| {
        cell.borrow()
            .as_ref()
            .unwrap()
            .loaded_rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
    });
    let decoded = ev.result.expect("F5 should reload recovered file");
    APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let state = b.as_mut().unwrap();
        let cfg = state.config.clone();
        state
            .windows
            .get_mut(&key)
            .unwrap()
            .apply_decoded(&decoded, &cfg);
        let win = &state.windows[&key];
        assert_eq!(win.meta.as_ref().unwrap().width, 256);
        assert!(win.failed_path.is_none());
    });

    APP.with(|cell| cell.take());
    unsafe { DestroyWindow(hwnd).unwrap() };
    let _ = fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "requires a Windows desktop and Direct2D"]
fn native_navigation_and_stale_results() {
    use std::{fs, time::Duration};
    let dir = std::env::temp_dir().join(format!("lv-navigation-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let asset = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/theme-landscape.jpg");
    let paths: Vec<_> = (0..100).map(|i| dir.join(format!("{i}.jpg"))).collect();
    for p in &paths {
        fs::copy(&asset, p).unwrap();
    }
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("Navigation"),
            WS_POPUP,
            0,
            0,
            1120,
            740,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    let key = hwnd.0 as isize;
    let config = AppConfig {
        auto_check_updates: false,
        remember_window_bounds: false,
        ..Default::default()
    };
    init_state(Default::default(), hwnd, unbounded().1, config).unwrap();
    APP.with(|cell|{
        let mut b=cell.borrow_mut();
        let state=b.as_mut().unwrap();
        let mut win=ViewerWindow::new(&state.gpu,hwnd,1120,740,1.).unwrap();
        win.nav=FolderNav::from_sorted_files(paths.clone(),&paths[0]);
        state.windows.insert(key,win);
        let mut samples=vec![];
        for (n,path) in paths.iter().enumerate(){
            let start=Instant::now();
            state.windows.get_mut(&key).unwrap().nav.set_index(n);
            start_load_in_state(state,hwnd,path,false);
            let event=state.loaded_rx.recv_timeout(Duration::from_secs(10)).unwrap();
            handle_loaded(state,event);
            samples.push(start.elapsed().as_secs_f64()*1000.);
            assert_eq!(&state.windows[&key].meta.as_ref().unwrap().path,path);
            while let Ok((path,ticket,img))=state.prefetch_rx.try_recv(){
                let k=path_cache_key(&path);
                if state.prefetch_in_flight.get(&k)==Some(&ticket) && let Some(img)=img{
                    state.prefetch_in_flight.remove(&k);
                    state.decoded_cache.insert(k,img);
                }
            }
        }
        let first=samples[0];
        samples.sort_by(f64::total_cmp);
        println!("100 local 1056x594 JPEG files, open to render: first {first:.2} ms, median {:.2} ms, p95 {:.2} ms",samples[49],samples[94]);
        for path in &paths{start_load_in_state(state,hwnd,path,false);}
        while state.windows[&key].loading_path.is_some(){
            let ev=state.loaded_rx.recv_timeout(Duration::from_secs(10)).unwrap();
            handle_loaded(state,ev);
        }
        assert_eq!(state.windows[&key].meta.as_ref().unwrap().path,paths[99]);
        let p=&paths[99];
        let old=state.decoded_cache.get(&path_cache_key(p)).unwrap();
        fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/logo-256.png"),p).unwrap();
        saved_file(state,0,p);
        while state.windows[&key].loading_path.is_some(){
            let ev=state.loaded_rx.recv_timeout(Duration::from_secs(10)).unwrap();
            handle_loaded(state,ev);
        }
        handle_loaded(state,LoadedEvent{hwnd_raw:key,load_gen:0,path:p.clone(),result:Ok(old)});
        assert_eq!(state.windows[&key].meta.as_ref().unwrap().width,256);
        assert_eq!(state.decoded_cache.get(&path_cache_key(p)).unwrap().meta.width,256);
    });
    APP.with(|cell| cell.take());
    unsafe {
        DestroyWindow(hwnd).unwrap();
    }
    for p in paths {
        fs::remove_file(p).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}

#[cfg(test)]
#[test]
#[ignore = "requires a Windows desktop and Direct2D"]
fn native_filmstrip_navigation() {
    use std::{fs, time::Duration};
    let asset = std::env::var_os("LUMAVIEW_BENCH_JPEG")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/theme-landscape.jpg")
        });
    let dir = std::env::temp_dir().join(format!("lv-strip-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let paths: Vec<_> = (0..8).map(|i| dir.join(format!("{i}.jpg"))).collect();
    for path in &paths {
        fs::copy(&asset, path).unwrap();
    }
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("Filmstrip"),
            WS_POPUP,
            0,
            0,
            1120,
            740,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    let key = hwnd.0 as isize;
    let config = AppConfig {
        auto_check_updates: false,
        remember_window_bounds: false,
        show_filmstrip: true,
        ..Default::default()
    };
    init_state(Default::default(), hwnd, unbounded().1, config).unwrap();
    APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let state = b.as_mut().unwrap();
        let mut win = ViewerWindow::new(&state.gpu, hwnd, 1120, 740, 1.).unwrap();
        win.nav = FolderNav::from_sorted_files(paths.clone(), &paths[0]);
        state.windows.insert(key, win);
    });
    let mut samples = vec![];
    let total = Instant::now();
    let mut preview_ms = None;
    for (n, path) in paths.iter().enumerate() {
        let start = Instant::now();
        APP.with(|cell| {
            let mut b = cell.borrow_mut();
            let state = b.as_mut().unwrap();
            state.windows.get_mut(&key).unwrap().nav.set_index(n);
            start_load_in_state(state, hwnd, path, false);
        });
        loop {
            for msg in [WM_APP_IMAGE_LOADED, WM_APP_PREFETCH_DONE, WM_APP_THUMB_DONE] {
                unsafe {
                    ipc_wnd_proc(hwnd, msg, WPARAM(0), LPARAM(0));
                }
            }
            let done = APP.with(|cell| {
                let b = cell.borrow();
                let state = b.as_ref().unwrap();
                let win = &state.windows[&key];
                if win.loading_path.is_some() {
                    assert!(win.meta.is_none());
                    if n == 0 && win.surface.image_bmp.is_some() && preview_ms.is_none() {
                        preview_ms = Some(start.elapsed().as_secs_f64() * 1000.);
                    }
                    return false;
                }
                assert_eq!(&win.meta.as_ref().unwrap().path, path);
                if samples.len() == n {
                    samples.push(start.elapsed().as_secs_f64() * 1000.);
                }
                if !state.thumb_in_flight.is_empty() || !state.prefetch_in_flight.is_empty() {
                    return false;
                }
                let visible = win.visible_filmstrip_range();
                assert!(!visible.is_empty());
                assert!(
                    visible
                        .iter()
                        .all(|(_, p)| win.thumb_bmps.contains_key(&path_cache_key(p)))
                );
                true
            });
            if done {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(1));
        }
        if n == 0 {
            if let Some(ms) = preview_ms {
                println!("first preview {ms:.1} ms");
            }
            println!(
                "first render {:.1} ms, first strip ready {:.1} ms",
                samples[0],
                total.elapsed().as_secs_f64() * 1000.
            );
        }
    }
    println!(
        "8 images incl. filmstrip + prefetch {:.1} ms, render times {samples:.1?} ms",
        total.elapsed().as_secs_f64() * 1000.
    );
    let point = |x: isize, y: isize| LPARAM(x | (y << 16));
    let inspect =
        |f: fn(&ViewerWindow)| APP.with(|cell| f(&cell.borrow().as_ref().unwrap().windows[&key]));
    inspect(|w| {
        assert_eq!(w.hit_test_button(20., 18.), UiAction::OpenSort);
        assert_eq!(w.hit_test_button(90., 18.), UiAction::ReverseSort);
        assert_eq!(
            w.resolve_cursor(108., 80., false, false),
            crate::studio::CursorKind::SizeWE
        );
    });
    crate::edit_test::request_shot("viewer-idle");
    unsafe {
        viewer_wnd_proc(hwnd, WM_TIMER, WPARAM(TIMER_HIDE_CHROME), LPARAM(0));
    }
    inspect(|w| {
        assert!(!w.show_chrome);
        assert_eq!(w.hit_test_button(1119., 0.), UiAction::Close);
        assert_eq!(w.hit_test_button(1119., 37.), UiAction::Close);
        assert_eq!(w.hit_test_button(1119., 39.), UiAction::None);
        assert!(
            w.buttons
                .iter()
                .any(|b| b.action == UiAction::ToggleFilmstrip)
        );
        assert!(!w.buttons.iter().any(|b| matches!(
            b.action,
            UiAction::EnterEdit | UiAction::Prev | UiAction::Next
        )));
    });
    input::handle_mouse_move(hwnd, point(18, 17));
    crate::edit_test::request_shot("sort");
    input::handle_lbutton_down(hwnd, point(18, 17));
    inspect(|w| {
        assert!(w.sort_menu);
        assert_eq!(
            w.hit_test_button(30., 55.),
            UiAction::SortBy(lumaview_core::config::SortField::Name)
        );
        assert_eq!(w.hit_test_button(800., 55.), UiAction::CloseSort);
    });
    input::handle_lbutton_down(hwnd, point(800, 55));
    for dark in [false, true] {
        APP.with(|cell| {
            let mut b = cell.borrow_mut();
            let state = b.as_mut().unwrap();
            state.config.dark_mode = dark;
            crate::edit_test::request_shot(if dark { "viewer-dark" } else { "viewer-light" });
            render_window(state, key);
        });
    }
    APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let state = b.as_mut().unwrap();
        state.config.dark_mode = false;
        state.config.show_filmstrip = false;
        let win = state.windows.get_mut(&key).unwrap();
        win.hovered = UiAction::Close;
        crate::edit_test::request_shot("viewer-close");
        render_window(state, key);
        assert_eq!(
            state.windows[&key].hit_test_button(1119., 0.),
            UiAction::Close
        );
        state.config.show_filmstrip = true;
        state.windows.get_mut(&key).unwrap().hovered = UiAction::None;
        render_window(state, key);
    });
    input::handle_lbutton_down(hwnd, point(106, 90));
    let mut frames = Vec::new();
    for x in (70..=278).step_by(2) {
        let start = Instant::now();
        input::handle_mouse_move(hwnd, point(x, 90));
        if x == 70 || x == 198 {
            crate::edit_test::request_shot(&format!("rail-{}", x + 2));
        }
        unsafe {
            viewer_wnd_proc(hwnd, WM_PAINT, WPARAM(0), LPARAM(0));
        }
        if x != 70 && x != 198 {
            frames.push(start.elapsed());
        }
        APP.with(|cell| {
            let app = cell.borrow();
            let w = &app.as_ref().unwrap().windows[&key];
            assert_eq!(w.image_viewport().0, (x + 2) as f32);
            assert_eq!(
                w.buttons
                    .iter()
                    .any(|b| matches!(b.action, UiAction::FilmstripName(_))),
                x + 2 >= 160
            );
            assert_eq!(w.nav.index(), 7);
            assert!(w.fit_mode);
        });
    }
    frames.sort();
    println!(
        "drag 1120x740, frame median {:?}, p95 {:?}",
        frames[frames.len() / 2],
        frames[frames.len() * 95 / 100]
    );
    input::handle_key_down(hwnd, WPARAM(27));
    inspect(|w| {
        assert!(w.rail_drag.is_none());
        assert_eq!(w.rail_width, 108.);
    });

    // Simulate a late result and a navigation change while sorting. No user config writes.
    APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let state = b.as_mut().unwrap();
        state.config.folder_sort.field = lumaview_core::config::SortField::Taken;
        request_directory(state, &dir);
        let stale = state.nav_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!stale.complete);
        state.config.folder_sort.field = lumaview_core::config::SortField::Name;
        state.config.folder_sort.descending = true;
        request_directory(state, &dir);
        apply_directory(state, stale);
        assert!(state.windows[&key].sorting);
        let win = state.windows.get_mut(&key).unwrap();
        win.nav.set_index(3);
        win.fit_mode = false;
        win.zoom = 2.;
        win.pan_x = 12.;
        while state.windows[&key].sorting {
            let event = state.nav_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            apply_directory(state, event);
        }
        let win = &state.windows[&key];
        assert_eq!(win.nav.current(), Some(paths[3].as_path()));
        assert_eq!(win.nav.index(), 4);
        assert_eq!(win.nav.neighbor_paths().0.as_ref(), Some(&paths[2]));
        assert_eq!((win.zoom, win.pan_x), (2., 12.));
    });
    APP.with(|cell| cell.take());
    unsafe {
        DestroyWindow(hwnd).unwrap();
    }
    for path in paths {
        fs::remove_file(path).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}
