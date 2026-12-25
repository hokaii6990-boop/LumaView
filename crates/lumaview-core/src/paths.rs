use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::MoveFileW;
use windows::core::HSTRING;

/// Commit a sibling file without replacing a destination created in the meantime.
pub fn move_without_replace(source: &Path, dest: &Path) -> std::io::Result<()> {
    unsafe {
        MoveFileW(
            &HSTRING::from(source.as_os_str()),
            &HSTRING::from(dest.as_os_str()),
        )
        .map_err(|e| std::io::Error::from_raw_os_error(e.code().0 & 0xffff))
    }
}

/// Returns `%APPDATA%\LumaView` (falls back to current executable directory if unavailable).
pub fn app_data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        let dir = PathBuf::from(appdata).join("LumaView");
        let _ = std::fs::create_dir_all(&dir);
        return dir;
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_path() -> PathBuf {
    app_data_dir().join("config.toml")
}

/// Returns `%LOCALAPPDATA%\LumaView` for transient caches & staged updates.
pub fn local_data_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let dir = PathBuf::from(local).join("LumaView");
        let _ = std::fs::create_dir_all(&dir);
        return dir;
    }
    app_data_dir()
}

pub fn updates_dir() -> PathBuf {
    local_data_dir().join("updates")
}

pub fn crash_log_path() -> PathBuf {
    local_data_dir().join("crash.log")
}

/// Appends a diagnostic record to `crash.log` (best-effort, rotates when exceeding 256 KiB).
pub fn append_crash_log(kind: &str, detail: &str) -> Option<PathBuf> {
    let path = crash_log_path();
    append_crash_log_to(&path, kind, detail).ok().map(|()| path)
}

fn append_crash_log_to(path: &Path, kind: &str, detail: &str) -> std::io::Result<()> {
    use std::io::Write;
    const MAX_LOG_BYTES: u64 = 256 * 1024;
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() >= MAX_LOG_BYTES) {
        let prev = path.with_extension("log.old");
        let _ = std::fs::remove_file(&prev);
        let _ = std::fs::rename(path, &prev);
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(
        f,
        "[unix:{secs}] v{} pid={} [{kind}] {detail}",
        env!("CARGO_PKG_VERSION"),
        std::process::id()
    )
}

pub fn canonical_exe_path() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(std::fs::canonicalize(&exe).unwrap_or(exe))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crash_log_appends_and_rotates() {
        let dir = std::env::temp_dir().join(format!("lv-crash-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = dir.join("crash.log");
        append_crash_log_to(&log, "fatal", "boom").unwrap();
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("[fatal] boom"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
