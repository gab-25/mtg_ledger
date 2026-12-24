fn main() {
    // `ui/dist` and `market-agents/dist` are git-ignored build output but the app bundles/embeds them; placeholders let
    // the workspace build and test without npm. Release builds get the real ones from beforeBuildCommand.
    println!("cargo:rerun-if-changed=../../market-agents/dist");
    let dist = std::path::Path::new("../../ui/dist");
    if !dist.exists() {
        std::fs::create_dir_all(dist).expect("cannot create ui/dist");
    }
    let agents = std::path::Path::new("../../market-agents/dist");
    std::fs::create_dir_all(agents).expect("cannot create market-agents/dist");
    for name in ["cardmarket-agent.js", "cardtrader-agent.js"] {
        let file = agents.join(name);
        if !file.exists() {
            std::fs::write(
                &file,
                "// placeholder: run `npm run build` in market-agents/\n",
            )
            .expect("cannot create a market agent placeholder");
        }
    }
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["agent_result"])),
    )
    .expect("tauri build failed");
}
