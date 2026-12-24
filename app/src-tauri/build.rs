fn main() {
    // `ui/dist` is git-ignored build output but tauri.conf.json bundles it; an empty directory lets the
    // workspace build and test without the UI. Release bundles get the real one from beforeBuildCommand.
    let dist = std::path::Path::new("../../ui/dist");
    if !dist.exists() {
        std::fs::create_dir_all(dist).expect("cannot create ui/dist");
    }
    tauri_build::build()
}
