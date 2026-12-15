use crate::core::network::minecraft_versions::{self, Catalog};
use crate::core::versions::compatibility::{Candidate, Context, Report, evaluate};

#[tauri::command]
pub async fn load_minecraft_versions() -> Catalog {
    minecraft_versions::load(&minecraft_versions::path()).await
}

#[tauri::command]
pub async fn refresh_minecraft_versions(force: bool) -> Result<Option<Catalog>, String> {
    minecraft_versions::refresh(force).await
}

#[tauri::command]
pub async fn check_library_compatibility(
    items: Vec<Candidate>,
    context: Context,
) -> Result<Vec<Report>, String> {
    tokio::task::spawn_blocking(move || evaluate(&items, &context))
        .await
        .map_err(|e| e.to_string())
}
