use std::path::Path;

fn main() {
    println!("cargo:rustc-check-cfg=cfg(mobile_assets)");
    if std::env::var("CARGO_CFG_TARGET_FAMILY").as_deref() == Ok("wasm") {
        return;
    }
    let bundle = Path::new("../../target/mobile-panel");
    println!("cargo:rerun-if-changed={}", bundle.display());
    if bundle.join("panel_bg.wasm").is_file() && bundle.join("panel.js").is_file() {
        println!("cargo:rustc-cfg=mobile_assets");
    } else if std::env::var("PROFILE").as_deref() == Ok("release") {
        panic!(
            "Build the mobile panel with `bash scripts/build-mobile-panel.sh` before packaging."
        );
    }
}
