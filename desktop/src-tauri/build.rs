fn main() {
    // On Windows, WebRTC (echo cancellation) is built beforehand by
    // scripts/build-webrtc-windows.ps1 together with the Abseil libraries it
    // uses. Link those too.
    println!("cargo:rerun-if-env-changed=WIRED_WEBRTC_EXTRA_LIBS");
    if std::env::var_os("CARGO_FEATURE_ECHO").is_some()
        && let Ok(dir) = std::env::var("WIRED_WEBRTC_EXTRA_LIBS")
    {
        println!("cargo:rustc-link-search=native={dir}");
        let libs = std::fs::read_dir(&dir).into_iter().flatten().flatten();
        for path in libs.map(|entry| entry.path()) {
            if path.extension().is_some_and(|e| e == "lib")
                && let Some(name) = path.file_stem()
            {
                println!("cargo:rustc-link-lib={}", name.to_string_lossy());
            }
        }
        println!("cargo:rustc-link-lib=winmm");
    }
    tauri_build::build();
}
