use std::{fs, io::Write, path::Path};
use tauri_app_lib::{
    core::{modpacks::modpack_service::inspect_modpack, scanners::launchers::*},
    models::profile::Profile,
};
use tempfile::tempdir;
use zip::{ZipWriter, write::SimpleFileOptions};

fn write(dir: &Path, file: &str, data: serde_json::Value) {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data.to_string()).unwrap();
}

#[test]
fn separates_loader_builds_snapshots_and_tokens() {
    for (id, mc, name, build) in [
        ("Fabric 26.4", "26.4", "Fabric", ""),
        ("Forge or NeoForge 1.21.1", "1.21.1", "NeoForge", ""),
        ("fabric-loader-0.18.4-26.4", "26.4", "Fabric", "0.18.4"),
        ("fabric-loader-0.15.7-1.20.1", "1.20.1", "Fabric", "0.15.7"),
        ("26.4-snapshot-7", "26.4-snapshot-7", "", ""),
        ("neoforge-21.1.1-1.21.1", "1.21.1", "NeoForge", "21.1.1"),
        ("1.20.1-forge-47.2.0", "1.20.1", "Forge", "47.2.0"),
        ("neoforge-26.4.3-beta", "", "NeoForge", "26.4.3-beta"),
        (
            "quilt-loader-0.28.0-26.4-rc-2",
            "26.4-rc-2",
            "Quilt",
            "0.28.0",
        ),
        ("forgery-forgetful-24w33a", "24w33a", "", ""),
    ] {
        assert_eq!(guess_minecraft_version(id), mc, "{id}");
        assert_eq!(
            guess_loader(id),
            (name.to_owned(), build.to_owned()),
            "{id}"
        );
    }
}

#[test]
fn official_profile_and_metadata_precedence() {
    let dir = tempdir().unwrap();
    let folder = dir.path().join("26.3");
    let file = "versions/selected/selected.json";
    let mut json = serde_json::json!({"minecraftVersion":"26.4","inheritsFrom":"1.21.1","components":[{"uid":"net.minecraft","version":"1.20.1"}],"id":"forge-45.0.0-1.19.4","libraries":[{"name":"net.neoforged:neoforge:21.1.1"}]});
    for (key, expected) in [
        ("minecraftVersion", "26.4"),
        ("inheritsFrom", "1.21.1"),
        ("components", "1.20.1"),
        ("id", "1.19.4"),
    ] {
        write(&folder, file, json.clone());
        assert_eq!(
            parse_version_metadata(&folder.join(file)),
            (expected.into(), "NeoForge".into(), "21.1.1".into())
        );
        json.as_object_mut().unwrap().remove(key);
    }
    write(
        &folder,
        "launcher_profiles.json",
        serde_json::json!({"selectedProfile":"a","profiles":{"a":{"lastVersionId":"selected"},"b":{"lastVersionId":"1.18"}}}),
    );
    write(
        &folder,
        "versions/1.18/1.18.json",
        serde_json::json!({"id":"1.18"}),
    );
    assert_eq!(metadata_for_environment(&folder).0, "1.19.4");
    fs::remove_file(folder.join("launcher_profiles.json")).unwrap();
    let mixed = metadata_for_environment(&folder);
    assert!(mixed.0.is_empty() && mixed.3.starts_with("Multiple versions"));
}

#[test]
fn prism_multimc_legacy_and_custom_paths() {
    let dir = tempdir().unwrap();
    for root in ["MultiMC", "PrismLauncher"] {
        let path = dir.path().join(root);
        write(
            &path,
            "instances/custom/mmc-pack.json",
            serde_json::json!({"components":[{"uid":"net.fabricmc.fabric-loader","cachedVersion":"0.18.4","cachedRequires":[{"uid":"net.minecraft","equals":"26.4"}]}]}),
        );
        let instance = &discover_game_environments(&path, None)[0];
        assert_eq!(instance.minecraft_version, "26.4");
        assert_eq!(instance.loader_version, "0.18.4");
        assert_eq!(instance.loader, "Fabric");
        assert_eq!(
            instance.launcher,
            if root == "MultiMC" {
                "MultiMC"
            } else {
                "Prism Launcher"
            }
        );
    }
    let path = dir.path().join("home/fabric-loader-0.18.4-26.4");
    fs::create_dir_all(&path).unwrap();
    assert_eq!(
        discover_game_environments(dir.path(), None)[0].minecraft_version,
        "26.4"
    );
    write(
        &path,
        "custom.json",
        serde_json::json!({"libraries":[{"name":"net.minecraftforge:forge:1.20.1-47.2.0:universal"}]}),
    );
    let (version, loader, build, _) = metadata_for_environment(&path);
    assert_eq!(
        (version, loader, build),
        ("1.20.1".into(), "Forge".into(), "47.2.0".into())
    );
}

#[test]
fn curseforge_instance_and_modpack_choose_primary_neoforge() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "minecraftinstance.json",
        serde_json::json!({"gameVersion":"1.21.1","baseModLoader":{"name":"neoforge-21.1.1"}}),
    );
    assert_eq!(metadata_for_environment(dir.path()).1, "NeoForge");
    let path = dir.path().join("pack.zip");
    let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
    zip.start_file("manifest.json", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(br#"{"minecraft":{"version":"1.21.1","modLoaders":[{"id":"forge-47.2.0"},{"id":"neoforge-21.1.1","primary":true}]}}"#).unwrap();
    zip.finish().unwrap();
    let result = inspect_modpack(&path).unwrap();
    assert_eq!(result.loader, "NeoForge");
    assert_eq!(result.loader_version, "21.1.1");
}

#[test]
fn legacy_placeholders_are_not_versions() {
    for value in ["Not detected", "Multiple versions (2)"] {
        let profile:Profile=serde_json::from_value(serde_json::json!({"id":"a","name":"a","minecraft_version":value,"created_at":"","updated_at":""})).unwrap();
        assert_eq!(profile.minecraft_version, None);
    }
}

#[test]
fn shared_profile_keeps_isolated_directories_and_partial_loader_hints() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("mods")).unwrap();
    write(
        root,
        "launcher_profiles.json",
        serde_json::json!({"profiles":{"local":{"lastVersionId":"26.4-snapshot-7"}}}),
    );
    write(
        root,
        "versions/1.21.1/custom.json",
        serde_json::json!({"libraries":[{"name":"net.neoforged:neoforge:21.1.1"}]}),
    );
    let found = discover_game_environments(root, None);
    assert_eq!(found.len(), 2);
    assert!(
        found
            .iter()
            .any(|i| i.minecraft_version == "26.4-snapshot-7")
    );
    assert!(found.iter().any(|i| i.minecraft_version == "1.21.1"
        && i.loader == "NeoForge"
        && i.loader_version == "21.1.1"));
}
