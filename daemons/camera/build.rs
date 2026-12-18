fn main() {
    println!("cargo:rerun-if-changed=x264_shim.c");
    println!("cargo:rerun-if-changed=mpp_shim.c");
    println!("cargo:rerun-if-changed=colour_neon.c");
    println!("cargo:rerun-if-env-changed=FREESTAR_MPP_DIR");
    // The colour stage's loops: NEON where the target has it (the unit, and Apple silicon for the tests), plain C elsewhere.
    let mut colour = cc::Build::new();
    colour.file("colour_neon.c").opt_level(3);
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("arm") {
        colour.flag("-mfpu=neon");
    }
    colour.compile("fs_colour_neon");
    // Only the unit's build links the encoder; tests on the Mac use the trait.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        cc::Build::new().file("x264_shim.c").compile("fs_x264_shim");
        println!("cargo:rustc-link-lib=x264");
        if std::env::var_os("CARGO_FEATURE_MPP").is_some() {
            let dir = std::env::var("FREESTAR_MPP_DIR").expect("feature mpp needs FREESTAR_MPP_DIR (the install prefix of os/mpp/build-mpp.sh)");
            cc::Build::new().file("mpp_shim.c").include(format!("{dir}/include/rockchip")).compile("fs_mpp_shim");
            println!("cargo:rustc-link-search=native={dir}/lib");
            println!("cargo:rustc-link-lib=dylib=rockchip_mpp");
            // The image keeps the library beside the daemons, not on the loader path.
            println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/freestar");
        }
    }
}
