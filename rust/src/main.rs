//! It's Cup Time for Windows and Linux. The macOS app is in Sources/main.swift; both follow the same rules.
#![cfg_attr(windows, windows_subsystem = "windows")]
// on macOS only the tests are of use, and they do not touch everything
#![cfg_attr(target_os = "macos", allow(dead_code))]

mod app;
mod core;
mod icon;
mod l10n;
mod schedule;
mod settings;
mod system;
#[cfg_attr(windows, path = "ui_windows.rs")]
#[cfg_attr(target_os = "linux", path = "ui_linux.rs")]
#[cfg_attr(target_os = "macos", path = "ui_none.rs")]
mod ui;

use std::fs::{File, TryLockError};

/// Local wall clock time.
fn now() -> chrono::NaiveDateTime {
    chrono::Local::now().naive_local()
}

/// Until just after the next full second.
fn until_next_second(now: chrono::NaiveDateTime) -> std::time::Duration {
    let ms = now.and_utc().timestamp_subsec_millis().min(999);
    std::time::Duration::from_millis((1005 - ms).into())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    system::dll::system_only();
    let dir = system::config_dir().filter(|d| std::fs::create_dir_all(d).is_ok());
    // the lock is held until exit: a second copy would show the same breaks twice
    let lock = dir.as_ref().and_then(|d| File::create(d.join("lock")).ok());
    if let Some(Err(TryLockError::WouldBlock)) = lock.as_ref().map(File::try_lock) {
        return Ok(());
    }
    if let Err(e) = system::refresh_login() {
        eprintln!("itscuptime: launch at login: {e}");
    }
    ui::run(core::Core::new(dir.map(|d| d.join("settings.txt")), now()))
}
