fn main() {
    println!("cargo:rerun-if-changed=x264_shim.c");
    // Only the unit's build links the encoder; tests on the Mac use the trait.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        cc::Build::new().file("x264_shim.c").compile("fs_x264_shim");
        println!("cargo:rustc-link-lib=x264");
    }
}
