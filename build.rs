fn main() {
    println!("cargo:rerun-if-changed=assets/rusttranslate.ico");
    winresource::WindowsResource::new()
        .set_icon("assets/rusttranslate.ico")
        .set("ProductName", "RustTranslate")
        .set("FileDescription", "RustTranslate")
        .compile()
        .expect("Windows SDK");
}
