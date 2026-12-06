//! Embeds the app icon in heatlog's executables, so Explorer, the taskbar,
//! jump lists and pinned shortcuts all show the same flame - and an in-app
//! update, which replaces only the exes, carries a new icon with it.

fn main() {
    println!("cargo:rerun-if-changed=installer/heatlog.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("installer/heatlog.ico");
        if let Err(e) = res.compile() {
            // A missing resource compiler costs the icon, not the build.
            println!("cargo:warning=could not embed the icon: {e}");
        }
    }
}
