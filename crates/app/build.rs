use std::path::Path;
use std::process::Command;

fn main() {
    drop_the_pdb_of_debug_builds();
    link_the_windows_icon();
    println!("cargo:rerun-if-changed=../../build/drop_pdb.rs");
    println!("cargo:rerun-if-changed=../../build/windows_icon.rs");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=KELVIN_BUILD_GUARD");
    // Forced by Windows: the linker gives the main thread 1 MB of stack unless told otherwise,
    // and a debug build of the shell needs more; Linux and macOS give 8 MB.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bin=kelvin-app=/STACK:8388608");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") && std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64") {
        println!("cargo:rustc-link-arg-bin=kelvin-app=-Wl,--disable-new-dtags,-rpath,$ORIGIN/../lib/x11");
    }
    refuse_under_the_disk_floor();
}

fn refuse_under_the_disk_floor() {
    let Some(guard) = std::env::var_os("KELVIN_BUILD_GUARD") else { return };
    if !Path::new(&guard).exists() {
        return;
    }
    let run = Command::new("python").arg(&guard).arg("floor").output().expect("the build guard needs python on the path");
    if !run.status.success() {
        panic!("{}", String::from_utf8_lossy(&run.stdout));
    }
}

include!("../../build/drop_pdb.rs");
include!("../../build/windows_icon.rs");
