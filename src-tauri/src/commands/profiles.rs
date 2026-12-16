use crate::core::storage::user_data_service::{
    Saved, Snapshot, default_user_data_path, delete_profile, edit_user_data, open_user_data,
    save_profile, set_mod_tags,
};
use crate::models::profile::Profile;
use crate::models::user_data::{AppSettings, UserDataStore};
use std::path::Path;
use tauri::command;

#[command]
pub async fn load_user_data_cmd() -> Result<Snapshot, String> {
    tokio::task::spawn_blocking(|| open_user_data(&default_user_data_path()))
        .await
        .map_err(|e| format!("data_access|{e}"))?
}

async fn save<T: Send + 'static>(
    revision: String,
    edit: impl FnOnce(&mut UserDataStore) -> T + Send + 'static,
) -> Result<Saved<T>, String> {
    tokio::task::spawn_blocking(move || edit_user_data(&default_user_data_path(), &revision, edit))
        .await
        .map_err(|e| format!("data_write|{e}"))?
}

#[command]
pub async fn save_profile_cmd(
    profile: Profile,
    revision: String,
) -> Result<Saved<Profile>, String> {
    save(revision, move |store| save_profile(store, profile)).await
}

#[command]
pub async fn delete_profile_cmd(
    profile_id: String,
    revision: String,
) -> Result<Saved<bool>, String> {
    save(revision, move |store| delete_profile(store, &profile_id)).await
}

#[command]
pub async fn set_active_profile_cmd(
    profile_id: Option<String>,
    revision: String,
) -> Result<Saved<()>, String> {
    save(revision, move |store| store.active_profile_id = profile_id).await
}

#[command]
pub async fn save_settings_cmd(
    settings: AppSettings,
    revision: String,
) -> Result<Saved<()>, String> {
    save(revision, move |store| store.settings = settings).await
}

#[command]
pub async fn set_mod_tags_cmd(
    sha256: String,
    tags: Vec<String>,
    revision: String,
) -> Result<Saved<()>, String> {
    save(revision, move |store| set_mod_tags(store, sha256, tags)).await
}

#[command]
pub fn get_app_data_dir_cmd() -> String {
    let p = default_user_data_path();
    let dir = p.parent().unwrap_or(&p);
    let _ = std::fs::create_dir_all(dir);
    dir.to_string_lossy().to_string()
}

#[command]
pub fn open_path_in_explorer_cmd(path: String) -> Result<bool, String> {
    let p = Path::new(&path);
    if !p.exists() {
        let _ = std::fs::create_dir_all(p);
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&path)
            .spawn()
            .map_err(|e| format!("Failed to open Windows Explorer: {}", e))?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = std::process::Command::new("xdg-open").arg(&path).spawn();
    }
    Ok(true)
}

#[command]
pub async fn set_minecraft_override(
    hash: String,
    versions: Vec<String>,
    revision: String,
) -> Result<Saved<()>, String> {
    if !matches!(hash.len(), 40 | 64)
        || !hash.bytes().all(|c| c.is_ascii_hexdigit())
        || versions
            .iter()
            .any(|v| v.is_empty() || v == "all" || v.len() > 128)
    {
        return Err("invalid_override".into());
    }
    save(revision, move |store| set_override(store, hash, versions)).await
}

fn set_override(store: &mut UserDataStore, hash: String, versions: Vec<String>) {
    if versions.is_empty() {
        store.minecraft_version_overrides.remove(&hash);
    } else {
        store.minecraft_version_overrides.insert(hash, versions);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::storage::user_data_service::load_user_data;

    #[test]
    fn override_roundtrip_preserves_settings_tags_and_unreadable_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("user_data.json");
        let hash = "b".repeat(64);
        let mut original = UserDataStore::default();
        original.mod_tags.insert(hash.clone(), vec!["tag".into()]);
        original.settings.modrinth_lookup = false;
        let first = open_user_data(&path).unwrap();
        let saved = edit_user_data(&path, &first.revision, |s| *s = original.clone()).unwrap();
        let versions = vec!["26.4".into(), "26.3".into()];
        let change = |rev: &str, values| {
            edit_user_data(&path, rev, |s| set_override(s, hash.clone(), values))
        };
        let saved = change(&saved.revision, versions.clone()).unwrap();
        assert_eq!(
            load_user_data(Some(&path))
                .unwrap()
                .minecraft_version_overrides[&hash],
            versions
        );
        let saved = change(&saved.revision, vec![]).unwrap();
        assert_eq!(load_user_data(Some(&path)).unwrap(), original);
        std::fs::write(&path, b"{").unwrap();
        assert!(change(&saved.revision, vec![]).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"{");
    }
}
