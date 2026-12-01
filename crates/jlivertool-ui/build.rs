use flate2::{write::GzEncoder, Compression};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

fn main() {
    println!("cargo:rustc-check-cfg=cfg(mobile_assets)");
    if std::env::var("CARGO_CFG_TARGET_FAMILY").as_deref() == Ok("wasm") {
        return;
    }
    let bundle = Path::new("../../target/mobile-panel");
    println!("cargo:rerun-if-changed={}", bundle.display());
    if bundle.join("panel_bg.wasm").is_file() && bundle.join("panel.js").is_file() {
        let wasm = fs::read(bundle.join("panel_bg.wasm")).unwrap();
        let js = fs::read(bundle.join("panel.js")).unwrap();
        let mut hash = Sha256::new();
        hash.update(Sha256::digest(js));
        hash.update(Sha256::digest(&wasm));
        println!("cargo:rerun-if-changed=fonts/OFL.txt");
        hash.update(Sha256::digest(fs::read("fonts/OFL.txt").unwrap()));
        println!("cargo:rustc-env=MOBILE_ASSET_ID={:x}", hash.finalize());
        let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let mut gzip = GzEncoder::new(
            fs::File::create(out.join("panel.wasm.gz")).unwrap(),
            Compression::default(),
        );
        gzip.write_all(&wasm).unwrap();
        gzip.finish().unwrap();
        println!("cargo:rustc-cfg=mobile_assets");
    } else if std::env::var("PROFILE").as_deref() == Ok("release") {
        panic!(
            "Build the mobile panel with `bash scripts/build-mobile-panel.sh` before packaging."
        );
    }
}
