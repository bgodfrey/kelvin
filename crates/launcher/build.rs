fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../build/windows_icon.rs");
    link_the_windows_icon();
}

include!("../../build/windows_icon.rs");
