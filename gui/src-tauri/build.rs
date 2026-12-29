fn main() -> Result<(), std::env::VarError> {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/quit.m");
        cc::Build::new()
            .cargo_metadata(false)
            .file("src/quit.m")
            .flag("-fobjc-arc")
            .compile("quit");
        // Keep the Objective-C class that registers the quit handlers at load time.
        println!(
            "cargo:rustc-link-search=native={}",
            std::env::var("OUT_DIR")?
        );
        println!("cargo:rustc-link-lib=static:+whole-archive=quit");
    }
    tauri_build::build();
    Ok(())
}
