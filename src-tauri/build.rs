// Lightweight build script for `oris-desktop`.
// Native Swift/C++/OpenCV compilation is isolated in `crates/oris-native-sys`.
use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // Linker rpath flags apply to the final executables and do not propagate from
        // `oris-native-sys`, so emit them directly here.
        println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
        println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path/../Resources/native");
        if env::var("PROFILE").as_deref() == Ok("debug") {
            let native_resources = env::var_os("DEP_ORIS_NATIVE_NATIVE_RESOURCES")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("Manifest path"))
                        .join("resources/native")
                });
            println!(
                "cargo:rustc-link-arg=-Wl,-rpath,{}",
                native_resources.display()
            );
        }
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        if env::var_os("CARGO_FEATURE_DESKTOP").is_none() {
            embed_windows_service_manifest();
            return;
        }
        println!("cargo:rerun-if-changed=native/windows/app.manifest");
        println!("cargo:rerun-if-env-changed=ORIS_WINDOWS_PUBLISHER");
        let publisher = env::var("ORIS_WINDOWS_PUBLISHER").unwrap_or_else(|_| "CN=Jayden H".into());
        let publisher = publisher
            .replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let manifest =
            include_str!("native/windows/app.manifest").replace("__PUBLISHER__", &publisher);
        tauri_build::try_build(
            tauri_build::Attributes::new()
                .windows_attributes(tauri_build::WindowsAttributes::new().app_manifest(manifest)),
        )
        .expect("Could not prepare Windows application resources");
    } else if env::var_os("CARGO_FEATURE_DESKTOP").is_some() {
        tauri_build::build();
    }
}

// A headless Service still needs the primary sparse-package identity. The GUI
// manifest deliberately has no primary identity; the CLI gets no Service resource.
fn embed_windows_service_manifest() {
    println!("cargo:rerun-if-changed=native/windows/service.manifest");
    println!("cargo:rerun-if-env-changed=ORIS_WINDOWS_PUBLISHER");
    let publisher = env::var("ORIS_WINDOWS_PUBLISHER")
        .unwrap_or_else(|_| "CN=Jayden H".into())
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    std::fs::write(
        out.join("service.manifest"),
        include_str!("native/windows/service.manifest").replace("__PUBLISHER__", &publisher),
    )
    .expect("Could not stage Service executable manifest");
    // ASCII relative resource names avoid passing Unicode user paths through RC
    // source encoding. CreateProcess receives the current directory as UTF-16.
    std::fs::write(
        out.join("service.rc"),
        r#"1 24 "service.manifest"
"#,
    )
    .expect("Could not stage Service resource source");
    let status = std::process::Command::new("rc.exe")
        .current_dir(&out)
        .args(["/nologo", "/fo", "service.res", "service.rc"])
        .status()
        .expect("Windows SDK resource compiler is required");
    assert!(
        status.success(),
        "Could not compile primary Service identity resource"
    );
    println!(
        "cargo:rustc-link-arg-bin=oris-service={}",
        out.join("service.res").display()
    );
}
