use std::{fs::File, io::Write, path::Path};
use tauri_app_lib::{
    core::{
        scanners::mod_parser::parse_mod_jar,
        versions::{
            compatibility::{Candidate, Context, Status, evaluate},
            matches,
        },
    },
    models::mod_file::ModMetadata,
};
use zip::{ZipWriter, write::SimpleFileOptions};

fn fabric_status(metadata: ModMetadata, version: &str) -> Status {
    let candidate = Candidate {
        metadata,
        ..Default::default()
    };
    let context = Context {
        version: Some(version.into()),
        loader: Some("Fabric".into()),
        ..Default::default()
    };
    evaluate(&[candidate], &context)[0].status
}

fn fixture(name: &str, entries: &[(&str, &str)]) -> ModMetadata {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    let mut archive = ZipWriter::new(File::create(&path).unwrap());
    for (entry, body) in entries {
        archive
            .start_file(*entry, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(body.as_bytes()).unwrap();
    }
    archive.finish().unwrap();
    parse_mod_jar(&path).unwrap().metadata
}

#[test]
fn explicit_markers_and_known_ids_are_separate_from_mod_versions() {
    for (file, mc, ver) in [
        ("sodium-fabric-0.6.13+mc1.21.5.jar", "1.21.5", "0.6.13"),
        ("modernfix-fabric-5.25.2+mc1.20.1.jar", "1.20.1", "5.25.2"),
        ("jei-1.20.1-fabric-15.74.0.234.jar", "1.20.1", "15.74.0.234"),
        ("example-1.2.3+mc26.4.jar", "26.4", "1.2.3"),
        ("example-fabric-26.4-2.5.0.jar", "26.4", "2.5.0"),
        ("example-neoforge-26.1.2-5.0.jar", "26.1.2", "5.0"),
        (
            "example-1.2.3+mc33.8-rc-2.jar.disabled",
            "33.8-rc-2",
            "1.2.3",
        ),
    ] {
        let m = fixture(file, &[]);
        assert_eq!(m.mc_versions, vec![mc], "{file}");
        assert_eq!(m.version, ver, "{file}");
        assert!(m.inferred_mc);
        assert_eq!(m.issues, vec!["missing_metadata"]);
    }
    assert!(fixture("unknown.jar", &[]).version.is_empty());
    assert!(
        fixture("ambiguous-1.21.1-1.20.1.jar", &[])
            .mc_versions
            .is_empty()
    );
}

#[test]
fn alternatives_do_not_turn_into_wildcards() {
    let m = fixture(
        "fabric.jar",
        &[(
            "fabric.mod.json",
            r#"{"id":"demo","version":"@version@","depends":{"minecraft":["1.20.1","1.21.1"],"java":">=17","fabricloader":">=0.16.0"}}"#,
        )],
    );
    assert!(m.version.is_empty());
    assert_eq!(m.mc_versions, vec!["1.20.1", "1.21.1"]);
    assert_eq!(m.dependencies.len(), 2);
    use tauri_app_lib::models::mod_file::DependencyTarget;
    assert!(
        m.dependencies
            .iter()
            .any(|d| d.target == DependencyTarget::Java)
    );
    assert!(
        m.dependencies
            .iter()
            .any(|d| d.target == DependencyTarget::Loader)
    );
    let rule = m.mc_rule.unwrap();
    assert_eq!(matches("1.21.1", &rule), Some(true));
    assert_eq!(matches("26.4", &rule), Some(false));
}

#[test]
fn quilt_nested_predicates_and_alternatives() {
    let m = fixture(
        "quilt.jar",
        &[(
            "quilt.mod.json",
            r#"{"quilt_loader":{"id":"demo","version":"1.0","depends":["quilt_loader",{"id":"minecraft","versions":{"any":[{"all":[">=1.20","<1.21"]},"=26.4"]}}]}}"#,
        )],
    );
    assert_eq!(m.dependencies[0].id, "quilt_loader");
    let rule = m.mc_rule.unwrap();
    assert_eq!(matches("1.20.1", &rule), Some(true));
    assert_eq!(matches("1.21", &rule), Some(false));
    assert_eq!(matches("26.4", &rule), Some(true));
    assert_eq!(matches("26.4.1", &rule), Some(false));
}

#[test]
fn forge_manifest_and_multiple_mods() {
    let descriptor = r#"[[mods]]
modId="first"
version="${file.jarVersion}"
[[dependencies.first]]
modId="minecraft"
mandatory=true
versionRange="[1.20,1.21)"
[[mods]]
modId="second"
version="3.1"
[[dependencies.second]]
modId="minecraft"
mandatory=true
versionRange="[1.20.1,)"
[[dependencies.second]]
modId="library"
mandatory=true
versionRange="[5,)"
"#;
    let m = fixture(
        "forge.jar",
        &[
            ("META-INF/mods.toml", descriptor),
            (
                "META-INF/MANIFEST.MF",
                "Manifest-Version: 1.0\r\nImplementation-Version: 2.4.\r\n 17\r\n\r\n",
            ),
        ],
    );
    assert_eq!(m.version, "2.4.17");
    assert_eq!(m.additional_mods[0].id, "second");
    assert_eq!(m.additional_mods[0].version, "3.1");
    assert!(m.dependencies[0].required);
    let rule = m.mc_rule.unwrap();
    assert_eq!(matches("1.20", &rule), Some(false));
    assert_eq!(matches("1.20.1", &rule), Some(true));
    assert_eq!(matches("1.21", &rule), Some(false));
}

#[test]
fn neo_required_by_default() {
    let m = fixture(
        "neo.jar",
        &[(
            "META-INF/neoforge.mods.toml",
            r#"[[mods]]
modId="addon"
version="${file.jarVersion}"
[[dependencies.addon]]
modId="core"
[[dependencies.addon]]
modId="extra"
type="optional"
"#,
        )],
    );
    assert_eq!(m.loaders, vec!["NeoForge"]);
    assert!(m.version.is_empty());
    assert!(m.dependencies[0].required);
    assert!(!m.dependencies[1].required);
}

#[test]
fn broken_conflicting_and_unknown_archives() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("broken.jar");
    std::fs::write(&path, b"not a zip").unwrap();
    assert_eq!(
        parse_mod_jar(&path).unwrap().metadata.issues,
        vec!["corrupt_archive"]
    );
    assert_eq!(
        fixture("bad.jar", &[("fabric.mod.json", "{")]).issues,
        vec!["invalid_metadata"]
    );
    assert_eq!(
        fixture("other.jar", &[("litemod.json", "{}")]).issues,
        vec!["unsupported_format"]
    );
    let m = fixture(
        "multi.jar",
        &[
            ("fabric.mod.json", r#"{"id":"a","version":"5"}"#),
            (
                "quilt.mod.json",
                r#"{"quilt_loader":{"id":"b","version":"7"}}"#,
            ),
        ],
    );
    assert_eq!(m.issues, vec!["conflicting_metadata"]);
    assert_eq!(m.loaders, vec!["Fabric", "Quilt"]);
}

#[test]
fn plugin_and_legacy_metadata() {
    let p = fixture(
        "plugin.jar",
        &[(
            "plugin.yml",
            "name: Server\nversion: '2.0' # comment\napi-version: '1.20'\ncommands:\n  name: nested",
        )],
    );
    assert_eq!(p.name, "Server");
    assert_eq!(p.version, "2.0");
    assert_eq!(p.kind, "Plugin");
    let m = fixture(
        "old.jar",
        &[(
            "mcmod.info",
            r#"[{"modid":"legacy","version":"2.2","mcversion":"1.7.10"}]"#,
        )],
    );
    assert_eq!(m.version, "2.2");
    assert_eq!(m.mc_versions, vec!["1.7.10"]);
}

#[test]
fn repository_fabric_files_match_their_target() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("mods_library");
    for (file, version) in [
        ("architectury-9.2.14-fabric.jar", "9.2.14"),
        ("embeddium-fabric-0.3.25+mc1.20.1.jar", "0.3.25+mc1.20.1"),
        ("jei-1.20.1-fabric-15.74.0.234.jar", "15.74.0.234"),
        ("modernfix-fabric-5.25.2+mc1.20.1.jar", "5.25.2+mc1.20.1"),
    ] {
        let m = parse_mod_jar(&base.join(file)).unwrap().metadata;
        assert_eq!(m.version, version);
        assert_eq!(fabric_status(m.clone(), "1.20.1"), Status::Likely, "{file}");
        if file.starts_with("jei-") {
            assert!(m.inferred_mc);
            assert_eq!(matches("26.4", m.mc_rule.as_ref().unwrap()), Some(false));
        }
    }
}

#[test]
fn declared_mod_number_is_not_a_game_version() {
    let m = fixture(
        "example-1.20.1.jar",
        &[("fabric.mod.json", r#"{"id":"demo","version":"1.20.1"}"#)],
    );
    assert!(m.mc_versions.is_empty());
    assert_eq!(fabric_status(m, "26.4"), Status::Unknown);
    let explicit = fixture(
        "example-1.20.1+mc1.20.1.jar",
        &[("fabric.mod.json", r#"{"id":"demo","version":"1.20.1"}"#)],
    );
    assert_eq!(explicit.mc_versions, vec!["1.20.1"]);
}

#[test]
fn compatibility_on_large_library() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("mods_library");
    let samples = [
        "architectury-9.2.14-fabric.jar",
        "embeddium-fabric-0.3.25+mc1.20.1.jar",
        "jei-1.20.1-fabric-15.74.0.234.jar",
        "modernfix-fabric-5.25.2+mc1.20.1.jar",
    ]
    .map(|file| parse_mod_jar(&dir.join(file)).unwrap().metadata);
    let items: Vec<_> = (0..5_000)
        .map(|i| Candidate {
            hash: i.to_string(),
            metadata: samples[i % samples.len()].clone(),
            ..Default::default()
        })
        .collect();
    for version in ["1.20.1", "26.4"] {
        let context = Context {
            filter_version: Some(version.into()),
            filter_loader: Some("Fabric".into()),
            version: Some(version.into()),
            loader: Some("Fabric".into()),
            ..Default::default()
        };
        let start = std::time::Instant::now();
        let reports = evaluate(&items, &context);
        eprintln!(
            "{version}: {} reports in {:?}",
            reports.len(),
            start.elapsed()
        );
        assert_eq!(reports.len(), items.len());
        assert!(
            reports
                .iter()
                .any(|r| r.filter_match == Some(version == "1.20.1"))
        );
    }
}
