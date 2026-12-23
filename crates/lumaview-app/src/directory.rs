//! Directory metadata and immutable navigation snapshots shared by viewer windows.
use crate::decode_pool::{WM_APP_NAV_READY, path_cache_key};
use crossbeam_channel::Sender;
use lumaview_core::config::{FolderSort, SortField};
use lumaview_image::{FolderNav, metadata::capture_time, nav::compare_names};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering::Relaxed},
};
use std::time::{Instant, SystemTime};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

struct Photo {
    path: PathBuf,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    size: Option<u64>,
    taken: OnceLock<Option<[u16; 6]>>,
}

fn scan(dir: &Path, cancel: &AtomicBool) -> Vec<Photo> {
    // On Windows DirEntry already contains these attributes. Never stat in a comparator.
    let mut photos: Vec<_> = FolderNav::entries(dir)
        .take_while(|_| !cancel.load(Relaxed))
        .map(|entry| {
            let meta = entry.metadata().ok();
            Photo {
                path: entry.path(),
                modified: meta.as_ref().and_then(|m| m.modified().ok()),
                created: meta.as_ref().and_then(|m| m.created().ok()),
                size: meta.map(|m| m.len()),
                taken: OnceLock::new(),
            }
        })
        .collect();
    // Stable sorts of the indices below use this natural order to break ties.
    if !cancel.load(Relaxed) {
        photos.sort_unstable_by(|a, b| compare_names(&a.path, &b.path));
    }
    photos
}

fn compare<T: Ord>(a: &Option<T>, b: &Option<T>, desc: bool) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) if desc => b.cmp(a),
        (Some(a), Some(b)) => a.cmp(b),
        _ => a.is_none().cmp(&b.is_none()),
    }
}

fn order(photos: &[Photo], sort: FolderSort, cancel: &AtomicBool) -> Option<Vec<usize>> {
    let mut indices: Vec<_> = (0..photos.len()).collect();
    let desc = sort.descending;
    match sort.field {
        SortField::Name => {
            if desc {
                indices.reverse()
            }
        }
        SortField::Taken => {
            for photo in photos {
                if cancel.load(Relaxed) {
                    return None;
                }
                photo.taken.get_or_init(|| capture_time(&photo.path));
            }
            indices.sort_by(|&a, &b| {
                compare(
                    photos[a].taken.get().unwrap(),
                    photos[b].taken.get().unwrap(),
                    desc,
                )
            });
        }
        SortField::Extension => {
            let keys: Vec<_> = photos
                .iter()
                .map(|p| p.path.extension().map(|s| s.to_ascii_lowercase()))
                .collect();
            indices.sort_by(|&a, &b| compare(&keys[a], &keys[b], desc));
        }
        SortField::Modified => {
            indices.sort_by(|&a, &b| compare(&photos[a].modified, &photos[b].modified, desc))
        }
        SortField::Created => {
            indices.sort_by(|&a, &b| compare(&photos[a].created, &photos[b].created, desc))
        }
        SortField::Size => {
            indices.sort_by(|&a, &b| compare(&photos[a].size, &photos[b].size, desc))
        }
    }
    (!cancel.load(Relaxed)).then_some(indices)
}

pub struct View {
    pub scanned: Instant,
    pub dirty: bool,
    pub sort: FolderSort,
    photos: Arc<Vec<Photo>>,
    paths: Arc<Vec<PathBuf>>,
    positions: HashMap<String, usize>,
}

impl View {
    fn new(
        photos: Arc<Vec<Photo>>,
        scanned: Instant,
        sort: FolderSort,
        cancel: &AtomicBool,
    ) -> Option<Self> {
        let indices = order(&photos, sort, cancel)?;
        let mut positions = HashMap::with_capacity(indices.len());
        let paths = indices
            .into_iter()
            .enumerate()
            .map(|(i, idx)| {
                let p = &photos[idx].path;
                positions.insert(path_cache_key(p), i);
                p.clone()
            })
            .collect();
        Some(Self {
            scanned,
            dirty: false,
            sort,
            photos,
            paths: Arc::new(paths),
            positions,
        })
    }

    pub fn select(&self, current: &Path) -> Option<FolderNav> {
        let index = *self.positions.get(&path_cache_key(current))?;
        Some(FolderNav::from_shared_files(self.paths.clone(), index))
    }
}

pub struct Ready {
    pub key: String,
    pub view: View,
    pub cancel: Arc<AtomicBool>,
    pub complete: bool,
}

pub fn start(
    dir: PathBuf,
    previous: Option<&View>,
    sort: FolderSort,
    tx: Sender<Ready>,
    hwnd: isize,
) -> std::io::Result<Arc<AtomicBool>> {
    let cached = previous.map(|v| (v.photos.clone(), v.scanned, v.dirty));
    let token = Arc::new(AtomicBool::new(false));
    let cancel = token.clone();
    std::thread::Builder::new()
        .name("lumaview-dir-sort".into())
        .spawn(move || {
            let fresh = cached.is_none();
            let (photos, scanned) = match cached {
                Some((photos, scanned, false)) => (photos, scanned),
                previous => {
                    let photos = scan(&dir, &cancel);
                    if let Some((old, _, _)) = previous {
                        // Merge the two natural orders so deleting or renaming a photo
                        // doesn't trigger another EXIF read of every remaining file.
                        let mut prior = old.iter().peekable();
                        for photo in &photos {
                            while prior
                                .peek()
                                .is_some_and(|p| compare_names(&p.path, &photo.path).is_lt())
                            {
                                prior.next();
                            }
                            if let Some(p) = prior.peek()
                                && p.path == photo.path
                                && p.size == photo.size
                                && p.modified.is_some()
                                && p.modified == photo.modified
                                && let Some(date) = p.taken.get()
                            {
                                let _ = photo.taken.set(*date);
                            }
                        }
                    }
                    (Arc::new(photos), Instant::now())
                }
            };
            let publish = |sort, complete| {
                if cancel.load(Relaxed) {
                    return false;
                }
                let Some(view) = View::new(photos.clone(), scanned, sort, &cancel) else {
                    return false;
                };
                if cancel.load(Relaxed)
                    || tx
                        .send(Ready {
                            key: path_cache_key(&dir),
                            view,
                            cancel: cancel.clone(),
                            complete,
                        })
                        .is_err()
                {
                    return false;
                }
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(hwnd as *mut _)),
                        WM_APP_NAV_READY,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
                true
            };
            // A saved capture-time preference must not delay browsing a newly opened folder.
            if fresh
                && photos.len() > 1
                && sort.field == SortField::Taken
                && !publish(FolderSort::default(), false)
            {
                return;
            }
            publish(sort, true);
        })?;
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn photo(name: &str, n: u64) -> Photo {
        let stamp = SystemTime::UNIX_EPOCH + Duration::from_secs(n);
        Photo {
            path: PathBuf::from(name),
            size: Some(n),
            modified: Some(stamp),
            created: Some(stamp),
            taken: OnceLock::from((n > 0).then_some([2026, 1, 1, 0, 0, n as u16])),
        }
    }

    #[test]
    fn ordering_is_stable_and_missing_dates_are_last_both_ways() {
        use SortField::*;
        let photos = [
            photo("a1.png", 1),
            photo("a2.JPG", 0),
            photo("a10.jpg", 2),
            photo("b.png", 1),
        ];
        let cancel = AtomicBool::new(false);
        let sorted =
            |field, descending| order(&photos, FolderSort { field, descending }, &cancel).unwrap();
        assert_eq!(sorted(Name, true), [3, 2, 1, 0]);
        assert_eq!(sorted(Extension, false), [1, 2, 0, 3]);
        assert_eq!(sorted(Extension, true), [0, 3, 1, 2]);
        for field in [Size, Modified, Created] {
            assert_eq!(sorted(field, false), [1, 0, 3, 2]);
            assert_eq!(sorted(field, true), [2, 0, 3, 1]);
        }
        assert_eq!(sorted(Taken, false), [0, 3, 2, 1]);
        assert_eq!(sorted(Taken, true), [2, 0, 3, 1]);
        cancel.store(true, Relaxed);
        assert!(
            order(
                &photos,
                FolderSort {
                    field: Taken,
                    descending: false
                },
                &cancel
            )
            .is_none()
        );
    }

    #[test]
    fn scan_reuses_exif_and_preserves_current_across_views() {
        let dir = std::env::temp_dir().join(format!("lv-sort-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        // Little-endian TIFF with ExifIFD at byte 26 and DateTimeOriginal at byte 44.
        let mut tiff = vec![
            73, 73, 42, 0, 8, 0, 0, 0, 1, 0, 105, 135, 4, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0, 0, 0, 0,
            1, 0, 3, 144, 2, 0, 20, 0, 0, 0, 44, 0, 0, 0, 0, 0, 0, 0,
        ];
        tiff.extend_from_slice(b"2025:02:19 20:31:45\0");
        let dated = dir.join("scene10.tif");
        let undated = dir.join("scene2.tif");
        std::fs::write(&dated, tiff).unwrap();
        std::fs::write(&undated, b"unsupported").unwrap();
        let cancel = AtomicBool::new(false);
        let photos = Arc::new(scan(&dir, &cancel));
        assert_eq!(photos[0].path, undated);
        assert!(photos[1].taken.get().is_none());
        let sort = FolderSort {
            field: SortField::Taken,
            descending: false,
        };
        let view = View::new(photos.clone(), Instant::now(), sort, &cancel).unwrap();
        assert_eq!(
            photos[1].taken.get(),
            Some(&Some([2025, 2, 19, 20, 31, 45]))
        );
        std::fs::remove_file(&dated).unwrap();
        std::fs::remove_file(&undated).unwrap();
        std::fs::remove_dir(dir).unwrap();
        let mut nav = view.select(&undated).unwrap();
        assert_eq!(nav.index(), 1);
        assert_eq!(nav.prev(), Some(dated.as_path()));
        assert_eq!(view.select(&undated).unwrap().index(), 1);
        assert_eq!(
            order(
                &photos,
                FolderSort {
                    descending: true,
                    ..sort
                },
                &cancel
            )
            .unwrap(),
            [1, 0]
        );
    }

    #[test]
    #[ignore = "large directory sorting benchmark"]
    fn large_folder_sort() {
        let count = 100_000;
        let photos: Arc<Vec<Photo>> = Arc::new(
            (0..count)
                .map(|n| photo(&format!("C:/photos/IMG_{n}.jpg"), n * 31991 % count))
                .collect(),
        );
        for field in [SortField::Name, SortField::Size, SortField::Taken] {
            let start = Instant::now();
            let view = View::new(
                photos.clone(),
                start,
                FolderSort {
                    field,
                    descending: true,
                },
                &AtomicBool::new(false),
            )
            .unwrap();
            let sorted = start.elapsed();
            let start = Instant::now();
            let nav = view.select(Path::new("C:/photos/IMG_50000.jpg")).unwrap();
            assert_eq!(nav.len(), count as usize);
            println!(
                "{field:?} 100k cached metadata, build {sorted:?}, select {:?}",
                start.elapsed()
            );
        }
    }
}
