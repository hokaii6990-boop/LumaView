use crossbeam_channel::Sender;
use lumaview_image::{
    DecodedImage, FolderNav,
    loader::{
        FileVersion, JpegPreview, decode_thumbnail_with_options, decode_with_preview, jpeg_preview,
    },
};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_IMAGE_LOADED: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 3;
pub const WM_APP_NAV_READY: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 4;
pub const WM_APP_PREFETCH_DONE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 5;
pub const WM_APP_THUMB_DONE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 6;

pub const MAX_DECODED_CACHE_BYTES: usize = 96 * 1024 * 1024;
pub const MAX_DECODED_CACHE_ENTRIES: usize = 4;
pub const MAX_THUMB_CACHE_ENTRIES: usize = 64;
pub const DIR_CACHE_TTL_SECS: u64 = 10;

pub fn path_cache_key(p: &Path) -> String {
    p.to_string_lossy().to_ascii_lowercase()
}

pub struct DecodeJob {
    pub hwnd_raw: isize,
    pub load_gen: u64,
    pub path: PathBuf,
    pub prefetch: bool,
    pub enable_icc: bool,
    pub cached: Option<Arc<DecodedImage>>,
}

pub struct LoadedEvent {
    pub hwnd_raw: isize,
    pub load_gen: u64,
    pub path: PathBuf,
    pub result: std::result::Result<Arc<DecodedImage>, String>,
}

pub type BackgroundResult = (PathBuf, u64, Option<Arc<DecodedImage>>);
struct ThumbJob {
    path: PathBuf,
    ticket: u64,
    icc: bool,
    source: Option<Arc<DecodedImage>>,
}

fn run_thumb(job: &ThumbJob) -> Option<Arc<DecodedImage>> {
    if let Some(src) = &job.source
        && src.icc == job.icc
        && src.version.is_some()
        && src.version == FileVersion::read(&job.path).ok()
    {
        return src.thumbnail(128).map(Arc::new);
    }
    decode_thumbnail_with_options(&job.path, 128, job.icc)
        .ok()
        .map(Arc::new)
}

struct PreviewRequest {
    hwnd: isize,
    generation: u64,
    raw: Arc<Vec<u8>>,
    icc: bool,
}

pub struct PreviewEvent {
    pub hwnd: isize,
    pub generation: u64,
    pub image: JpegPreview,
}

fn run_job(
    job: &DecodeJob,
    previews: Option<&Sender<PreviewRequest>>,
) -> Result<Arc<DecodedImage>, String> {
    // Never block the message loop on SMB file attributes.
    if let Some(img) = &job.cached
        && img.icc == job.enable_icc
        && let Some(v) = img.version
        && FileVersion::read(&job.path).ok() == Some(v)
    {
        return Ok(img.clone());
    }
    let img = decode_with_preview(&job.path, job.enable_icc, true, |raw| {
        if let Some(tx) = previews {
            let _ = tx.try_send(PreviewRequest {
                hwnd: job.hwnd_raw,
                generation: job.load_gen,
                raw,
                icc: job.enable_icc,
            });
        }
    })
    .map_err(|e| format!("{e:#}"))?;
    if img.version.is_some() && img.version != FileVersion::read(&job.path).ok() {
        return Err("图片在加载时被修改，请刷新".into());
    }
    Ok(Arc::new(img))
}

#[derive(Default)]
struct DecodeQueue {
    jobs: VecDeque<DecodeJob>,
    // Only running prefetches can be promoted. Queued ones are replaced
    // by regular foreground jobs, and completed tickets are never reused.
    running: HashMap<u64, Option<DecodeJob>>,
}

impl DecodeQueue {
    fn take_next(&mut self) -> DecodeJob {
        let job = self.jobs.pop_front().unwrap();
        if job.prefetch {
            self.running.insert(job.load_gen, None);
        }
        job
    }

    fn push(&mut self, job: DecodeJob, promote: Option<u64>) {
        if job.prefetch {
            self.jobs.push_back(job);
            return;
        }
        self.jobs.retain(|old| {
            if old.prefetch {
                Some(old.load_gen) != promote
            } else {
                old.hwnd_raw != job.hwnd_raw
            }
        });
        if let Some(slot) = promote.and_then(|ticket| self.running.get_mut(&ticket))
            && slot.is_none()
        {
            *slot = Some(job);
        } else {
            self.jobs.push_front(job);
        }
    }
}

pub struct DecodePool {
    pub preview_rx: crossbeam_channel::Receiver<PreviewEvent>,
    queue: Arc<(Mutex<DecodeQueue>, Condvar)>,
    thumb_queue: Arc<(Mutex<VecDeque<ThumbJob>>, Condvar)>,
    latest_win_gen: Arc<Mutex<HashMap<isize, u64>>>,
}

impl DecodePool {
    pub fn new(
        ipc_hwnd_raw: isize,
        loaded_tx: Sender<LoadedEvent>,
        prefetch_tx: Sender<BackgroundResult>,
        thumb_tx: Sender<BackgroundResult>,
    ) -> Self {
        let queue = Arc::new((Mutex::new(DecodeQueue::default()), Condvar::new()));
        let thumb_queue = Arc::new((Mutex::new(VecDeque::<ThumbJob>::new()), Condvar::new()));
        let latest_win_gen = Arc::new(Mutex::new(HashMap::<isize, u64>::new()));

        // No pending preview queue. An occupied decoder must never hold up the
        // full image, nor retain compressed files from a burst of navigation.
        let (requests, rx) = crossbeam_channel::bounded::<PreviewRequest>(0);
        let (preview_tx, preview_rx) = crossbeam_channel::bounded(1);
        let generations = latest_win_gen.clone();
        std::thread::Builder::new()
            .name("lumaview-preview".into())
            .spawn(move || {
                while let Ok(req) = rx.recv() {
                    let current = || {
                        generations
                            .lock()
                            .is_ok_and(|m| m.get(&req.hwnd) == Some(&req.generation))
                    };
                    if current()
                        && let Ok(image) = jpeg_preview(&req.raw, req.icc)
                        && current()
                        && preview_tx
                            .try_send(PreviewEvent {
                                hwnd: req.hwnd,
                                generation: req.generation,
                                image,
                            })
                            .is_ok()
                    {
                        unsafe {
                            let _ = PostMessageW(
                                Some(HWND(ipc_hwnd_raw as *mut _)),
                                WM_APP_IMAGE_LOADED,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                }
            })
            .ok();

        for idx in 0..4 {
            let previews = requests.clone();
            let q_arc = Arc::clone(&queue);
            let gen_arc = Arc::clone(&latest_win_gen);
            let l_tx = loaded_tx.clone();
            let p_tx = prefetch_tx.clone();
            std::thread::Builder::new()
                .name(format!("lumaview-decode-{idx}"))
                .spawn(move || {
                    loop {
                        let mut job = {
                            let (lock, cvar) = &*q_arc;
                            let mut q = match lock.lock() {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                            while q.jobs.is_empty() {
                                q = match cvar.wait(q) {
                                    Ok(g) => g,
                                    Err(_) => return,
                                };
                            }
                            q.take_next()
                        };

                        if job.prefetch {
                            let result = run_job(&job, None).ok();
                            let promoted = q_arc
                                .0
                                .lock()
                                .unwrap()
                                .running
                                .remove(&job.load_gen)
                                .flatten();
                            if let Some(mut foreground) = promoted {
                                // run_job rechecks the file version and ICC before reuse.
                                foreground.cached = result;
                                job = foreground;
                            } else {
                                if p_tx.send((job.path, job.load_gen, result)).is_ok() {
                                    unsafe {
                                        let _ = PostMessageW(
                                            Some(HWND(ipc_hwnd_raw as *mut _)),
                                            WM_APP_PREFETCH_DONE,
                                            WPARAM(0),
                                            LPARAM(0),
                                        );
                                    }
                                }
                                continue;
                            }
                        }
                        let stale = gen_arc
                            .lock()
                            .ok()
                            .and_then(|m| m.get(&job.hwnd_raw).copied())
                            .is_none_or(|cur| cur != job.load_gen);
                        if stale {
                            continue;
                        }
                        let result = run_job(&job, Some(&previews));
                        let _ = l_tx.send(LoadedEvent {
                            hwnd_raw: job.hwnd_raw,
                            load_gen: job.load_gen,
                            path: job.path,
                            result,
                        });
                        unsafe {
                            let _ = PostMessageW(
                                Some(HWND(ipc_hwnd_raw as *mut _)),
                                WM_APP_IMAGE_LOADED,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                })
                .ok();
        }

        // Dedicated background thumbnail workers (keeps main image decode lane uncongested).
        for idx in 0..2 {
            let tq_arc = Arc::clone(&thumb_queue);
            let t_tx = thumb_tx.clone();
            std::thread::Builder::new()
                .name(format!("lumaview-thumb-{idx}"))
                .spawn(move || {
                    loop {
                        let job = {
                            let (lock, cvar) = &*tq_arc;
                            let mut q = match lock.lock() {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                            while q.is_empty() {
                                q = match cvar.wait(q) {
                                    Ok(g) => g,
                                    Err(_) => return,
                                };
                            }
                            q.pop_front().unwrap()
                        };
                        let decoded = run_thumb(&job);
                        if t_tx.send((job.path, job.ticket, decoded)).is_ok() {
                            unsafe {
                                let _ = PostMessageW(
                                    Some(HWND(ipc_hwnd_raw as *mut _)),
                                    WM_APP_THUMB_DONE,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        }
                    }
                })
                .ok();
        }

        Self {
            preview_rx,
            queue,
            thumb_queue,
            latest_win_gen,
        }
    }

    pub fn set_window_gen(&self, hwnd_raw: isize, generation: u64) {
        if let Ok(mut map) = self.latest_win_gen.lock() {
            map.insert(hwnd_raw, generation);
        }
    }

    pub fn remove_window(&self, hwnd_raw: isize) {
        if let Ok(mut map) = self.latest_win_gen.lock() {
            map.remove(&hwnd_raw);
        }
    }

    pub fn enqueue(&self, job: DecodeJob, promote: Option<u64>) {
        let (lock, cvar) = &*self.queue;
        if let Ok(mut q) = lock.lock() {
            q.push(job, promote);
            cvar.notify_one();
        }
    }

    pub fn prune(
        &self,
        thumbs: &std::collections::HashSet<String>,
        neighbors: &std::collections::HashSet<String>,
    ) {
        if let Ok(mut q) = self.queue.0.lock() {
            q.jobs
                .retain(|j| !j.prefetch || neighbors.contains(&path_cache_key(&j.path)));
        }
        if let Ok(mut q) = self.thumb_queue.0.lock() {
            q.retain(|j| thumbs.contains(&path_cache_key(&j.path)));
        }
    }
    pub fn enqueue_thumb(
        &self,
        path: PathBuf,
        ticket: u64,
        icc: bool,
        source: Option<Arc<DecodedImage>>,
    ) {
        let (lock, cvar) = &*self.thumb_queue;
        if let Ok(mut q) = lock.lock() {
            let job = ThumbJob {
                path,
                ticket,
                icc,
                source,
            };
            if job.source.is_some() {
                // Never pin a queue of large images beyond the LRU budget.
                for older in q.iter_mut() {
                    older.source = None;
                }
                q.push_front(job);
            } else {
                q.push_back(job);
            }
            cvar.notify_one();
        }
    }
}

#[derive(Default)]
pub struct DecodedCache {
    entries: VecDeque<(String, Arc<DecodedImage>)>,
    total_bytes: usize,
}

impl DecodedCache {
    pub fn get(&mut self, key: &str) -> Option<Arc<DecodedImage>> {
        let pos = self.entries.iter().position(|(k, _)| k == key)?;
        let item = self.entries.remove(pos)?;
        let arc = Arc::clone(&item.1);
        self.entries.push_back(item);
        Some(arc)
    }

    pub fn remove(&mut self, key: &str) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == key)
            && let Some((_, old)) = self.entries.remove(pos)
        {
            self.total_bytes = self.total_bytes.saturating_sub(old.total_bytes());
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
    }

    pub fn insert(&mut self, key: String, img: Arc<DecodedImage>) {
        self.remove(&key);
        let size = img.total_bytes();
        if size > MAX_DECODED_CACHE_BYTES {
            return;
        }
        while !self.entries.is_empty()
            && (self.entries.len() >= MAX_DECODED_CACHE_ENTRIES
                || self.total_bytes + size > MAX_DECODED_CACHE_BYTES)
        {
            if let Some((_, evicted)) = self.entries.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.total_bytes());
            }
        }
        self.total_bytes += size;
        self.entries.push_back((key, img));
    }
}

pub fn spawn_dir_scan(dir: PathBuf, nav_tx: Sender<(PathBuf, Vec<PathBuf>)>, ipc_hwnd_raw: isize) {
    std::thread::Builder::new()
        .name("lumaview-dir-scan".into())
        .spawn(move || {
            let files = FolderNav::scan_dir(&dir);
            if nav_tx.send((dir, files)).is_ok() {
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(ipc_hwnd_raw as *mut _)),
                        WM_APP_NAV_READY,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumaview_image::{ExifSummary, ImageMeta};

    #[test]
    fn foreground_replaces_queued_or_adopts_running_prefetch_only_by_ticket() {
        let job = |ticket, prefetch| DecodeJob {
            hwnd_raw: if prefetch { 0 } else { 1 },
            load_gen: ticket,
            path: "photo.jpg".into(),
            prefetch,
            enable_icc: true,
            cached: None,
        };
        let mut q = DecodeQueue::default();
        q.push(job(1, true), None);
        q.push(job(2, false), Some(1));
        assert_eq!(q.take_next().load_gen, 2);
        assert!(q.jobs.is_empty());
        q.push(job(3, true), None);
        assert_eq!(q.take_next().load_gen, 3);
        q.push(job(4, false), Some(3));
        assert!(q.jobs.is_empty());
        q.push(job(5, false), Some(1));
        assert_eq!(q.take_next().load_gen, 5);
        assert_eq!(q.running.remove(&3).flatten().unwrap().load_gen, 4);
    }

    fn dummy_img(path: &str, bytes: usize) -> DecodedImage {
        DecodedImage {
            meta: ImageMeta {
                path: PathBuf::from(path),
                file_name: path.to_string(),
                width: 10,
                height: 10,
                format_name: "PNG".to_string(),
                file_size: bytes as u64,
                has_alpha: false,
                frame_count: 1,
                exif: ExifSummary::default(),
            },
            bgra_premul: vec![1; bytes],
            frames: Vec::new(),
            stream: None,
            version: None,
            icc: true,
        }
    }

    #[test]
    fn decoded_cache_enforces_lru_and_clears_cleanly() {
        let mut cache = DecodedCache::default();
        for i in 0..6 {
            cache.insert(
                format!("k{i}"),
                Arc::new(dummy_img(&format!("img{i}.png"), 1024)),
            );
        }
        assert!(cache.get("k0").is_none());
        assert!(cache.get("k5").is_some());
        cache.clear();
        assert!(cache.get("k5").is_none());
    }
}

#[test]
fn replacement_and_color_change_bypass_cache() {
    let file = std::env::temp_dir().join(format!("lv-cache-{}.png", std::process::id()));
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    std::fs::copy(assets.join("logo-128.png"), &file).unwrap();
    let mut job = DecodeJob {
        hwnd_raw: 1,
        load_gen: 1,
        path: file.clone(),
        prefetch: false,
        enable_icc: true,
        cached: None,
    };
    let first = run_job(&job, None).unwrap();
    job.cached = Some(first.clone());
    assert!(Arc::ptr_eq(&first, &run_job(&job, None).unwrap()));
    job.enable_icc = false;
    assert!(!run_job(&job, None).unwrap().icc);
    job.enable_icc = true;
    std::fs::copy(assets.join("logo-256.png"), &file).unwrap();
    assert_eq!(run_job(&job, None).unwrap().meta.width, 256);
    std::fs::remove_file(file).unwrap();
}
