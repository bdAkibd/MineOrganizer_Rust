use super::modrinth::{ModrinthVersion, create_client, get_project_versions, parse_version};
use super::publications::{self, Publication};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Release,
    Beta,
    Alpha,
}
impl Channel {
    fn accepts(self, kind: &str) -> bool {
        match kind {
            "release" => true,
            "beta" => matches!(self, Self::Beta | Self::Alpha),
            "alpha" => matches!(self, Self::Alpha),
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStatus {
    Current,
    Available,
    NotFound,
    NoMatch,
    NetworkError,
    UnknownTarget,
}

#[derive(Debug, Serialize)]
pub struct ModUpdateInfo {
    pub file_hash: String,
    pub status: UpdateStatus,
    pub current_version: String,
    pub new_version_number: String,
    pub changelog: String,
}
impl ModUpdateInfo {
    fn new(hash: &str, status: UpdateStatus) -> Self {
        Self {
            file_hash: hash.into(),
            status,
            current_version: String::new(),
            new_version_number: String::new(),
            changelog: String::new(),
        }
    }
}

struct Target<'a> {
    loader: &'a str,
    game: &'a str,
    channel: Channel,
}
impl Target<'_> {
    fn valid(&self) -> bool {
        matches!(
            self.loader,
            "fabric" | "forge" | "neoforge" | "quilt" | "liteloader"
        ) && crate::models::profile::is_version(self.game)
    }
    fn payload(&self, hashes: &[String]) -> serde_json::Value {
        serde_json::json!({"algorithm":"sha1","hashes":hashes,"loaders":[self.loader],"game_versions":[self.game]})
    }
    fn eligible(&self, installed: &Publication, v: &ModrinthVersion) -> bool {
        v.project_id == installed.project_id
            && !v.version_id.is_empty()
            && !v.version_number.is_empty()
            && self.channel.accepts(&v.version_type)
            && v.game_versions.iter().any(|g| g == self.game)
            && v.loaders
                .iter()
                .any(|l| l.eq_ignore_ascii_case(self.loader))
            && v.files.iter().any(|f| {
                f.filename.to_ascii_lowercase().ends_with(".jar")
                    && !f.url.is_empty()
                    && (!f.sha1.is_empty() || !f.sha512.is_empty())
            })
    }
    fn compare(
        &self,
        hash: &str,
        installed: &Publication,
        versions: &[ModrinthVersion],
    ) -> ModUpdateInfo {
        let mut result = ModUpdateInfo::new(hash, UpdateStatus::NoMatch);
        result.current_version = installed.version_number.clone();
        let latest = versions
            .iter()
            .filter(|v| self.eligible(installed, v))
            .filter_map(|v| Some((v.date_published.parse::<DateTime<Utc>>().ok()?, v)))
            .max_by_key(|(date, _)| *date);
        let Some((published, v)) = latest else {
            return result;
        };
        if v.version_id == installed.version_id
            || v.files.iter().any(|f| f.sha1.eq_ignore_ascii_case(hash))
        {
            result.status = UpdateStatus::Current;
        } else if published > installed.date_published {
            result.status = UpdateStatus::Available;
            result.new_version_number = v.version_number.clone();
            result.changelog = v.changelog.clone();
        } else if installed.game_versions.iter().any(|g| g == self.game)
            && self.channel.accepts(&installed.version_type)
        {
            result.status = UpdateStatus::Current;
        }
        result
    }
}

async fn latest(
    endpoint: &str,
    target: &Target<'_>,
    hashes: &[String],
) -> Result<HashMap<String, serde_json::Value>, String> {
    let response = create_client()?
        .post(endpoint)
        .json(&target.payload(hashes))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    response
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())
}

/// A manual update check resolves the installed release first. A missing hash in
/// the update endpoint alone cannot distinguish an unknown file from no match.
pub async fn check_mod_updates(
    file_hashes: &[String],
    loader: &str,
    minecraft_version: &str,
    channel: Channel,
) -> Result<Vec<ModUpdateInfo>, String> {
    use UpdateStatus::*;
    let loader = loader.trim().to_ascii_lowercase();
    let target = Target {
        loader: &loader,
        game: minecraft_version.trim(),
        channel,
    };
    if !target.valid() || file_hashes.is_empty() {
        return Ok(file_hashes
            .iter()
            .map(|h| ModUpdateInfo::new(h, UnknownTarget))
            .collect());
    }
    let hashes: Vec<_> = file_hashes.iter().map(|h| h.to_ascii_lowercase()).collect();
    let lookup = publications::lookup(hashes.clone(), true, false).await?;
    Ok(resolve(
        &hashes,
        &target,
        &lookup,
        "https://api.modrinth.com/v2/version_files/update",
    )
    .await)
}

async fn resolve(
    hashes: &[String],
    target: &Target<'_>,
    lookup: &publications::Lookup,
    endpoint: &str,
) -> Vec<ModUpdateInfo> {
    use UpdateStatus::*;
    let mut pending = Vec::new();
    let mut results: Vec<_> = hashes
        .iter()
        .enumerate()
        .map(|(i, hash)| {
            let status = match lookup.publications.get(hash) {
                _ if matches!(lookup.error, Some("lookup_failed" | "rate_limited")) => NetworkError,
                None => NotFound,
                Some(p)
                    if !p
                        .loaders
                        .iter()
                        .any(|l| l.eq_ignore_ascii_case(target.loader)) =>
                {
                    NoMatch
                }
                Some(_) => {
                    pending.push(i);
                    NetworkError
                }
            };
            ModUpdateInfo::new(hash, status)
        })
        .collect();
    for batch in pending.chunks(100) {
        let keys: Vec<_> = batch.iter().map(|&i| hashes[i].clone()).collect();
        let Ok(data) = latest(endpoint, target, &keys).await else {
            break;
        };
        for &i in batch {
            let hash = &hashes[i];
            let installed = &lookup.publications[hash];
            let Some(raw) = data.get(hash) else {
                results[i].status = NoMatch;
                continue;
            };
            let candidate = parse_version(raw);
            if candidate.version_id.is_empty() || candidate.project_id != installed.project_id {
                continue;
            }
            // API v2 filters by game and loader only. If the newest release is
            // outside the selected channel, look for the newest eligible one.
            results[i] = if !target.channel.accepts(&candidate.version_type) {
                let Ok(versions) =
                    get_project_versions(&installed.project_id, target.loader, target.game).await
                else {
                    continue;
                };
                target.compare(hash, installed, &versions)
            } else {
                target.compare(hash, installed, &[candidate])
            };
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use UpdateStatus::*;

    fn installed_files() -> std::collections::BTreeMap<String, serde_json::Value> {
        serde_json::from_str(include_str!(
            "../../../tests/fixtures/modrinth_version_files.json"
        ))
        .unwrap()
    }

    fn fixture() -> (String, Publication, ModrinthVersion) {
        let (hash, json) = installed_files().into_iter().next().unwrap();
        let mut v = parse_version(&json);
        v.files[0].url = "https://example.org/mod.jar".into();
        v.files[0].filename = "mod.jar".into();
        v.version_type = "release".into();
        let installed = Publication::from_version(&v, &hash).unwrap();
        (hash, installed, v)
    }
    fn target() -> Target<'static> {
        Target {
            game: "1.20.1",
            loader: "fabric",
            channel: Channel::Release,
        }
    }

    #[tokio::test]
    async fn only_jei_has_a_newer_release_in_the_recorded_fabric_response() {
        let installed = installed_files();
        let hashes: Vec<_> = installed.keys().cloned().collect();
        let lookup = publications::Lookup {
            publications: installed
                .into_iter()
                .map(|(h, v)| {
                    let p = Publication::from_version(&parse_version(&v), &h).unwrap();
                    (h, p)
                })
                .collect(),
            error: None,
        };
        let (url, _) = super::super::publications::tests::serve(
            200,
            include_str!("../../../tests/fixtures/modrinth_updates.json"),
        )
        .await;
        let results = resolve(&hashes, &target(), &lookup, &url).await;
        assert_eq!(results.iter().filter(|r| r.status == Current).count(), 3);
        let jei = results.iter().find(|r| r.status == Available).unwrap();
        assert_eq!(jei.current_version, "15.74.0.234");
        assert_eq!(jei.new_version_number, "15.75.0.244");
    }

    #[test]
    fn updates_require_newer_publication_and_different_hash() {
        let (hash, p, mut v) = fixture();
        let check =
            |v: &ModrinthVersion| target().compare(&hash, &p, std::slice::from_ref(v)).status;
        assert_eq!(check(&v), Current);
        v.date_published = "2035-01-02T00:00:00Z".into();
        v.version_id = "other".into();
        assert_eq!(check(&v), Current);
        v.files[0].sha1 = "f".repeat(40);
        v.version_number = "0.0.1-alpha".into();
        assert_eq!(check(&v), Available);
        v.version_id = p.version_id.clone();
        assert_eq!(check(&v), Current);
        v.version_id = "older".into();
        v.date_published = "2010-01-01T00:00:00Z".into();
        assert_eq!(check(&v), Current);
    }

    #[test]
    fn refuses_wrong_game_loader_channel_and_project() {
        let (hash, p, v) = fixture();
        let check =
            |v: &ModrinthVersion| target().compare(&hash, &p, std::slice::from_ref(v)).status;
        for loader in ["forge", "neoforge"] {
            let mut other = v.clone();
            other.loaders = vec![loader.into()];
            assert_eq!(check(&other), NoMatch);
        }
        let mut other = v.clone();
        other.game_versions = vec!["26.4".into(), "1.21.1".into()];
        assert_eq!(check(&other), NoMatch);
        other = v.clone();
        other.project_id = "unrelated".into();
        assert_eq!(check(&other), NoMatch);
        other = v.clone();
        other.version_type = "beta".into();
        assert_eq!(check(&other), NoMatch);
        let beta = Target {
            channel: Channel::Beta,
            ..target()
        };
        assert_eq!(beta.compare(&hash, &p, &[other.clone()]).status, Current);
        assert_eq!(target().compare(&hash, &p, &[other, v]).status, Current);
        assert_eq!(target().compare(&hash, &p, &[]).status, NoMatch);
    }
    #[tokio::test]
    async fn distinguishes_unindexed_files_no_match_and_unavailable_service() {
        use super::super::publications::tests::serve;
        let (hash, installed, _) = fixture();
        let hashes = [hash.clone(), "0".repeat(40)];
        let mut lookup = publications::Lookup {
            publications: HashMap::from([(hash.clone(), installed)]),
            error: None,
        };
        let (url, body) = serve(200, "{}").await;
        let results = resolve(&hashes, &target(), &lookup, &url).await;
        let request: serde_json::Value = serde_json::from_str(&body.await.unwrap()).unwrap();
        assert_eq!(request, target().payload(&hashes[..1]));
        assert_eq!(results[0].status, NoMatch);
        assert_eq!(results[1].status, NotFound);
        let (url, _) = serve(503, "{}").await;
        assert_eq!(
            resolve(&hashes, &target(), &lookup, &url).await[0].status,
            NetworkError
        );
        lookup.publications.get_mut(&hash).unwrap().loaders = vec!["forge".into()];
        assert_eq!(
            resolve(&hashes, &target(), &lookup, "").await[0].status,
            NoMatch
        );
        lookup.error = Some("rate_limited");
        assert_eq!(
            resolve(&hashes, &target(), &lookup, "").await[1].status,
            NetworkError
        );
    }

    #[tokio::test]
    async fn missing_target_stops_before_network() {
        let hashes = ["a".repeat(40)];
        for (loader, game) in [
            ("all", "26.4"),
            ("Mixed", "1.20.1"),
            ("fabric", "Not detected"),
            ("forge", "Multiple versions (2)"),
            ("fabric", ""),
        ] {
            assert_eq!(
                check_mod_updates(&hashes, loader, game, Channel::Release)
                    .await
                    .unwrap()[0]
                    .status,
                UnknownTarget
            );
        }
        assert_eq!(
            target().payload(&hashes),
            serde_json::json!({"algorithm":"sha1","hashes":hashes,"loaders":["fabric"],"game_versions":["1.20.1"]})
        );
    }
}
