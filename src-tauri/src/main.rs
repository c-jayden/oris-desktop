// Start the desktop app. The app setup lives in lib.rs.
// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().skip(1).eq(["--runtime-role"]) {
        println!("{}", oris_desktop_lib::client_runtime_identity());
        return;
    }
    oris_desktop_lib::run();
}
