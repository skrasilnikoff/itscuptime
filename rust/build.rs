fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // icon, manifest and version info, see windows/app.rc
        let res = concat!(env!("CARGO_MANIFEST_DIR"), "/windows/app.res");
        println!("cargo:rerun-if-changed={res}");
        println!("cargo:rustc-link-arg-bins={res}");
    }
}
