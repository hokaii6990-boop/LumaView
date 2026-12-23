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
mod host;
mod icons;
mod input;
mod layout;
mod review;
mod settings_ui;
mod shell_ops;
mod studio;
mod ui;
mod window;

use lumaview_core::updater::sync_installed_file_associations;
use lumaview_core::{acquire_primary_lock, try_send_open_to_existing, try_send_quit_to_existing};
use std::path::PathBuf;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let raw_args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if raw_args.len() == 1 && raw_args[0] == "--quit-running" {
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

    if let Err(err) = host::run_app(paths, primary_lock) {
        eprintln!("LumaView fatal error: {err:#}");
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
