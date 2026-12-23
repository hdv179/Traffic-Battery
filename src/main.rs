#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod battery_hist;
mod config;
mod fmt;
mod i18n;
mod layout;
mod model;
mod protocol;
mod runcat;
mod skin;
mod traffic;
#[cfg(any(windows, winck))]
mod drivers;
#[cfg(any(windows, winck))]
mod win;

#[cfg(any(windows, winck))]
fn main() {
    win::app::run();
}

#[cfg(not(any(windows, winck)))]
fn main() {
    eprintln!("traffic-battery chạy trên Windows 10/11.");
}
