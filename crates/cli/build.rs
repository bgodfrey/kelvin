fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../build/drop_pdb.rs");
    println!("cargo:rerun-if-changed=../../build/windows_icon.rs");
    drop_the_pdb_of_debug_builds();
    link_the_windows_icon();
}

include!("../../build/drop_pdb.rs");
include!("../../build/windows_icon.rs");
