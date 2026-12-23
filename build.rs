//! Gives the Windows program its icon and version details.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .set("ProductName", "tagalong")
            .set("FileDescription", "tagalong: a desktop pet for your taskbar")
            .set("OriginalFilename", "tagalong.exe")
            .set("LegalCopyright", "MIT licence. Unofficial fan project.")
            .compile()
            .expect("the icon goes into the program");
    }
}
