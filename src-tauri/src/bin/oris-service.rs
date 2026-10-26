// Service executable entry point; this process owns background workers and business storage.
#![cfg_attr(windows, windows_subsystem = "windows")]
fn main() {
    if std::env::args().skip(1).eq(["--runtime-role"]) {
        println!("{}", oris_desktop_lib::runtime_identity("service"));
        return;
    }
    if let Err(error) = oris_desktop_lib::run_service(std::env::args().skip(1).collect()) {
        eprintln!("ORIS service: {error}");
        std::process::exit(1);
    }
}
