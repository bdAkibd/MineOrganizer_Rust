use std::collections::{HashMap, HashSet};
use std::env;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::core::scanners::mod_parser::parse_mod_jar;
use crate::models::mod_file::ModFile;

const MOD_CACHE_VERSION: u32 = 4;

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

fn cache_key(path: &Path) -> String {
    fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_string()
}

fn file_signature(path: &Path) -> Option<(u64, u128)> {
    let meta = fs::metadata(path).ok()?;
    let modified_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some((meta.len(), modified_ns))
}

fn load_cache(cache_path: &Path) -> ModMetadataCache {
    if !cache_path.is_file() {
        return ModMetadataCache::default();
    }
    match fs::read_to_string(cache_path) {
        Ok(content) => match serde_json::from_str::<ModMetadataCache>(&content) {
            Ok(cache) if cache.version == MOD_CACHE_VERSION => cache,
            _ => ModMetadataCache::default(),
        },
        Err(_) => ModMetadataCache::default(),
    }
}

fn save_cache(cache: &ModMetadataCache, cache_path: &Path) {
    if let Some(parent) = cache_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp_path = cache_path.with_extension("tmp");
    if let Ok(json) = serde_json::to_string(cache) {
        if let Ok(mut file) = File::create(&tmp_path) {
            if file.write_all(json.as_bytes()).is_ok() && file.flush().is_ok() {
                drop(file);
                let _ = fs::rename(&tmp_path, cache_path);
            }
        }
    }
}

/// Scan a directory of mods using a disk cache keyed by canonical path, file size, and mtime.
/// Unchanged `.jar` files reuse their cached hashes and metadata without reopening or re-hashing.
pub fn scan_mods_dir_cached(dir: &Path, custom_cache_path: Option<&Path>) -> Vec<ModFile> {
    if !dir.is_dir() {
        return Vec::new();
    }

    let entries: Vec<PathBuf> = match fs::read_dir(dir) {
        Ok(read_dir) => read_dir
            .filter_map(|e| e.ok().map(|d| d.path()))
            .filter(|p| {
                if !p.is_file() {
                    return false;
                }
                let name = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                name.ends_with(".jar") || name.ends_with(".jar.disabled") || name.ends_with(".disabled")
            })
            .collect(),
        Err(_) => return Vec::new(),
    };

    let resolved_cache_path = custom_cache_path
        .map(|p| p.to_path_buf())
        .unwrap_or_else(default_mod_cache_path);
    let mut cache = load_cache(&resolved_cache_path);

    let mut cached_mods = Vec::new();
    let mut to_parse: Vec<(PathBuf, String, u64, u128)> = Vec::new();
    let mut active_keys = HashSet::new();

    for path in entries {
        let key = cache_key(&path);
        active_keys.insert(key.clone());

        if let Some((size, modified_ns)) = file_signature(&path) {
            if let Some(hit) = cache.entries.get(&key) {
                if hit.size == size && hit.modified_ns == modified_ns {
                    let mut mf = hit.mod_file.clone();
                    super::mod_parser::refresh_filename_hints(&path, &mut mf.metadata);
                    mf.file_name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    mf.path = path;
                    cached_mods.push(mf);
                    continue;
                }
            }
            to_parse.push((path, key, size, modified_ns));
        }
    }

    let mut dirty = false;

    // Prune deleted files belonging to this scanned directory
    let dir_prefix = fs::canonicalize(dir)
        .unwrap_or_else(|_| dir.to_path_buf())
        .to_string_lossy()
        .to_string();
    let before_len = cache.entries.len();
    cache.entries.retain(|k, _| {
        if active_keys.contains(k) {
            return true;
        }
        let k_parent = Path::new(k)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        k_parent != dir_prefix
    });
    if cache.entries.len() != before_len {
        dirty = true;
    }

    if !to_parse.is_empty() {
        let parsed: Vec<(String, u64, u128, ModFile)> = to_parse
            .par_iter()
            .filter_map(|(path, key, size, modified_ns)| {
                parse_mod_jar(path)
                    .ok()
                    .map(|mf| (key.clone(), *size, *modified_ns, mf))
            })
            .collect();

        for (key, size, modified_ns, mf) in parsed {
            cache.entries.insert(
                key,
                CachedModEntry {
                    size,
                    modified_ns,
                    mod_file: mf.clone(),
                },
            );
            cached_mods.push(mf);
            dirty = true;
        }
    }

    if dirty {
        save_cache(&cache, &resolved_cache_path);
    }

    cached_mods.sort_by(|a, b| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()));
    cached_mods
}
