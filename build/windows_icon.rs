fn link_the_windows_icon() {
    println!("cargo:rerun-if-changed=../../assets/Kelvin.res");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins={}/../../assets/Kelvin.res", env!("CARGO_MANIFEST_DIR"));
    }
}
