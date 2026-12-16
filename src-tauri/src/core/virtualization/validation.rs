use super::destinations::{Destination, usable};
use super::engine::{DeployOptions, VirtualizationPlan};
use crate::core::{
    network::{modrinth::valid_jar, publications::cached_publications},
    scanners::mod_parser::parse_mod_jar,
    storage::user_data_service::load_user_data,
    versions::compatibility::{Candidate, Context, Status, evaluate},
};
use crate::models::mod_file::{DependencyTarget, ModFile};
use rayon::prelude::*;
use std::collections::HashMap;

pub(super) fn check(
    plan: &mut VirtualizationPlan,
    options: &DeployOptions,
    dest: &Destination,
    library: &HashMap<String, ModFile>,
) {
    let version = usable(options.game).or(usable(Some(&dest.game)));
    let loader = usable(options.loader).or(usable(Some(&dest.loader)));
    let build = usable(options.build).or(usable(Some(&dest.build)));
    if version.is_none() || loader.is_none() {
        plan.warnings.push("unknown_target".into());
    }

    // Re-read exactly the files which will be active, including external jars.
    // The scan cache alone cannot detect a same-size edit with a preserved timestamp.
    let files: Vec<_> = plan
        .actions
        .par_iter()
        .filter(|a| {
            matches!(
                a.action.as_str(),
                "Keep link" | "Keep external file" | "Create link"
            )
        })
        .map(|a| {
            let new = if a.action == "Create link" {
                library.get(&a.filename.to_lowercase())
            } else {
                None
            };
            let path = new.map(|m| m.path.as_path()).unwrap_or(&a.path);
            let mut file =
                parse_mod_jar(path).map_err(|_| format!("damaged_file|{}", a.filename))?;
            if !valid_jar(path) {
                return Err(format!("damaged_file|{}", a.filename));
            }
            if (new.is_some() || a.details == "Already matches profile")
                && library
                    .get(&a.filename.to_lowercase())
                    .is_some_and(|m| m.sha256 != file.sha256)
            {
                return Err(format!("rollback_changed|{}", a.filename));
            }
            file.file_name = a.filename.clone();
            Ok(file)
        })
        .collect();
    let (publications, overrides) = if options.cache.is_some() {
        (
            cached_publications(),
            match load_user_data(None) {
                Ok(data) => data.minecraft_version_overrides,
                Err(error) => {
                    plan.errors.push(error);
                    return;
                }
            },
        )
    } else {
        Default::default()
    };
    let mut candidates = Vec::new();
    for file in files {
        let file = match file {
            Ok(m) => m,
            Err(e) => {
                plan.errors.push(e);
                continue;
            }
        };
        let sha = file.sha256.as_deref().unwrap_or(&file.sha1);
        plan.inventory
            .insert(file.file_name.clone(), sha.to_owned());
        if build.is_none()
            && file.metadata.dependencies.iter().any(|d| {
                d.target == DependencyTarget::Loader
                    && d.required
                    && d.version_requirement.as_deref().is_some_and(|v| v != "*")
            })
        {
            plan.warnings.push(format!(
                "insufficient_data|{} · {}",
                file.file_name,
                loader.unwrap_or("loader")
            ));
        }
        // Each physical slot has a distinct identity even if the same jar was renamed.
        candidates.push(Candidate {
            hash: file.file_name,
            publication: publications.get(&file.sha1).cloned(),
            overrides: overrides
                .get(sha)
                .or_else(|| overrides.get(&file.sha1))
                .cloned()
                .unwrap_or_default(),
            sha1: file.sha1,
            metadata: file.metadata,
        });
    }
    let ctx = Context {
        version: version.map(str::to_owned),
        loader: loader.map(str::to_owned),
        loader_version: build.map(str::to_owned),
        selected: Some(candidates.iter().map(|c| c.hash.clone()).collect()),
        ..Default::default()
    };
    for (item, r) in candidates.iter().zip(evaluate(&candidates, &ctx)) {
        let detail = format!("{}|{} {}", r.reason, item.hash, r.detail);
        match r.status {
            Status::Supported | Status::Likely => {}
            Status::Unknown | Status::Plugin => plan.warnings.push(detail),
            _ => plan.errors.push(detail),
        }
        for key in r.warnings {
            plan.warnings.push(format!("{key}|{}", item.hash));
        }
    }
}
