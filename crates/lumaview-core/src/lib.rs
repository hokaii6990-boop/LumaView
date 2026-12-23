pub mod config;
pub mod ipc;
pub mod paths;
pub mod updater;

pub use config::{AppConfig, WindowBounds};
pub use ipc::{
    IpcCommand, PrimaryLock, acquire_primary_lock, start_ipc_server, stop_ipc_server,
    try_send_open_to_existing, try_send_quit_to_existing,
};
