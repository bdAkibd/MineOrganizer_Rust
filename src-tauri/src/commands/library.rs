use crate::core::modpacks::{
    import::{import_bytes, import_paths},
    modpack_service::ModpackImportResult,
};
use std::path::PathBuf;
use tauri::command;

use crate::core::scanners::mod_cache::{default_mod_cache_path, scan_mods_dir_cached};
use crate::core::scanners::mod_parser::parse_mod_jar;
use crate::models::mod_file::ModFile;

#[command]
pub async fn scan_library_mods(dir_path: String) -> Result<Vec<ModFile>, String> {
    tokio::task::spawn_blocking(move || {
        let cache_path = default_mod_cache_path();
        scan_mods_dir_cached(&PathBuf::from(&dir_path), Some(&cache_path))
    })
    .await
    .map_err(|e| format!("Library scan task failed: {}", e))
}

#[command]
pub async fn parse_single_mod(file_path: String) -> Result<ModFile, String> {
    tokio::task::spawn_blocking(move || parse_mod_jar(&PathBuf::from(&file_path)))
        .await
        .map_err(|e| format!("Parse mod task failed: {}", e))?
}

#[command]
pub async fn import_files_to_library_cmd(
    source_paths: Vec<String>,
    library_dir: String,
) -> Result<ModpackImportResult, String> {
    tokio::task::spawn_blocking(move || {
        import_paths(source_paths, std::path::Path::new(&library_dir))
    })
    .await
    .map_err(|e| e.to_string())
}

#[command]
pub async fn save_binary_to_library_cmd(
    file_name: String,
    bytes: Vec<u8>,
    library_dir: String,
) -> Result<ModpackImportResult, String> {
    tokio::task::spawn_blocking(move || {
        import_bytes(&file_name, bytes, std::path::Path::new(&library_dir))
    })
    .await
    .map_err(|e| e.to_string())
}

#[command]
pub fn delete_mod_file_cmd(file_path: String) -> Result<bool, String> {
    let p = PathBuf::from(&file_path);
    if p.exists() && p.is_file() {
        std::fs::remove_file(p).map_err(|e| e.to_string())?;
        Ok(true)
    } else {
        Err("File not found".to_string())
    }
}
