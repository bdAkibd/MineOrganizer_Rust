use tauri_app_lib::{
    core::{
        network::publications::Publication,
        versions::compatibility::{Candidate, Context, Report, Source, Status, evaluate},
    },
    models::mod_file::{DependencyTarget, ModDependency, ModMetadata, VersionRule},
};

fn candidate(id: &str) -> Candidate {
    Candidate {
        hash: id.into(),
        sha1: format!("sha1-{id}"),
        metadata: ModMetadata {
            kind: "Mod".into(),
            id: id.into(),
            version: "2.0".into(),
            loaders: vec!["Fabric".into()],
            mc_versions: vec![">=1.20".into()],
            mc_rule: Some(VersionRule::Fabric(">=1.20".into())),
            ..Default::default()
        },
        ..Default::default()
    }
}
fn publication() -> Publication {
    serde_json::from_value(serde_json::json!({
        "version_id":"v","project_id":"p","version_number":"2.0","version_type":"release",
        "date_published":"2026-01-01T00:00:00Z","checked_at":"2026-02-01T00:00:00Z",
        "game_versions":["1.20.1"],"loaders":["fabric"],"dependencies":[],"source":"Modrinth"
    }))
    .unwrap()
}
fn context() -> Context {
    Context {
        version: Some("1.20.1".into()),
        loader: Some("Fabric".into()),
        filter_version: Some("1.20.1".into()),
        ..Default::default()
    }
}
fn inspect(c: &Candidate) -> Report {
    evaluate(std::slice::from_ref(c), &context()).pop().unwrap()
}

#[test]
fn explicit_loader_and_manual_version_have_separate_priorities() {
    let mut c = candidate("example");
    assert_eq!(inspect(&c).status, Status::Likely);
    c.publication = Some(publication());
    assert_eq!(inspect(&c).status, Status::Supported);
    c.metadata.mc_rule = Some(VersionRule::Fabric("1.21".into()));
    let r = inspect(&c);
    assert_eq!(r.status, Status::Incompatible);
    assert_eq!(r.filter_match, Some(false));
    assert!(r.warnings.contains(&"sources_disagree"));
    c.overrides = vec!["1.20.1".into()];
    assert_eq!(inspect(&c).source, Source::Manual);
    assert_eq!(inspect(&c).filter_match, Some(true));
    c.metadata.loaders = vec!["Forge".into()];
    let r = inspect(&c);
    assert_eq!(r.status, Status::WrongLoader);
    assert!(!r.warnings.is_empty());
    c.overrides.clear();
    c.metadata.loaders = vec!["Fabric".into()];
    c.metadata.inferred_mc = true;
    assert_eq!(inspect(&c).status, Status::Supported);
}

#[test]
fn absent_support_is_unknown_and_filter_is_independent() {
    let mut c = candidate("example");
    c.publication = Some(publication());
    let ctx = Context {
        filter_version: Some("26.4".into()),
        ..context()
    };
    let r = evaluate(&[c.clone()], &ctx).pop().unwrap();
    assert_eq!(r.status, Status::Supported);
    assert_eq!(r.filter_match, None);
    c.publication.as_mut().unwrap().game_versions = vec!["26.4".into()];
    assert_eq!(inspect(&c).status, Status::Unknown);
    c.publication = None;
    c.metadata.mc_rule = None;
    c.metadata.mc_versions.clear();
    assert_eq!(inspect(&c).status, Status::Unknown);
    c.metadata.kind = "Plugin".into();
    assert_eq!(inspect(&c).status, Status::Plugin);
    c.metadata.issues = vec!["corrupt_archive".into()];
    assert_eq!(inspect(&c).status, Status::Damaged);
}

#[test]
fn profile_checks_versions_aliases_duplicates_and_reverse_conflicts() {
    let mut c = candidate("addon");
    let mut dep = ModDependency {
        id: "core".into(),
        required: true,
        version_requirement: Some(">=2.1".into()),
        rule: Some(VersionRule::Fabric(">=2.1".into())),
        ..Default::default()
    };
    c.metadata.dependencies.push(dep.clone());
    let mut core = candidate("core");
    let mut ctx = Context {
        selected: Some(Default::default()),
        ..context()
    };
    let r = evaluate(&[c.clone(), core.clone()], &ctx);
    assert_eq!(r[0].status, Status::Missing);
    assert_eq!(r[0].filter_match, Some(true));
    ctx.selected.as_mut().unwrap().insert(core.sha1.clone());
    assert_eq!(
        evaluate(&[c.clone(), core.clone()], &ctx)[0].status,
        Status::DependencyVersion
    );
    core.metadata.id = "other".into();
    core.metadata.provides.insert("core".into(), "2.2".into());
    assert_eq!(
        evaluate(&[c.clone(), core.clone()], &ctx)[0].status,
        Status::Likely
    );
    core.metadata.id = "addon".into();
    assert_eq!(
        evaluate(&[c.clone(), core.clone()], &ctx)[0].status,
        Status::Conflict
    );
    core.metadata.id = "core".into();
    core.metadata.version = "3.0".into();
    dep.incompatible = true;
    dep.required = false;
    c.metadata.dependencies = vec![dep];
    ctx.selected.as_mut().unwrap().insert(c.hash.clone());
    for r in evaluate(&[c, core], &ctx) {
        assert_eq!(r.status, Status::Conflict);
    }
}

#[test]
fn runtime_requirements_are_not_mod_ids() {
    let mut c = candidate("addon");
    for (id, target) in [
        ("java", DependencyTarget::Java),
        ("fabricloader", DependencyTarget::Loader),
    ] {
        c.metadata.dependencies.push(ModDependency {
            id: id.into(),
            target,
            required: true,
            version_requirement: Some(">=0.15".into()),
            ..Default::default()
        });
    }
    let mut ctx = Context {
        selected: Some(Default::default()),
        loader_version: Some("0.14.2".into()),
        ..context()
    };
    assert_eq!(
        evaluate(&[c.clone()], &ctx)[0].status,
        Status::DependencyVersion
    );
    ctx.loader_version = Some("0.17.1".into());
    assert_eq!(evaluate(&[c], &ctx)[0].status, Status::Likely);
}

#[test]
fn modrinth_dependencies_use_project_and_exact_version_ids() {
    let mut c = candidate("addon");
    let mut p = publication();
    p.dependencies.push(serde_json::from_value(serde_json::json!({"project_id":"lib","version_id":"lib1","dependency_type":"required"})).unwrap());
    c.publication = Some(p);
    let mut library = candidate("library");
    let mut lib = publication();
    lib.project_id = "lib".into();
    lib.version_id = "lib2".into();
    library.publication = Some(lib);
    let mut ctx = Context {
        selected: Some(Default::default()),
        ..context()
    };
    assert_eq!(
        evaluate(&[c.clone(), library.clone()], &ctx)[0].status,
        Status::Missing
    );
    ctx.selected.as_mut().unwrap().insert(library.hash.clone());
    assert_eq!(
        evaluate(&[c.clone(), library.clone()], &ctx)[0].status,
        Status::DependencyVersion
    );
    library.publication.as_mut().unwrap().version_id = "lib1".into();
    assert_eq!(
        evaluate(&[c.clone(), library.clone()], &ctx)[0].status,
        Status::Supported
    );
    c.publication.as_mut().unwrap().dependencies[0].dependency_type = "incompatible".into();
    assert_eq!(evaluate(&[c, library], &ctx)[0].status, Status::Conflict);
}

#[test]
fn universal_archive_uses_the_selected_loader_for_ranges_and_dependencies() {
    let mut c = candidate("universal");
    c.metadata.loaders.push("Forge".into());
    c.metadata.additional_mods.push(ModMetadata {
        id: c.metadata.id.clone(),
        loaders: vec!["Forge".into()],
        mc_rule: Some(VersionRule::Maven("[1.19,1.20)".into())),
        dependencies: vec![ModDependency {
            id: "forge_only_lib".into(),
            required: true,
            ..Default::default()
        }],
        ..Default::default()
    });
    let items = [c];
    let mut ctx = Context {
        selected: Some(Default::default()),
        filter_loader: Some("Forge".into()),
        ..context()
    };
    let report = &evaluate(&items, &ctx)[0];
    assert_eq!(report.status, Status::Likely);
    assert_eq!(report.filter_match, Some(false));
    ctx.loader = Some("Forge".into());
    assert_eq!(evaluate(&items, &ctx)[0].status, Status::Incompatible);
    ctx.version = Some("1.19.4".into());
    assert_eq!(evaluate(&items, &ctx)[0].status, Status::Missing);
}
