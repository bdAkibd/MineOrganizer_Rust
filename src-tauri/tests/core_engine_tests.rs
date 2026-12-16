use std::fs::{self, File};
use std::io::Write;
use tempfile::tempdir;
use zip::write::{SimpleFileOptions, ZipWriter};

use tauri_app_lib::core::diagnostics::log_analyzer::{analyze_log_content, read_log_text_safely};
use tauri_app_lib::core::network::modrinth::{
    check_modrinth_connectivity_at_url, is_network_error_message,
};
use tauri_app_lib::core::scanners::launchers::{
    guess_loader, guess_minecraft_version, loader_from_coordinate, parse_curseforge_metadata,
    parse_version_metadata,
};
use tauri_app_lib::core::scanners::mod_cache::scan_mods_dir_cached;
use tauri_app_lib::core::scanners::mod_parser::{parse_mod_jar, scan_mods_dir_parallel};
use tauri_app_lib::core::virtualization::engine::{
    DeployOptions, RollbackManifest, apply_profile, apply_target, get_deployed_mods_info,
    preview_profile, preview_target, rollback_last,
};
use tauri_app_lib::{
    core::versions::compatibility::{Candidate, Context, Status, evaluate},
    models::mod_file::{ModDependency, ModMetadata},
};

// ============================================================================
// Scanners Tests
// ============================================================================

#[test]
fn test_guess_minecraft_version() {
    assert_eq!(
        guess_minecraft_version("fabric-loader-0.15.7-1.20.1"),
        "1.20.1"
    );
    assert_eq!(guess_minecraft_version("1.19.2-forge-43.2.0"), "1.19.2");
    assert_eq!(guess_minecraft_version("release 1.21"), "1.21");
    assert_eq!(guess_minecraft_version("no_version_here"), "");
}

#[test]
fn test_guess_loader() {
    let (loader, ver) = guess_loader("fabric-loader-0.15.7-1.20.1");
    assert_eq!(loader, "Fabric");
    assert_eq!(ver, "0.15.7");

    let (loader, ver) = guess_loader("forge-47.2.0-1.20.1");
    assert_eq!(loader, "Forge");
    assert_eq!(ver, "47.2.0");

    let (loader, _) = guess_loader("optifine_1.20.1_hd_u_i6");
    assert_eq!(loader, "OptiFine");
}

#[test]
fn test_loader_from_coordinate() {
    let (loader, ver) = loader_from_coordinate("net.fabricmc:fabric-loader:0.15.11");
    assert_eq!(loader, "Fabric");
    assert_eq!(ver, "0.15.11");

    let (loader, ver) = loader_from_coordinate("net.neoforged:neoforge:20.4.190");
    assert_eq!(loader, "NeoForge");
    assert_eq!(ver, "20.4.190");
}

#[test]
fn test_parse_version_metadata() {
    let dir = tempdir().unwrap();
    let json_file = dir.path().join("1.20.1-Fabric.json");

    let content = r#"{
        "id": "1.20.1-Fabric",
        "inheritsFrom": "1.20.1",
        "libraries": [
            { "name": "net.fabricmc:fabric-loader:0.15.7" }
        ]
    }"#;
    fs::write(&json_file, content).unwrap();

    let (mc_ver, loader, loader_ver) = parse_version_metadata(&json_file);
    assert_eq!(mc_ver, "1.20.1");
    assert_eq!(loader, "Fabric");
    assert_eq!(loader_ver, "0.15.7");
}

#[test]
fn test_parse_curseforge_metadata() {
    let dir = tempdir().unwrap();
    let manifest_file = dir.path().join("manifest.json");

    let content = r#"{
        "minecraft": {
            "version": "1.20.1",
            "modLoaders": [
                { "id": "forge-47.2.0", "primary": true }
            ]
        }
    }"#;
    fs::write(&manifest_file, content).unwrap();

    let meta = parse_curseforge_metadata(dir.path()).unwrap();
    assert_eq!(meta.0, "1.20.1");
    assert_eq!(meta.1, "Forge");
    assert_eq!(meta.2, "47.2.0");
}

// ============================================================================
// Mod Parser & Compatibility Tests
// ============================================================================

#[test]
fn test_check_mod_compatibility() {
    let meta = ModMetadata {
        id: "sodium".to_string(),
        name: "Sodium".to_string(),
        version: "0.5.8".to_string(),
        description: None,
        loaders: vec!["Fabric".to_string()],
        mc_versions: vec!["1.20.1".to_string()],
        dependencies: vec![ModDependency {
            target: Default::default(),
            id: "fabric-api".to_string(),
            version_requirement: None,
            required: true,
            ..Default::default()
        }],
        icon_url: None,
        homepage: None,
        source_url: None,
        kind: "Mod".to_string(),
        ..Default::default()
    };

    let candidates = [
        Candidate {
            metadata: meta,
            ..Default::default()
        },
        Candidate {
            hash: "api".into(),
            metadata: ModMetadata {
                id: "fabric-api".into(),
                loaders: vec!["Fabric".into()],
                ..Default::default()
            },
            ..Default::default()
        },
    ];
    for (version, loader, selected, status) in [
        ("1.20.1", "Fabric", vec!["api"], Status::Likely),
        ("1.20.1", "Forge", vec!["api"], Status::WrongLoader),
        ("1.19.2", "Fabric", vec!["api"], Status::Incompatible),
        ("1.20.1", "Fabric", vec![], Status::Missing),
    ] {
        let context = Context {
            version: Some(version.into()),
            loader: Some(loader.into()),
            selected: Some(selected.into_iter().map(str::to_owned).collect()),
            ..Default::default()
        };
        assert_eq!(evaluate(&candidates, &context)[0].status, status);
    }
}

#[test]
fn test_parse_mod_jar_fabric() {
    let dir = tempdir().unwrap();
    let jar_path = dir.path().join("test_mod.jar");

    // Create dummy ZIP with fabric.mod.json
    {
        let file = File::create(&jar_path).unwrap();
        let mut zip = ZipWriter::new(file);
        let options = SimpleFileOptions::default();
        zip.start_file("fabric.mod.json", options).unwrap();
        let fabric_json = r#"{
            "schemaVersion": 1,
            "id": "my_mod",
            "name": "My Cool Mod",
            "version": "1.2.3",
            "description": "Awesome fabric mod",
            "depends": {
                "minecraft": ">=1.20.1"
            }
        }"#;
        zip.write_all(fabric_json.as_bytes()).unwrap();
        zip.finish().unwrap();
    }

    let parsed = parse_mod_jar(&jar_path).unwrap();
    assert_eq!(parsed.file_name, "test_mod.jar");
    assert_eq!(parsed.metadata.id, "my_mod");
    assert_eq!(parsed.metadata.name, "My Cool Mod");
    assert_eq!(parsed.metadata.version, "1.2.3");
    assert_eq!(parsed.metadata.loaders, vec!["Fabric"]);
    assert_eq!(parsed.metadata.mc_versions, vec![">=1.20.1"]);
    assert!(!parsed.sha1.is_empty());
    assert!(parsed.sha256.is_some());
}

#[test]
fn test_scan_mods_dir_parallel() {
    let dir = tempdir().unwrap();

    // Create 3 dummy jars
    for i in 1..=3 {
        let jar_path = dir.path().join(format!("mod_{}.jar", i));
        let file = File::create(&jar_path).unwrap();
        let mut zip = ZipWriter::new(file);
        let options = SimpleFileOptions::default();
        zip.start_file("fabric.mod.json", options).unwrap();
        let fabric_json = format!(
            r#"{{ "id": "mod_{}", "name": "Mod {}", "version": "1.0.0" }}"#,
            i, i
        );
        zip.write_all(fabric_json.as_bytes()).unwrap();
        zip.finish().unwrap();
    }

    let mods = scan_mods_dir_parallel(dir.path());
    assert_eq!(mods.len(), 3);
}

// ============================================================================
// Virtualization Tests
// ============================================================================

#[test]
fn test_virtualization_preview_and_apply() {
    let temp = tempdir().unwrap();
    let library_dir = temp.path().join("library");
    let instance_dir = temp.path().join("instance");
    let mods_dir = instance_dir.join("mods");
    let backup_dir = temp.path().join("backup");

    fs::create_dir_all(&library_dir).unwrap();
    fs::create_dir_all(&mods_dir).unwrap();
    fs::create_dir_all(&backup_dir).unwrap();

    // Create mod in library
    let lib_mod = library_dir.join("jei.jar");
    {
        let file = File::create(&lib_mod).unwrap();
        let mut zip = ZipWriter::new(file);
        let options = SimpleFileOptions::default();
        zip.start_file("fabric.mod.json", options).unwrap();
        zip.write_all(b"{\"id\":\"jei\",\"name\":\"JEI\",\"version\":\"15.0.0\"}")
            .unwrap();
        zip.finish().unwrap();
    }

    let parsed_lib = parse_mod_jar(&lib_mod).unwrap();
    let mod_hash = parsed_lib.sha256.unwrap();

    // 1. Preview
    let plan = preview_profile(
        &instance_dir,
        "Test Profile",
        std::slice::from_ref(&mod_hash),
        &library_dir,
        Some("1.20.1"),
        Some("Fabric"),
    );
    assert!(plan.errors.is_empty());
    assert!(plan.can_apply);
    assert_eq!(plan.actions.len(), 1);
    assert_eq!(plan.actions[0].action, "Create link");
    assert_eq!(plan.actions[0].filename, "jei.jar");

    // 2. Apply
    let result = apply_profile(
        &instance_dir,
        "Test Profile",
        std::slice::from_ref(&mod_hash),
        &library_dir,
        Some(&backup_dir),
        Some("1.20.1"),
        Some("Fabric"),
    )
    .unwrap();

    assert!(result.success);
    assert_eq!(result.created_count, 1);
    assert!(mods_dir.join("jei.jar").exists());

    // 3. Rollback
    let rollback_msg = rollback_last(Some(&backup_dir), Some(&library_dir)).unwrap();
    assert!(rollback_msg.contains("The last operation was undone"));
    assert!(!mods_dir.join("jei.jar").exists());
}

// ============================================================================
// Diagnostics Tests
// ============================================================================

#[test]
fn test_diagnostics_out_of_memory() {
    let dummy_path = std::path::PathBuf::from("crash-2026-11-06.txt");
    let content = r#"
---- Minecraft Crash Report ----
Description: Rendering screen
java.lang.OutOfMemoryError: Java heap space
    at java.base/java.util.Arrays.copyOf(Arrays.java:3537)
"#;
    let res = analyze_log_content(content, &dummy_path, "crash_report", None);
    assert_eq!(res.category, "out_of_memory");
    assert_eq!(res.exception_class, "java.lang.OutOfMemoryError");
    assert!(res.recommendation.contains("Increase allocated RAM"));
}

#[test]
fn test_diagnostics_java_version() {
    let dummy_path = std::path::PathBuf::from("latest.log");
    let content = r#"
Exception in thread "main" java.lang.UnsupportedClassVersionError: com/example/mymod/Main has been compiled by a more recent version of the Java Runtime (class file version 65.0), this compiler only recognizes class file versions up to 61.0
"#;
    let res = analyze_log_content(content, &dummy_path, "log", None);
    assert_eq!(res.category, "java_version");
    assert!(res.summary.contains("requires Java 21"));
    assert!(res.recommendation.contains("Java 21"));
}

#[test]
fn test_diagnostics_missing_dependency() {
    let dummy_path = std::path::PathBuf::from("latest.log");
    let content = r#"
Incomplete reindexing:
Mod 'sodium' (0.5.8) requires fabricloader >=0.15.0, but only 0.14.21 is present!
"#;
    let res = analyze_log_content(content, &dummy_path, "log", None);
    assert_eq!(res.category, "missing_dependency");
    assert!(res.title.contains("Missing Mod Dependencies"));
}

#[test]
fn test_diagnostics_duplicate_mod() {
    let dummy_path = std::path::PathBuf::from("latest.log");
    let content = r#"
[main/ERROR]: Duplicate mods found with id 'cloth-config': [cloth-config-11.1.118.jar, cloth-config-11.0.106.jar]
"#;
    let res = analyze_log_content(content, &dummy_path, "log", None);
    assert_eq!(res.category, "duplicate_mod");
    assert_eq!(res.suspected_mods, vec!["cloth-config"]);
}

#[test]
fn test_diagnostics_mixin_conflict() {
    let dummy_path = std::path::PathBuf::from("crash-2026-11-06.txt");
    let content = r#"
---- Minecraft Crash Report ----
Description: Initializing game
org.spongepowered.asm.mixin.transformer.throwables.MixinTransformerError: An unexpected critical error was encountered in class [net.minecraft.client.renderer.LevelRenderer]
    at me.jellysquid.mods.sodium.client.render.SodiumWorldRenderer.init(SodiumWorldRenderer.java:120)
"#;
    let res = analyze_log_content(content, &dummy_path, "crash_report", None);
    assert_eq!(res.category, "mixin_conflict");
    assert!(res.suspected_mods.contains(&"Sodium".to_string()));
}

#[test]
fn test_diagnostics_caused_by() {
    let dummy_path = std::path::PathBuf::from("crash-2026-11-06.txt");
    let content = r#"
Minecraft Crash Report:
Time: 2026-11-06 20:00:00
Minecraft Version: 1.20.1
Java Version: 17.0.8

Caused by: java.lang.NullPointerException: Cannot read field "world"
    at com.simibubi.create.content.kinetics.base.KineticBlockEntity.tick(KineticBlockEntity.java:45)
"#;
    let res = analyze_log_content(content, &dummy_path, "crash_report", None);
    assert_eq!(res.category, "mod_exception");
    assert_eq!(res.exception_class, "java.lang.NullPointerException");
    assert_eq!(res.minecraft_version, "1.20.1");
    assert!(res.suspected_mods.contains(&"Create".to_string()));
}

#[test]
fn test_read_log_text_safely() {
    let dir = tempdir().unwrap();
    let file_path = dir.path().join("test.log");

    let text = "Line 1\nLine 2\nLine 3\nLine 4\n";
    fs::write(&file_path, text).unwrap();

    let read_text = read_log_text_safely(&file_path, 1024);
    assert_eq!(read_text, text);
}

// ============================================================================
// Phase 3 Tests: Modpacks & User Data Storage
// ============================================================================

use tauri_app_lib::core::modpacks::modpack_service::{
    ModpackExportOptions, export_profile_to_modpack, inspect_modpack, is_safe_relative_path,
};
use tauri_app_lib::core::storage::user_data_service::{
    delete_profile, edit_user_data, load_user_data, open_user_data, save_profile, set_mod_tags,
};
use tauri_app_lib::models::profile::Profile;
use tauri_app_lib::models::user_data::AppSettings;

#[test]
fn test_is_safe_relative_path() {
    let dir = tempdir().unwrap();
    let base = dir.path();

    assert!(is_safe_relative_path(base, "config/mod.toml"));
    assert!(is_safe_relative_path(base, "sub/dir/nested.json"));
    assert!(!is_safe_relative_path(base, "../escaping.txt"));
    assert!(!is_safe_relative_path(base, "sub/../../escaping.txt"));
    assert!(!is_safe_relative_path(base, "/absolute/path"));
}

#[test]
fn test_modpack_inspect_morgpack() {
    let dir = tempdir().unwrap();
    let archive_path = dir.path().join("sample.morgpack");

    {
        let file = File::create(&archive_path).unwrap();
        let mut zip = ZipWriter::new(file);
        let options = SimpleFileOptions::default();
        zip.start_file("modpack.json", options).unwrap();
        let json_data = r#"{
            "format_version": 1,
            "name": "Super Pack",
            "minecraft_version": "1.20.1",
            "loader": "Fabric",
            "loader_version": "0.15.7",
            "has_configs": true,
            "mods": [
                { "filename": "sodium.jar", "sha256": "abc" }
            ]
        }"#;
        zip.write_all(json_data.as_bytes()).unwrap();
        zip.finish().unwrap();
    }

    let inspect = inspect_modpack(&archive_path).unwrap();
    assert_eq!(inspect.format, "morgpack");
    assert_eq!(inspect.name, "Super Pack");
    assert_eq!(inspect.minecraft_version, "1.20.1");
    assert_eq!(inspect.loader, "Fabric");
    assert_eq!(inspect.loader_version, "0.15.7");
    assert!(inspect.has_configs);
    assert_eq!(inspect.mod_filenames, vec!["sodium.jar"]);
}

#[test]
fn test_modpack_inspect_mrpack() {
    let dir = tempdir().unwrap();
    let archive_path = dir.path().join("modrinth_pack.mrpack");

    {
        let file = File::create(&archive_path).unwrap();
        let mut zip = ZipWriter::new(file);
        let options = SimpleFileOptions::default();
        zip.start_file("modrinth.index.json", options).unwrap();
        let json_data = r#"{
            "formatVersion": 1,
            "game": "minecraft",
            "name": "Fabulously Optimized",
            "versionId": "1.0.0",
            "dependencies": {
                "minecraft": "1.20.1",
                "fabric-loader": "0.15.11"
            },
            "files": [
                {
                    "path": "mods/sodium-fabric-0.5.8.jar",
                    "hashes": { "sha1": "12345" }
                }
            ]
        }"#;
        zip.write_all(json_data.as_bytes()).unwrap();
        zip.finish().unwrap();
    }

    let inspect = inspect_modpack(&archive_path).unwrap();
    assert_eq!(inspect.format, "modrinth");
    assert_eq!(inspect.name, "Fabulously Optimized");
    assert_eq!(inspect.minecraft_version, "1.20.1");
    assert_eq!(inspect.loader, "fabric");
    assert_eq!(inspect.loader_version, "0.15.11");
    assert_eq!(inspect.mod_filenames, vec!["sodium-fabric-0.5.8.jar"]);
}

#[test]
fn test_modpack_export_profile() {
    let dir = tempdir().unwrap();
    let library_dir = dir.path().join("library");
    fs::create_dir_all(&library_dir).unwrap();

    let jar_path = library_dir.join("test_mod.jar");
    {
        let file = File::create(&jar_path).unwrap();
        let mut zip = ZipWriter::new(file);
        let options = SimpleFileOptions::default();
        zip.start_file("fabric.mod.json", options).unwrap();
        zip.write_all(b"{\"id\":\"test_mod\",\"name\":\"Test Mod\",\"version\":\"1.0.0\"}")
            .unwrap();
        zip.finish().unwrap();
    }
    let parsed_mod = parse_mod_jar(&jar_path).unwrap();

    let profile = Profile {
        id: "prof_123".to_string(),
        name: "My Cool Profile".to_string(),
        instance_id: Some("inst_1".to_string()),
        instance_path: None,
        minecraft_version: Some("1.20.1".to_string()),
        loader: Some("Fabric".to_string()),
        loader_version: Some("0.15.7".to_string()),
        enabled_mod_hashes: vec![parsed_mod.sha256.clone().unwrap()],
        enabled_resourcepack_hashes: Vec::new(),
        enabled_shaderpack_hashes: Vec::new(),
        active_mods: vec![parsed_mod.sha256.clone().unwrap()],
        active_assets: Vec::new(),
        created_at: String::new(),
        updated_at: String::new(),
    };

    let output_archive = dir.path().join("exported.morgpack");
    let options = ModpackExportOptions {
        include_configs: false,
        include_resourcepacks: false,
        include_shaderpacks: false,
        include_saves: false,
        selected_saves: None,
    };

    let report =
        export_profile_to_modpack(&profile, &[parsed_mod], &output_archive, &options).unwrap();
    assert_eq!(report.mods_count, 1);
    assert!(output_archive.exists());

    // Verify inspecting exported pack
    let inspect = inspect_modpack(&output_archive).unwrap();
    assert_eq!(inspect.format, "morgpack");
    assert_eq!(inspect.name, "My Cool Profile");
    assert_eq!(inspect.mod_count, 1);
}

#[test]
fn test_user_data_store_persistence() {
    let dir = tempdir().unwrap();
    let user_data_path = dir.path().join("user_data.json");

    let store = open_user_data(&user_data_path).unwrap();
    assert_eq!(store.data.profiles.len(), 0);

    // Add profile
    let prof = Profile {
        id: "p1".to_string(),
        name: "Profile Alpha".to_string(),
        instance_id: None,
        instance_path: None,
        minecraft_version: Some("1.20.1".to_string()),
        loader: Some("Fabric".to_string()),
        loader_version: None,
        enabled_mod_hashes: vec!["hash123".to_string()],
        enabled_resourcepack_hashes: Vec::new(),
        enabled_shaderpack_hashes: Vec::new(),
        active_mods: vec!["hash123".to_string()],
        active_assets: Vec::new(),
        created_at: String::new(),
        updated_at: String::new(),
    };

    let saved =
        edit_user_data(&user_data_path, &store.revision, |s| save_profile(s, prof)).unwrap();
    assert_eq!(saved.value.name, "Profile Alpha");

    // Add tags
    let tagged = edit_user_data(&user_data_path, &saved.revision, |s| {
        set_mod_tags(
            s,
            "hash123".into(),
            vec!["optimization".into(), "client".into()],
        )
    })
    .unwrap();

    // Save settings
    let settings = AppSettings {
        locale: "ru".to_string(),
        close_launcher_on_apply: true,
        ..AppSettings::default()
    };
    let configured =
        edit_user_data(&user_data_path, &tagged.revision, |s| s.settings = settings).unwrap();

    // Reload from file to ensure atomic disk persistence
    let reloaded = load_user_data(Some(&user_data_path)).unwrap();
    assert_eq!(reloaded.profiles.len(), 1);
    assert_eq!(reloaded.profiles[0].name, "Profile Alpha");
    assert_eq!(reloaded.settings.locale, "ru");
    assert!(reloaded.settings.close_launcher_on_apply);
    assert_eq!(
        reloaded.mod_tags.get("hash123").unwrap(),
        &vec!["optimization".to_string(), "client".to_string()]
    );

    // Delete profile
    let deleted = edit_user_data(&user_data_path, &configured.revision, |s| {
        delete_profile(s, "p1")
    })
    .unwrap();
    assert!(deleted.value);

    let reloaded_after_delete = load_user_data(Some(&user_data_path)).unwrap();
    assert_eq!(reloaded_after_delete.profiles.len(), 0);
}

// ============================================================================
// Phase 4 Tests: Incremental Deploy, Hardlink/Copy Detection, Cache, Network
// ============================================================================

fn create_dummy_mod_jar(path: &std::path::Path, id: &str, name: &str) -> String {
    let file = File::create(path).unwrap();
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default();
    zip.start_file("fabric.mod.json", options).unwrap();
    let json = format!(r#"{{"id":"{}","name":"{}","version":"1.0.0"}}"#, id, name);
    zip.write_all(json.as_bytes()).unwrap();
    zip.finish().unwrap();
    parse_mod_jar(path).unwrap().sha256.unwrap()
}

#[test]
fn test_virtualization_hardlink_and_copy_no_false_remove() {
    let temp = tempdir().unwrap();
    let library_dir = temp.path().join("library");
    let instance_dir = temp.path().join("instance");
    let mods_dir = instance_dir.join("mods");

    fs::create_dir_all(&library_dir).unwrap();
    fs::create_dir_all(&mods_dir).unwrap();

    let lib_hardlink = library_dir.join("sodium.jar");
    let lib_copy = library_dir.join("lithium.jar");
    let h_hardlink = create_dummy_mod_jar(&lib_hardlink, "sodium", "Sodium");
    let h_copy = create_dummy_mod_jar(&lib_copy, "lithium", "Lithium");

    // Deploy one as hardlink and one as exact copy
    fs::hard_link(&lib_hardlink, mods_dir.join("sodium.jar")).unwrap();
    fs::copy(&lib_copy, mods_dir.join("lithium.jar")).unwrap();

    let plan = preview_profile(
        &instance_dir,
        "Hardlink & Copy Profile",
        &[h_hardlink, h_copy],
        &library_dir,
        Some("26.3"),
        Some("Fabric"),
    );

    assert!(
        plan.errors.is_empty(),
        "Expected no errors, got: {:?}",
        plan.errors
    );
    assert!(
        !plan.can_apply,
        "Already matching hardlink/copy should require no changes"
    );
    assert_eq!(plan.actions.len(), 2);
    assert!(plan.actions.iter().all(|a| a.action == "Keep link"));
}

#[test]
fn test_virtualization_add_only_new_mode() {
    let temp = tempdir().unwrap();
    let library_dir = temp.path().join("library");
    let instance_dir = temp.path().join("instance");
    let mods_dir = instance_dir.join("mods");
    let backup_dir = temp.path().join("backup");

    fs::create_dir_all(&library_dir).unwrap();
    fs::create_dir_all(&mods_dir).unwrap();
    fs::create_dir_all(&backup_dir).unwrap();

    let lib_existing_unselected = library_dir.join("old_mod.jar");
    let lib_existing_selected = library_dir.join("kept_mod.jar");
    let lib_new_mod = library_dir.join("new_mod.jar");

    let _h_old = create_dummy_mod_jar(&lib_existing_unselected, "old_mod", "Old Mod");
    let h_kept = create_dummy_mod_jar(&lib_existing_selected, "kept_mod", "Kept Mod");
    let h_new = create_dummy_mod_jar(&lib_new_mod, "new_mod", "New Mod");

    // Put old_mod (copy), kept_mod (hardlink), and an external unmanaged jar into mods/
    fs::copy(&lib_existing_unselected, mods_dir.join("old_mod.jar")).unwrap();
    fs::hard_link(&lib_existing_selected, mods_dir.join("kept_mod.jar")).unwrap();
    create_dummy_mod_jar(&mods_dir.join("external_custom.jar"), "ext", "External");

    // Preview in add_only_new mode: should NOT remove old_mod.jar, should only create new_mod.jar
    let plan = preview_target(
        &instance_dir,
        "Incremental Profile",
        &[h_kept.clone(), h_new.clone()],
        &library_dir,
        DeployOptions {
            game: Some("26.3"),
            loader: Some("Fabric"),
            add_only_new: true,
            ..Default::default()
        },
    );

    assert!(plan.errors.is_empty());
    assert!(plan.can_apply);
    assert!(!plan.actions.iter().any(|a| a.action == "Remove link"));
    assert_eq!(
        plan.actions
            .iter()
            .filter(|a| a.action == "Create link")
            .count(),
        1
    );

    // Apply in add_only_new mode
    let res = apply_target(
        &instance_dir,
        "Incremental Profile",
        &[h_kept, h_new],
        &library_dir,
        Some(&backup_dir),
        DeployOptions {
            game: Some("26.3"),
            loader: Some("Fabric"),
            add_only_new: true,
            ..Default::default()
        },
    )
    .unwrap();

    assert!(res.success);
    assert_eq!(res.created_count, 1);
    assert_eq!(res.removed_count, 0);
    assert!(mods_dir.join("old_mod.jar").exists());
    assert!(mods_dir.join("kept_mod.jar").exists());
    assert!(mods_dir.join("external_custom.jar").exists());
    assert!(mods_dir.join("new_mod.jar").exists());

    // Deployed info helper reports all 4 mods
    let info = get_deployed_mods_info(&instance_dir, Some("26.3"), Some("Fabric"), None);
    assert_eq!(info.deployed_filenames.len(), 4);

    // Rollback only removes new_mod.jar
    rollback_last(Some(&backup_dir), Some(&library_dir)).unwrap();
    assert!(!mods_dir.join("new_mod.jar").exists());
    assert!(mods_dir.join("old_mod.jar").exists());
    assert!(mods_dir.join("kept_mod.jar").exists());
    assert!(mods_dir.join("external_custom.jar").exists());
}

#[test]
fn test_virtualization_removed_links_manifest_kind_and_rollback() {
    let temp = tempdir().unwrap();
    let library_dir = temp.path().join("library");
    let instance_dir = temp.path().join("instance");
    let mods_dir = instance_dir.join("mods");
    let backup_dir = temp.path().join("backup");

    fs::create_dir_all(&library_dir).unwrap();
    fs::create_dir_all(&mods_dir).unwrap();
    fs::create_dir_all(&backup_dir).unwrap();

    let lib_hardlink = library_dir.join("hardlinked.jar");
    let lib_copy = library_dir.join("copied.jar");
    create_dummy_mod_jar(&lib_hardlink, "hardlinked", "Hardlinked");
    create_dummy_mod_jar(&lib_copy, "copied", "Copied");

    fs::hard_link(&lib_hardlink, mods_dir.join("hardlinked.jar")).unwrap();
    fs::copy(&lib_copy, mods_dir.join("copied.jar")).unwrap();

    // Apply empty profile (full sync) so both managed files are removed
    let res = apply_profile(
        &instance_dir,
        "Empty Profile",
        &[],
        &library_dir,
        Some(&backup_dir),
        Some("26.3"),
        Some("Fabric"),
    )
    .unwrap();

    assert_eq!(res.removed_count, 2);
    assert!(!mods_dir.join("hardlinked.jar").exists());
    assert!(!mods_dir.join("copied.jar").exists());

    let manifest_path = res.manifest_path.unwrap();
    let manifest: RollbackManifest =
        serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();

    let hl_rec = manifest
        .removed_links
        .iter()
        .find(|r| r.path.ends_with("hardlinked.jar"))
        .unwrap();
    let cp_rec = manifest
        .removed_links
        .iter()
        .find(|r| r.path.ends_with("copied.jar"))
        .unwrap();

    assert_eq!(hl_rec.kind, "hardlink");
    assert_eq!(cp_rec.kind, "copy");

    // Rollback restores both files
    rollback_last(Some(&backup_dir), Some(&library_dir)).unwrap();
    assert!(mods_dir.join("hardlinked.jar").exists());
    assert!(mods_dir.join("copied.jar").exists());
}

#[test]
fn test_mod_cache_reuses_unchanged_jars() {
    let temp = tempdir().unwrap();
    let library_dir = temp.path().join("library");
    let cache_path = temp.path().join("mod_cache.json");
    fs::create_dir_all(&library_dir).unwrap();

    let expected_hash =
        create_dummy_mod_jar(&library_dir.join("cached.jar"), "cached", "Cached Mod");

    let first = scan_mods_dir_cached(&library_dir, Some(&cache_path));
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].sha256.as_deref(), Some(expected_hash.as_str()));
    assert!(cache_path.is_file());

    let second = scan_mods_dir_cached(&library_dir, Some(&cache_path));
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].sha256.as_deref(), Some(expected_hash.as_str()));
}

#[test]
fn test_network_connectivity_and_error_classification() {
    assert!(is_network_error_message(
        "[NETWORK_OFFLINE] Modrinth search request failed"
    ));
    assert!(is_network_error_message(
        "[NETWORK_TIMEOUT] request timed out"
    ));
    assert!(!is_network_error_message(
        "Modrinth API error: status 404 Not Found"
    ));

    let rt = tokio::runtime::Runtime::new().unwrap();

    // 1. Unreachable local port -> offline = true
    let closed_port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let closed_url = format!("http://127.0.0.1:{}/", closed_port);
    let offline_status = rt.block_on(check_modrinth_connectivity_at_url(&closed_url));
    assert!(!offline_status.reachable);
    assert!(offline_status.offline);

    // 2. Reachable local mock HTTP 200 server -> reachable = true, offline = false
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            use std::io::Read;
            let mut buf = [0u8; 512];
            let _ = stream.read(&mut buf);
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
        }
    });

    let ok_url = format!("http://127.0.0.1:{}/", addr.port());
    let online_status = rt.block_on(check_modrinth_connectivity_at_url(&ok_url));
    handle.join().unwrap();

    assert!(online_status.reachable);
    assert!(!online_status.offline);
    assert!(online_status.error_kind.is_none());
}
