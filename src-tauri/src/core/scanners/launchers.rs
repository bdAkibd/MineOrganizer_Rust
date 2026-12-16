use crate::models::instance::Instance;
use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// Return standard candidate directories for TLauncher, Legacy Launcher, Minecraft, and CurseForge.
pub fn default_game_directory_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    if let Ok(appdata) = env::var("APPDATA") {
        let roaming = PathBuf::from(&appdata);
        candidates.push(roaming.join(".minecraft"));
        candidates.push(roaming.join("MultiMC"));
        candidates.push(roaming.join("TLauncher").join("minecraft"));
        candidates.push(
            roaming
                .join(".tlauncher")
                .join("legacy")
                .join("Minecraft")
                .join("game"),
        );
    }

    if let Ok(userprofile) = env::var("USERPROFILE") {
        let home = PathBuf::from(userprofile);
        candidates.push(home.join(".minecraft"));
        candidates.push(home.join("curseforge").join("minecraft").join("Instances"));
    }

    deduplicate_paths(candidates)
}

/// Return known candidate directories for Prism Launcher.
pub fn default_prism_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    if let Ok(appdata) = env::var("APPDATA") {
        candidates.push(PathBuf::from(&appdata).join("PrismLauncher"));
    }

    if let Ok(localappdata) = env::var("LOCALAPPDATA") {
        candidates.push(
            PathBuf::from(&localappdata)
                .join("Programs")
                .join("PrismLauncher"),
        );
    }

    if let Ok(userprofile) = env::var("USERPROFILE") {
        let home = PathBuf::from(userprofile);
        candidates.push(home.join("AppData").join("Roaming").join("PrismLauncher"));
        candidates.push(home.join("PrismLauncher"));
    }

    deduplicate_paths(candidates)
}

/// Find the standard Prism directory containing an instances folder.
pub fn find_default_prism_data_dir() -> Option<PathBuf> {
    default_prism_candidates()
        .into_iter()
        .find(|p| p.join("instances").is_dir())
}

/// Check whether a folder resembles a Prism data directory.
pub fn is_prism_data_dir(path: &Path) -> bool {
    path.is_dir() && path.join("instances").is_dir()
}

/// Scan Prism instances and return structured records.
pub fn scan_prism_instances(prism_data_dir: &Path) -> Vec<Instance> {
    let instances_dir = prism_data_dir.join("instances");
    if !instances_dir.is_dir() {
        return Vec::new();
    }

    let mut results = Vec::new();
    if let Ok(entries) = fs::read_dir(&instances_dir) {
        let mut dirs: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|d| d.path()))
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort_by(|a, b| a.file_name().cmp(&b.file_name()));

        for dir in dirs {
            if !dir.join("instance.cfg").is_file() && !dir.join("mmc-pack.json").is_file() {
                continue;
            }
            results.push(parse_prism_instance(&dir));
        }
    }

    results
}

/// Parse metadata for one Prism instance folder.
pub fn parse_prism_instance(instance_dir: &Path) -> Instance {
    let dir_name = instance_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Unknown")
        .to_string();

    let cfg_path = instance_dir.join("instance.cfg");
    let pack_path = instance_dir.join("mmc-pack.json");

    let cfg = read_instance_cfg(&cfg_path);
    let name = cfg.get("name").cloned().unwrap_or_else(|| dir_name.clone());
    let (minecraft_version, loader, loader_version, _) = metadata_for_environment(instance_dir);

    let status = if !cfg_path.is_file() {
        "instance.cfg is missing".to_string()
    } else if !pack_path.is_file() {
        "mmc-pack.json is missing".to_string()
    } else if minecraft_version.is_empty() {
        "Could not detect version".to_string()
    } else {
        "Ready to check".to_string()
    };

    let icon = cfg.get("iconkey").cloned();

    Instance {
        id: dir_name,
        name,
        path: instance_dir.to_path_buf(),
        launcher: if instance_dir
            .to_string_lossy()
            .to_ascii_lowercase()
            .contains("multimc")
        {
            "MultiMC".into()
        } else {
            "Prism Launcher".into()
        },
        minecraft_version,
        loader,
        loader_version,
        status,
        icon,
    }
}

/// Determine a launcher label from a path.
pub fn launcher_for_game_directory(path: &Path) -> String {
    let path_str = path.to_string_lossy().to_lowercase();
    if path_str.contains(".tlauncher")
        || (path_str.contains("legacy")
            && path_str.contains("minecraft")
            && path_str.contains("game"))
    {
        "Legacy Launcher".to_string()
    } else if path_str.contains("tlauncher") {
        "TLauncher".to_string()
    } else if path_str.contains("curseforge") {
        "CurseForge".to_string()
    } else if path
        .file_name()
        .map(|n| n.to_string_lossy().eq_ignore_ascii_case(".minecraft"))
        .unwrap_or(false)
    {
        "Minecraft Launcher / TLauncher".to_string()
    } else {
        "Minecraft (user folder)".to_string()
    }
}

/// Check whether a folder looks like a Minecraft game directory.
pub fn is_game_directory(path: &Path) -> bool {
    if !path.is_dir() {
        return false;
    }
    if [
        "mmc-pack.json",
        "instance.cfg",
        "minecraftinstance.json",
        "manifest.json",
    ]
    .iter()
    .any(|name| path.join(name).is_file())
    {
        return true;
    }
    for sub in &[
        "versions",
        "mods",
        "assets",
        "libraries",
        "home",
        "instances",
    ] {
        if path.join(sub).is_dir() {
            return true;
        }
    }
    (named(path, "instances") && children(path, "instances").any(|p| is_instance(&p)))
        || (path.parent().is_some_and(|p| named(p, "versions"))
            && !list_json_files(path).is_empty())
}

fn named(path: &Path, name: &str) -> bool {
    path.file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case(name))
}

fn children(root: &Path, subdir: &str) -> impl Iterator<Item = PathBuf> {
    let dir = if named(root, subdir) {
        root.to_owned()
    } else {
        root.join(subdir)
    };
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
}

fn is_instance(path: &Path) -> bool {
    [
        "mods",
        "config",
        "resourcepacks",
        "shaderpacks",
        "minecraft",
        ".minecraft",
    ]
    .iter()
    .any(|d| path.join(d).is_dir())
        || [
            "manifest.json",
            "mmc-pack.json",
            "instance.cfg",
            "minecraftinstance.json",
        ]
        .iter()
        .any(|f| path.join(f).is_file())
}

/// Discover instances/environments within a directory.
pub fn discover_game_environments(path: &Path, launcher_override: Option<&str>) -> Vec<Instance> {
    if !path.is_dir() {
        return Vec::new();
    }
    let launcher = launcher_override
        .map(str::to_owned)
        .unwrap_or_else(|| launcher_for_game_directory(path));
    if path.join("mmc-pack.json").is_file()
        || path.join("instance.cfg").is_file()
        || path.parent().is_some_and(|p| named(p, "versions"))
    {
        return vec![scan_game_directory(path, &launcher)];
    }
    let mut paths: Vec<_> = children(path, "instances")
        .filter(|p| is_instance(p))
        .collect();
    paths.extend(children(path, "home").filter(|p| looks_like_home_environment(p)));
    if path.join("mods").is_dir() && official_profile(path).is_some() {
        paths.push(path.to_owned());
    }
    for dir in children(path, "versions") {
        if dir.join("mods").is_dir()
            || list_json_files(&dir).iter().any(|file| {
                let (_, loader, _) = parse_version_metadata(file);
                !loader.is_empty() && loader != "Vanilla"
            })
        {
            paths.push(dir);
        }
    }
    if paths.is_empty() {
        paths.push(path.to_owned());
    }
    paths.sort();
    deduplicate_paths(paths)
        .into_iter()
        .map(|p| scan_game_directory(&p, &launcher))
        .collect()
}

/// Scan a single game or environment directory into an Instance record.
pub fn scan_game_directory(path: &Path, launcher: &str) -> Instance {
    if path.join("mmc-pack.json").is_file() || path.join("instance.cfg").is_file() {
        return parse_prism_instance(path);
    }
    let (version, loader, loader_version, status) = metadata_for_environment(path);
    let resolved_lower = path.to_string_lossy().to_lowercase();
    let mut hasher = Sha256::new();
    hasher.update(resolved_lower.as_bytes());
    let hash_hex = hex::encode(hasher.finalize());
    let short_hash = &hash_hex[..12];

    let sanitized_launcher = launcher.to_lowercase().replace([' ', '/'], "-");
    let instance_id = format!("{}-{}", sanitized_launcher, short_hash);

    let folder_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Minecraft");
    let name = format!("{}: {}", launcher, folder_name);

    Instance {
        id: instance_id,
        name,
        path: path.to_path_buf(),
        launcher: launcher.to_string(),
        minecraft_version: version,
        loader,
        loader_version,
        status,
        icon: None,
    }
}

// ----------------------------------------------------------------------------
// Internal Helpers
// ----------------------------------------------------------------------------

fn deduplicate_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut unique = Vec::new();
    let mut seen = HashSet::new();

    for path in paths {
        let key = path.to_string_lossy().to_lowercase();
        if seen.insert(key) {
            unique.push(path);
        }
    }

    unique
}

fn read_instance_cfg(path: &Path) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    let content = match fs::read_to_string(path) {
        Ok(c) => c,
        Err(_) => return map,
    };

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with(';')
            || trimmed.starts_with('[')
        {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            map.insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }
    map
}

fn looks_like_home_environment(path: &Path) -> bool {
    if !path.is_dir() {
        return false;
    }
    for sub in &["mods", "config", "versions", ".minecraft", "minecraft"] {
        if path.join(sub).is_dir() {
            return true;
        }
    }
    if path.join("manifest.json").is_file() {
        return true;
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if !guess_minecraft_version(name).is_empty() || !guess_loader(name).0.is_empty() {
        return true;
    }
    false
}

fn list_json_files(path: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.filter_map(|e| e.ok()) {
            let p = entry.path();
            if p.is_file()
                && p.extension()
                    .map(|e| e.eq_ignore_ascii_case("json"))
                    .unwrap_or(false)
            {
                files.push(p);
            }
        }
    }
    files.sort();
    files
}

// "Fabric 26.4" commonly names a game folder, while "fabric-loader-0.18.4"
// and "neoforge-26.4.3" identify loader builds.
fn game_after_loader(marker: &str, number: &str) -> bool {
    match marker.to_ascii_lowercase().as_str() {
        "fabric-loader" | "quilt-loader" => false,
        "fabric" | "quilt" | "optifine" => !number.starts_with("0."),
        _ => number.starts_with("1."),
    }
}

pub fn guess_minecraft_version(value: &str) -> String {
    if crate::core::network::minecraft_versions::known_id(value.trim()) {
        return value.trim().into();
    }
    // Remove the loader build first, including modern dotted NeoForge builds.
    static GAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)(?:^|[^a-z0-9.])((?:1|2[6-9]|[3-9]\d|\d{3,})\.\d+(?:\.\d+)?(?:-(?:snapshot|pre|rc|pre-release)-?\d+)?|\d\dw\d\d[a-z]|[ab]1\.\d+(?:\.\d+)?)(?:$|[^a-z0-9.])"
    ).unwrap()
    });
    let stripped = LOADER.replace_all(value, |c: &regex::Captures| {
        if let Some(v) = c.get(2)
            && game_after_loader(&c[1], v.as_str())
        {
            return format!(" {}", v.as_str());
        }
        " ".to_owned()
    });
    GAME.captures(&stripped)
        .map(|c| c[1].to_owned())
        .unwrap_or_default()
}

static LOADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)(?:^|[^a-z0-9])(neoforge|forge|fabric(?:-loader)?|quilt(?:-loader)?|liteloader|optifine)(?:[-_ ]?(\d+(?:\.\d+)+(?:-(?:beta|alpha|rc)\d*)?(?:\+build\.\d+)?)|\b|_)"
).unwrap()
});

pub fn guess_loader(version_id: &str) -> (String, String) {
    let Some(c) = LOADER
        .captures_iter(version_id)
        .min_by_key(|c| !c[1].eq_ignore_ascii_case("neoforge"))
    else {
        return Default::default();
    };
    let name = match c[1].to_ascii_lowercase().as_str() {
        "neoforge" => "NeoForge",
        "forge" => "Forge",
        "fabric" | "fabric-loader" => "Fabric",
        "quilt" | "quilt-loader" => "Quilt",
        "liteloader" => "LiteLoader",
        _ => "OptiFine",
    };
    (
        name.into(),
        c.get(2)
            .filter(|v| !game_after_loader(&c[1], v.as_str()))
            .map(|v| v.as_str().to_owned())
            .unwrap_or_default(),
    )
}

pub fn loader_from_coordinate(coordinate: &str) -> (String, String) {
    let mut parts = coordinate.split(':');
    let group = parts.next().unwrap_or_default().to_ascii_lowercase();
    let artifact = parts.next().unwrap_or_default().to_ascii_lowercase();
    let version = parts.next().unwrap_or_default();
    let name = match (group.as_str(), artifact.as_str()) {
        ("net.neoforged", "neoforge" | "forge") => "NeoForge",
        ("net.minecraftforge", "forge" | "fmlloader") => "Forge",
        ("net.fabricmc", "fabric-loader") => "Fabric",
        ("org.quiltmc", "quilt-loader") => "Quilt",
        ("optifine", "optifine") => "OptiFine",
        _ => return Default::default(),
    };
    let build = if matches!(name, "Forge" | "NeoForge") {
        version
            .split_once('-')
            .filter(|(game, _)| game.starts_with("1."))
            .map(|(_, v)| v)
            .unwrap_or(version)
    } else {
        version
    };
    (name.into(), build.into())
}

fn json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn field<'a>(data: &'a Value, key: &str) -> &'a str {
    data.pointer(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
}

pub(crate) fn primary_loader(mc: &Value) -> (String, String) {
    let Some(items) = mc["modLoaders"].as_array() else {
        return Default::default();
    };
    items
        .iter()
        .find(|i| i["primary"] == true)
        .or(items.first())
        .map(|v| guess_loader(field(v, "/id")))
        .unwrap_or_default()
}

type Detected = (String, String, String);

fn detect(data: &Value, folder: &str) -> Detected {
    let id = ["/id", "/lastVersionId", "/versionId"]
        .into_iter()
        .map(|k| field(data, k))
        .find(|v| !v.is_empty())
        .unwrap_or_default();
    let parent = field(data, "/inheritsFrom");
    let mut game = [
        "/minecraft/version",
        "/minecraftVersion",
        "/gameVersion",
        "/mcVersion",
        "/minecraft_version",
        "/baseModLoader/minecraftVersion",
        "/inheritsFrom",
        "/dependencies/minecraft",
    ]
    .into_iter()
    .map(|k| guess_minecraft_version(field(data, k)))
    .find(|s| !s.is_empty())
    .unwrap_or_default();
    let mut loader = primary_loader(&data["minecraft"]);
    if loader.0.is_empty() {
        loader = guess_loader(field(data, "/baseModLoader/name"));
        if loader.1.is_empty() {
            loader.1 = field(data, "/baseModLoader/forgeVersion").into();
        }
    }
    if loader.0.is_empty() {
        loader = guess_loader(field(data, "/loader"));
        if !loader.0.is_empty() && loader.1.is_empty() {
            loader.1 = field(data, "/loaderVersion").into();
        }
    }
    let mut required_game = String::new();
    for comp in data["components"].as_array().into_iter().flatten() {
        if comp["disabled"] == true {
            continue;
        }
        let uid = field(comp, "/uid");
        let v = [field(comp, "/version"), field(comp, "/cachedVersion")]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        if uid == "net.minecraft" && game.is_empty() {
            game = guess_minecraft_version(v);
        }
        if loader.0.is_empty() {
            let name = match uid {
                "net.neoforged" | "net.neoforged.neoforge" => "NeoForge",
                "net.minecraftforge" | "net.minecraftforge.forge" => "Forge",
                "net.fabricmc.fabric-loader" => "Fabric",
                "org.quiltmc.quilt-loader" => "Quilt",
                "com.mumfrey.liteloader" => "LiteLoader",
                _ => "",
            };
            if !name.is_empty() {
                loader = (name.into(), v.into());
            }
        }
        for dep in comp["cachedRequires"].as_array().into_iter().flatten() {
            if dep["uid"] == "net.minecraft" {
                required_game = guess_minecraft_version(field(dep, "/equals"));
            }
        }
    }
    if game.is_empty() {
        game = required_game;
    }
    for key in ["neoforge", "forge", "fabric-loader", "quilt-loader"] {
        if loader.0.is_empty()
            && let Some(v) = data["dependencies"][key].as_str()
        {
            loader = (guess_loader(key).0, v.into());
        }
    }
    for lib in data["libraries"].as_array().into_iter().flatten() {
        let coord = field(lib, "/name");
        let found = loader_from_coordinate(coord);
        if game.is_empty()
            && let Some(ver) = coord.split(':').nth(2)
        {
            if coord.starts_with("com.mojang:minecraft:")
                || coord.starts_with("net.minecraft:client:")
            {
                game = guess_minecraft_version(ver);
            } else if found.0 == "Forge"
                && let Some((v, _)) = ver.split_once('-')
            {
                game = guess_minecraft_version(v);
            }
        }
        if !found.0.is_empty()
            && (loader.0.is_empty() || (loader.0 == "Forge" && found.0 == "NeoForge"))
        {
            loader = found;
        }
    }
    for hint in [id, parent, field(data, "/baseModLoader/name"), folder] {
        if game.is_empty() {
            game = guess_minecraft_version(hint);
        }
        let found = guess_loader(hint);
        if loader.0.is_empty() || (loader.0 == found.0 && loader.1.is_empty()) {
            loader = found;
        }
    }
    if loader.0.is_empty() && !game.is_empty() {
        loader.0 = "Vanilla".into();
    }
    (game, loader.0, loader.1)
}

pub fn parse_version_metadata(version_json: &Path) -> Detected {
    let Some(data) = json(version_json) else {
        return Default::default();
    };
    let folder = version_json
        .parent()
        .and_then(Path::file_name)
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    detect(&data, folder)
}

pub fn parse_curseforge_metadata(path: &Path) -> Option<(String, String, String, String)> {
    for name in ["minecraftinstance.json", "manifest.json"] {
        let Some(data) = json(&path.join(name)) else {
            continue;
        };
        if data.get("minecraft").is_none()
            && data.get("baseModLoader").is_none()
            && data.get("gameVersion").is_none()
        {
            continue;
        }
        let (game, loader, build) = detect(&data, "");
        if !game.is_empty() {
            return Some((
                game,
                loader,
                build,
                if name == "manifest.json" {
                    "Metadata read from CurseForge manifest.json"
                } else {
                    "Metadata read from environment JSON"
                }
                .into(),
            ));
        }
    }
    None
}

fn official_profile(path: &Path) -> Option<Detected> {
    let data = json(&path.join("launcher_profiles.json"))?;
    let profiles = data["profiles"].as_object()?;
    let profile = profiles.get(field(&data, "/selectedProfile")).or_else(|| {
        let mut local = profiles
            .values()
            .filter(|v| !field(v, "/lastVersionId").is_empty() && field(v, "/gameDir").is_empty());
        let only = local.next()?;
        local.next().is_none().then_some(only)
    })?;
    let game_dir = field(profile, "/gameDir");
    if !game_dir.is_empty() && Path::new(game_dir) != path {
        return None;
    }
    let id = field(profile, "/lastVersionId");
    if id.is_empty() || id.contains(['/', '\\', ':']) || matches!(id, "." | "..") {
        return None;
    }
    let file = path.join("versions").join(id).join(format!("{id}.json"));
    let meta = json(&file).unwrap_or_else(|| profile.clone());
    let found = detect(&meta, id);
    (!found.0.is_empty()).then_some(found)
}

pub fn metadata_for_environment(path: &Path) -> (String, String, String, String) {
    environment_metadata(path, true)
}

pub(crate) fn environment_metadata(path: &Path, nested: bool) -> (String, String, String, String) {
    if let Some(cf) = parse_curseforge_metadata(path) {
        return cf;
    }
    if let Some(data) = json(&path.join("mmc-pack.json")) {
        let (game, loader, build) = detect(
            &data,
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default(),
        );
        if !game.is_empty() {
            return (game, loader, build, "Ready to check".into());
        }
    }
    if let Some((game, loader, build)) = official_profile(path) {
        return (
            game,
            loader,
            build,
            "Metadata read from environment JSON".into(),
        );
    }
    let folder = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let mut detected: Vec<_> = list_json_files(path)
        .iter()
        .filter_map(|p| json(p))
        .map(|d| detect(&d, ""))
        .filter(|t| !t.0.is_empty() || !t.1.is_empty())
        .collect();
    let loader_hint = detected
        .iter()
        .find(|d| !d.1.is_empty() && d.1 != "Vanilla")
        .cloned();
    detected.retain(|d| !d.0.is_empty());
    if nested
        && detected.is_empty()
        && let Ok(entries) = fs::read_dir(path.join("versions"))
    {
        for entry in entries.flatten() {
            detected.extend(
                list_json_files(&entry.path())
                    .iter()
                    .map(|f| parse_version_metadata(f))
                    .filter(|t| !t.0.is_empty()),
            );
        }
    }
    if detected.is_empty() {
        let (game, mut loader, mut build) = detect(&Value::Null, folder);
        if let Some((_, name, version)) = loader_hint {
            loader = name;
            build = version;
        }
        let status = if game.is_empty() {
            "Version not detected; check the folder metadata"
        } else {
            "Version detected from folder name"
        };
        return (game, loader, build, status.into());
    }
    let (version, mut loader, mut build) = detected[0].clone();
    if detected.iter().any(|t| t.0 != version) {
        let status = "Multiple versions found in the folder; choose a separate environment for precise management";
        return (String::new(), "Mixed".into(), String::new(), status.into());
    }
    if detected.iter().any(|t| t.1 != loader) {
        loader = "Mixed".into();
    }
    if detected.iter().any(|t| t.2 != build) {
        build.clear();
    }
    if loader == "Vanilla" {
        if let Some((_, name, version)) = loader_hint {
            loader = name;
            build = version;
        } else if let (name, version) = guess_loader(folder)
            && !name.is_empty()
        {
            loader = name;
            build = version;
        }
    }
    (
        version,
        loader,
        build,
        "Metadata read from environment JSON".into(),
    )
}
