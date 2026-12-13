//! Puts the icon and the name into the program file.
//! `assets/app.res` is made from `assets/app.rc` with `windres -O res app.rc app.res`, so building needs no resource compiler.
fn main() {
    println!("cargo:rerun-if-changed=assets/app.res");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins={}/assets/app.res", std::env::var("CARGO_MANIFEST_DIR").unwrap());
    }
}
