//! One evaluator for the profile badge and the independent library filters.
use super::{matches, version_matches};
use crate::core::network::publications::Publication;
use crate::models::mod_file::{DependencyTarget, ModMetadata, VersionRule};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Deserialize, Default, Clone)]
pub struct Candidate {
    pub hash: String,
    pub sha1: String,
    pub metadata: ModMetadata,
    pub publication: Option<Publication>,
    #[serde(default)]
    pub overrides: Vec<String>,
}

impl Candidate {
    // Universal archives can declare different dependencies for each loader.
    // Extra entries from a single Forge descriptor already share the root rules.
    fn metadata_for(&self, loader: Option<&str>) -> &ModMetadata {
        let root = &self.metadata;
        if let Some(loader) = loader
            && root.loaders.len() > 1
            && let Some(part) = root
                .additional_mods
                .iter()
                .find(|m| m.id == root.id && declared(&m.loaders, loader))
        {
            return part;
        }
        root
    }
}

#[derive(Default, Deserialize)]
pub struct Context {
    pub version: Option<String>,
    pub loader: Option<String>,
    pub loader_version: Option<String>,
    pub selected: Option<HashSet<String>>,
    pub filter_version: Option<String>,
    pub filter_loader: Option<String>,
}

#[derive(Serialize, PartialEq, Eq, Debug, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Supported,
    Likely,
    Incompatible,
    Unknown,
    Missing,
    DependencyVersion,
    WrongLoader,
    Conflict,
    Plugin,
    Damaged,
}
use Status::*;

#[derive(Serialize, PartialEq, Eq, Debug, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Manual,
    Modrinth,
    Jar,
    Filename,
    Profile,
    NoneKnown,
}
use Source::*;

#[derive(Debug, Serialize)]
pub struct Report {
    pub status: Status,
    pub reason: &'static str,
    pub source: Source,
    pub detail: String,
    pub warnings: Vec<&'static str>,
    pub filter_match: Option<bool>,
}
impl Report {
    fn new(
        status: Status,
        reason: &'static str,
        source: Source,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            status,
            reason,
            source,
            detail: detail.into(),
            warnings: Vec::new(),
            filter_match: None,
        }
    }
    fn warn(mut self, reason: &'static str) -> Self {
        if !self.warnings.contains(&reason) {
            self.warnings.push(reason);
        }
        self
    }
}

fn target(value: &Option<String>) -> Option<&str> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|v| !matches!(*v, "" | "Not detected" | "all" | "—") && !v.starts_with("Multiple "))
}

fn declared(values: &[String], value: &str) -> bool {
    values.iter().any(|v| v.eq_ignore_ascii_case(value))
}

fn loader_match(item: &Candidate, loader: &str) -> Option<bool> {
    let m = &item.metadata;
    if !m.filename_only && !m.loaders.is_empty() && !declared(&m.loaders, loader) {
        return Some(false);
    }
    if let Some(p) = &item.publication
        && !p.loaders.is_empty()
    {
        return declared(&p.loaders, loader).then_some(true);
    }
    (!m.loaders.is_empty()).then(|| declared(&m.loaders, loader))
}

fn game(item: &Candidate, m: &ModMetadata, version: &str) -> Report {
    let local = match &m.mc_rule {
        Some(rule) => matches(version, rule),
        None if !m.mc_versions.is_empty() => {
            Some(m.mc_versions.iter().any(|r| version_matches(version, r)))
        }
        _ => None,
    };
    let explicit = local.filter(|_| !m.inferred_mc && !m.filename_only);
    let published = item
        .publication
        .as_ref()
        .filter(|p| !p.game_versions.is_empty())
        .map(|p| p.game_versions.iter().any(|v| v == version));
    if !item.overrides.is_empty() {
        let yes = item.overrides.iter().any(|v| v == version);
        let mut r = Report::new(
            if yes { Likely } else { Incompatible },
            "manual_versions",
            Manual,
            item.overrides.join(", "),
        );
        if explicit.is_some_and(|x| x != yes) || published.is_some_and(|x| x != yes) {
            r = r.warn("sources_disagree");
        }
        return r;
    }
    if explicit == Some(false) {
        let r = Report::new(Incompatible, "jar_excludes", Jar, m.mc_versions.join(", "));
        return if published == Some(true) {
            r.warn("sources_disagree")
        } else {
            r
        };
    }
    if let Some(known) = published {
        return if known {
            Report::new(Supported, "author_support", Modrinth, version)
        } else {
            Report::new(Unknown, "not_listed", Modrinth, version)
        };
    }
    let source = if m.inferred_mc || m.filename_only {
        Filename
    } else {
        Jar
    };
    match local {
        Some(true) => Report::new(Likely, "range_matches", source, m.mc_versions.join(", ")),
        Some(false) => Report::new(Unknown, "filename_hint", Filename, m.mc_versions.join(", ")),
        None => Report::new(Unknown, "insufficient_data", NoneKnown, version),
    }
}

fn base(item: &Candidate, version: Option<&str>, loader: Option<&str>) -> Report {
    let m = &item.metadata;
    if m.issues
        .iter()
        .any(|s| matches!(s.as_str(), "corrupt_archive" | "read_error"))
    {
        return Report::new(Damaged, "damaged_file", Jar, "");
    }
    if m.kind == "Plugin" {
        return Report::new(Plugin, "server_only", Jar, "");
    }
    if let Some(l) = loader {
        match loader_match(item, l) {
            Some(false) if !m.filename_only => {
                let r = Report::new(WrongLoader, "requires_loader", Jar, m.loaders.join(", "));
                return if item
                    .publication
                    .as_ref()
                    .is_some_and(|p| declared(&p.loaders, l))
                {
                    r.warn("sources_disagree")
                } else {
                    r
                };
            }
            _ => {}
        }
    }
    let mut result = version
        .map(|v| game(item, item.metadata_for(loader), v))
        .unwrap_or_else(|| Report::new(Unknown, "no_target", NoneKnown, ""));
    if !matches!(result.status, Incompatible)
        && let Some(l) = loader
        && loader_match(item, l) != Some(true)
    {
        result = Report::new(
            Unknown,
            "loader_unconfirmed",
            if item.publication.is_some() {
                Modrinth
            } else {
                Jar
            },
            l,
        );
    }
    if m.issues.iter().any(|s| s == "conflicting_metadata") {
        result = result.warn("sources_disagree");
        if result.source == Jar && result.status == Likely {
            result.status = Unknown;
            result.reason = "insufficient_data";
        }
    }
    result
}

#[derive(Default)]
struct Providers {
    ids: HashMap<String, Vec<String>>,
    roots: HashMap<String, HashSet<String>>,
    projects: HashMap<String, HashSet<String>>,
    versions: HashSet<String>,
    reverse: HashMap<String, Vec<(String, Option<VersionRule>)>>,
    unknown_projects: bool,
}
impl Providers {
    fn add(&mut self, c: &Candidate, loader: Option<&str>) {
        let m = c.metadata_for(loader);
        if m.kind == "Plugin"
            || m.issues
                .iter()
                .any(|s| matches!(s.as_str(), "corrupt_archive" | "read_error"))
        {
            return;
        }
        for part in std::iter::once(m).chain(&m.additional_mods) {
            if !part.filename_only {
                self.roots
                    .entry(part.id.to_lowercase())
                    .or_default()
                    .insert(c.hash.clone());
                self.ids
                    .entry(part.id.to_lowercase())
                    .or_default()
                    .push(part.version.clone());
            }
            for (id, v) in &part.provides {
                self.ids
                    .entry(id.to_lowercase())
                    .or_default()
                    .push(v.clone());
            }
        }
        for d in &m.dependencies {
            if d.incompatible {
                self.reverse
                    .entry(d.id.to_lowercase())
                    .or_default()
                    .push((m.id.clone(), d.rule.clone()));
            }
        }
        if let Some(p) = &c.publication {
            self.projects
                .entry(p.project_id.clone())
                .or_default()
                .insert(p.version_id.clone());
            self.versions.insert(p.version_id.clone());
        } else {
            self.unknown_projects = true;
        }
    }

    fn problem(&self, item: &Candidate, ctx: &Context) -> Option<Report> {
        let m = item.metadata_for(target(&ctx.loader));
        for part in std::iter::once(m).chain(&m.additional_mods) {
            let id = part.id.to_lowercase();
            if !part.filename_only
                && self
                    .roots
                    .get(&id)
                    .is_some_and(|providers| providers.iter().any(|hash| hash != &item.hash))
            {
                return Some(Report::new(Conflict, "duplicate_id", Profile, &part.id));
            }
            if let Some(conflicts) = self.reverse.get(&id) {
                for (other, rule) in conflicts {
                    if rule
                        .as_ref()
                        .is_none_or(|r| matches(&part.version, r) == Some(true))
                    {
                        return Some(Report::new(Conflict, "conflicts_with", Jar, other));
                    }
                }
            }
        }
        let mut missing = Vec::new();
        let mut uncertain = None;
        for d in &m.dependencies {
            if !d.required && !d.incompatible {
                continue;
            }
            let id = d.id.to_lowercase();
            let wanted = d.version_requirement.as_deref().unwrap_or("*");
            let satisfies = |v: &str| {
                if wanted == "*" || wanted.is_empty() {
                    Some(true)
                } else if v.is_empty() {
                    None
                } else if let Some(rule) = &d.rule {
                    matches(v, rule)
                } else {
                    Some(version_matches(v, wanted))
                }
            };
            let actual: Vec<&str> = match d.target {
                DependencyTarget::Java => continue,
                DependencyTarget::Loader => {
                    let Some(v) = target(&ctx.loader_version) else {
                        continue;
                    };
                    vec![v]
                }
                DependencyTarget::Mod if id == "minecraft" => {
                    let Some(v) = target(&ctx.version) else {
                        continue;
                    };
                    vec![v]
                }
                DependencyTarget::Mod => {
                    let mut found: Vec<_> = self
                        .ids
                        .get(&id)
                        .into_iter()
                        .flatten()
                        .map(String::as_str)
                        .collect();
                    if let Some(v) = m.provides.get(&id) {
                        found.push(v);
                    }
                    for part in &m.additional_mods {
                        if part.id.eq_ignore_ascii_case(&id) {
                            found.push(&part.version);
                        }
                    }
                    found
                }
            };
            if actual.is_empty() {
                if d.required {
                    missing.push(d.id.clone());
                }
                continue;
            }
            let ok = actual.iter().any(|v| satisfies(v) == Some(true));
            if d.incompatible {
                if ok {
                    return Some(Report::new(Conflict, "conflicts_with", Jar, &d.id));
                }
            } else if !ok {
                if actual.iter().any(|v| satisfies(v).is_none()) {
                    uncertain = Some(Report::new(Unknown, "insufficient_data", Jar, &d.id));
                } else {
                    return Some(Report::new(
                        DependencyVersion,
                        "dependency_version",
                        Jar,
                        format!("{} {} ({})", d.id, wanted, actual.join(", ")),
                    ));
                }
            }
        }
        if let Some(p) = &item.publication {
            for dep in &p.dependencies {
                let Some(id) = dep.project_id.as_ref().or(dep.version_id.as_ref()) else {
                    continue;
                };
                let installed = dep.project_id.as_ref().and_then(|k| self.projects.get(k));
                let present = dep
                    .version_id
                    .as_ref()
                    .map_or(installed.is_some(), |v| self.versions.contains(v));
                if dep.dependency_type == "incompatible" && present {
                    return Some(Report::new(Conflict, "conflicts_with", Modrinth, id));
                }
                if dep.dependency_type == "required" && !present {
                    if installed.is_some() {
                        return Some(Report::new(
                            DependencyVersion,
                            "dependency_version",
                            Modrinth,
                            format!("{} {}", id, dep.version_id.as_deref().unwrap_or("")),
                        ));
                    }
                    if self.unknown_projects {
                        uncertain = Some(Report::new(Unknown, "insufficient_data", Modrinth, id));
                    } else if missing.is_empty() {
                        return Some(Report::new(Missing, "missing_mods", Modrinth, id));
                    }
                }
            }
        }
        if !missing.is_empty() {
            return Some(Report::new(
                Missing,
                "missing_mods",
                Jar,
                missing.join(", "),
            ));
        }
        uncertain
    }
}

pub fn evaluate(items: &[Candidate], ctx: &Context) -> Vec<Report> {
    let mut providers = Providers::default();
    if let Some(selected) = &ctx.selected {
        for c in items {
            if selected.contains(&c.hash) || selected.contains(&c.sha1) {
                providers.add(c, target(&ctx.loader));
            }
        }
    }
    let filter = target(&ctx.filter_version);
    let filter_loader = target(&ctx.filter_loader);
    items
        .iter()
        .map(|item| {
            let mut report = base(item, target(&ctx.version), target(&ctx.loader));
            if ctx.selected.is_some()
                && !matches!(report.status, Incompatible | WrongLoader | Damaged | Plugin)
                && let Some(mut problem) = providers.problem(item, ctx)
            {
                problem.warnings.extend(report.warnings);
                report = problem;
            }
            report.filter_match = match (filter, filter_loader) {
                (None, None) => Some(true),
                (None, Some(l)) => loader_match(item, l),
                _ => match base(item, filter, filter_loader).status {
                    Likely | Supported => Some(true),
                    Unknown => None,
                    _ => Some(false),
                },
            };
            report
        })
        .collect()
}

// Original Rust callers use an ID-only dependency inventory.
pub fn legacy(
    metadata: &ModMetadata,
    version: &str,
    loader: &str,
    available: Option<&HashSet<String>>,
) -> (String, String) {
    let item = Candidate {
        metadata: metadata.clone(),
        ..Default::default()
    };
    let mut report = base(&item, Some(version), Some(loader));
    if let Some(ids) = available
        && matches!(report.status, Likely | Supported)
    {
        let mut providers = Providers::default();
        for id in ids {
            providers.ids.insert(id.to_lowercase(), vec![String::new()]);
        }
        if let Some(problem) = providers.problem(
            &item,
            &Context {
                loader: Some(loader.into()),
                version: Some(version.into()),
                ..Default::default()
            },
        ) {
            report = problem;
        }
    }
    let label = match report.status {
        Likely | Supported => "Likely compatible",
        Plugin => "Server plugin",
        Unknown | Damaged => "Unknown",
        Missing => "Missing dependencies",
        _ => "Incompatible",
    };
    (label.into(), format!("{} {}", report.reason, report.detail))
}
