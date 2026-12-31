fn main() {
    // `ui/dist` is git-ignored build output but the app bundles it; a placeholder lets the workspace build and test
    // without npm. Release builds get the real one from beforeBuildCommand.
    let dist = std::path::Path::new("../../ui/dist");
    if !dist.exists() {
        std::fs::create_dir_all(dist).expect("cannot create ui/dist");
    }
    tauri_build::build();
}
