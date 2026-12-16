use crate::core::network::publications::{self, Lookup, Publication};
use crate::core::storage::user_data_service::default_user_data_path;
use crate::models::user_data::UserDataStore;
use std::path::Path;
use tauri::command;

use crate::core::network::modrinth::{
    Channel, ModUpdateInfo, ModrinthConnectivityStatus, ModrinthSearchResponse, ModrinthVersion,
    check_mod_updates, check_modrinth_connectivity, download_verified, get_project_versions,
    search_modrinth,
};

#[command]
pub async fn check_modrinth_connection_cmd() -> ModrinthConnectivityStatus {
    check_modrinth_connectivity().await
}

#[command]
pub async fn search_modrinth_cmd(
    query: String,
    loader: String,
    minecraft_version: String,
    limit: usize,
    offset: usize,
) -> Result<ModrinthSearchResponse, String> {
    search_modrinth(&query, &loader, &minecraft_version, limit, offset).await
}

#[command]
pub async fn get_project_versions_cmd(
    project_id_or_slug: String,
    loader: String,
    minecraft_version: String,
) -> Result<Vec<ModrinthVersion>, String> {
    get_project_versions(&project_id_or_slug, &loader, &minecraft_version).await
}

#[command]
pub async fn download_modrinth_file_cmd(
    version: ModrinthVersion,
    filename: String,
    destination_dir: String,
) -> Result<String, String> {
    if Path::new(&filename).file_name().and_then(|s| s.to_str()) != Some(&filename) {
        return Err("invalid_filename".into());
    }
    let file = version
        .files
        .iter()
        .find(|f| f.filename == filename)
        .ok_or("invalid_file")?;
    let hash = file.sha1.to_ascii_lowercase();
    let publication = Publication::from_version(&version, &hash)?;
    let dest_path = Path::new(&destination_dir).join(&filename);
    let downloaded = download_verified(file, &dest_path).await?;
    if !hash.is_empty()
        && let Err(e) = publications::remember(hash, publication).await
    {
        eprintln!("Publication cache: {e}");
    }
    Ok(downloaded.to_string_lossy().to_string())
}

#[command]
pub async fn check_mod_updates_cmd(
    file_hashes: Vec<String>,
    loader: String,
    minecraft_version: String,
    channel: Channel,
) -> Result<Vec<ModUpdateInfo>, String> {
    check_mod_updates(&file_hashes, &loader, &minecraft_version, channel).await
}

#[command]
pub async fn lookup_publications(
    hashes: Vec<String>,
    online: bool,
    force: bool,
) -> Result<Lookup, String> {
    let enabled = if online {
        match tokio::fs::read(default_user_data_path()).await {
            Ok(bytes) => serde_json::from_slice::<UserDataStore>(&bytes)
                .is_ok_and(|s| s.settings.modrinth_lookup),
            Err(e) => {
                e.kind() == std::io::ErrorKind::NotFound
                    && UserDataStore::default().settings.modrinth_lookup
            }
        }
    } else {
        false
    };
    publications::lookup(hashes, enabled, force).await
}
