//! The theme editor is one self-contained HTML file the release workflow fetches from the themes
//! site into `assets/` before building. A build without it (every build on a developer's machine,
//! and a release made while the site is down) still works: the window opens the editor's web page.
fn main() {
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rustc-check-cfg=cfg(has_theme_editor)");
    if std::path::Path::new("assets/cinder-theme-editor.html").is_file() {
        println!("cargo:rustc-cfg=has_theme_editor");
    }
}
