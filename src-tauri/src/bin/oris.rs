// CLI executable entry point; route commands to the local Service or explicit offline tools.
fn main() {
    if std::env::args().skip(1).eq(["--runtime-role"]) {
        println!("{}", oris_desktop_lib::runtime_identity("cli"));
        return;
    }
    if let Err(error) = oris_desktop_lib::run_cli(std::env::args().skip(1).collect()) {
        eprintln!("ORIS: {error}");
        std::process::exit(1);
    }
}
