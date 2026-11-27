fn main() {
    #[cfg(target_os = "macos")]
    link_clang_runtime();
    tauri_build::build()
}

/// whisper.cpp (Metal) and onnxruntime (CoreML) use `@available(...)`, which
/// needs `___isPlatformVersionAtLeast` from clang's runtime. With release LTO
/// the linker no longer finds it, so link `libclang_rt.osx.a` explicitly.
#[cfg(target_os = "macos")]
fn link_clang_runtime() {
    let Ok(out) = std::process::Command::new("xcrun")
        .args(["clang", "--print-file-name=libclang_rt.osx.a"])
        .output()
    else {
        return;
    };
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if let Some(dir) = std::path::Path::new(&path).parent().filter(|_| std::path::Path::new(&path).is_file()) {
        println!("cargo:rustc-link-search=native={}", dir.display());
        println!("cargo:rustc-link-lib=static=clang_rt.osx");
    }
}
