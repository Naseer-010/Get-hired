fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Match the usual Linux main-thread reserve. MSVC defaults to 1 MiB,
    // which debug builds can exhaust while polling nested CLI futures.
    // Scope the reserve to the shipped executable, including cross builds.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bin=get-hired=/STACK:8388608");
    }
}
