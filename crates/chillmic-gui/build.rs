fn main() {
    println!("cargo:rerun-if-changed=../../assets/chillmic.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/chillmic.ico")
            .set("ProductName", "ChillMic")
            .set("FileDescription", "ChillMic")
            .set("CompanyName", "ChillMic contributors")
            .set("LegalCopyright", "MIT OR Apache-2.0");
        res.compile().expect("failed to embed Windows resources");
    }
}
