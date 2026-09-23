// Start the desktop app. The app setup lives in lib.rs.
// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    oris_desktop_lib::run();
}
