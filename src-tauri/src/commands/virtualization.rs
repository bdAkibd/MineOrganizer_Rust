use std::path::PathBuf;
use tauri::command;

use crate::core::scanners::mod_cache::default_mod_cache_path;
use crate::core::virtualization::engine::{
    DeployOptions, DeployedModsInfo, VirtualizationPlan, VirtualizationResult, apply_target,
    get_deployed_mods_info, preview_target, rollback_last,
};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Deployment {
    instance_path: PathBuf,
    profile_name: String,
    desired_hashes: Vec<String>,
    library_dir: PathBuf,
    mc_version: Option<String>,
    loader: Option<String>,
    loader_version: Option<String>,
    add_only_new: bool,
    destination: Option<PathBuf>,
}

impl Deployment {
    fn options<'a>(&'a self, cache: &'a std::path::Path) -> DeployOptions<'a> {
        DeployOptions {
            game: self.mc_version.as_deref(),
            loader: self.loader.as_deref(),
            build: self.loader_version.as_deref(),
            add_only_new: self.add_only_new,
            destination: self.destination.as_deref(),
            cache: Some(cache),
            revision: None,
        }
    }
}

#[command]
pub async fn preview_profile_cmd(deployment: Deployment) -> Result<VirtualizationPlan, String> {
    tokio::task::spawn_blocking(move || {
        preview_target(
            &deployment.instance_path,
            &deployment.profile_name,
            &deployment.desired_hashes,
            &deployment.library_dir,
            deployment.options(&default_mod_cache_path()),
        )
    })
    .await
    .map_err(|e| e.to_string())
}

#[command]
pub async fn apply_profile_cmd(
    deployment: Deployment,
    revision: String,
    backup_dir: Option<PathBuf>,
) -> Result<VirtualizationResult, String> {
    tokio::task::spawn_blocking(move || {
        apply_target(
            &deployment.instance_path,
            &deployment.profile_name,
            &deployment.desired_hashes,
            &deployment.library_dir,
            backup_dir.as_deref(),
            DeployOptions {
                revision: Some(&revision),
                ..deployment.options(&default_mod_cache_path())
            },
        )
    })
    .await
    .map_err(|e| e.to_string())?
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
