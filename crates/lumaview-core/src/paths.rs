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

pub fn canonical_exe_path() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(std::fs::canonicalize(&exe).unwrap_or(exe))
}
