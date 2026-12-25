#![windows_subsystem = "windows"]

mod app;
mod decode_pool;
mod dialog;
mod dialog_input;
mod dialog_ui;
mod directory;
mod edit_jobs;
mod edit_render;
#[cfg(test)]
mod edit_test;
mod edit_ui;
mod export;
mod export_ui;
mod gpu;
mod icons;
mod input;
mod layout;
mod review;
mod settings_ui;
mod shell_ops;
mod studio;
mod ui;
mod window;

use lumaview_core::paths::append_crash_log;
use lumaview_core::updater::sync_installed_file_associations;
use lumaview_core::{acquire_primary_lock, try_send_open_to_existing, try_send_quit_to_existing};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
use windows::core::{HSTRING, w};

static FATAL_REPORTED: AtomicBool = AtomicBool::new(false);

fn report_fatal(kind: &str, detail: &str, silent: bool) {
    let log_path = append_crash_log(kind, detail);
    if silent || FATAL_REPORTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let body = match log_path {
        Some(p) => format!(
            "LumaView 遇到未预期错误，需要关闭。\n\n错误摘要：{detail}\n\n诊断日志已写入：\n{}",
            p.display()
        ),
        None => format!("LumaView 遇到未预期错误，需要关闭。\n\n错误摘要：{detail}"),
    };
    unsafe {
        let _ = MessageBoxW(
            None,
            &HSTRING::from(body),
            w!("LumaView 错误"),
            MB_OK | MB_ICONERROR,
        );
    }
}

fn install_panic_hook(silent: bool) {
    std::panic::set_hook(Box::new(move |info| {
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
            .unwrap_or("unknown panic");
        let detail = match info.location() {
            Some(loc) => format!("{payload} ({}:{}:{})", loc.file(), loc.line(), loc.column()),
            None => payload.to_string(),
        };
        report_fatal("panic", &detail, silent);
    }));
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let raw_args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let is_quit_cmd = raw_args.len() == 1 && raw_args[0] == "--quit-running";
    install_panic_hook(is_quit_cmd);

    if is_quit_cmd {
        if acquire_primary_lock().is_some() {
            return;
        }
        if try_send_quit_to_existing() {
            for _ in 0..40 {
                std::thread::sleep(std::time::Duration::from_millis(50));
                if acquire_primary_lock().is_some() {
                    return;
                }
            }
        }
        std::process::exit(1);
    }

    let is_relaunch = raw_args.iter().any(|a| a == "--relaunch-after-update");
    let paths: Vec<PathBuf> = raw_args
        .into_iter()
        .filter(|a| a != "--relaunch-after-update")
        .map(PathBuf::from)
        .collect();

    // Kernel-mutex single-instance election: if multiple images are opened at once
    // from Windows Explorer, only 1 process becomes primary and all others hand off
    // their paths over Named Pipe cleanly without racing.
    let primary_lock = if is_relaunch {
        // Wait for the previous executable to release its mutex and keep the lock directly
        // without handing off to a shutting-down pipe.
        let mut acquired = None;
        for _ in 0..100 {
            if let Some(lock) = acquire_primary_lock() {
                acquired = Some(lock);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        match acquired {
            Some(lock) => lock,
            None => match acquire_primary_or_handoff(&paths) {
                Some(lock) => lock,
                None => return,
            },
        }
    } else {
        match acquire_primary_or_handoff(&paths) {
            Some(lock) => lock,
            None => return,
        }
    };

    sync_installed_file_associations(is_relaunch);

    if let Err(err) = app::run_app(paths, primary_lock) {
        report_fatal("fatal", &format!("{err:#}"), false);
    }
}

fn acquire_primary_or_handoff(paths: &[PathBuf]) -> Option<lumaview_core::PrimaryLock> {
    if let Some(lock) = acquire_primary_lock() {
        if try_send_open_to_existing(paths, 0) {
            return None;
        }
        return Some(lock);
    }
    if try_send_open_to_existing(paths, 1500) {
        return None;
    }
    acquire_primary_lock()
}
