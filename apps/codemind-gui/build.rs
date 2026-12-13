//! Embeds the application icon and version info in the Windows executable.

fn main() {
    println!("cargo:rerun-if-changed=../../packaging/windows/codemind.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../packaging/windows/codemind.ico");
        res.set("ProductName", "CodeMind");
        res.set("FileDescription", "CodeMind");
        if let Err(e) = res.compile() {
            // Missing resource compiler: build still works, only without an icon.
            println!("cargo:warning=ícone não incorporado: {e}");
        }
    }
}
