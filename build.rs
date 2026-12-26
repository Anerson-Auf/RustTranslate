fn main() {
    println!("cargo:rerun-if-changed=assets/rusttranslate.ico");
    winresource::WindowsResource::new()
        .set_icon("assets/rusttranslate.ico")
        // Tesseract opens model files through the narrow Windows CRT API.
        .set_manifest(r#"<assembly manifestVersion="1.0" xmlns="urn:schemas-microsoft-com:asm.v1">
            <application xmlns="urn:schemas-microsoft-com:asm.v3">
                <windowsSettings>
                    <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
                </windowsSettings>
            </application>
        </assembly>"#)
        .set("ProductName", "RustTranslate")
        .set("FileDescription", "RustTranslate")
        .compile()
        .expect("Windows SDK");
}
