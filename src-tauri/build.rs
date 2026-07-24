fn main() {
    #[cfg(target_os = "macos")]
    cc::Build::new()
        .file("native/macos_audio_queue.c")
        .flag("-mmacosx-version-min=13.0")
        .warnings(true)
        .compile("voiceflow_macos_audio_queue");
    #[cfg(target_os = "macos")]
    println!("cargo:rustc-link-lib=framework=AudioToolbox");
    tauri_build::build()
}
