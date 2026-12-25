use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
    GetLastError, HANDLE, INVALID_HANDLE_VALUE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES, FILE_GENERIC_WRITE,
    FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_INBOUND, ReadFile, WriteFile,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    WaitNamedPipeW,
};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
use windows::core::{HSTRING, PCWSTR, w};

unsafe extern "system" {
    fn ProcessIdToSessionId(dwprocessid: u32, psessionid: *mut u32) -> i32;
}

const MUTEX_NAME: PCWSTR = w!("Local\\LumaView-SingleInstance-v1");
const EMPTY_TOKEN: &str = "__LUMAVIEW_OPEN_EMPTY__";
const QUIT_TOKEN: &str = "__LUMAVIEW_QUIT__";

static PIPE_NAME: LazyLock<HSTRING> = LazyLock::new(|| {
    let mut session_id = 0u32;
    unsafe {
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut session_id);
    }
    let user = std::env::var("USERNAME").unwrap_or_default();
    let domain = std::env::var("USERDOMAIN").unwrap_or_default();
    HSTRING::from(pipe_name_for_session(session_id, &domain, &user))
});

fn pipe_name_for_session(session_id: u32, domain: &str, user: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(domain.to_ascii_lowercase().as_bytes());
    hasher.update(b"\\");
    hasher.update(user.to_ascii_lowercase().as_bytes());
    let digest = hasher.finalize();
    let mut tag = String::with_capacity(16);
    for b in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(&mut tag, "{b:02x}");
    }
    format!(r"\\.\pipe\LumaView-SPMW-v1-s{session_id}-{tag}")
}

fn pipe_name() -> PCWSTR {
    PCWSTR(PIPE_NAME.as_ptr())
}

static IPC_STOPPING: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone)]
pub enum IpcCommand {
    Open(Vec<PathBuf>),
    Quit,
}

/// Kernel mutex guard held by the single primary LumaView process for its lifetime.
pub struct PrimaryLock(HANDLE);

impl Drop for PrimaryLock {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Attempts to claim single-instance leadership via a named kernel mutex.
/// Returns `Some(PrimaryLock)` only if no other LumaView process currently holds it.
pub fn acquire_primary_lock() -> Option<PrimaryLock> {
    unsafe {
        let Ok(handle) = CreateMutexW(None, false, MUTEX_NAME) else {
            return None;
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            return None;
        }
        Some(PrimaryLock(handle))
    }
}

/// Normalizes a filesystem path for IPC transport without hitting disk/SMB `canonicalize` syscalls
/// and without corrupting UNC network paths (`\\server\share`).
pub fn normalize_ipc_path(p: &Path) -> String {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let text = abs.to_string_lossy();
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        text.into_owned()
    }
}

fn send_pipe_payload(payload: &str, max_wait_ms: u64) -> bool {
    let deadline = Instant::now() + Duration::from_millis(max_wait_ms);
    unsafe {
        loop {
            let handle = CreateFileW(
                pipe_name(),
                FILE_GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            );
            match handle {
                Ok(h) if h != INVALID_HANDLE_VALUE => {
                    let bytes = payload.as_bytes();
                    let mut written = 0u32;
                    let ok = WriteFile(h, Some(bytes), Some(&mut written), None).is_ok()
                        && written as usize == bytes.len();
                    let _ = CloseHandle(h);
                    return ok;
                }
                _ => {
                    let err = GetLastError();
                    if Instant::now() >= deadline {
                        return false;
                    }
                    if err == ERROR_PIPE_BUSY {
                        let _ = WaitNamedPipeW(pipe_name(), 80);
                    } else if err == ERROR_FILE_NOT_FOUND {
                        std::thread::sleep(Duration::from_millis(20));
                    } else {
                        return false;
                    }
                }
            }
        }
    }
}

/// Attempts to hand off the requested file paths to an already-running LumaView process.
/// Returns `true` if successfully handed off (caller should exit immediately).
pub fn try_send_open_to_existing(paths: &[PathBuf], max_wait_ms: u64) -> bool {
    let payload = if paths.is_empty() {
        format!("{EMPTY_TOKEN}\n")
    } else {
        let mut s = String::new();
        for p in paths {
            s.push_str(&normalize_ipc_path(p));
            s.push('\n');
        }
        s
    };
    send_pipe_payload(&payload, max_wait_ms)
}

/// Asks an already-running LumaView process to close gracefully (used by installer/updater).
pub fn try_send_quit_to_existing() -> bool {
    send_pipe_payload(&format!("{QUIT_TOKEN}\n"), 200)
}

fn handle_pipe_client<F>(pipe_raw: isize, on_cmd: &F)
where
    F: Fn(IpcCommand),
{
    let pipe = HANDLE(pipe_raw as *mut _);
    let mut data = Vec::with_capacity(512);
    let mut buf = [0u8; 4096];
    loop {
        let mut read_bytes = 0u32;
        let ok = unsafe { ReadFile(pipe, Some(&mut buf), Some(&mut read_bytes), None) };
        if ok.is_err() || read_bytes == 0 {
            break;
        }
        data.extend_from_slice(&buf[..read_bytes as usize]);
        if data.len() > 1024 * 1024 {
            break;
        }
    }
    unsafe {
        let _ = DisconnectNamedPipe(pipe);
        let _ = CloseHandle(pipe);
    }

    if let Ok(text) = String::from_utf8(data) {
        let mut paths = Vec::new();
        let mut quit = false;
        let mut saw_empty = false;
        for line in text.lines() {
            let line = line.trim();
            if line == QUIT_TOKEN {
                quit = true;
                break;
            }
            if line == EMPTY_TOKEN {
                saw_empty = true;
                continue;
            }
            if !line.is_empty() {
                paths.push(PathBuf::from(line));
            }
        }
        if quit {
            on_cmd(IpcCommand::Quit);
        } else if !paths.is_empty() || saw_empty {
            on_cmd(IpcCommand::Open(paths));
        }
    }
}

/// Signals the background Named Pipe server to stop accepting connections and wakes it up.
pub fn stop_ipc_server() {
    IPC_STOPPING.store(true, Ordering::SeqCst);
    unsafe {
        if let Ok(h) = CreateFileW(
            pipe_name(),
            FILE_GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        ) && h != INVALID_HANDLE_VALUE
        {
            let _ = CloseHandle(h);
        }
    }
}

/// Spawns a background listener thread for incoming Named Pipe requests.
/// Hands off each connected client to a worker thread so the next pipe instance opens immediately.
pub fn start_ipc_server<F>(on_cmd: F)
where
    F: Fn(IpcCommand) + Send + Sync + 'static,
{
    IPC_STOPPING.store(false, Ordering::SeqCst);
    let on_cmd = std::sync::Arc::new(on_cmd);
    std::thread::Builder::new()
        .name("lumaview-ipc".into())
        .spawn(move || {
            loop {
                if IPC_STOPPING.load(Ordering::SeqCst) {
                    break;
                }
                let pipe = unsafe {
                    CreateNamedPipeW(
                        pipe_name(),
                        PIPE_ACCESS_INBOUND,
                        PIPE_TYPE_BYTE
                            | PIPE_READMODE_BYTE
                            | PIPE_WAIT
                            | PIPE_REJECT_REMOTE_CLIENTS,
                        PIPE_UNLIMITED_INSTANCES,
                        0,
                        65536,
                        0,
                        None,
                    )
                };
                if pipe == INVALID_HANDLE_VALUE || pipe == HANDLE::default() {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }

                let connected = unsafe {
                    match ConnectNamedPipe(pipe, None) {
                        Ok(()) => true,
                        Err(_) => GetLastError() == ERROR_PIPE_CONNECTED,
                    }
                };

                if IPC_STOPPING.load(Ordering::SeqCst) {
                    unsafe {
                        if connected {
                            let _ = DisconnectNamedPipe(pipe);
                        }
                        let _ = CloseHandle(pipe);
                    }
                    break;
                }

                if connected {
                    let raw = pipe.0 as isize;
                    let cb = std::sync::Arc::clone(&on_cmd);
                    std::thread::spawn(move || {
                        handle_pipe_client(raw, &*cb);
                    });
                } else {
                    unsafe {
                        let _ = CloseHandle(pipe);
                    }
                }
            }
        })
        .ok();
}

#[allow(dead_code)]
fn _unused_attr(_: FILE_FLAGS_AND_ATTRIBUTES) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_preserves_unc_and_strips_verbatim_prefix() {
        let p = Path::new(r"\\?\UNC\fileserver\share\test.jpg");
        assert_eq!(normalize_ipc_path(p), r"\\fileserver\share\test.jpg");

        let unc = Path::new(r"\\192.0.2.10\share\photos\a.jpg");
        assert_eq!(normalize_ipc_path(unc), r"\\192.0.2.10\share\photos\a.jpg");

        let local = Path::new(r"D:\folder\sub\..\pic.png");
        assert_eq!(normalize_ipc_path(local), r"D:\folder\pic.png");
    }

    #[test]
    fn pipe_name_isolates_sessions_and_users() {
        let a = pipe_name_for_session(1, "HOST", "Alice");
        let a_case = pipe_name_for_session(1, "host", "alice");
        let b = pipe_name_for_session(2, "HOST", "Alice");
        let c = pipe_name_for_session(1, "HOST", "Bob");
        assert!(a.starts_with(r"\\.\pipe\LumaView-SPMW-v1-s1-"));
        assert_eq!(a, a_case);
        assert_ne!(a, b);
        assert_ne!(a, c);
    }
}
