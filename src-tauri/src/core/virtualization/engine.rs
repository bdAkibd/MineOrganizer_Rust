pub use super::rollback_guard::ManifestRecord;
use super::rollback_guard::{create_reference_link, file_hash};
use super::{destinations, validation};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

use crate::core::scanners::mod_cache::scan_mods_dir_cached;
use crate::core::scanners::mod_parser::scan_mods_dir_parallel;
use crate::core::virtualization::rollback_guard::RollbackGuard;
use crate::models::mod_file::ModFile;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VirtualizationAction {
    pub filename: String,
    pub action: String, // "Create link", "Remove link", "Keep link", "Keep external file", "Conflict", "Not in library", "No changes"
    pub details: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct VirtualizationPlan {
    pub profile_name: String,
    pub instance_path: PathBuf,
    pub mods_dir: Option<PathBuf>,
    pub actions: Vec<VirtualizationAction>,
    pub errors: Vec<String>,
    pub can_apply: bool,
    pub warnings: Vec<String>,
    pub choices: Vec<PathBuf>,
    pub revision: String,
    #[serde(skip)]
    pub(super) inventory: std::collections::BTreeMap<String, String>,
    #[serde(skip)]
    removals: Vec<ManifestRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VirtualizationResult {
    pub success: bool,
    pub message: String,
    pub created_count: usize,
    pub removed_count: usize,
    pub manifest_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeployedModsInfo {
    pub mods_dir: Option<PathBuf>,
    pub deployed_filenames: Vec<String>,
    pub deployed_hashes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RollbackManifest {
    pub id: String,
    pub profile_name: String,
    pub instance_path: String,
    pub mods_dir: String,
    pub created_links: Vec<ManifestRecord>,
    pub removed_links: Vec<ManifestRecord>,
    pub completed: bool,
    pub rolled_back: bool,
    #[serde(default)]
    pub rollback_errors: Vec<String>,
}

pub fn default_backup_dir() -> PathBuf {
    if let Ok(local_appdata) = env::var("LOCALAPPDATA") {
        PathBuf::from(local_appdata)
            .join("MineOrganizer")
            .join("rollback")
    } else if let Ok(home) = env::var("USERPROFILE") {
        PathBuf::from(home).join(".mineorganizer").join("rollback")
    } else {
        PathBuf::from("./rollback")
    }
}

/// Find the appropriate mods folder for an instance or environment.
pub fn find_mods_dir(
    instance_path: &Path,
    mc_version: Option<&str>,
    loader: Option<&str>,
) -> Option<PathBuf> {
    let candidates = destinations::choices(instance_path, mc_version, loader).ok()?;
    destinations::select(&candidates, None).map(|d| d.path.clone())
}

fn scan_library(library_dir: &Path, cache_path: Option<&Path>) -> Vec<ModFile> {
    match cache_path {
        Some(cp) => scan_mods_dir_cached(library_dir, Some(cp)),
        None => scan_mods_dir_parallel(library_dir),
    }
}

/// Inspect mods currently present in the target instance's `mods/` folder.
pub fn get_deployed_mods_info(
    instance_path: &Path,
    mc_version: Option<&str>,
    loader: Option<&str>,
    cache_path: Option<&Path>,
) -> DeployedModsInfo {
    let mods_dir = find_mods_dir(instance_path, mc_version, loader);
    let mut deployed_filenames = Vec::new();
    let mut deployed_hashes = Vec::new();

    if let Some(ref dir) = mods_dir
        && dir.is_dir()
    {
        for m in scan_library(dir, cache_path) {
            deployed_filenames.push(m.file_name);
            deployed_hashes.push(m.sha256.unwrap_or(m.sha1));
        }
    }

    DeployedModsInfo {
        mods_dir,
        deployed_filenames,
        deployed_hashes,
    }
}

/// Preview profile actions without modifying any files (full sync mode).
pub fn preview_profile(
    instance_path: &Path,
    profile_name: &str,
    desired_mod_hashes: &[String],
    library_dir: &Path,
    mc_version: Option<&str>,
    loader: Option<&str>,
) -> VirtualizationPlan {
    preview_profile_with_options(
        instance_path,
        profile_name,
        desired_mod_hashes,
        library_dir,
        mc_version,
        loader,
        false,
        None,
    )
}

/// Preview profile actions with explicit incremental (`add_only_new`) and cache options.
pub fn preview_profile_with_options(
    instance_path: &Path,
    profile_name: &str,
    desired_mod_hashes: &[String],
    library_dir: &Path,
    mc_version: Option<&str>,
    loader: Option<&str>,
    add_only_new: bool,
    cache_path: Option<&Path>,
) -> VirtualizationPlan {
    preview_target(
        instance_path,
        profile_name,
        desired_mod_hashes,
        library_dir,
        DeployOptions {
            game: mc_version,
            loader,
            add_only_new,
            cache: cache_path,
            ..Default::default()
        },
    )
}

#[derive(Default, Clone, Copy)]
pub struct DeployOptions<'a> {
    pub game: Option<&'a str>,
    pub loader: Option<&'a str>,
    pub build: Option<&'a str>,
    pub add_only_new: bool,
    pub cache: Option<&'a Path>,
    pub destination: Option<&'a Path>,
    pub revision: Option<&'a str>,
}

pub fn preview_target(
    instance: &Path,
    profile: &str,
    hashes: &[String],
    library: &Path,
    options: DeployOptions,
) -> VirtualizationPlan {
    prepare(instance, profile, hashes, library, options).0
}

fn prepare(
    instance: &Path,
    profile: &str,
    hashes: &[String],
    library: &Path,
    options: DeployOptions,
) -> (VirtualizationPlan, HashMap<String, ModFile>) {
    let mut plan = VirtualizationPlan {
        profile_name: profile.into(),
        instance_path: instance.into(),
        ..Default::default()
    };
    let mut files = HashMap::new();
    let result = plan_actions(&mut plan, hashes, library, &options, &mut files);
    if let Err(e) = result {
        plan.errors.push(e);
    }
    plan.can_apply = plan.errors.is_empty()
        && plan
            .actions
            .iter()
            .any(|a| matches!(a.action.as_str(), "Create link" | "Remove link"));
    let bytes = serde_json::to_vec(&(
        options.game,
        options.loader,
        options.build,
        options.add_only_new,
        &plan.mods_dir,
        &plan.actions,
        &plan.inventory,
        &plan.warnings,
        &plan.removals,
    ))
    .unwrap_or_default();
    plan.revision = hex::encode(Sha256::digest(bytes));
    (plan, files)
}

fn plan_actions(
    plan: &mut VirtualizationPlan,
    hashes: &[String],
    library: &Path,
    options: &DeployOptions,
    files: &mut HashMap<String, ModFile>,
) -> Result<(), String> {
    let choices = destinations::choices(&plan.instance_path, options.game, options.loader)?;
    plan.choices = choices.iter().map(|d| d.path.clone()).collect();
    let Some(dest) = destinations::select(&choices, options.destination) else {
        return Err(if choices.len() > 1 && options.destination.is_none() {
            "choose_mods_dir".into()
        } else {
            format!("target_mismatch|{}", plan.instance_path.display())
        });
    };
    let dir = &dest.path;
    plan.mods_dir = Some(dir.clone());
    if !library.is_dir() {
        return Err(format!("target_missing|{}", library.display()));
    }
    let library = std::path::absolute(library).map_err(|e| e.to_string())?;
    if dir == &library
        || same_file::is_same_file(dir, &library).unwrap_or(false)
        || (fs::symlink_metadata(dir).is_ok() && !dir.is_dir())
    {
        return Err(format!("target_mismatch|{}", dir.display()));
    }
    let mut by_hash = HashMap::new();
    for file in scan_library(&library, options.cache) {
        let key = file.file_name.to_lowercase();
        if let Some(h) = &file.sha256 {
            by_hash.insert(h.clone(), key.clone());
        }
        by_hash.insert(file.sha1.clone(), key.clone());
        if files.insert(key.clone(), file).is_some() {
            return Err(format!("Conflict|{key}"));
        }
    }
    let mut needed = HashSet::new();
    for hash in hashes {
        if let Some(key) = by_hash.get(hash) {
            needed.insert(key.clone());
        } else {
            let short: String = hash.chars().take(12).collect();
            plan.errors.push(format!("Not in library|{short}"));
            plan.actions.push(VirtualizationAction {
                filename: short,
                action: "Not in library".into(),
                details: "Mod selected in profile but missing from library".into(),
                path: dir.clone(),
            });
        }
    }
    if dir.is_dir() {
        for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
            let p = entry.map_err(|e| e.to_string())?.path();
            let name = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let key = name.to_lowercase();
            if !key.ends_with(".jar") {
                continue;
            }
            let wanted = needed.contains(&key);
            let existing = files.get(&key);
            let same = existing.is_some_and(|m| file_matches_library_mod(&p, m));
            let managed = if is_symlink(&p) {
                fs::canonicalize(&p).is_ok_and(|target| {
                    target.is_file()
                        && fs::canonicalize(&library).is_ok_and(|lib| target.starts_with(lib))
                })
            } else {
                same
            };
            let matches = wanted && same;
            let (action, details) = if matches {
                needed.remove(&key);
                ("Keep link", "Already matches profile")
            } else if managed && !options.add_only_new {
                let (kind, target) = detect_library_link_kind(&p, &library);
                let record = ManifestRecord::capture(&p, &target, &kind)
                    .map_err(|_| format!("rollback_changed|{name}"))?;
                plan.removals.push(record);
                ("Remove link", "Managed link to mod not selected in profile")
            } else if wanted && !options.add_only_new {
                needed.remove(&key);
                plan.errors.push(format!("Conflict|{name}"));
                ("Conflict", "Conflict")
            } else {
                if wanted {
                    needed.remove(&key);
                    plan.warnings
                        .push(format!("Existing file kept in add-only-new mode|{name}"));
                }
                if managed {
                    ("Keep link", "Existing mod kept in add-only-new mode")
                } else {
                    (
                        "Keep external file",
                        "Not managed by MineOrganizer and will not be changed",
                    )
                }
            };
            plan.actions.push(VirtualizationAction {
                filename: name,
                action: action.into(),
                details: details.into(),
                path: p,
            });
        }
    }
    for key in needed {
        let file = &files[&key];
        if !key.ends_with(".jar") {
            plan.errors.push(format!("Conflict|{}", file.file_name));
            continue;
        }
        plan.actions.push(VirtualizationAction {
            filename: file.file_name.clone(),
            action: "Create link".into(),
            details: format!("Link to {}", file.path.display()),
            path: dir.join(&file.file_name),
        });
    }
    plan.actions.sort_by(|a, b| a.filename.cmp(&b.filename));
    plan.removals.sort_by(|a, b| a.path.cmp(&b.path));
    if plan.actions.is_empty() {
        plan.actions.push(VirtualizationAction {
            filename: "—".into(),
            action: "No changes".into(),
            details: "Folder already matches the profile".into(),
            path: dir.clone(),
        });
    }
    validation::check(plan, options, dest, files);
    Ok(())
}
/// Apply a virtualization plan transactionally with automatic rollback on error (full sync mode).
pub fn apply_profile(
    instance_path: &Path,
    profile_name: &str,
    desired_mod_hashes: &[String],
    library_dir: &Path,
    backup_dir: Option<&Path>,
    mc_version: Option<&str>,
    loader: Option<&str>,
) -> Result<VirtualizationResult, String> {
    apply_profile_with_options(
        instance_path,
        profile_name,
        desired_mod_hashes,
        library_dir,
        backup_dir,
        mc_version,
        loader,
        false,
        None,
    )
}

/// Apply a virtualization plan transactionally with incremental (`add_only_new`) and cache options.
pub fn apply_profile_with_options(
    instance_path: &Path,
    profile_name: &str,
    desired_mod_hashes: &[String],
    library_dir: &Path,
    backup_dir: Option<&Path>,
    mc_version: Option<&str>,
    loader: Option<&str>,
    add_only_new: bool,
    cache_path: Option<&Path>,
) -> Result<VirtualizationResult, String> {
    apply_target(
        instance_path,
        profile_name,
        desired_mod_hashes,
        library_dir,
        backup_dir,
        DeployOptions {
            game: mc_version,
            loader,
            add_only_new,
            cache: cache_path,
            ..Default::default()
        },
    )
}

static OPERATIONS: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn apply_target(
    instance: &Path,
    profile: &str,
    hashes: &[String],
    library: &Path,
    backup_dir: Option<&Path>,
    options: DeployOptions,
) -> Result<VirtualizationResult, String> {
    let _lock = OPERATIONS.lock().map_err(|e| e.to_string())?;
    let (plan, files) = prepare(instance, profile, hashes, library, options);
    if !plan.errors.is_empty() {
        return Err(plan.errors.join("\n"));
    }
    if options.revision.is_some_and(|r| r != plan.revision) {
        return Err("preview_changed".into());
    }
    let dir = plan.mods_dir.ok_or("target_mismatch")?;
    if !plan.can_apply {
        return Ok(VirtualizationResult {
            success: true,
            message: "No changes".into(),
            created_count: 0,
            removed_count: 0,
            manifest_path: None,
        });
    }
    let bdir = backup_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(default_backup_dir);
    fs::create_dir_all(&bdir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let id = Uuid::new_v4().to_string();
    let path = bdir.join(format!("{id}.json"));
    let mut manifest = RollbackManifest {
        id,
        profile_name: profile.into(),
        instance_path: instance.to_string_lossy().into(),
        mods_dir: dir.to_string_lossy().into(),
        created_links: vec![],
        removed_links: vec![],
        completed: false,
        rolled_back: false,
        rollback_errors: vec![],
    };
    write_manifest(&path, &manifest)?;
    let mut guard = RollbackGuard::new();
    let result = (|| -> Result<(), String> {
        for rec in plan.removals {
            manifest.removed_links.push(rec.clone());
            write_manifest(&path, &manifest)?;
            rec.remove_owned()
                .map_err(|_| format!("rollback_changed|{}", rec.path))?;
            guard.removed_links.push(rec);
        }
        for action in plan.actions.iter().filter(|a| a.action == "Create link") {
            let source = &files[&action.filename.to_lowercase()].path;
            let expected = &plan.inventory[&action.filename];
            if &file_hash(source).map_err(|e| e.to_string())? != expected {
                return Err("preview_changed".into());
            }
            let kind = create_reference_link(source, &action.path)
                .map_err(|e| format!("{} · {e}", action.filename))?;
            let record = ManifestRecord::capture(&action.path, source, kind)
                .map_err(|_| format!("rollback_changed|{}", action.path.display()))?;
            guard.created_links.push(record.clone());
            if record.sha256.as_ref() != Some(expected) {
                return Err("preview_changed".into());
            }
            manifest.created_links.push(record);
            write_manifest(&path, &manifest)?;
        }
        manifest.completed = true;
        write_manifest(&path, &manifest)
    })();
    if let Err(mut err) = result {
        manifest.completed = false;
        manifest.rollback_errors = guard.execute_rollback();
        manifest.rolled_back = manifest.rollback_errors.is_empty();
        manifest.created_links = std::mem::take(&mut guard.created_links);
        manifest.removed_links = std::mem::take(&mut guard.removed_links);
        for problem in &manifest.rollback_errors {
            err.push('\n');
            err.push_str(problem);
        }
        if let Err(e) = write_manifest(&path, &manifest) {
            err.push('\n');
            err.push_str(&e);
        }
        return Err(err);
    }
    guard.commit();
    Ok(VirtualizationResult {
        success: true,
        message: "Profile applied successfully".into(),
        created_count: manifest.created_links.len(),
        removed_count: manifest.removed_links.len(),
        manifest_path: Some(path),
    })
}

pub fn rollback_last(
    backup_dir: Option<&Path>,
    _library_dir: Option<&Path>,
) -> Result<String, String> {
    let _lock = OPERATIONS.lock().map_err(|e| e.to_string())?;
    let dir = backup_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(default_backup_dir);
    let mut operations = Vec::new();
    if dir.is_dir() {
        for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            if path
                .extension()
                .is_none_or(|v| !v.eq_ignore_ascii_case("json"))
            {
                continue;
            }
            let bytes = fs::read(&path).map_err(|e| e.to_string())?;
            let m: RollbackManifest =
                serde_json::from_slice(&bytes).map_err(|e| format!("{} · {e}", path.display()))?;
            if !m.rolled_back
                && (m.completed || !m.created_links.is_empty() || !m.removed_links.is_empty())
            {
                let modified = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .map_err(|e| e.to_string())?;
                operations.push((modified, path, m));
            }
        }
    }
    let (_, path, mut manifest) = operations
        .into_iter()
        .max_by_key(|(time, _, _)| *time)
        .ok_or("No applied operations are available for rollback.")?;
    for rec in manifest.created_links.iter().chain(&manifest.removed_links) {
        if Path::new(&rec.path).parent() != Some(Path::new(&manifest.mods_dir)) {
            return Err(format!("rollback_changed|{}", rec.path));
        }
    }
    let mut guard = RollbackGuard::new();
    guard.created_links = std::mem::take(&mut manifest.created_links);
    guard.removed_links = std::mem::take(&mut manifest.removed_links);
    manifest.rollback_errors = guard.execute_rollback();
    manifest.created_links = std::mem::take(&mut guard.created_links);
    manifest.removed_links = std::mem::take(&mut guard.removed_links);
    manifest.rolled_back = manifest.rollback_errors.is_empty();
    write_manifest(&path, &manifest)?;
    if !manifest.rolled_back {
        return Err(manifest.rollback_errors.join("\n"));
    }
    Ok(format!(
        "The last operation was undone for profile \"{}\".",
        manifest.profile_name
    ))
}
fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

fn detect_library_link_kind(path: &Path, library_dir: &Path) -> (String, PathBuf) {
    let fallback_target = library_dir.join(path.file_name().unwrap_or_default());
    if is_symlink(path) {
        let target = fs::canonicalize(path).unwrap_or(fallback_target);
        return ("symlink".to_string(), target);
    }

    if fallback_target.is_file() && same_file::is_same_file(path, &fallback_target).unwrap_or(false)
    {
        return ("hardlink".to_string(), fallback_target);
    }

    ("copy".to_string(), fallback_target)
}

fn file_matches_library_mod(path: &Path, wanted: &ModFile) -> bool {
    if is_symlink(path) {
        let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let wanted_resolved =
            fs::canonicalize(&wanted.path).unwrap_or_else(|_| wanted.path.clone());
        return resolved == wanted_resolved;
    }

    if same_file::is_same_file(path, &wanted.path).unwrap_or(false) {
        return true;
    }

    path.metadata().is_ok_and(|m| m.len() == wanted.size)
        && wanted
            .sha256
            .as_ref()
            .is_some_and(|h| file_hash(path).is_ok_and(|hash| &hash == h))
}

fn write_manifest(path: &Path, manifest: &RollbackManifest) -> Result<(), String> {
    let mut tmp =
        tempfile::NamedTempFile::new_in(path.parent().unwrap()).map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(&mut tmp, manifest).map_err(|e| e.to_string())?;
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    tmp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}
