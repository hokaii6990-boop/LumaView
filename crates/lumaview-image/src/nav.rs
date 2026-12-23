use crate::loader::is_supported_image;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Default, Clone)]
pub struct FolderNav {
    files: Arc<Vec<PathBuf>>,
    index: usize,
    backwards: bool,
}

impl FolderNav {
    /// Scans all supported images in `current`'s parent directory using directory entry metadata
    /// (`file_type`) to avoid per-file `stat` round-trips over SMB/network shares.
    pub fn scan_dir(dir: &Path) -> Vec<PathBuf> {
        let mut files: Vec<_> = Self::entries(dir).map(|e| e.path()).collect();
        Self::sort(&mut files);
        files
    }

    pub fn entries(dir: &Path) -> impl Iterator<Item = std::fs::DirEntry> {
        std::fs::read_dir(dir)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .filter(|e| {
                let name = e.file_name();
                if !is_supported_image(Path::new(&name)) {
                    return false;
                }
                match e.file_type() {
                    Ok(ft) if ft.is_file() => true,
                    Ok(ft) if ft.is_symlink() => e.path().is_file(),
                    Ok(_) => false,
                    Err(_) => e.path().is_file(),
                }
            })
    }

    fn sort(files: &mut [PathBuf]) {
        files.sort_by(|a, b| compare_names(a, b));
    }

    pub fn rename_in_place(&mut self, old: &Path, new: &Path) -> Option<usize> {
        let i = self
            .files
            .iter()
            .position(|p| p.as_os_str().eq_ignore_ascii_case(old.as_os_str()))?;
        Arc::make_mut(&mut self.files)[i] = new.to_owned();
        Some(i)
    }

    /// Update a naturally sorted list without sorting the whole folder on the UI thread.
    pub fn rename(&mut self, old: &Path, new: &Path) {
        let Some(i) = self.rename_in_place(old, new) else {
            return;
        };
        let files = Arc::make_mut(&mut self.files);
        let entry = files.remove(i);
        let j = files.partition_point(|p| compare_names(p, &entry).is_lt());
        files.insert(j, entry);
        if self.index == i {
            self.index = j;
        } else if i < self.index && self.index <= j {
            self.index -= 1;
        } else if j <= self.index && self.index < i {
            self.index += 1;
        }
    }

    pub fn from_sorted_files(mut files: Vec<PathBuf>, current: &Path) -> Self {
        let cur_name = current
            .file_name()
            .map(|s| s.to_string_lossy().to_ascii_lowercase());
        let index = files
            .iter()
            .position(|p| {
                p.file_name()
                    .map(|s| s.to_string_lossy().to_ascii_lowercase())
                    == cur_name
            })
            .unwrap_or_else(|| {
                // The file may have appeared since the folder was cached.
                files.push(current.to_owned());
                Self::sort(&mut files);
                files.iter().position(|p| p == current).unwrap_or(0)
            });

        Self::from_shared_files(Arc::new(files), index)
    }

    pub fn from_shared_files(files: Arc<Vec<PathBuf>>, index: usize) -> Self {
        let index = index.min(files.len().saturating_sub(1));
        Self {
            files,
            index,
            backwards: false,
        }
    }

    pub fn single(current: &Path) -> Self {
        Self {
            files: Arc::new(vec![current.to_path_buf()]),
            index: 0,
            backwards: false,
        }
    }

    pub fn from_file(current: &Path) -> Self {
        let Some(dir) = current.parent() else {
            return Self::single(current);
        };
        Self::from_sorted_files(Self::scan_dir(dir), current)
    }

    pub fn neighbor_paths(&self) -> (Option<PathBuf>, Option<PathBuf>) {
        if self.files.len() <= 1 {
            return (None, None);
        }
        let next_idx = (self.index + 1) % self.files.len();
        let prev_idx = if self.index == 0 {
            self.files.len() - 1
        } else {
            self.index - 1
        };
        let next = self.files.get(next_idx).cloned();
        let prev = if prev_idx != next_idx {
            self.files.get(prev_idx).cloned()
        } else {
            None
        };
        (next, prev)
    }

    pub fn prefers_previous(&self) -> bool {
        self.backwards
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn index(&self) -> usize {
        self.index
    }

    pub fn files(&self) -> &[PathBuf] {
        &self.files
    }

    pub fn set_index(&mut self, idx: usize) -> Option<&Path> {
        if self.files.is_empty() {
            return None;
        }
        let target = idx.min(self.files.len() - 1);
        if target != self.index {
            self.backwards = target < self.index;
        }
        self.index = target;
        self.current()
    }

    /// Removes the current entry (e.g. after deleting to Recycle Bin) and returns the next path to display.
    pub fn remove_current(&mut self) -> Option<PathBuf> {
        if self.files.is_empty() {
            return None;
        }
        Arc::make_mut(&mut self.files).remove(self.index);
        if self.files.is_empty() {
            self.index = 0;
            return None;
        }
        if self.index >= self.files.len() {
            self.index = self.files.len() - 1;
        }
        self.current().map(|p| p.to_path_buf())
    }

    pub fn current(&self) -> Option<&Path> {
        self.files.get(self.index).map(|p| p.as_path())
    }

    /// Drop a recycled photo from other viewers' filmstrips without jumping.
    pub fn remove_path(&mut self, path: &Path) -> bool {
        let Some(idx) = self
            .files
            .iter()
            .position(|p| p.as_os_str().eq_ignore_ascii_case(path.as_os_str()))
        else {
            return false;
        };
        if idx == self.index {
            self.remove_current();
        } else {
            Arc::make_mut(&mut self.files).remove(idx);
            if idx < self.index {
                self.index -= 1;
            }
        }
        true
    }

    pub fn next_image(&mut self) -> Option<&Path> {
        if self.files.len() <= 1 {
            return self.current();
        }
        self.backwards = false;
        self.index = (self.index + 1) % self.files.len();
        self.current()
    }

    pub fn prev(&mut self) -> Option<&Path> {
        if self.files.len() <= 1 {
            return self.current();
        }
        self.backwards = true;
        self.index = if self.index == 0 {
            self.files.len() - 1
        } else {
            self.index - 1
        };
        self.current()
    }
}

pub fn compare_names(a: &Path, b: &Path) -> Ordering {
    let na = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let nb = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
    natural_cmp(na, nb).then_with(|| a.cmp(b))
}

/// Natural numeric sort (e.g., `img2.png` < `img10.png`), case-insensitive.
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ia = a.bytes().peekable();
    let mut ib = b.bytes().peekable();

    loop {
        match (ia.peek(), ib.peek()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(&ca), Some(&cb)) if ca.is_ascii_digit() && cb.is_ascii_digit() => {
                let mut na: u64 = 0;
                let mut la: usize = 0;
                while let Some(&d) = ia.peek() {
                    if !d.is_ascii_digit() {
                        break;
                    }
                    na = na.saturating_mul(10).saturating_add((d - b'0') as u64);
                    la += 1;
                    ia.next();
                }
                let mut nb: u64 = 0;
                let mut lb: usize = 0;
                while let Some(&d) = ib.peek() {
                    if !d.is_ascii_digit() {
                        break;
                    }
                    nb = nb.saturating_mul(10).saturating_add((d - b'0') as u64);
                    lb += 1;
                    ib.next();
                }
                match na.cmp(&nb) {
                    Ordering::Equal => {
                        if la != lb {
                            return la.cmp(&lb);
                        }
                    }
                    ord => return ord,
                }
            }
            (Some(&ca), Some(&cb)) => {
                ia.next();
                ib.next();
                let ord = ca.to_ascii_lowercase().cmp(&cb.to_ascii_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_sort_orders_numbers_numerically() {
        assert_eq!(natural_cmp("img2.png", "img10.png"), Ordering::Less);
        assert_eq!(natural_cmp("Photo_01.jpg", "photo_2.jpg"), Ordering::Less);
        assert_eq!(natural_cmp("a.png", "a.png"), Ordering::Equal);
    }

    #[test]
    fn renamed_files_move_without_changing_the_selected_photo() {
        let files = ["a1.png", "a2.png", "a10.png"].map(PathBuf::from).to_vec();
        let mut nav = FolderNav::from_sorted_files(files, Path::new("a2.png"));
        nav.rename(Path::new("a2.png"), Path::new("a20.png"));
        assert_eq!(nav.index(), 2);
        assert_eq!(nav.current(), Some(Path::new("a20.png")));
        nav.rename(Path::new("a1.png"), Path::new("a30.png"));
        assert_eq!(nav.index(), 1);
        assert_eq!(nav.current(), Some(Path::new("a20.png")));
        assert_eq!(nav.next_image(), Some(Path::new("a30.png")));
        assert!(nav.remove_path(Path::new("a20.png")));
        assert_eq!(nav.current(), Some(Path::new("a30.png")));
        assert_eq!(nav.index(), 1);
    }

    #[test]
    fn sorted_nav_and_neighbors_preserve_position() {
        let files = vec![
            PathBuf::from("a.jpg"),
            PathBuf::from("b.jpg"),
            PathBuf::from("c.jpg"),
        ];
        let mut nav = FolderNav::from_sorted_files(files, Path::new("b.jpg"));
        assert_eq!(nav.index(), 1);
        assert_eq!(
            nav.neighbor_paths(),
            (Some(PathBuf::from("c.jpg")), Some(PathBuf::from("a.jpg")))
        );
        assert_eq!(nav.next_image(), Some(Path::new("c.jpg")));
        assert_eq!(
            nav.neighbor_paths(),
            (Some(PathBuf::from("a.jpg")), Some(PathBuf::from("b.jpg")))
        );
        let after_del = nav.remove_current();
        assert_eq!(after_del, Some(PathBuf::from("b.jpg")));
        assert_eq!(nav.len(), 2);
    }
}
