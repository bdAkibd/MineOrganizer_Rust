use crate::core::storage::{atomic_write, lock_file};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::core::scanners::mod_parser::parse_mod_jar;
use crate::models::mod_file::ModFile;

const MOD_CACHE_VERSION: u32 = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedModEntry {
    size: u64,
    modified_ns: u128,
    mod_file: ModFile,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ModMetadataCache {
    version: u32,
    entries: HashMap<String, CachedModEntry>,
}

impl Default for ModMetadataCache {
    fn default() -> Self {
        Self {
            version: MOD_CACHE_VERSION,
            entries: HashMap::new(),
        }
    }
}

/// Return the default disk path for the mod metadata/hash cache.
pub fn default_mod_cache_path() -> PathBuf {
    if let Ok(local_appdata) = env::var("LOCALAPPDATA") {
        PathBuf::from(local_appdata)
            .join("MineOrganizer")
            .join("mod_cache.json")
    } else if let Ok(home) = env::var("USERPROFILE") {
        PathBuf::from(home)
            .join(".mineorganizer")
            .join("mod_cache.json")
    } else {
        PathBuf::from("./mod_cache.json")
    }
}

fn file_signature(path: &Path) -> Option<(u64, u128)> {
    let meta = fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((meta.len(), modified.as_nanos()))
}

/// Only raw JAR metadata and hashes live here. Profile compatibility, publications
/// and overrides are evaluated separately against the in-memory library.
pub fn scan_mods_dir_cached(dir: &Path, custom_cache_path: Option<&Path>) -> Vec<ModFile> {
    let path = custom_cache_path
        .map(Path::to_owned)
        .unwrap_or_else(default_mod_cache_path);
    scan_with(dir, &path, parse_mod_jar)
}

fn scan_with(
    dir: &Path,
    cache_path: &Path,
    parse: impl Fn(&Path) -> Result<ModFile, String> + Sync,
) -> Vec<ModFile> {
    if !dir.is_dir() {
        return vec![];
    }
    let Ok(_lock) = lock_file(cache_path) else {
        return super::mod_parser::scan_mods_dir_parallel(dir);
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return vec![];
    };
    let loaded = fs::read(cache_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<ModMetadataCache>(&bytes).ok())
        .filter(|cache| cache.version == MOD_CACHE_VERSION);
    let mut dirty = loaded.is_none();
    let mut cache = loaded.unwrap_or_default();
    let mut mods = Vec::new();
    let mut pending = Vec::new();
    let mut active = HashSet::new();
    let parent = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_owned());

    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if !(name.ends_with(".jar") || name.ends_with(".disabled")) || !path.is_file() {
            continue;
        }
        // Keep aliases distinct: disabled status and name hints belong to the
        // directory entry, even when two symlinks resolve to the same JAR.
        let key = parent
            .join(entry.file_name())
            .to_string_lossy()
            .into_owned();
        let signature = file_signature(&path);
        if let Some(hit) = cache.entries.get(&key)
            && signature == Some((hit.size, hit.modified_ns))
        {
            let mut file = hit.mod_file.clone();
            super::mod_parser::refresh_filename_hints(&path, &mut file.metadata);
            file.path = path;
            mods.push(file);
            active.insert(key);
        } else {
            pending.push((path, key, signature));
        }
    }

    let before = cache.entries.len();
    cache
        .entries
        .retain(|key, _| active.contains(key) || Path::new(key).parent() != Some(&parent));
    dirty |= before != cache.entries.len();
    let parsed: Vec<_> = pending
        .into_par_iter()
        .filter_map(|(path, key, signature)| {
            let file = parse(&path).ok()?;
            let stable = signature.filter(|s| Some(*s) == file_signature(&path));
            Some((key, stable, file))
        })
        .collect();
    for (key, signature, file) in parsed {
        if let Some((size, modified_ns)) = signature {
            cache.entries.insert(
                key,
                CachedModEntry {
                    size,
                    modified_ns,
                    mod_file: file.clone(),
                },
            );
            dirty = true;
        }
        mods.push(file);
    }
    if dirty && let Ok(json) = serde_json::to_vec(&cache) {
        let _ = atomic_write(cache_path, &json);
    }
    mods.sort_by_cached_key(|m| m.file_name.to_lowercase());
    mods
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn old_or_corrupt_cache_is_rebuilt_and_unchanged_files_are_not_rehashed() {
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("demo.jar");
        let cache = dir.path().join("mod_cache.json");
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mods_library/architectury-9.2.14-fabric.jar");
        fs::copy(source, &jar).unwrap();
        let calls = AtomicUsize::new(0);
        let scan = || {
            scan_with(dir.path(), &cache, |p| {
                calls.fetch_add(1, Ordering::Relaxed);
                parse_mod_jar(p)
            })
        };
        let hash = scan()[0].sha1.clone();
        assert_eq!(scan()[0].sha1, hash);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        let mut old: ModMetadataCache = serde_json::from_slice(&fs::read(&cache).unwrap()).unwrap();
        old.version -= 1;
        old.entries.values_mut().next().unwrap().mod_file.sha1 = "stale".into();
        fs::write(&cache, serde_json::to_vec(&old).unwrap()).unwrap();
        assert_eq!(scan()[0].sha1, hash);
        assert_eq!(scan()[0].sha1, hash);
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        fs::write(&cache, b"{").unwrap();
        assert_eq!(scan()[0].sha1, hash);
        assert_eq!(calls.load(Ordering::Relaxed), 3);
        fs::remove_file(jar).unwrap();
        assert!(scan().is_empty());
        let next: ModMetadataCache = serde_json::from_slice(&fs::read(cache).unwrap()).unwrap();
        assert_eq!(next.version, MOD_CACHE_VERSION);
        assert!(next.entries.is_empty());
    }
}
