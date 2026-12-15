use crate::core::network::minecraft_versions::{self, Catalog};
use crate::core::versions::matches;
use crate::models::mod_file::VersionRule;

#[tauri::command]
pub async fn load_minecraft_versions() -> Catalog {
    minecraft_versions::load(&minecraft_versions::path()).await
}

#[tauri::command]
pub async fn refresh_minecraft_versions(force: bool) -> Result<Option<Catalog>, String> {
    minecraft_versions::refresh(force).await
}

#[tauri::command]
pub async fn match_minecraft_versions(
    version: String,
    rules: Vec<VersionRule>,
) -> Vec<Option<bool>> {
    rules.iter().map(|r| matches(&version, r)).collect()
}
