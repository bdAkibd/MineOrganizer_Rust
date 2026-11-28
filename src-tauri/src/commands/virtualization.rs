use std::path::PathBuf;
use tauri::command;

use crate::core::scanners::mod_cache::default_mod_cache_path;
use crate::core::virtualization::engine::{
    apply_profile_with_options, get_deployed_mods_info, preview_profile_with_options, rollback_last,
    DeployedModsInfo, VirtualizationPlan, VirtualizationResult,
};

#[command]
pub async fn preview_profile_cmd(
    instance_path: String,
    profile_name: String,
    desired_hashes: Vec<String>,
    library_dir: String,
    mc_version: Option<String>,
    loader: Option<String>,
    add_only_new: Option<bool>,
) -> Result<VirtualizationPlan, String> {
    tokio::task::spawn_blocking(move || {
        let cache_path = default_mod_cache_path();
        preview_profile_with_options(
            &PathBuf::from(&instance_path),
            &profile_name,
            &desired_hashes,
            &PathBuf::from(&library_dir),
            mc_version.as_deref(),
            loader.as_deref(),
            add_only_new.unwrap_or(false),
            Some(&cache_path),
        )
    })
    .await
    .map_err(|e| format!("Preview task failed: {}", e))
}

#[command]
pub async fn apply_profile_cmd(
    instance_path: String,
    profile_name: String,
    desired_hashes: Vec<String>,
    library_dir: String,
    backup_dir: Option<String>,
    mc_version: Option<String>,
    loader: Option<String>,
    add_only_new: Option<bool>,
) -> Result<VirtualizationResult, String> {
    tokio::task::spawn_blocking(move || {
        let cache_path = default_mod_cache_path();
        apply_profile_with_options(
            &PathBuf::from(&instance_path),
            &profile_name,
            &desired_hashes,
            &PathBuf::from(&library_dir),
            backup_dir.as_deref().map(PathBuf::from).as_deref(),
            mc_version.as_deref(),
            loader.as_deref(),
            add_only_new.unwrap_or(false),
            Some(&cache_path),
        )
    })
    .await
    .map_err(|e| format!("Apply task failed: {}", e))?
}

#[command]
pub async fn get_deployed_mods_info_cmd(
    instance_path: String,
    mc_version: Option<String>,
    loader: Option<String>,
) -> Result<DeployedModsInfo, String> {
    tokio::task::spawn_blocking(move || {
        let cache_path = default_mod_cache_path();
        get_deployed_mods_info(
            &PathBuf::from(&instance_path),
            mc_version.as_deref(),
            loader.as_deref(),
            Some(&cache_path),
        )
    })
    .await
    .map_err(|e| format!("Inspect deployed mods task failed: {}", e))
}

#[command]
pub async fn rollback_last_cmd(
    backup_dir: Option<String>,
    library_dir: Option<String>,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        rollback_last(
            backup_dir.as_deref().map(PathBuf::from).as_deref(),
            library_dir.as_deref().map(PathBuf::from).as_deref(),
        )
    })
    .await
    .map_err(|e| format!("Rollback task failed: {}", e))?
}
