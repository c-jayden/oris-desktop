// Build the Swift/C++ bridge and prepare native libraries once per native-source change.
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn output(program: &str, arguments: &[&str]) -> String {
    let result = Command::new(program)
        .args(arguments)
        .output()
        .unwrap_or_else(|error| panic!("Could not start {program}: {error}"));
    assert!(
        result.status.success(),
        "{program} failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout)
        .expect("Build tool returned invalid UTF-8")
        .trim()
        .to_owned()
}

fn run(command: &mut Command) {
    let status = command.status().expect("Could not start native build tool");
    assert!(status.success(), "Native build step failed: {command:?}");
}

// Check the OpenCV major version before compiling code that uses its API.
fn validate_opencv_headers(prefix: &Path) -> Result<(), String> {
    let include = prefix.join("include/opencv4/opencv2");
    if !include.join("core.hpp").is_file() {
        return Err(format!(
            "{}: OpenCV 4 headers are missing",
            prefix.display()
        ));
    }
    let version_header = include.join("core/version.hpp");
    let header = std::fs::read_to_string(&version_header).map_err(|error| {
        format!(
            "{}: could not read the OpenCV version: {error}",
            version_header.display()
        )
    })?;
    let major = header.lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        if fields.next() == Some("#define") && fields.next() == Some("CV_VERSION_MAJOR") {
            fields.next().and_then(|value| value.parse::<u32>().ok())
        } else {
            None
        }
    });
    match major {
        Some(4) => Ok(()),
        Some(version) => Err(format!(
            "{}: OpenCV {version} is unsupported; ORIS requires OpenCV 4.x (use opencv@4 or a prepared project prefix)",
            prefix.display()
        )),
        None => Err(format!(
            "{}: CV_VERSION_MAJOR could not be determined",
            version_header.display()
        )),
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=ORIS_OPENCV_PREFIX");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=../../native/Bridge.swift");
        println!("cargo:rerun-if-changed=../../native/CodeAlert.swift");
        println!("cargo:rerun-if-changed=../../native/CaptionHud.swift");
        println!("cargo:rerun-if-changed=../../native/Calendar.swift");
        println!("cargo:rerun-if-changed=../../native/Camera.swift");
        println!("cargo:rerun-if-changed=../../native/Package.swift");
        println!("cargo:rerun-if-changed=../../native/Applications.swift");
        println!("cargo:rerun-if-changed=../../native/FaceBridge.cpp");
        println!("cargo:rerun-if-changed=../../resources/models");
        println!("cargo:rerun-if-changed=../../../scripts/bundle-native.py");
        println!("cargo:rerun-if-changed=../../../scripts/bundle-native-prepare.py");
        println!("cargo:rerun-if-env-changed=APPLE_SIGNING_IDENTITY");
        println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
        build_macos();
    } else if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        build_windows();
    }
}

fn build_windows() {
    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("x86_64") {
        panic!("The Windows native adapter currently targets x86_64-pc-windows-msvc.");
    }
    let crate_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("Manifest directory"));
    // Keep the normal drive path: MSVC can misparse canonicalize()'s verbatim prefix.
    let tauri_dir = crate_dir.ancestors().nth(2).expect("src-tauri directory");
    let repo_root = tauri_dir.parent().expect("Repository root");
    let record = repo_root.join(".native-build/opencv-windows-x64.prefix");
    if record.exists() {
        println!("cargo:rerun-if-changed={}", record.display());
    }
    let prefix = env::var_os("ORIS_OPENCV_PREFIX")
        .map(PathBuf::from)
        .or_else(|| {
            std::fs::read_to_string(&record)
                .ok()
                .map(|p| PathBuf::from(p.trim()))
        })
        .expect("Run scripts/windows/prepare-native.ps1 in a Visual Studio x64 developer shell before building Windows. No toolchain or camera is started automatically.");
    let include = prefix.join("include");
    assert!(
        include.join("opencv2/core.hpp").is_file(),
        "Windows OpenCV headers are missing"
    );
    let libdir = [
        prefix.join("x64/vc17/lib"),
        prefix.join("x64/vc16/lib"),
        prefix.join("lib"),
    ]
    .into_iter()
    .find(|dir| dir.is_dir())
    .unwrap_or_else(|| prefix.join("lib"));
    let bindir = [
        prefix.join("x64/vc17/bin"),
        prefix.join("x64/vc16/bin"),
        prefix.join("bin"),
    ]
    .into_iter()
    .find(|dir| dir.is_dir())
    .unwrap_or_else(|| prefix.join("bin"));
    let resources = tauri_dir.join("resources/native-windows");
    std::fs::create_dir_all(&resources).expect("Could not prepare native runtime resources");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    let executable_dir = out
        .ancestors()
        .find(|path| path.file_name().is_some_and(|name| name == "build"))
        .and_then(Path::parent)
        .expect("Cargo target profile directory");
    let mut copied = 0;
    for entry in std::fs::read_dir(&bindir).expect("OpenCV runtime directory is missing") {
        let path = entry.expect("Native library entry").path();
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"))
        {
            let name = path.file_name().expect("DLL filename");
            std::fs::copy(&path, resources.join(name)).expect("Could not bundle OpenCV runtime");
            std::fs::copy(&path, executable_dir.join(name))
                .expect("Could not stage OpenCV runtime for development");
            copied += 1;
        }
    }
    assert!(copied > 0, "OpenCV Windows runtime DLLs are missing");
    // prepare-native also stages the licensed MSVC runtime for clean installations.
    for entry in std::fs::read_dir(&resources).expect("Native resources") {
        let path = entry.expect("Native resource entry").path();
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"))
        {
            std::fs::copy(&path, executable_dir.join(path.file_name().unwrap()))
                .expect("Could not stage native runtime");
        }
    }
    let mut bridge = cc::Build::new();
    bridge
        .cpp(true)
        .std("c++20")
        .flag("/EHsc")
        .flag("/utf-8")
        .flag("/permissive-")
        .define("_WIN32_WINNT", "0x0A00")
        .include(&include)
        .include(tauri_dir.join("native"));
    for file in [
        "FaceBridge.cpp",
        "WindowsAudio.cpp",
        "WindowsBridge.cpp",
        "WindowsCamera.cpp",
        "WindowsNotifications.cpp",
        "WindowsOverlay.cpp",
    ] {
        println!("cargo:rerun-if-changed=../../native/{file}");
        bridge.file(tauri_dir.join("native").join(file));
    }
    println!("cargo:rerun-if-changed=../../native/WindowsSupport.h");
    bridge.compile("oris_windows_native");
    println!("cargo:rustc-link-search=native={}", libdir.display());
    if libdir.join("opencv_world4120.lib").is_file() {
        println!("cargo:rustc-link-lib=opencv_world4120");
    } else {
        for library in [
            "opencv_core4120",
            "opencv_imgproc4120",
            "opencv_dnn4120",
            "opencv_objdetect4120",
        ] {
            println!("cargo:rustc-link-lib={library}");
        }
    }
    for library in [
        "user32",
        "gdi32",
        "comctl32",
        "dwmapi",
        "advapi32",
        "propsys",
        "wtsapi32",
        "crypt32",
        "ole32",
        "shell32",
        "uuid",
        "mf",
        "mfplat",
        "mfreadwrite",
        "mfuuid",
        "windowsapp",
        "runtimeobject",
    ] {
        println!("cargo:rustc-link-lib={library}");
    }
}

// Choose a working OpenCV installation, copy its dependencies, and build the native bridge.
fn build_macos() {
    let crate_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("Manifest path"));
    let tauri_dir = crate_dir
        .join("../..")
        .canonicalize()
        .unwrap_or_else(|_| crate_dir.join("../.."));
    let repo_root = tauri_dir.parent().expect("Repository root");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Build output path"));
    let is_release = env::var("PROFILE").as_deref() == Ok("release");
    let architecture = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        _ => panic!("Unsupported macOS target architecture"),
    };
    let deployment = env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "26.0".into());
    let sdk = output("xcrun", &["--sdk", "macosx", "--show-sdk-path"]);
    let swift = output("xcrun", &["--find", "swiftc"]);
    let swift_root = Path::new(&swift)
        .parent()
        .and_then(Path::parent)
        .expect("Swift toolchain location");
    let swift_runtime = swift_root.join("lib/swift/macosx");
    let prefix_record = repo_root.join(format!(".native-build/opencv-{architecture}.prefix"));
    if prefix_record.exists() {
        println!("cargo:rerun-if-changed={}", prefix_record.display());
    }
    let explicit = env::var_os("ORIS_OPENCV_PREFIX").map(PathBuf::from);
    let mut prefixes = Vec::new();
    if let Some(prefix) = &explicit {
        prefixes.push(prefix.clone());
    } else {
        if let Ok(prefix) = std::fs::read_to_string(&prefix_record) {
            prefixes.push(PathBuf::from(prefix.trim()));
        }
        for prefix in [
            "/opt/homebrew/opt/opencv@4",
            "/usr/local/opt/opencv@4",
            "/opt/homebrew/opt/opencv",
            "/usr/local/opt/opencv",
        ] {
            prefixes.push(PathBuf::from(prefix));
        }
    }
    let bundler = repo_root.join("scripts/bundle-native.py");
    let native_resources = tauri_dir.join("resources/native");
    let mut failures = Vec::new();
    let prefix = prefixes
        .into_iter()
        .find(|prefix| {
            if let Err(error) = validate_opencv_headers(prefix) {
                failures.push(error);
                return false;
            }
            let check = Command::new("python3")
                .arg(&bundler)
                .arg("--libdir")
                .arg(prefix.join("lib"))
                .arg("--output")
                .arg(&native_resources)
                .args([
                    "--architecture",
                    architecture,
                    "--minimum-macos",
                    &deployment,
                    "--check-only",
                ])
                .output();
            match check {
                Ok(check) if check.status.success() => true,
                Ok(check) => {
                    failures.push(String::from_utf8_lossy(&check.stderr).into_owned());
                    false
                }
                Err(error) => {
                    failures.push(error.to_string());
                    false
                }
            }
        })
        .unwrap_or_else(|| {
            panic!(
                "No self-contained OpenCV 4 installation is available. Run `pnpm native:prepare` from the project root, use Homebrew opencv@4, or set ORIS_OPENCV_PREFIX to a matching 4.x installation. No Homebrew packages were modified.\n{}",
                failures.join("\n")
            )
        });
    let libdir = prefix.join("lib");
    let includedir = prefix.join("include/opencv4");
    run(Command::new("python3")
        .arg(&bundler)
        .arg("--libdir")
        .arg(&libdir)
        .args([
            "--architecture",
            architecture,
            "--minimum-macos",
            &deployment,
        ])
        .arg("--output")
        .arg(&native_resources));

    let target = format!("{architecture}-apple-macosx{deployment}");
    let swift_archive = out.join("liboris_native.a");
    let mut swift_command = Command::new(&swift);
    if env::var_os("CARGO_FEATURE_ISOLATED_RELEASE").is_some() {
        swift_command.args(["-D", "ISOLATED_RELEASE"]);
    }
    // Use -Onone in dev/test builds so Swift bridge recompiles 3-5x faster; keep -O for release.
    let swift_opt = if is_release { "-O" } else { "-Onone" };
    run(swift_command
        .args([
            "-swift-version",
            "5",
            "-parse-as-library",
            "-emit-library",
            "-static",
            swift_opt,
            "-module-name",
            "OrisNative",
            "-target",
            &target,
            "-sdk",
            &sdk,
        ])
        .arg(tauri_dir.join("native/Bridge.swift"))
        .arg(tauri_dir.join("native/Camera.swift"))
        .arg(tauri_dir.join("native/Applications.swift"))
        .arg(tauri_dir.join("native/Package.swift"))
        .arg(tauri_dir.join("native/CodeAlert.swift"))
        .arg(tauri_dir.join("native/CaptionHud.swift"))
        .arg(tauri_dir.join("native/Calendar.swift"))
        .arg("-o")
        .arg(&swift_archive));
    let object = out.join("FaceBridge.o");
    let cxx_opt = if is_release { "-O2" } else { "-O0" };
    run(Command::new("xcrun")
        .args([
            "clang++",
            "-std=c++17",
            cxx_opt,
            "-fPIC",
            "-arch",
            architecture,
            "-isysroot",
            &sdk,
        ])
        .arg(format!("-mmacosx-version-min={deployment}"))
        .arg(format!("-I{}", includedir.display()))
        .arg("-c")
        .arg(tauri_dir.join("native/FaceBridge.cpp"))
        .arg("-o")
        .arg(&object));
    run(Command::new("xcrun")
        .arg("ar")
        .arg("crs")
        .arg(out.join("liboris_face.a"))
        .arg(&object));

    println!("cargo:native_resources={}", native_resources.display());
    println!("cargo:rustc-link-search=native={}", out.display());
    println!(
        "cargo:rustc-link-search=native={}",
        native_resources.display()
    );
    println!("cargo:rustc-link-search=native={}", swift_runtime.display());
    println!("cargo:rustc-link-search=native={sdk}/usr/lib/swift");
    println!("cargo:rustc-link-lib=static=oris_native");
    println!("cargo:rustc-link-lib=static=oris_face");
    for library in [
        "opencv_core",
        "opencv_imgproc",
        "opencv_dnn",
        "opencv_objdetect",
        "c++",
    ] {
        println!("cargo:rustc-link-lib=dylib={library}");
    }
    // Swift emits LC_LINKER_OPTION autolink directives into the static archive.
    // Both Swift search roots are supplied to Apple's linker to resolve them.
    for framework in [
        "AppKit",
        "Foundation",
        "AVFoundation",
        "ApplicationServices",
        "CoreAudio",
        "CoreFoundation",
        "CoreGraphics",
        "CoreImage",
        "CoreMedia",
        "CoreVideo",
        "EventKit",
        "Security",
    ] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
