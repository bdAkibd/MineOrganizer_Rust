use std::{fs, sync::Barrier, thread};
use tauri_app_lib::core::storage::user_data_service::*;
use tempfile::tempdir;

const LEGACY: &[u8] = br#"{
  "profiles":[{"id":"p","name":"old","minecraft_version":"1.20.1","active_mods":["abc"],"extra":7}],
  "settings":{"locale":"ru","modrinth_lookup":false,"theme":"dark"},
  "other":{"x":1}
}"#;

#[test]
fn first_run_is_distinct_from_missing_and_unreadable_files() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("user_data.json");
    let new = open_user_data(&path).unwrap();
    assert_eq!(new.status, Status::FirstRun);
    assert!(!path.exists());
    let saved = edit_user_data(&path, &new.revision, |s| s.settings.locale = "uk".into()).unwrap();
    fs::remove_file(&path).unwrap();
    assert_eq!(
        edit_user_data(&path, &saved.revision, |_| ()).unwrap_err(),
        "data_missing"
    );
    let recovered = open_user_data(&path).unwrap();
    assert_eq!(recovered.status, Status::RecoveredMissing);
    assert_eq!(recovered.data.settings.locale, "uk");
    fs::remove_file(&path).unwrap();
    fs::remove_file(path.with_extension("json.bak")).unwrap();
    assert_eq!(open_user_data(&path).unwrap_err(), "data_missing");
    fs::create_dir(&path).unwrap();
    assert!(
        open_user_data(&path)
            .unwrap_err()
            .starts_with("data_access|")
    );
    assert!(path.is_dir());
}

#[test]
fn incompatible_or_unreadable_data_is_never_replaced_by_defaults() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("user_data.json");
    let backup = path.with_extension("json.bak");
    for bytes in [
        b"{".as_slice(),
        b"{}",
        b"null",
        br#"{"profiles":{}}"#,
        b"\xff",
    ] {
        fs::write(&path, bytes).unwrap();
        fs::write(&backup, b"broken").unwrap();
        assert_eq!(open_user_data(&path).unwrap_err(), "data_corrupt");
        assert!(edit_user_data(&path, "new", |_| ()).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read(&backup).unwrap(), b"broken");
    }
    let newer = br#"{"version":2,"profiles":{}}"#;
    fs::write(&path, newer).unwrap();
    fs::write(&backup, LEGACY).unwrap();
    assert_eq!(open_user_data(&path).unwrap_err(), "data_version");
    assert_eq!(
        edit_user_data(&path, "new", |_| ()).unwrap_err(),
        "data_version"
    );
    assert_eq!(fs::read(&path).unwrap(), newer);
    assert_eq!(fs::read(&backup).unwrap(), LEGACY);
}

#[test]
fn legacy_profiles_survive_edits_and_recovery_preserves_exact_bytes() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("user_data.json");
    let backup = path.with_extension("json.bak");
    fs::write(&path, LEGACY).unwrap();
    let loaded = open_user_data(&path).unwrap();
    assert_eq!(loaded.status, Status::Ready);
    assert_eq!(loaded.data.profiles[0].enabled_mod_hashes, ["abc"]);
    assert_eq!(fs::read(&backup).unwrap(), LEGACY);
    let saved =
        edit_user_data(&path, &loaded.revision, |s| s.settings.locale = "ja".into()).unwrap();
    let previous = fs::read(&path).unwrap();
    let raw: serde_json::Value = serde_json::from_slice(&previous).unwrap();
    assert_eq!(raw["other"]["x"], 1);
    assert_eq!(raw["settings"]["theme"], "dark");
    assert_eq!(raw["profiles"][0]["extra"], 7);
    assert_eq!(fs::read(&backup).unwrap(), LEGACY);
    edit_user_data(&path, &saved.revision, |s| s.profiles.clear()).unwrap();
    assert_eq!(fs::read(&backup).unwrap(), previous);
    let damaged = b"{\x00\xff";
    fs::write(&path, damaged).unwrap();
    assert!(load_user_data(Some(&path)).is_err());
    let restored = open_user_data(&path).unwrap();
    assert_eq!(restored.status, Status::RecoveredCorrupt);
    assert_eq!(fs::read(restored.preserved_path.unwrap()).unwrap(), damaged);
    assert_eq!(fs::read(&path).unwrap(), previous);
    assert_eq!(restored.data.profiles, loaded.data.profiles);
    assert_eq!(restored.data.settings.locale, "ja");
    assert!(!restored.data.settings.modrinth_lookup);
    assert_eq!(open_user_data(&path).unwrap().status, Status::Ready);
}

#[test]
fn failed_backup_does_not_replace_primary_or_shared_tmp() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("user_data.json");
    fs::write(&path, LEGACY).unwrap();
    let loaded = open_user_data(&path).unwrap();
    let backup = path.with_extension("json.bak");
    fs::remove_file(&backup).unwrap();
    fs::create_dir(backup).unwrap();
    let other = path.with_extension("tmp");
    fs::write(&other, b"other").unwrap();
    let err = edit_user_data(&path, &loaded.revision, |s| s.profiles.clear()).unwrap_err();
    assert!(err.starts_with("data_write|"));
    assert_eq!(fs::read(path).unwrap(), LEGACY);
    assert_eq!(fs::read(other).unwrap(), b"other");
}

#[test]
fn concurrent_writers_reject_stale_revisions_and_allow_retry() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("user_data.json");
    fs::write(&path, LEGACY).unwrap();
    let loaded = open_user_data(&path).unwrap();
    let barrier = Barrier::new(2);
    let save = |name: &str, rev: &str| {
        edit_user_data(&path, rev, |s| {
            set_mod_tags(s, name.into(), vec!["tag".into()])
        })
    };
    let run = |key: &str| {
        barrier.wait();
        save(key, &loaded.revision)
    };
    thread::scope(|scope| {
        let first = scope.spawn(|| run("a"));
        let second = run("b");
        let (loser, result) = match (first.join().unwrap(), second) {
            (Ok(_), Err(e)) => ("b", e),
            (Err(e), Ok(_)) => ("a", e),
            other => panic!("expected exactly one winner, got {other:?}"),
        };
        assert_eq!(result, "data_conflict");
        let fresh = open_user_data(&path).unwrap();
        assert_eq!(fresh.data.mod_tags.len(), 1);
        save(loser, &fresh.revision).unwrap();
    });
    let store = load_user_data(Some(&path)).unwrap();
    assert_eq!(store.mod_tags.len(), 2);
    assert_eq!(store.profiles, loaded.data.profiles);
}

#[test]
fn intact_primary_repairs_bad_backup_without_discarding_it() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("user_data.json");
    let backup = path.with_extension("json.bak");
    fs::write(&path, LEGACY).unwrap();
    fs::write(&backup, b"bad backup").unwrap();
    let snapshot = open_user_data(&path).unwrap();
    assert_eq!(snapshot.status, Status::Ready);
    assert_eq!(fs::read(&backup).unwrap(), LEGACY);
    let archived = fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .find(|f| {
            f.file_name()
                .to_string_lossy()
                .starts_with("user_data.bak.corrupt-")
        })
        .unwrap();
    assert_eq!(fs::read(archived.path()).unwrap(), b"bad backup");

    let external = br#"{"settings":{"locale":"de"}}"#;
    let err = edit_user_data(&path, &snapshot.revision, |s| {
        s.profiles.clear();
        fs::write(&path, external).unwrap();
    })
    .unwrap_err();
    assert_eq!(err, "data_conflict");
    assert_eq!(fs::read(path).unwrap(), external);
    assert_eq!(fs::read(backup).unwrap(), LEGACY);
}
