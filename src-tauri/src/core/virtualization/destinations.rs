use crate::core::scanners::launchers::environment_metadata;
use crate::models::profile::is_version;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub(super) struct Destination {
    pub path: PathBuf,
    pub game: String,
    pub loader: String,
    pub build: String,
}

pub(super) fn usable(v: Option<&str>) -> Option<&str> {
    v.map(str::trim)
        .filter(|v| is_version(v) && !v.eq_ignore_ascii_case("mixed"))
}

fn metadata(dir: &Path) -> Destination {
    let (game, mut loader, build, _) = environment_metadata(dir, false);
    // A standalone version number in a folder name says nothing about the loader.
    if loader == "Vanilla"
        && !dir.join("mmc-pack.json").is_file()
        && !dir.join("manifest.json").is_file()
        && !dir.join("launcher_profiles.json").is_file()
        && !dir
            .join(format!(
                "{}.json",
                dir.file_name().unwrap_or_default().to_string_lossy()
            ))
            .is_file()
    {
        loader.clear();
    }
    Destination {
        path: dir.join("mods"),
        game,
        loader,
        build,
    }
}

fn agrees(d: &Destination, game: Option<&str>, loader: Option<&str>) -> bool {
    !game.is_some_and(|g| !d.game.is_empty() && g != d.game)
        && !loader
            .is_some_and(|l| usable(Some(&d.loader)).is_some_and(|v| !v.eq_ignore_ascii_case(l)))
}

pub(super) fn choices(
    instance: &Path,
    game: Option<&str>,
    loader: Option<&str>,
) -> Result<Vec<Destination>, String> {
    let instance = std::path::absolute(instance).map_err(|e| e.to_string())?;
    if !instance.is_dir() {
        return Err(format!("target_missing|{}", instance.display()));
    }
    let game = usable(game);
    let loader = usable(loader);
    let root = metadata(&instance);
    if ["mmc-pack.json", "minecraftinstance.json", "manifest.json"]
        .iter()
        .any(|name| instance.join(name).is_file())
        && !agrees(&root, game, loader)
    {
        return Ok(Vec::new());
    }
    let mut bases: Vec<_> = [".minecraft", "minecraft"]
        .iter()
        .map(|name| instance.join(name))
        .filter(|d| d.is_dir())
        .collect();
    if bases.is_empty() || instance.join("mods").is_dir() || instance.join("versions").is_dir() {
        bases.push(instance.clone());
    }
    let mut result = Vec::new();
    for base in bases {
        let shared = if base == instance {
            root.clone()
        } else {
            metadata(&base)
        };
        let mut isolated = false;
        let versions = base.join("versions");
        if versions.is_dir() {
            for entry in fs::read_dir(&versions).map_err(|e| e.to_string())? {
                let dir = entry.map_err(|e| e.to_string())?.path();
                if !dir.is_dir() {
                    continue;
                }
                let dest = metadata(&dir);
                if !dest.path.is_dir() && usable(Some(&dest.loader)).is_none_or(|l| l == "Vanilla")
                {
                    continue;
                }
                isolated = true;
                if agrees(&dest, game, loader) {
                    result.push(dest);
                }
            }
        }
        if (!isolated || shared.path.is_dir())
            && agrees(&shared, game, loader)
            && agrees(&root, game, loader)
        {
            result.push(Destination {
                game: if shared.game.is_empty() {
                    root.game.clone()
                } else {
                    shared.game
                },
                loader: if shared.loader.is_empty() {
                    root.loader.clone()
                } else {
                    shared.loader
                },
                build: if shared.build.is_empty() {
                    root.build.clone()
                } else {
                    shared.build
                },
                path: shared.path,
            });
        }
    }
    for d in &mut result {
        let path = if d.path.exists() {
            dunce::canonicalize(&d.path)
        } else {
            dunce::canonicalize(d.path.parent().unwrap()).map(|p| p.join("mods"))
        };
        d.path = path.map_err(|e| e.to_string())?;
    }
    result.sort_by(|a, b| a.path.cmp(&b.path));
    result.dedup_by(|a, b| a.path == b.path);
    Ok(result)
}

pub(super) fn select<'a>(
    choices: &'a [Destination],
    requested: Option<&Path>,
) -> Option<&'a Destination> {
    match requested {
        Some(path) => choices.iter().find(|d| d.path == path),
        None if choices.len() == 1 => choices.first(),
        _ => None,
    }
}
