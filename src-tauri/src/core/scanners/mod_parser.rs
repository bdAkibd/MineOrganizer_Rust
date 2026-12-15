pub use crate::core::versions::version_matches;
use base64::Engine;
use rayon::prelude::*;
use regex::Regex;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

use crate::models::mod_file::{DependencyTarget, ModDependency, ModFile, ModMetadata, VersionRule};

/// Read and parse metadata for a single mod JAR file.
pub fn parse_mod_jar(path: &Path) -> Result<ModFile, String> {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown.jar")
        .to_string();

    let mut file = File::open(path).map_err(|e| format!("Failed to open file: {}", e))?;
    let metadata = file
        .metadata()
        .map_err(|e| format!("Failed to read file metadata: {}", e))?;
    let size = metadata.len();

    // Compute SHA1 and SHA256 hashes
    let mut sha1_hasher = Sha1::new();
    let mut sha256_hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];

    loop {
        let bytes_read = file
            .read(&mut buffer)
            .map_err(|e| format!("Failed to read file for hashing: {}", e))?;
        if bytes_read == 0 {
            break;
        }
        sha1_hasher.update(&buffer[..bytes_read]);
        sha256_hasher.update(&buffer[..bytes_read]);
    }

    let sha1 = hex::encode(sha1_hasher.finalize());
    let sha256 = hex::encode(sha256_hasher.finalize());

    // Extract archive metadata
    let mod_meta = extract_archive_metadata(path);

    let disabled = file_name.ends_with(".disabled") || file_name.ends_with(".disabled.jar");

    Ok(ModFile {
        file_name,
        path: path.to_path_buf(),
        size,
        sha1,
        sha256: Some(sha256),
        sha512: None,
        metadata: mod_meta,
        tags: Vec::new(),
        disabled,
    })
}

/// Scan a directory of mods in parallel across CPU threads using Rayon.
pub fn scan_mods_dir_parallel(dir: &Path) -> Vec<ModFile> {
    if !dir.is_dir() {
        return Vec::new();
    }

    let entries: Vec<_> = match fs::read_dir(dir) {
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
                name.ends_with(".jar")
                    || name.ends_with(".jar.disabled")
                    || name.ends_with(".disabled")
            })
            .collect(),
        Err(_) => return Vec::new(),
    };

    let mut mods: Vec<ModFile> = entries
        .par_iter()
        .filter_map(|path| parse_mod_jar(path).ok())
        .collect();

    mods.sort_by_key(|m| m.file_name.to_lowercase());
    mods
}

// ----------------------------------------------------------------------------
// Internal extraction logic
// ----------------------------------------------------------------------------

fn extract_archive_metadata(path: &Path) -> ModMetadata {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(_) => return fallback_metadata_from_filename(path, "read_error"),
    };
    let mut archive = match ZipArchive::new(file) {
        Ok(a) => a,
        Err(zip::result::ZipError::Io(e)) if e.kind() != std::io::ErrorKind::UnexpectedEof => {
            return fallback_metadata_from_filename(path, "read_error");
        }
        Err(zip::result::ZipError::UnsupportedArchive(_)) => {
            return fallback_metadata_from_filename(path, "unsupported_format");
        }
        Err(_) => return fallback_metadata_from_filename(path, "corrupt_archive"),
    };
    let names: HashSet<_> = archive.file_names().map(str::to_owned).collect();
    let mut descriptors = Vec::new();
    let mut issues = Vec::new();
    for entry in [
        "plugin.yml",
        "fabric.mod.json",
        "quilt.mod.json",
        "META-INF/neoforge.mods.toml",
        "META-INF/mods.toml",
        "mcmod.info",
    ] {
        if !names.contains(entry) {
            continue;
        }
        let parsed = match entry {
            "plugin.yml" => parse_plugin_yml(&mut archive),
            "fabric.mod.json" => parse_fabric_json(&mut archive, &names),
            "quilt.mod.json" => parse_quilt_json(&mut archive, &names),
            "mcmod.info" => parse_mcmod_info(&mut archive, &names),
            _ => parse_forge_toml(&mut archive, entry, &names),
        };
        match parsed {
            Some(m) if !m.id.is_empty() => descriptors.push(m),
            _ => issues.push("invalid_metadata".into()),
        }
    }
    let mut iter = descriptors.into_iter();
    let Some(mut meta) = iter.next() else {
        let reason = if !issues.is_empty() {
            "invalid_metadata"
        } else if names.contains("litemod.json") || names.contains("paper-plugin.yml") {
            "unsupported_format"
        } else {
            "missing_metadata"
        };
        return fallback_metadata_from_filename(path, reason);
    };
    meta.issues.append(&mut issues);
    for other in iter {
        if meta.id != other.id
            || (!meta.version.is_empty()
                && !other.version.is_empty()
                && meta.version != other.version)
        {
            meta.issues.push("conflicting_metadata".into());
        }
        for loader in &other.loaders {
            if !meta.loaders.contains(loader) {
                meta.loaders.push(loader.clone());
            }
        }
        meta.additional_mods.push(other);
    }
    refresh_filename_hints(path, &mut meta);
    meta
}

/// Re-evaluate only filename guesses when the downloaded catalog grows.
/// A mod release can have the same number as a historic Minecraft release.
pub(super) fn refresh_filename_hints(path: &Path, meta: &mut ModMetadata) {
    if meta.kind != "Mod"
        || (!meta.inferred_mc && (meta.mc_rule.is_some() || !meta.mc_versions.is_empty()))
    {
        return;
    }
    let (version, mod_version, loaders) = filename_versions(
        path,
        if meta.filename_only {
            ""
        } else {
            &meta.version
        },
    );
    if meta.filename_only {
        meta.version = mod_version;
        meta.loaders = loaders;
    }
    meta.inferred_mc = version.is_some();
    meta.mc_rule = version.clone().map(VersionRule::Fabric);
    meta.mc_versions = version.into_iter().collect();
}

fn read_text(archive: &mut ZipArchive<File>, entry: &str) -> Option<String> {
    const LIMIT: u64 = 4 * 1024 * 1024;
    let file = archive.by_name(entry).ok()?;
    let mut text = String::new();
    file.take(LIMIT + 1).read_to_string(&mut text).ok()?;
    (text.len() <= LIMIT as usize).then_some(text)
}

fn rule_from_json(v: &serde_json::Value, quilt: bool, labels: &mut Vec<String>) -> VersionRule {
    if let Some(s) = v.as_str().filter(|s| !s.trim().is_empty()) {
        labels.push(s.to_owned());
        return if quilt {
            VersionRule::Quilt(s.into())
        } else {
            VersionRule::Fabric(s.into())
        };
    }
    if let Some(array) = v.as_array() {
        return VersionRule::Any(
            array
                .iter()
                .map(|x| rule_from_json(x, quilt, labels))
                .collect(),
        );
    }
    if quilt {
        for key in ["all", "any"] {
            if let Some(array) = v.get(key).and_then(|a| a.as_array()) {
                let children = array
                    .iter()
                    .map(|x| rule_from_json(x, true, labels))
                    .collect();
                return if key == "all" {
                    VersionRule::All(children)
                } else {
                    VersionRule::Any(children)
                };
            }
        }
    }
    VersionRule::Unknown
}

fn raw_requirement(value: &serde_json::Value) -> String {
    value
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| value.to_string())
}

fn provided_ids(
    obj: &serde_json::Value,
    version: &str,
) -> std::collections::HashMap<String, String> {
    obj.get("provides")
        .and_then(|a| a.as_array())
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let id = v.as_str().or_else(|| v.get("id")?.as_str())?;
            let ver = v.get("version").and_then(|x| x.as_str()).unwrap_or(version);
            Some((id.to_lowercase(), clean_version(ver)))
        })
        .collect()
}

/// Only inspect nested libraries listed by the loader. Never extract files to disk.
fn bundled_providers(
    archive: &mut ZipArchive<File>,
    descriptor: &serde_json::Value,
    version: &str,
) -> std::collections::HashMap<String, String> {
    let mut ids = provided_ids(descriptor, version);
    let mut budget = 64 * 1024 * 1024u64;
    let entries = descriptor
        .get("jars")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten();
    for entry in entries.take(512) {
        let Some(name) = entry.as_str().or_else(|| entry.get("file")?.as_str()) else {
            continue;
        };
        let Ok(file) = archive.by_name(name) else {
            continue;
        };
        if file.size() > budget {
            continue;
        }
        let mut bytes = Vec::new();
        let result = file.take(budget + 1).read_to_end(&mut bytes);
        budget = budget.saturating_sub(bytes.len() as u64);
        if result.is_err() {
            continue;
        }
        let Ok(mut nested) = ZipArchive::new(std::io::Cursor::new(bytes)) else {
            continue;
        };
        for desc in ["fabric.mod.json", "quilt.mod.json"] {
            let Ok(file) = nested.by_name(desc) else {
                continue;
            };
            let mut body = String::new();
            if file.take(512 * 1024).read_to_string(&mut body).is_err() {
                continue;
            }
            let Ok(raw) = serde_json::from_str::<serde_json::Value>(&body) else {
                continue;
            };
            let obj = raw.get("quilt_loader").unwrap_or(&raw);
            let Some(id) = obj.get("id").and_then(|v| v.as_str()) else {
                continue;
            };
            let ver = clean_version(
                obj.get("version")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
            );
            ids.extend(provided_ids(obj, &ver));
            ids.insert(id.to_lowercase(), ver);
            break;
        }
    }
    ids
}

fn parse_fabric_json(
    archive: &mut ZipArchive<File>,
    names: &HashSet<String>,
) -> Option<ModMetadata> {
    let content = read_text(archive, "fabric.mod.json")?;
    let val: serde_json::Value = serde_json::from_str(&content).ok()?;
    let id = val
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let name = val
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&id)
        .to_string();
    let version = val
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let description = val
        .get("description")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let mut dependencies = Vec::new();
    let mut mc_versions = Vec::new();

    let mut mc_rule = None;
    for (field, incompatible) in [("depends", false), ("breaks", true)] {
        let Some(depends) = val.get(field).and_then(|d| d.as_object()) else {
            continue;
        };
        for (dep_id, dep_ver) in depends {
            let ver_str = raw_requirement(dep_ver);
            if dep_id == "minecraft" && !incompatible {
                mc_rule = Some(rule_from_json(dep_ver, false, &mut mc_versions));
            } else {
                dependencies.push(ModDependency {
                    target: dep_id.as_str().into(),
                    id: dep_id.clone(),
                    version_requirement: Some(ver_str),
                    required: !incompatible,
                    incompatible,
                    rule: Some(rule_from_json(dep_ver, false, &mut Vec::new())),
                });
            }
        }
    }

    let icon_data = extract_icon_data(archive, val.get("icon"), names);

    Some(ModMetadata {
        id,
        name,
        version: clean_version(&version),
        description,
        loaders: vec!["Fabric".to_string()],
        provides: bundled_providers(archive, &val, &version),
        mc_versions,
        mc_rule,
        dependencies,
        icon_url: icon_data,
        homepage: val
            .get("contact")
            .and_then(|c| c.get("homepage"))
            .and_then(|h| h.as_str())
            .map(|s| s.to_string()),
        source_url: val
            .get("contact")
            .and_then(|c| c.get("sources"))
            .and_then(|s| s.as_str())
            .map(|s| s.to_string()),
        kind: "Mod".to_string(),
        ..Default::default()
    })
}

fn parse_quilt_json(
    archive: &mut ZipArchive<File>,
    names: &HashSet<String>,
) -> Option<ModMetadata> {
    let content = read_text(archive, "quilt.mod.json")?;
    let val: serde_json::Value = serde_json::from_str(&content).ok()?;
    let quilt = val.get("quilt_loader")?;
    let id = quilt
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let version = quilt
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let meta = quilt.get("metadata");
    let name = meta
        .and_then(|m| m.get("name"))
        .and_then(|n| n.as_str())
        .unwrap_or(&id)
        .to_string();
    let description = meta
        .and_then(|m| m.get("description"))
        .and_then(|d| d.as_str())
        .map(|s| s.to_string());

    let mut dependencies = Vec::new();
    let mut mc_versions = Vec::new();
    let mut constraints = Vec::new();
    for (field, incompatible) in [("depends", false), ("breaks", true)] {
        let Some(depends) = quilt.get(field).and_then(|d| d.as_array()) else {
            continue;
        };
        for item in depends {
            // Each nested dependency array represents alternatives.
            let alternatives = item
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_else(|| std::slice::from_ref(item));
            let mut rules = Vec::new();
            for dep in alternatives {
                let Some(dep_id) = dep
                    .as_str()
                    .or_else(|| dep.get("id").and_then(|i| i.as_str()))
                else {
                    continue;
                };
                let versions = dep.get("versions");
                let conditional = dep.get("unless").is_some()
                    || dep
                        .get("optional")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                if dep_id == "minecraft" && !incompatible {
                    let rule = versions
                        .map(|v| rule_from_json(v, true, &mut mc_versions))
                        .unwrap_or_else(|| VersionRule::Quilt("*".into()));
                    rules.push(if conditional {
                        VersionRule::Unknown
                    } else {
                        rule
                    });
                } else {
                    dependencies.push(ModDependency {
                        target: dep_id.into(),
                        id: dep_id.to_owned(),
                        version_requirement: versions.map(raw_requirement),
                        required: !incompatible && !conditional && alternatives.len() == 1,
                        incompatible: incompatible && !conditional && alternatives.len() == 1,
                        rule: versions.map(|v| rule_from_json(v, true, &mut Vec::new())),
                    });
                }
            }
            if !rules.is_empty() {
                if rules.len() != alternatives.len() {
                    rules.push(VersionRule::Unknown);
                }
                constraints.push(VersionRule::Any(rules));
            }
        }
    }
    let mc_rule = (!constraints.is_empty()).then_some(VersionRule::All(constraints));

    let icon_data = extract_icon_data(archive, meta.and_then(|m| m.get("icon")), names);

    Some(ModMetadata {
        id,
        name,
        version: clean_version(&version),
        description,
        loaders: vec!["Quilt".to_string()],
        provides: bundled_providers(archive, quilt, &version),
        mc_versions,
        mc_rule,
        dependencies,
        icon_url: icon_data,
        homepage: None,
        source_url: None,
        kind: "Mod".to_string(),
        ..Default::default()
    })
}

fn manifest_version(text: &str) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines().take_while(|line| !line.is_empty()) {
        if let Some(tail) = line.strip_prefix(' ') {
            lines.last_mut()?.push_str(tail);
        } else {
            lines.push(line.to_string());
        }
    }
    lines.iter().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case("Implementation-Version")
            .then(|| clean_version(value))
    })
}

fn parse_forge_toml(
    archive: &mut ZipArchive<File>,
    entry_name: &str,
    names: &HashSet<String>,
) -> Option<ModMetadata> {
    let content = read_text(archive, entry_name)?;
    let toml: toml::Value = toml::from_str(&content).ok()?;
    let neo = entry_name.contains("neoforge");
    let loader = if neo { "NeoForge" } else { "Forge" };
    let manifest = read_text(archive, "META-INF/MANIFEST.MF").and_then(|s| manifest_version(&s));
    let mut mods = Vec::new();
    let mut rules = Vec::new();
    for m in toml.get("mods")?.as_array()? {
        let field = |key: &str| m.get(key).and_then(|x| x.as_str());
        let id = field("modId")?;
        let version = match field("version") {
            Some("${file.jarVersion}") => manifest.clone().unwrap_or_default(),
            raw => clean_version(raw.unwrap_or_default()),
        };
        let mut metadata = ModMetadata {
            id: id.into(),
            name: field("displayName").unwrap_or(id).into(),
            version,
            loaders: vec![loader.into()],
            kind: "Mod".into(),
            description: field("description").map(str::to_owned),
            ..Default::default()
        };
        if mods.is_empty() {
            metadata.icon_url = field("logoFile")
                .and_then(|logo| extract_raw_icon(archive, logo, names))
                .or_else(|| extract_fallback_icon(archive, names));
        }
        if let Some(deps) = toml
            .get("dependencies")
            .and_then(|d| d.get(id))
            .and_then(|a| a.as_array())
        {
            for dep in deps {
                let Some(dep_id) = dep.get("modId").and_then(|v| v.as_str()) else {
                    continue;
                };
                let range = dep.get("versionRange").and_then(|v| v.as_str());
                let required = if neo {
                    dep.get("type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("required")
                        == "required"
                } else {
                    dep.get("mandatory")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false)
                };
                let incompatible =
                    neo && dep.get("type").and_then(|v| v.as_str()) == Some("incompatible");
                if dep_id.eq_ignore_ascii_case("minecraft") && !incompatible {
                    if let Some(s) = range {
                        metadata.mc_versions.push(s.into());
                        rules.push(VersionRule::Maven(s.into()));
                    }
                } else {
                    metadata.dependencies.push(ModDependency {
                        target: dep_id.into(),
                        id: dep_id.into(),
                        version_requirement: range.map(str::to_string),
                        required,
                        incompatible,
                        rule: range.map(|s| VersionRule::Maven(s.into())),
                    });
                }
            }
        }
        if let Some(java) = toml
            .get("features")
            .and_then(|features| features.get(id))
            .and_then(|features| features.get("javaVersion"))
            .and_then(|v| v.as_str())
        {
            metadata.dependencies.push(ModDependency {
                target: DependencyTarget::Java,
                id: "java".into(),
                version_requirement: Some(java.to_string()),
                rule: Some(VersionRule::Maven(java.into())),
                incompatible: false,
                required: true,
            });
        }
        mods.push(metadata);
    }
    let mut iter = mods.into_iter();
    let mut main = iter.next()?;
    for other in iter {
        main.mc_versions.extend(other.mc_versions.iter().cloned());
        main.dependencies.extend(other.dependencies.iter().cloned());
        main.additional_mods.push(other);
    }
    if !rules.is_empty() {
        main.mc_rule = Some(VersionRule::All(rules));
    }
    Some(main)
}

fn parse_mcmod_info(
    archive: &mut ZipArchive<File>,
    names: &HashSet<String>,
) -> Option<ModMetadata> {
    let content = read_text(archive, "mcmod.info")?;
    let val: serde_json::Value = serde_json::from_str(&content).ok()?;
    let first = val
        .as_array()
        .or_else(|| val.get("modList")?.as_array())?
        .first()?;

    let id = first
        .get("modid")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let name = first
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&id)
        .to_string();
    let version = first
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let description = first
        .get("description")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let mc_ver = first
        .get("mcversion")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let logo_file = first
        .get("logoFile")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let icon_data = if let Some(ref logo) = logo_file {
        extract_raw_icon(archive, logo, names)
    } else {
        extract_fallback_icon(archive, names)
    };

    let mut mc_versions = Vec::new();
    if !mc_ver.is_empty() {
        mc_versions.push(mc_ver);
    }

    Some(ModMetadata {
        id,
        name,
        version: clean_version(&version),
        description,
        loaders: vec!["Forge".to_string()],
        mc_versions,
        dependencies: Vec::new(),
        icon_url: icon_data,
        homepage: None,
        source_url: None,
        kind: "Mod".to_string(),
        ..Default::default()
    })
}

fn parse_plugin_yml(archive: &mut ZipArchive<File>) -> Option<ModMetadata> {
    let content = read_text(archive, "plugin.yml")?;
    let mut name = String::new();
    let mut version = String::new();
    let mut api_version = String::new();

    for line in content.lines() {
        if line.starts_with(char::is_whitespace) {
            continue;
        }
        let trimmed = line.split(" #").next()?.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim().to_lowercase();
            let val = v.trim().trim_matches(['\'', '"']).to_string();
            if key == "name" {
                name = val;
            } else if key == "version" {
                version = val;
            } else if key == "api-version" {
                api_version = val;
            }
        }
    }

    let id = name.to_lowercase().replace(' ', "");
    let mut mc_versions = Vec::new();
    if !api_version.is_empty() {
        mc_versions.push(api_version);
    }

    Some(ModMetadata {
        id,
        name,
        version: clean_version(&version),
        description: Some("Bukkit/Spigot/Paper server plugin".to_string()),
        loaders: vec!["Bukkit/Spigot/Paper".to_string()],
        mc_versions,
        dependencies: Vec::new(),
        icon_url: None,
        homepage: None,
        source_url: None,
        kind: "Plugin".to_string(),
        ..Default::default()
    })
}

fn clean_version(raw: &str) -> String {
    let v = raw.trim();
    if v.contains("${") || v.eq_ignore_ascii_case("@version@") {
        String::new()
    } else {
        v.into()
    }
}

fn filename_versions(path: &Path, declared: &str) -> (Option<String>, String, Vec<String>) {
    use crate::core::network::minecraft_versions::known_id;
    use std::sync::LazyLock;
    static VERSION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|[+_. -])(?:(minecraft|mc)[_ -]?)?((?:\d+(?:\.\d+)+(?:-(?:snapshot|pre|rc)-?\d+)?|\d{2}w\d+[a-z]))").unwrap()
    });
    let filename = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let stem = filename
        .trim_end_matches(".disabled")
        .trim_end_matches(".jar")
        .trim_end_matches(".disabled");
    let loaders = ["NeoForge", "Fabric", "Forge", "Quilt"]
        .into_iter()
        .filter(|l| {
            stem.split(['+', '-', '_', '.'])
                .any(|s| s.eq_ignore_ascii_case(l))
        })
        .map(str::to_string)
        .collect();
    let mut marked = None;
    let mut numbers = Vec::new();
    for caps in VERSION.captures_iter(stem) {
        let Some(m) = caps.get(2) else {
            continue;
        };
        if stem[m.end()..].starts_with(|c: char| c.is_ascii_alphanumeric()) {
            continue;
        }
        if caps.get(1).is_some() {
            marked = Some(m.as_str());
        } else {
            numbers.push(m.as_str());
        }
    }
    let candidates: Vec<_> = numbers
        .iter()
        .copied()
        .filter(|s| *s != declared && known_id(s))
        .collect();
    let mc = marked.or_else(|| (candidates.len() == 1).then(|| candidates[0]));
    let remaining: Vec<_> = numbers.into_iter().filter(|s| Some(*s) != mc).collect();
    let version = if remaining.len() == 1 {
        remaining[0].to_owned()
    } else {
        String::new()
    };
    (mc.map(str::to_owned), version, loaders)
}

fn fallback_metadata_from_filename(path: &Path, issue: &str) -> ModMetadata {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown");
    let mut meta = ModMetadata {
        id: stem.to_lowercase().replace(' ', "-"),
        name: stem.into(),
        kind: "Mod".into(),
        issues: vec![issue.into()],
        filename_only: true,
        ..Default::default()
    };
    refresh_filename_hints(path, &mut meta);
    meta
}

fn extract_icon_data(
    archive: &mut ZipArchive<File>,
    icon_val: Option<&serde_json::Value>,
    names: &HashSet<String>,
) -> Option<String> {
    if let Some(val) = icon_val {
        if let Some(s) = val.as_str() {
            if let Some(data) = extract_raw_icon(archive, s, names) {
                return Some(data);
            }
        } else if let Some(obj) = val.as_object() {
            // Find highest resolution
            let mut entries: Vec<(&String, &serde_json::Value)> = obj.iter().collect();
            entries.sort_by_key(|(k, _)| k.parse::<u32>().unwrap_or(0));
            if let Some((_, v)) = entries.last()
                && let Some(s) = v.as_str()
                && let Some(data) = extract_raw_icon(archive, s, names)
            {
                return Some(data);
            }
        }
    }
    extract_fallback_icon(archive, names)
}

fn extract_raw_icon(
    archive: &mut ZipArchive<File>,
    icon_path: &str,
    names: &HashSet<String>,
) -> Option<String> {
    let cleaned = icon_path.trim_start_matches('/').replace('\\', "/");
    let target_name = if names.contains(&cleaned) {
        cleaned
    } else {
        names
            .iter()
            .find(|n| n.ends_with(&format!("/{}", cleaned)))?
            .clone()
    };

    let mut entry = archive.by_name(&target_name).ok()?;
    if entry.size() > 2 * 1024 * 1024 {
        return None;
    }

    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes).ok()?;

    let mime = if target_name.ends_with(".png") {
        "image/png"
    } else if target_name.ends_with(".jpg") || target_name.ends_with(".jpeg") {
        "image/jpeg"
    } else {
        "image/png"
    };

    let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Some(format!("data:{};base64,{}", mime, encoded))
}

fn extract_fallback_icon(
    archive: &mut ZipArchive<File>,
    names: &HashSet<String>,
) -> Option<String> {
    for fallback in &["icon.png", "logo.png", "pack.png"] {
        if names.contains(*fallback) {
            return extract_raw_icon(archive, fallback, names);
        }
    }
    None
}

pub use crate::core::versions::compatibility::legacy as check_mod_compatibility;
