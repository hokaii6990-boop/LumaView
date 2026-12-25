//! A window owns one export dialog. The worker never borrows a window or changes the editor.
use crate::{
    app::{APP, render_window},
    dialog::{Dialog, Prompt},
    ui::UiAction,
    window::ViewerWindow,
};
use anyhow::{Context, Result, ensure};
use crossbeam_channel::{Receiver, TryRecvError, bounded};
use lumaview_editor::{
    EditorSession, Snapshot,
    export::{Format, Options, Size},
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{KillTimer, SetTimer},
};

pub const TIMER: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open,
    Files,
    Current,
    Folder,
    Format(Format),
    Size(Size),
    Value,
    Quality,
    Start,
    Close,
    Reveal,
    NextError,
}
pub struct Current {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub label: &'static str,
}
pub struct Panel {
    pub current: Option<Current>,
    pub files: Vec<PathBuf>,
    pub folder: Option<PathBuf>,
    pub options: Options,
    pub value: String,
    pub error: Option<String>,
    pub report: Report,
    pub finished: bool,
    pub failure_index: usize,
    picked_folder: bool,
    pub replace_value: bool,
    running: Option<Worker>,
}

#[derive(Default)]
pub struct Report {
    pub successes: usize,
    pub errors: Vec<(PathBuf, String)>,
    pub bytes: u64,
    pub last: Option<PathBuf>,
}
impl Report {
    pub fn processed(&self) -> usize {
        self.successes + self.errors.len()
    }
}

enum Input {
    Current(PathBuf, Box<dyn FnOnce() -> Result<EditorSession> + Send>),
    Edited(PathBuf, Snapshot),
    Batch(Vec<PathBuf>, bool),
}
enum Event {
    Saved(PathBuf, u64),
    Failed(PathBuf, String),
    Aborted(String),
}
struct Worker {
    rx: Receiver<Event>,
    stop: Arc<AtomicBool>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
fn write_file(p: &Path, dir: &Path, options: Options, icc: bool) -> Result<(PathBuf, u64)> {
    let image = lumaview_image::loader::decode_for_batch(p, icc)?;
    options.write_copy(p, dir, image.width(), image.height(), image.into_raw())
}
impl Worker {
    fn launch(input: Input, options: Options, folder: PathBuf) -> Result<Self> {
        let (tx, rx) = bounded(16);
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        std::thread::Builder::new()
            .name("lumaview-export".into())
            .spawn(move || {
                let send = |path: PathBuf, res: Result<(PathBuf, u64)>| {
                    tx.send(match res {
                        Ok((dest, bytes)) => Event::Saved(dest, bytes),
                        Err(err) => Event::Failed(path, format!("{err:#}")),
                    })
                    .is_ok()
                };
                if let Err(err) = std::fs::create_dir_all(&folder) {
                    let _ = tx.send(Event::Aborted(format!("无法创建导出目录，{err}")));
                    return;
                }
                match input {
                    Input::Batch(paths, icc) => {
                        for path in paths {
                            if cancel.load(Ordering::Relaxed) {
                                break;
                            }
                            let result = write_file(&path, &folder, options, icc);
                            if !send(path, result) {
                                break;
                            }
                        }
                    }
                    Input::Current(path, source) => {
                        let result = source().and_then(|ed| {
                            options.write_copy(
                                &path,
                                &folder,
                                ed.width,
                                ed.height,
                                Arc::unwrap_or_clone(ed.base_rgba),
                            )
                        });
                        send(path, result);
                    }
                    Input::Edited(path, snap) => {
                        let result = crate::edit_render::bake(&snap).and_then(|pixels| {
                            options.write_copy(
                                &path,
                                &folder,
                                snap.doc.width,
                                snap.doc.height,
                                pixels,
                            )
                        });
                        send(path, result);
                    }
                }
            })?;
        Ok(Self { rx, stop })
    }
}

impl Panel {
    pub fn new(current: Option<Current>) -> Self {
        let folder = current.as_ref().and_then(|c| default_dir(&c.path));
        Self {
            current,
            files: Vec::new(),
            folder,
            options: Options {
                size: Size::Original,
                format: Format::Png,
                value: 1920,
                quality: 92,
            },
            value: "1920".into(),
            error: None,
            report: Report::default(),
            finished: false,
            failure_index: 0,
            picked_folder: false,
            replace_value: true,
            running: None,
        }
    }
    pub fn count(&self) -> usize {
        if self.files.is_empty() {
            usize::from(self.current.is_some())
        } else {
            self.files.len()
        }
    }
    pub fn busy(&self) -> bool {
        self.running.is_some()
    }
    pub fn stopping(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|w| w.stop.load(Ordering::Relaxed))
    }
    pub fn checked(&self) -> Result<Options> {
        let mut o = self.options;
        if o.size != Size::Original {
            o.value = self.value.parse().context("请输入有效尺寸")?;
        }
        if self.files.is_empty()
            && let Some(c) = &self.current
        {
            o.dimensions(c.width, c.height)?;
        } else {
            o.validate()?;
        }
        Ok(o)
    }
    fn choose(&mut self, files: Vec<PathBuf>) {
        self.files = files;
        if !self.picked_folder {
            self.folder = self
                .files
                .first()
                .or_else(|| self.current.as_ref().map(|c| &c.path))
                .and_then(|p| default_dir(p));
        }
    }
    fn poll(&mut self) -> bool {
        let Some(worker) = &self.running else {
            return false;
        };
        let mut changed = false;
        loop {
            match worker.rx.try_recv() {
                Ok(Event::Saved(path, bytes)) => {
                    self.report.successes += 1;
                    self.report.bytes += bytes;
                    self.report.last = Some(path);
                }
                Ok(Event::Aborted(message)) => self.error = Some(message),
                Ok(Event::Failed(path, reason)) => self.report.errors.push((path, reason)),
                Err(TryRecvError::Empty) => return changed,
                Err(TryRecvError::Disconnected) => {
                    if !self.stopping()
                        && self.report.processed() < self.count()
                        && self.error.is_none()
                    {
                        self.error = Some("导出意外中断".into());
                    }
                    self.running = None;
                    self.finished = true;
                    return true;
                }
            }
            changed = true;
        }
    }
}

fn default_dir(path: &Path) -> Option<PathBuf> {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join("LumaView 导出"))
}

fn panel(win: &mut ViewerWindow) -> Option<&mut Panel> {
    match &mut win.dialog.as_mut()?.prompt {
        Prompt::Export(panel) => Some(panel),
        _ => None,
    }
}

fn open(win: &mut ViewerWindow) -> Result<()> {
    ensure!(
        win.loading_path.is_none() && !win.output_busy() && !win.opening_editor(),
        "请等待当前任务完成"
    );
    if let Some(ed) = win.editor.as_mut() {
        ensure!(
            ed.drag.is_none() && ed.dragging.is_none() && ed.crop_draft.is_none(),
            "请先完成标注或裁剪"
        );
        ensure!(ed.confirm_input(), "请检查输入值");
        ed.commit_typing();
        ed.panel = None;
    }
    let current = win.meta.as_ref().and_then(|m| {
        let (w, h) = win.effective_image_size()?;
        Some(Current {
            path: if win.pasted.is_some() {
                PathBuf::from("剪贴板")
            } else {
                m.path.clone()
            },
            width: w as u32,
            height: h as u32,
            label: if win.editor.is_some() {
                "含标注"
            } else if win.animated() {
                "当前帧"
            } else {
                "当前图片"
            },
        })
    });
    win.show_dialog(Prompt::Export(Box::new(Panel::new(current))));
    Ok(())
}

fn start(win: &mut ViewerWindow, icc: bool) -> Result<()> {
    let p = panel(win).context("未打开导出面板")?;
    ensure!(p.count() > 0, "请先选择图片");
    let folder = p.folder.clone().context("请选择导出目录")?;
    let options = p.checked()?;
    let input = if !p.files.is_empty() {
        Input::Batch(p.files.clone(), icc)
    } else {
        let path = p.current.as_ref().context("请先选择图片")?.path.clone();
        if let Some(ed) = &win.editor {
            Input::Edited(path, ed.snapshot())
        } else {
            Input::Current(path, Box::new(win.display_source()))
        }
    };
    let hwnd = win.hwnd;
    ensure!(
        unsafe { SetTimer(Some(hwnd), TIMER, 80, None) } != 0,
        "无法启动导出进度显示"
    );
    let worker = Worker::launch(input, options, folder).inspect_err(|_| unsafe {
        let _ = KillTimer(Some(hwnd), TIMER);
    })?;
    if let Some(p) = panel(win) {
        p.running = Some(worker);
    }
    if let Some(dialog) = win.dialog.as_mut() {
        dialog.focus = UiAction::Export(Action::Close);
    }
    Ok(())
}

pub fn tick(win: &mut ViewerWindow) -> bool {
    let changed = panel(win).is_some_and(Panel::poll);
    if !panel(win).is_some_and(|p| p.busy()) {
        unsafe {
            let _ = KillTimer(Some(win.hwnd), TIMER);
        }
        if let Some(Dialog {
            prompt: Prompt::Export(_),
            focus,
        }) = &mut win.dialog
        {
            *focus = UiAction::Export(Action::Close);
        }
    }
    changed
}

/// Closing an active batch requests a stop after the current atomic write.
pub fn cancel_running(win: &mut ViewerWindow) -> bool {
    if let Some(w) = panel(win).and_then(|p| p.running.as_ref()) {
        w.stop.store(true, Ordering::Relaxed);
        return true;
    }
    false
}

fn change(
    win: &mut ViewerWindow,
    action: Action,
    icc: bool,
    pick: Result<Option<Vec<PathBuf>>>,
) -> Result<Option<PathBuf>> {
    if action == Action::Open {
        if win.dialog.is_none() {
            open(win)?;
        }
        return Ok(None);
    }
    let Some(p) = panel(win) else {
        return Ok(None);
    };
    if action == Action::Close {
        if !cancel_running(win) {
            win.take_dialog();
        }
        return Ok(None);
    }
    if p.busy() {
        return Ok(None);
    }
    if p.finished {
        match action {
            Action::Reveal => return Ok(p.report.last.clone()),
            Action::NextError if !p.report.errors.is_empty() => {
                p.failure_index = (p.failure_index + 1) % p.report.errors.len()
            }
            _ => {}
        }
        return Ok(None);
    }
    p.error = None;
    let mut focus = action;
    match action {
        Action::Start => {
            start(win, icc)?;
            return Ok(None);
        }
        Action::Files => {
            if let Some(paths) = pick? {
                p.choose(paths);
                focus = Action::Start;
            }
        }
        Action::Current => p.choose(Vec::new()),
        Action::Folder => {
            if let Some(paths) = pick? {
                p.folder = paths.into_iter().next();
                p.picked_folder = true;
                if p.count() > 0 {
                    focus = Action::Start;
                }
            }
        }
        Action::Format(fmt) => p.options.format = fmt,
        Action::Size(size) => {
            if p.options.size != size {
                p.value = match size {
                    Size::Percent => "50",
                    Size::Height => "1080",
                    _ => "1920",
                }
                .into();
            }
            p.options.size = size;
            if size != Size::Original {
                focus = Action::Value;
                p.replace_value = true;
            }
        }
        Action::Value => p.replace_value = true,
        Action::Quality => {
            p.options.quality = match p.options.quality {
                0..=79 => 80,
                80..=91 => 92,
                92..=99 => 100,
                _ => 70,
            }
        }
        _ => {}
    }
    if let Some(dialog) = win.dialog.as_mut() {
        dialog.focus = UiAction::Export(focus);
    }
    Ok(None)
}

pub fn dispatch(hwnd: HWND, action: Action) {
    // Native pickers run nested message loops, so release the APP borrow first.
    let pick = if matches!(action, Action::Files | Action::Folder) {
        crate::shell_ops::export_picker(hwnd, action == Action::Folder)
    } else {
        Ok(None)
    };
    let reveal = APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let state = b.as_mut()?;
        let key = hwnd.0 as isize;
        let win = state.windows.get_mut(&key)?;
        let reveal = match change(win, action, state.config.enable_icc, pick) {
            Ok(r) => r,
            Err(e) => {
                if let Some(p) = panel(win) {
                    p.error = Some(e.to_string());
                } else {
                    win.show_toast(e.to_string());
                }
                None
            }
        };
        render_window(state, key);
        reveal
    });
    if let Some(path) = reveal
        && crate::shell_ops::reveal_in_explorer(&path).is_err()
    {
        APP.with(|cell| {
            if let Some(s) = cell.borrow_mut().as_mut()
                && let Some(w) = s.windows.get_mut(&(hwnd.0 as isize))
                && let Some(p) = panel(w)
            {
                p.error = Some("无法在资源管理器中显示文件".into());
                render_window(s, hwnd.0 as isize);
            }
        });
    }
}

pub fn key(hwnd: HWND, vk: u16, ctrl: bool, shift: bool) -> bool {
    let mut activate = None;
    let handled = APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let Some(s) = b.as_mut() else {
            return false;
        };
        let id = hwnd.0 as isize;
        let Some(w) = s.windows.get_mut(&id) else {
            return false;
        };
        let Some(Dialog {
            prompt: Prompt::Export(p),
            focus,
        }) = w.dialog.as_mut()
        else {
            return false;
        };
        match vk {
            27 => activate = Some(Action::Close),
            9 => {
                let buttons = &w.buttons;
                if !buttons.is_empty() {
                    let i = buttons.iter().position(|b| b.action == *focus).unwrap_or(0);
                    let step = if shift { buttons.len() - 1 } else { 1 };
                    *focus = buttons[(i + step) % buttons.len()].action;
                    p.replace_value = true;
                }
            }
            13 | 32 => {
                if let UiAction::Export(a) = *focus {
                    activate = Some(if a == Action::Value && vk == 13 {
                        Action::Start
                    } else {
                        a
                    });
                }
            }
            _ if *focus == UiAction::Export(Action::Value) && !p.busy() && !p.finished => {
                p.error = None;
                match vk {
                    65 if ctrl => p.replace_value = true,
                    8 | 46 => {
                        if p.replace_value || vk == 46 {
                            p.value.clear()
                        } else {
                            p.value.pop();
                        }
                        p.replace_value = false;
                    }
                    48..=57 | 96..=105 => {
                        if p.replace_value {
                            p.value.clear();
                            p.replace_value = false;
                        }
                        if p.value.len() < 5 {
                            p.value
                                .push((if vk >= 96 { vk - 48 } else { vk }) as u8 as char);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        if activate.is_none() {
            render_window(s, id);
        }
        true
    });
    if let Some(action) = activate {
        dispatch(hwnd, action);
    }
    handled
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{Duration, Instant},
    };

    fn run(batch: &mut Panel, stop: bool) {
        batch.running = Some(
            Worker::launch(
                Input::Batch(batch.files.clone(), true),
                batch.checked().unwrap(),
                batch.folder.clone().unwrap(),
            )
            .unwrap(),
        );
        if stop {
            batch
                .running
                .as_ref()
                .unwrap()
                .stop
                .store(true, Ordering::Relaxed);
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while batch.busy() {
            batch.poll();
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(batch.finished);
    }

    #[test]
    fn mixed_batch_skips_animation_and_continues_after_error() {
        let dir = std::env::temp_dir().join(format!("lv-export-batch-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let gif = dir.join("动图.gif");
        fs::write(&gif, crate::edit_test::two_frame_gif()).unwrap();
        let bad = dir.join("损坏.png");
        fs::write(&bad, b"bad").unwrap();
        let good = dir.join("照片.jpg");
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/theme-landscape.jpg"),
            &good,
        )
        .unwrap();
        let mut batch = Panel::new(None);
        batch.options.size = Size::Longest;
        batch.value = "96".into();
        batch.choose(vec![bad.clone(), gif.clone(), good.clone(), good.clone()]);
        run(&mut batch, false);
        assert!(batch.error.is_none());
        assert_eq!(batch.report.successes, 2);
        assert_eq!(batch.report.errors.len(), 2);
        assert_eq!(batch.report.errors[0].0, bad);
        assert!(batch.report.errors[1].1.contains("动图"));
        let dest = dir.join("LumaView 导出");
        for name in ["照片_export.png", "照片_export_2.png"] {
            let path = dest.join(name);
            let img = lumaview_image::loader::decode_for_batch(&path, true).unwrap();
            assert_eq!(img.width().max(img.height()), 96);
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(dest).unwrap();
        for path in [bad, gif, good] {
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn invalid_directory_aborts_before_processing_files() {
        let mut batch = Panel::new(None);
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        batch.choose(vec![file.clone(); 2]);
        batch.folder = Some(file);
        run(&mut batch, false);
        assert!(batch.error.unwrap().contains("无法创建导出目录"));
        assert_eq!(batch.report.processed(), 0);
    }

    #[test]
    fn stopping_a_batch_leaves_unprocessed_items() {
        let dir = std::env::temp_dir().join(format!("lv-export-stop-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut batch = Panel::new(None);
        batch.choose(vec![dir.join("missing.jpg"); 40]);
        run(&mut batch, true);
        assert!(batch.error.is_none());
        assert!(batch.report.processed() < batch.count());
        fs::remove_dir(batch.folder.unwrap()).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
