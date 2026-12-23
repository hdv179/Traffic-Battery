// Nhúng app.manifest (khai báo Windows 8+ để cửa sổ layered con của taskbar hoạt động,
// DPI per-monitor v2, Common Controls 6). Chỉ áp dụng khi build bằng MSVC.
fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=app.ico");
    if os == "windows" {
        // Icon ứng dụng. Nếu không có rc.exe thì bỏ qua (exe vẫn build, chỉ thiếu icon).
        let _ = embed_resource::compile("app.rc", embed_resource::NONE);
    }
    if os == "windows" && env == "msvc" {
        let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{dir}\\app.manifest");
    }
}
