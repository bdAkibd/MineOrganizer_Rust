use serde_json::json;
use std::{fs, io::Write, path::Path};
use tauri_app_lib::core::{
    scanners::mod_parser::parse_mod_jar,
    virtualization::{engine::*, rollback_guard::RollbackGuard},
};
use tempfile::tempdir;
use zip::{ZipWriter, write::SimpleFileOptions};

fn jar(dir: &Path, name: &str, metadata: serde_json::Value) -> String {
    fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    let mut z = ZipWriter::new(fs::File::create(&path).unwrap());
    z.start_file("fabric.mod.json", SimpleFileOptions::default())
        .unwrap();
    z.write_all(metadata.to_string().as_bytes()).unwrap();
    z.finish().unwrap();
    parse_mod_jar(&path).unwrap().sha256.unwrap()
}

fn opts() -> DeployOptions<'static> {
    DeployOptions {
        game: Some("26.4"),
        loader: Some("Fabric"),
        ..Default::default()
    }
}

#[test]
fn rejects_single_wrong_target_selects_only_matching_paths_and_detects_stale_preview() {
    let t = tempdir().unwrap();
    let root = t.path().join(".minecraft");
    let lib = t.path().join("lib");
    let hostile = root.join("versions/1.20.1-forge/mods");
    fs::create_dir_all(&hostile).unwrap();
    let hashes = [jar(&lib, "a.jar", json!({"id":"a","version":"1"}))];
    for (mc, loader) in [
        ("26.4", "Fabric"),
        ("1.20.1", "NeoForge"),
        ("1.20", "Forge"),
    ] {
        assert!(find_mods_dir(&root, Some(mc), Some(loader)).is_none());
        assert!(find_mods_dir(hostile.parent().unwrap(), Some(mc), Some(loader)).is_none());
    }
    assert!(apply_target(&root, "p", &hashes, &lib, Some(t.path()), opts()).is_err());
    let a = root.join("versions/fabric-loader-0.18.4-26.4/mods");
    fs::create_dir_all(&a).unwrap();
    assert_eq!(
        find_mods_dir(&root, Some("26.4"), Some("Fabric")),
        Some(a.clone())
    );
    fs::create_dir_all(root.join("mods")).unwrap();
    let plan = preview_target(&root, "p", &hashes, &lib, opts());
    assert_eq!(plan.choices.len(), 2);
    assert!(!plan.can_apply);
    assert!(plan.mods_dir.is_none());
    let bad = DeployOptions {
        destination: Some(&hostile),
        ..opts()
    };
    assert!(apply_target(&root, "p", &hashes, &lib, Some(t.path()), bad).is_err());
    let chosen = DeployOptions {
        destination: Some(&a),
        ..opts()
    };
    let plan = preview_target(&root, "p", &hashes, &lib, chosen);
    assert!(plan.can_apply, "{:?}", plan.errors);
    assert_eq!(plan.mods_dir.as_deref(), Some(a.as_path()));
    jar(&a, "other.jar", json!({"id":"new","version":"2"}));
    let stale = DeployOptions {
        revision: Some(&plan.revision),
        ..chosen
    };
    assert_eq!(
        apply_target(&root, "p", &hashes, &lib, Some(t.path()), stale).unwrap_err(),
        "preview_changed"
    );
    assert!(!a.join("a.jar").exists());
    apply_target(&root, "p", &hashes, &lib, Some(t.path()), chosen).unwrap();
    assert!(a.join("a.jar").is_file());
    assert!(!root.join("mods/a.jar").exists());
}

#[test]
fn validate_final_inventory_external_dependencies_and_incremental_mode() {
    let t = tempdir().unwrap();
    let inst = t.path().join("inst");
    let lib = t.path().join("lib");
    let mods = inst.join("mods");
    fs::create_dir_all(&mods).unwrap();
    let a = jar(
        &lib,
        "addon.jar",
        json!({"id":"addon","version":"2","depends":{"core":">=2","minecraft":">=26.4","java":">=17","fabricloader":">=0.16"},"breaks":{"bad":"*"}}),
    );
    let plan = |inc| {
        preview_target(
            &inst,
            "p",
            std::slice::from_ref(&a),
            &lib,
            DeployOptions {
                add_only_new: inc,
                ..opts()
            },
        )
    };
    assert!(
        plan(false)
            .errors
            .iter()
            .any(|e| e.contains("missing_mods") && e.contains("core") && !e.contains("java"))
    );
    jar(&mods, "external.jar", json!({"id":"core","version":"1.0"}));
    assert!(
        plan(false)
            .errors
            .iter()
            .any(|e| e.contains("dependency_version"))
    );
    jar(
        &mods,
        "external.jar",
        json!({"id":"other","version":"2.2","provides":["core"]}),
    );
    assert!(plan(false).can_apply, "{:?}", plan(false).errors);
    assert!(!plan(false).warnings.is_empty());
    jar(&mods, "external.jar", json!({"id":"addon","version":"1"}));
    assert!(
        plan(false)
            .errors
            .iter()
            .any(|e| e.contains("duplicate_id"))
    );
    fs::copy(lib.join("addon.jar"), mods.join("external.jar")).unwrap();
    assert!(plan(true).errors.iter().any(|e| e.contains("duplicate_id")));
    jar(&mods, "external.jar", json!({"id":"core","version":"2.2"}));
    jar(&lib, "old.jar", json!({"id":"bad","version":"1"}));
    fs::hard_link(lib.join("old.jar"), mods.join("old.jar")).unwrap();
    assert!(plan(false).can_apply);
    assert!(
        plan(true)
            .errors
            .iter()
            .any(|e| e.contains("conflicts_with"))
    );
    fs::write(mods.join("broken.jar"), "bad").unwrap();
    assert!(
        plan(false)
            .errors
            .iter()
            .any(|e| e.contains("damaged_file"))
    );
    assert!(apply_target(&inst, "p", &[a], &lib, Some(t.path()), opts()).is_err());
    assert!(mods.join("old.jar").exists());
    assert!(!mods.join("addon.jar").exists());
}

#[test]
fn rollback_preserves_manual_replacements_and_records_partial_progress() {
    let t = tempdir().unwrap();
    let inst = t.path().join("inst");
    let lib = t.path().join("lib");
    let mods = inst.join("mods");
    fs::create_dir_all(&mods).unwrap();
    let hashes =
        ["a", "b"].map(|id| jar(&lib, &format!("{id}.jar"), json!({"id":id,"version":"1"})));
    let out = apply_target(&inst, "p", &hashes, &lib, Some(t.path()), opts()).unwrap();
    let path = out.manifest_path.unwrap();
    let a = mods.join("a.jar");
    fs::remove_file(&a).unwrap();
    fs::copy(lib.join("a.jar"), &a).unwrap();
    assert!(
        rollback_last(Some(t.path()), Some(&lib))
            .unwrap_err()
            .contains("rollback_changed")
    );
    assert!(a.exists());
    assert!(!mods.join("b.jar").exists());
    let m: RollbackManifest = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert!(!m.rolled_back && !m.rollback_errors.is_empty());
    assert!(
        m.created_links
            .iter()
            .all(|r| r.file_id.is_some() && r.sha256.is_some() && r.size.is_some())
    );
    fs::write(mods.join("b.jar"), "user").unwrap();
    fs::write(&a, "changed").unwrap();
    assert!(rollback_last(Some(t.path()), None).is_err());
    assert_eq!(fs::read(&a).unwrap(), b"changed");
    assert_eq!(fs::read(mods.join("b.jar")).unwrap(), b"user");
}

#[test]
fn guard_is_single_use_and_rejects_modified_copies_and_missing_sources() {
    let t = tempdir().unwrap();
    let src = t.path().join("src.jar");
    let path = t.path().join("test.jar");
    fs::write(&src, "abc").unwrap();
    fs::copy(&src, &path).unwrap();
    let mut guard = RollbackGuard::new();
    let rec = ManifestRecord::capture(&path, &src, "copy").unwrap();
    guard.created_links.push(rec.clone());
    fs::write(&path, "def").unwrap();
    assert!(!guard.execute_rollback().is_empty());
    fs::write(&path, "abc").unwrap();
    drop(guard);
    assert!(path.exists());
    let mut guard = RollbackGuard::new();
    guard.removed_links.push(rec);
    fs::remove_file(&path).unwrap();
    fs::remove_file(&src).unwrap();
    assert!(guard.execute_rollback()[0].contains("rollback_missing"));
    assert!(!path.exists());
}

#[test]
fn legacy_manifest_is_read_without_adopting_existing_file() {
    let t = tempdir().unwrap();
    let path = t.path().join("manual.jar");
    fs::write(&path, "keep").unwrap();
    let legacy = json!({"id":"1","profile_name":"test","instance_path":t.path(),"mods_dir":t.path(),
        "created_links":[{"path":path,"target":"unknown","kind":"copy"}],"removed_links":[],"completed":true,"rolled_back":false});
    fs::write(t.path().join("legacy.json"), legacy.to_string()).unwrap();
    assert!(
        rollback_last(Some(t.path()), None)
            .unwrap_err()
            .contains("rollback_legacy")
    );
    assert_eq!(fs::read(&path).unwrap(), b"keep");
}

#[test]
fn explicit_loader_and_version_constraints_block_deployment() {
    let t = tempdir().unwrap();
    let inst = t.path().join("Prism");
    let lib = t.path().join("lib");
    fs::create_dir_all(inst.join(".minecraft")).unwrap();
    fs::write(inst.join("mmc-pack.json"), json!({"components":[{"uid":"net.minecraft","version":"26.4"},{"uid":"net.fabricmc.fabric-loader","version":"0.18.4"}]}).to_string()).unwrap();
    let m = jar(
        &lib,
        "dep.jar",
        json!({"id":"dep","version":"1","depends":{"fabricloader":">=0.19"}}),
    );
    let plan = preview_target(&inst, "p", std::slice::from_ref(&m), &lib, opts());
    assert_eq!(plan.mods_dir, Some(inst.join(".minecraft/mods")));
    assert!(plan.errors.iter().any(|e| e.contains("dependency_version")));
    assert!(find_mods_dir(&inst, Some("26.4"), Some("Forge")).is_none());
    let v = jar(
        &lib,
        "wrong.jar",
        json!({"id":"wrong","version":"1","depends":{"minecraft":"1.20.1"}}),
    );
    assert!(
        preview_target(&inst, "p", &[v], &lib, opts())
            .errors
            .iter()
            .any(|e| e.contains("jar_excludes"))
    );
    let dir = t.path().join("game");
    fs::create_dir_all(&dir).unwrap();
    let plan = preview_target(
        &dir,
        "p",
        &[m],
        &lib,
        DeployOptions {
            loader: Some("NeoForge"),
            ..opts()
        },
    );
    assert!(plan.errors.iter().any(|e| e.contains("requires_loader")));
}

#[test]
fn rollback_failure_is_retryable_and_does_not_replace_user_content() {
    let t = tempdir().unwrap();
    let lib = t.path().join("lib");
    let inst = t.path().join("game");
    let backup = t.path().join("backup");
    let mods = inst.join("mods");
    fs::create_dir_all(&mods).unwrap();
    jar(&lib, "old.jar", json!({"id":"old","version":"1"}));
    let src = lib.join("old.jar");
    let path = mods.join("old.jar");
    fs::hard_link(&src, &path).unwrap();
    let out = apply_target(&inst, "empty", &[], &lib, Some(&backup), opts()).unwrap();
    let moved = lib.join("moved.jar");
    fs::rename(&src, &moved).unwrap();
    let err = rollback_last(Some(&backup), None).unwrap_err();
    assert!(err.contains("rollback_missing"));
    let manifest: RollbackManifest =
        serde_json::from_slice(&fs::read(out.manifest_path.unwrap()).unwrap()).unwrap();
    assert!(!manifest.rolled_back);
    fs::rename(&moved, &src).unwrap();
    fs::write(&path, "my data").unwrap();
    assert!(rollback_last(Some(&backup), None).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"my data");
    fs::remove_file(&path).unwrap();
    rollback_last(Some(&backup), None).unwrap();
    assert!(same_file::is_same_file(src, path).unwrap());
}

#[test]
fn interrupted_apply_removes_new_links_and_restores_the_original_copy() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("source.jar");
    let previous = dir.path().join("previous.jar");
    let created = dir.path().join("created.jar");
    fs::write(&source, b"original").unwrap();
    fs::copy(&source, &previous).unwrap();
    {
        let mut guard = RollbackGuard::new();
        guard
            .record_remove(previous.clone(), source.clone(), "copy".into())
            .unwrap();
        fs::remove_file(&previous).unwrap();
        fs::hard_link(&source, &created).unwrap();
        guard
            .record_create(created.clone(), source.clone(), "hardlink".into())
            .unwrap();
        // Another creation fails partway through the plan. Drop without commit.
        assert!(fs::hard_link(&source, &created).is_err());
    }
    assert!(!created.exists());
    assert_eq!(fs::read(&previous).unwrap(), b"original");
    assert!(!same_file::is_same_file(previous, source).unwrap());
}

#[test]
fn rollback_removes_only_the_recorded_symlink_and_preserves_its_target() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("source.jar");
    let link = dir.path().join("link.jar");
    fs::write(&source, b"source").unwrap();
    #[cfg(windows)]
    if let Err(e) = std::os::windows::fs::symlink_file(&source, &link) {
        if e.raw_os_error() == Some(1314) {
            eprintln!("Windows requires Developer Mode or the create symbolic links privilege");
            return;
        }
        panic!("{e}");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(&source, &link).unwrap();
    let mut guard = RollbackGuard::new();
    guard
        .record_create(link.clone(), source.clone(), "symlink".into())
        .unwrap();
    assert!(guard.execute_rollback().is_empty());
    assert!(!link.is_symlink());
    assert_eq!(fs::read(source).unwrap(), b"source");
}
