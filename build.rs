fn main() {
    // Loaded objects (the `load` directive) resolve gmk_* symbols from the executable.
    println!("cargo:rustc-link-arg-bins=-Wl,--export-dynamic");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-env=OXMAKE_HOST={}", std::env::var("TARGET").unwrap());
}
