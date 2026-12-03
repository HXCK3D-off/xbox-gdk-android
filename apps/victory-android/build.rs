//! Points the link at the loader library.
//!
//! `libvictoryloader.so` is the bring-up loader, and this repository does not build
//! it: its own build tree does, and it is staged beside this library in the
//! Android project's `jniLibs`, which is the directory Gradle packages into the
//! APK. Because both libraries land in the same directory inside the package,
//! the APK's loader resolves the dependency by name at run time; this script
//! only tells the linker where to find it when the link is made.
//!
//! `VICTORY_LOADER_LIB_DIR` overrides the directory for a build that stages the
//! library somewhere else.

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=VICTORY_LOADER_LIB_DIR");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android") {
        return;
    }

    let dir = match std::env::var_os("VICTORY_LOADER_LIB_DIR") {
        Some(explicit) => std::path::PathBuf::from(explicit),
        None => Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../android/app/src/main/jniLibs/arm64-v8a"),
    };
    println!("cargo:rustc-link-search=native={}", dir.display());
}
