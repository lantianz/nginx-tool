#![windows_subsystem = "windows"]

mod config;
mod history;
mod nginx;
mod platform;
mod ports;
mod storage;
mod ui;
mod worker;

fn main() {
    if let Err(error) = ui::run() {
        ui::startup_error(&format!("{error:#}"));
    }
}
