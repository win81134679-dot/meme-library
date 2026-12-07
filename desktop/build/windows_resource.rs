// meme-gui 與 meme-cli 的 build.rs 共用（`#[path]` 引入）：版本號只認 repo 根目錄的 VERSION，
// Windows 版另外把 assets\icon.ico 與檔案說明編進 exe 的資源段。

use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// VERSION 與 Cargo.toml 的 workspace version 不同就編不過：兩者只能由 tools\bump_version.py 一起改。
pub fn check_version() {
    let file = repo_root().join("VERSION");
    println!("cargo:rerun-if-changed={}", file.display());
    let text =
        std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("讀不到 {}：{e}", file.display()));
    let version = text.trim();
    let pkg = std::env::var("CARGO_PKG_VERSION").expect("cargo 會設 CARGO_PKG_VERSION");
    assert_eq!(
        version, pkg,
        "VERSION 是 {version}、desktop\\Cargo.toml 是 {pkg}：用 tools\\bump_version.py 一起改"
    );
}

pub fn embed(description: &str) {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let icon = repo_root().join("assets").join("icon.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let mut res = winresource::WindowsResource::new();
    res.set_icon(icon.to_str().expect("專案路徑要是合法的 UTF-8"))
        .set("ProductName", "梗圖庫")
        .set("FileDescription", description)
        .set("CompanyName", "梗圖庫")
        .set("LegalCopyright", "梗圖庫");
    if let Err(e) = res.compile() {
        panic!("編不進 Windows 資源（圖示、版本資訊）：{e}");
    }
}
