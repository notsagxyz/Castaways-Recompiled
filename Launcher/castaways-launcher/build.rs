//! Puts the Castaways Recompiled icon (projects/castaway/icon, our own art) into the launcher's
//! executable: a one-line .rc compiled to a COFF object with the project's pinned llvm-mingw
//! windres, then linked into the binary.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let repo = manifest.join("../..");
    let icon = repo.join("projects/castaway/icon/castaways.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let icon = icon.canonicalize().expect("projects/castaway/icon/castaways.ico is missing");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let rc = out.join("icon.rc");
    let object = out.join("icon.o");
    // windres wants forward slashes and no \\?\ prefix.
    let icon_path = icon.to_string_lossy().trim_start_matches(r"\\?\").replace('\\', "/");
    std::fs::write(&rc, format!("1 ICON \"{icon_path}\"\n")).expect("write icon.rc");
    let windres = std::env::var_os("WINDRES")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo.join("toolchain/llvm-mingw/bin/x86_64-w64-mingw32-windres.exe"));
    let status = Command::new(&windres)
        .arg(&rc)
        .args(["-O", "coff", "-o"])
        .arg(&object)
        .status()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", windres.display()));
    assert!(status.success(), "windres failed on {}", rc.display());
    println!("cargo:rustc-link-arg-bins={}", object.display());
}
