use super::{atomic_write, lock_file};
use crate::models::profile::Profile;
use crate::models::user_data::UserDataStore;
use chrono::Utc;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::env;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub fn default_user_data_path() -> PathBuf {
    if let Ok(local_appdata) = env::var("LOCALAPPDATA") {
        PathBuf::from(local_appdata)
            .join("MineOrganizer")
            .join("user_data.json")
    } else if let Ok(home) = env::var("USERPROFILE") {
        PathBuf::from(home)
            .join(".mineorganizer")
            .join("user_data.json")
    } else {
        PathBuf::from("./user_data.json")
    }
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ready,
    FirstRun,
    RecoveredMissing,
    RecoveredCorrupt,
}

#[derive(Debug, Serialize)]
pub struct Snapshot {
    pub data: UserDataStore,
    pub revision: String,
    pub status: Status,
    pub preserved_path: Option<PathBuf>,
}

#[derive(Debug, Serialize)]
pub struct Saved<T> {
    pub value: T,
    pub revision: String,
}

fn access(e: io::Error) -> String {
    format!("data_access|{e}")
}
fn write_error(e: impl std::fmt::Display) -> String {
    format!("data_write|{e}")
}

fn read(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound && !path.is_symlink() => Ok(None),
        Err(e) => Err(access(e)),
    }
}

fn decode(bytes: &[u8]) -> Result<UserDataStore, String> {
    let raw: Value = serde_json::from_slice(bytes).map_err(|_| "data_corrupt")?;
    if let Some(version) = raw.get("version")
        && version != 1
    {
        return Err("data_version".into());
    }
    // A versionless v1 file is supported, but serde defaults must not turn
    // unrelated JSON or a truncated object into an empty library.
    if ![
        "settings",
        "profiles",
        "mod_tags",
        "minecraft_version_overrides",
        "active_profile_id",
    ]
    .iter()
    .any(|key| raw.get(key).is_some())
    {
        return Err("data_corrupt".into());
    }
    let mut store: UserDataStore = serde_json::from_slice(bytes).map_err(|_| "data_corrupt")?;
    if let Some(profiles) = raw["profiles"].as_array() {
        for (p, old) in store.profiles.iter_mut().zip(profiles) {
            if old.get("enabled_mod_hashes").is_none() {
                p.enabled_mod_hashes.clone_from(&p.active_mods);
            }
        }
    }
    Ok(store)
}

// Retain unrecognized fields from compatible files. Tags and overrides are
// replaceable maps, so deleted entries must never be merged back.
fn retain_fields(new: &mut Value, old: &Value) {
    if let (Some(new), Some(old)) = (new.as_object_mut(), old.as_object()) {
        for (key, value) in old {
            if !new.contains_key(key) {
                new.insert(key.clone(), value.clone());
            }
        }
    }
}

fn encode(data: &UserDataStore, previous: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let mut new = serde_json::to_value(data).map_err(write_error)?;
    if let Some(bytes) = previous {
        let old: Value = serde_json::from_slice(bytes).map_err(write_error)?;
        retain_fields(&mut new, &old);
        retain_fields(&mut new["settings"], &old["settings"]);
        if let (Some(profiles), Some(old)) =
            (new["profiles"].as_array_mut(), old["profiles"].as_array())
        {
            for p in profiles {
                if let Some(prev) = old.iter().find(|prev| prev["id"] == p["id"]) {
                    retain_fields(p, prev);
                }
            }
        }
    }
    serde_json::to_vec_pretty(&new).map_err(write_error)
}

fn revision(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

struct Storage {
    backup: PathBuf,
    lock: File,
}

impl Storage {
    fn new(path: &Path) -> Result<Self, String> {
        Ok(Self {
            backup: path.with_extension("json.bak"),
            lock: lock_file(path).map_err(access)?,
        })
    }

    // An empty lock is also created on the first read. Mark it only once
    // data exists, to recognize loss of both files on subsequent launches.
    fn initialized(&self) -> Result<bool, String> {
        Ok(self.lock.metadata().map_err(access)?.len() != 0)
    }
    fn mark_initialized(&self) -> Result<(), String> {
        if !self.initialized()? {
            (&self.lock).write_all(b"1").map_err(write_error)?;
            self.lock.sync_all().map_err(write_error)?;
        }
        Ok(())
    }

    fn current(&self, bytes: Option<&[u8]>) -> Result<Snapshot, String> {
        if let Some(bytes) = bytes {
            let data = decode(bytes)?;
            Ok(Snapshot {
                data,
                revision: revision(bytes),
                status: Status::Ready,
                preserved_path: None,
            })
        } else if self.initialized()? || self.backup.try_exists().map_err(access)? {
            Err("data_missing".into())
        } else {
            Ok(Snapshot {
                data: UserDataStore::default(),
                revision: "new".into(),
                status: Status::FirstRun,
                preserved_path: None,
            })
        }
    }
}

/// Recovery is restricted to opening the application. An edit or a background
/// lookup must never silently recover and then overwrite a changed file.
pub fn open_user_data(path: &Path) -> Result<Snapshot, String> {
    let storage = Storage::new(path)?;
    let original = read(path)?;
    match storage.current(original.as_deref()) {
        Ok(snapshot) => {
            if let Some(bytes) = original {
                storage.mark_initialized()?;
                let backup = read(&storage.backup)?;
                let broken = backup
                    .as_deref()
                    .is_some_and(|b| matches!(decode(b), Err(e) if e == "data_corrupt"));
                if broken || backup.is_none() {
                    if let Some(invalid) = backup {
                        let archive =
                            path.with_extension(format!("bak.corrupt-{}.json", Uuid::new_v4()));
                        atomic_write(&archive, &invalid).map_err(write_error)?;
                    }
                    atomic_write(&storage.backup, &bytes).map_err(write_error)?;
                }
            }
            Ok(snapshot)
        }
        Err(e) if e == "data_corrupt" || e == "data_missing" => {
            let Some(bytes) = read(&storage.backup)? else {
                return Err(e);
            };
            let data = decode(&bytes).map_err(|_| e.clone())?;
            let mut preserved_path = None;
            let status = if let Some(original) = &original {
                let archive = path.with_extension(format!("corrupt-{}.json", Uuid::new_v4()));
                atomic_write(&archive, original).map_err(write_error)?;
                preserved_path = Some(archive);
                Status::RecoveredCorrupt
            } else {
                Status::RecoveredMissing
            };
            if read(path)? != original {
                return Err("data_conflict".into());
            }
            storage.mark_initialized()?;
            atomic_write(path, &bytes).map_err(write_error)?;
            Ok(Snapshot {
                data,
                revision: revision(&bytes),
                status,
                preserved_path,
            })
        }
        Err(e) => Err(e),
    }
}

pub fn load_user_data(custom_path: Option<&Path>) -> Result<UserDataStore, String> {
    let path = custom_path
        .map(Path::to_owned)
        .unwrap_or_else(default_user_data_path);
    let storage = Storage::new(&path)?;
    Ok(storage.current(read(&path)?.as_deref())?.data)
}

pub fn edit_user_data<T>(
    path: &Path,
    expected: &str,
    edit: impl FnOnce(&mut UserDataStore) -> T,
) -> Result<Saved<T>, String> {
    let storage = Storage::new(path)?;
    let original = read(path)?;
    let mut current = storage.current(original.as_deref())?;
    if current.revision != expected {
        return Err("data_conflict".into());
    }
    let value = edit(&mut current.data);
    let bytes = encode(&current.data, original.as_deref())?;
    decode(&bytes)?;
    // Editors outside MineOrganizer may not participate in the sibling lock.
    if read(path)? != original {
        return Err("data_conflict".into());
    }
    if let Some(previous) = original {
        if bytes == previous {
            return Ok(Saved {
                value,
                revision: current.revision,
            });
        }
        atomic_write(&storage.backup, &previous).map_err(write_error)?;
    }
    atomic_write(path, &bytes).map_err(write_error)?;
    storage.mark_initialized()?;
    if current.status == Status::FirstRun {
        atomic_write(&storage.backup, &bytes).map_err(write_error)?;
    }
    Ok(Saved {
        value,
        revision: revision(&bytes),
    })
}

pub fn save_profile(store: &mut UserDataStore, mut profile: Profile) -> Profile {
    let now = Utc::now().to_rfc3339();
    if profile.id.is_empty() {
        profile.id = Uuid::new_v4().to_string();
        profile.created_at = now.clone();
        store.active_profile_id = Some(profile.id.clone());
    }
    profile.updated_at = now;
    if let Some(existing) = store.profiles.iter_mut().find(|p| p.id == profile.id) {
        *existing = profile.clone();
    } else {
        store.profiles.push(profile.clone());
    }
    profile
}

pub fn delete_profile(store: &mut UserDataStore, id: &str) -> bool {
    let before = store.profiles.len();
    store.profiles.retain(|p| p.id != id);
    if store.active_profile_id.as_deref() == Some(id) {
        store.active_profile_id = store.profiles.first().map(|p| p.id.clone());
    }
    before != store.profiles.len()
}

pub fn set_mod_tags(store: &mut UserDataStore, sha256: String, tags: Vec<String>) {
    let mut clean_tags: Vec<_> = tags
        .into_iter()
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
        .collect();
    clean_tags.dedup();
    if clean_tags.is_empty() {
        store.mod_tags.remove(&sha256);
    } else {
        store.mod_tags.insert(sha256, clean_tags);
    }
}
