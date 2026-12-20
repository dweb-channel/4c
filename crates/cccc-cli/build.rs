#[path = "../cccc-core/build_support/mod.rs"]
mod source_id;

fn main() {
    println!("cargo:rustc-check-cfg=cfg(cccc_bundled_layerfs)");
    println!("cargo:rerun-if-env-changed=CCCC_BUNDLED_LAYERFS");
    if let Some(path) = std::env::var_os("CCCC_BUNDLED_LAYERFS") {
        let path = std::path::PathBuf::from(path);
        assert!(
            path.is_absolute() && path.is_file(),
            "CCCC_BUNDLED_LAYERFS must point to an absolute executable path"
        );
        println!("cargo:rerun-if-changed={}", path.display());
        println!("cargo:rustc-cfg=cccc_bundled_layerfs");
    }
    source_id::emit(std::path::Path::new("../..")).expect("fingerprint CCCC application source");
    if std::env::var("TARGET").is_ok_and(|target| target.ends_with("-windows-msvc")) {
        // The unoptimized async command dispatcher can exhaust the default
        // 1 MiB main stack before it parses even --version.
        println!("cargo:rustc-link-arg-bin=cccc=/STACK:8388608");
    }
}
