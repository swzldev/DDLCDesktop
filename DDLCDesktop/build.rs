fn main() {
    println!("cargo:rerun-if-changed=res/app-icon.ico");
    // Read by `VERSION` in main.rs.
    println!("cargo:rerun-if-env-changed=DDLC_BUILD_VERSION");

    // Embed the application icon (and version info) into the Windows executable.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("res/app-icon.ico");
        res.set("ProductName", "DDLC Desktop");
        res.set("FileDescription", "DDLC Desktop");
        if let Err(e) = res.compile() {
            // Not fatal: the app works fine without an embedded icon.
            println!("cargo:warning=failed to embed Windows resources: {e}");
        }
    }
}
