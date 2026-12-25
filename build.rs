fn main() {
    println!("cargo:rerun-if-changed=assets");
    // Embedding needs the Windows resource compiler, so checks that run on
    // other systems skip it.
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon_with_id("assets/on.ico", "1")
        .set_icon_with_id("assets/off.ico", "2")
        .set("ProductName", "ZerionDPI")
        .set("FileDescription", "ZerionDPI")
        .compile()
        .expect("embedding the icon failed");
}
