fn main() {
    println!("cargo:rerun-if-changed=packaging/icons/icon.ico");

    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("packaging/icons/icon.ico");
        res.set("ProductName", "OpenReel");
        res.set("FileDescription", "OpenReel - Editor de video open source");
        res.set("CompanyName", "OpenReel contributors");
        res.set(
            "LegalCopyright",
            "Copyright (c) 2026 OpenReel contributors (MIT)",
        );
        res.set("FileVersion", &format!("{}.0", env!("CARGO_PKG_VERSION")));
        res.set("ProductVersion", env!("CARGO_PKG_VERSION"));
        res.set("OriginalFilename", "openreel.exe");
        res.compile().expect("failed to compile Windows resources");
    }
}
