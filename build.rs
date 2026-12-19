use embed_manifest::{embed_manifest, new_manifest};

fn main() {
    // The layered child window inside the taskbar needs a Windows 8+ compatibility entry
    // and Per-Monitor V2 DPI awareness; the default manifest includes both.
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_manifest(new_manifest("Nabiz")).expect("manifest gömülemedi");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
