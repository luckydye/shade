fn main() {
    // Windows: embed the app icon so Explorer, the Start menu and the taskbar
    // show it instead of the generic executable icon.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=windows/shade.rc");
        println!("cargo:rerun-if-changed=../shade-gpui/assets/Shade.ico");
        embed_resource::compile("windows/shade.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("failed to embed Windows resources");
    }
}
