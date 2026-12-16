use super::modrinth::create_client;
use crate::core::storage::user_data_service::default_user_data_path;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, RwLock};
use tokio::{fs, sync::Mutex};

const FORMAT: u32 = 1;
const URLS: [&str; 2] = [
    "https://api.modrinth.com/v2/tag/game_version",
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
];

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Release,
    Snapshot,
    #[serde(alias = "old_alpha")]
    Alpha,
    #[serde(alias = "old_beta")]
    Beta,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct Item {
    #[serde(alias = "id")]
    version: String,
    #[serde(rename = "type", alias = "version_type")]
    kind: Kind,
    #[serde(alias = "releaseTime")]
    date: DateTime<Utc>,
}

#[derive(Deserialize)]
struct Manifest {
    versions: Vec<Item>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Catalog {
    format: u32,
    pub source: String,
    updated_at: Option<DateTime<Utc>>,
    versions: Vec<Item>,
}

static BUNDLED: LazyLock<Catalog> = LazyLock::new(|| Catalog {
    format: FORMAT,
    source: "bundled".into(),
    updated_at: None,
    versions: serde_json::from_str(include_str!("../../../../src/lib/minecraftVersions.json"))
        .expect("invalid bundled Minecraft catalog"),
});

// Filename guesses can also use versions published after this binary was built.
static KNOWN: LazyLock<RwLock<HashSet<String>>> = LazyLock::new(|| RwLock::new(BUNDLED.ids()));

pub fn known_id(id: &str) -> bool {
    KNOWN.read().is_ok_and(|set| set.contains(id))
}

impl Catalog {
    fn ids(&self) -> HashSet<String> {
        self.versions.iter().map(|v| v.version.clone()).collect()
    }

    fn register(&self) {
        if let Ok(mut ids) = KNOWN.write() {
            ids.extend(self.ids());
        }
    }

    fn valid(&self, previous: &Self) -> bool {
        let ids = self.ids();
        self.format == FORMAT
            && matches!(self.source.as_str(), "Modrinth" | "Mojang")
            && self.updated_at.is_some()
            && self.versions.len() == ids.len()
            && self.versions.iter().any(|v| v.kind == Kind::Release)
            && ids
                .iter()
                .all(|s| !s.trim().is_empty() && s.trim() == s && !s.chars().any(char::is_control))
            && previous.versions.iter().all(|v| {
                ids.contains(&v.version)
                    && (v.kind != Kind::Release
                        || self
                            .versions
                            .iter()
                            .any(|n| n.version == v.version && n.kind == Kind::Release))
            })
    }

    fn fresh(&self) -> bool {
        self.updated_at
            .is_some_and(|date| (0..43200).contains(&(Utc::now() - date).num_seconds()))
    }
}

pub fn path() -> PathBuf {
    default_user_data_path().with_file_name("minecraft_versions.json")
}

pub async fn load(path: &Path) -> Catalog {
    let catalog = fs::read(path)
        .await
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Catalog>(&bytes).ok())
        .filter(|c| c.valid(&BUNDLED))
        .unwrap_or_else(|| BUNDLED.clone());
    catalog.register();
    catalog
}

async fn save(path: &Path, catalog: &Catalog) -> Result<(), String> {
    let bytes = serde_json::to_vec(catalog).map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).await.map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = async {
        fs::write(&tmp, bytes).await?;
        fs::rename(&tmp, path).await
    }
    .await;
    if result.is_err() {
        let _ = fs::remove_file(tmp).await;
    }
    result.map_err(|e| e.to_string())
}

static REFRESH: Mutex<()> = Mutex::const_new(());

pub async fn refresh(force: bool) -> Result<Option<Catalog>, String> {
    let Ok(_lock) = REFRESH.try_lock() else {
        return Ok(None);
    };
    refresh_from(&path(), force, URLS).await
}

async fn refresh_from(
    path: &Path,
    force: bool,
    urls: [&str; 2],
) -> Result<Option<Catalog>, String> {
    let current = load(path).await;
    if !force && current.fresh() {
        return Ok(None);
    }
    fetch_catalog(path, &current, urls, create_client()?).await
}

async fn fetch_catalog(
    path: &Path,
    current: &Catalog,
    urls: [&str; 2],
    client: reqwest::Client,
) -> Result<Option<Catalog>, String> {
    let mut failures = Vec::new();
    for (url, source) in urls.into_iter().zip(["Modrinth", "Mojang"]) {
        let result = async {
            let response = client.get(url).send().await?.error_for_status()?;
            if source == "Modrinth" {
                response.json::<Vec<Item>>().await
            } else {
                let mut items = response.json::<Manifest>().await?.versions;
                // Mojang uses spaces in some historic snapshot IDs. Keep the IDs that
                // Modrinth accepts when the bundled publication time also matches.
                for item in &mut items {
                    if item.version.contains(' ') {
                        let alias = item
                            .version
                            .replace(" Pre-Release ", "-pre")
                            .replace(' ', "-");
                        if BUNDLED
                            .versions
                            .iter()
                            .any(|v| v.version == alias && v.date == item.date)
                        {
                            item.version = alias;
                        }
                    }
                }
                Ok(items)
            }
        }
        .await;
        let versions = match result {
            Ok(items) => items,
            Err(error) => {
                failures.push(format!("{source}: {error}"));
                continue;
            }
        };
        let next = Catalog {
            format: FORMAT,
            versions,
            updated_at: Some(Utc::now()),
            source: source.into(),
        };
        if !next.valid(current) {
            failures.push(format!("{source}: incomplete Minecraft catalog"));
            continue;
        }
        save(path, &next).await?;
        next.register();
        return Ok(Some(next));
    }
    Err(failures.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    #[tokio::test]
    #[ignore = "optional live check of both public catalog formats"]
    async fn live_catalog_sources() {
        let dir = tempfile::tempdir().unwrap();
        for (urls, expected) in [(URLS, "Modrinth"), (["", URLS[1]], "Mojang")] {
            let path = dir.path().join(expected);
            let result = refresh_from(&path, true, urls).await.unwrap().unwrap();
            assert_eq!(result.source, expected);
            assert_eq!(load(&path).await.ids(), result.ids());
        }
    }

    async fn endpoint(status: u16, body: String) -> String {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut socket, _) = server.accept().await.unwrap();
            let _ = socket.read(&mut [0; 2048]).await.unwrap();
            let response = format!(
                "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        url
    }

    #[tokio::test]
    async fn offline_start_and_timeout_keep_the_last_valid_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.json");
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_millis(100))
            .build()
            .unwrap();
        // Keep a loopback listener bound without sending an HTTP response.
        let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", silent.local_addr().unwrap());
        assert!(
            fetch_catalog(&path, &BUNDLED, [&url, &url], client.clone())
                .await
                .is_err()
        );
        assert!(!path.exists());
        assert_eq!(load(&path).await.source, "bundled");

        let mut items = BUNDLED.versions.clone();
        for (version, kind) in [("99.7", Kind::Release), ("99.8-snapshot-1", Kind::Snapshot)] {
            items.push(Item {
                version: version.into(),
                kind,
                date: Utc::now(),
            });
        }
        let first = endpoint(200, serde_json::to_string(&items).unwrap()).await;
        let catalog = refresh_from(&path, true, [&first, ""])
            .await
            .unwrap()
            .unwrap();
        assert!(known_id("99.7"));
        let previous = fs::read(&path).await.unwrap();
        assert!(
            fetch_catalog(&path, &catalog, [&url, &url], client)
                .await
                .is_err()
        );
        let empty = endpoint(200, "[]".into()).await;
        let limited = endpoint(429, String::new()).await;
        assert!(refresh_from(&path, true, [&limited, &empty]).await.is_err());
        assert_eq!(fs::read(&path).await.unwrap(), previous);
        assert!(load(&path).await.ids().contains("99.7"));
    }

    #[tokio::test]
    async fn fallback_and_cache_survive_bad_responses() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.json");
        assert_eq!(load(&path).await.source, "bundled");
        fs::write(&path, "broken").await.unwrap();
        assert_eq!(load(&path).await.source, "bundled");
        let mut items = BUNDLED.versions.clone();
        items.push(
            serde_json::from_str(
                r#"{"id":"future-test","type":"old_beta","releaseTime":"2011-01-01T00:00:00Z"}"#,
            )
            .unwrap(),
        );
        assert_eq!(items.last().unwrap().kind, Kind::Beta);
        let first = endpoint(429, String::new()).await;
        let second = endpoint(200, serde_json::json!({"versions":items}).to_string()).await;
        let c = refresh_from(&path, false, [&first, &second])
            .await
            .unwrap()
            .unwrap();
        assert_eq!(c.source, "Mojang");
        assert!(c.fresh());
        assert!(
            refresh_from(&path, false, ["", ""])
                .await
                .unwrap()
                .is_none()
        );
        let first = endpoint(200, "[]".into()).await;
        let second = endpoint(
            200,
            serde_json::json!({"versions":BUNDLED.versions}).to_string(),
        )
        .await;
        assert!(refresh_from(&path, true, [&first, &second]).await.is_err());
        assert!(load(&path).await.ids().contains("future-test"));
        let first = endpoint(
            200,
            serde_json::to_string(&items)
                .unwrap()
                .replace("\"type\":", "\"version_type\":"),
        )
        .await;
        assert_eq!(
            refresh_from(&path, true, [&first, ""])
                .await
                .unwrap()
                .unwrap()
                .source,
            "Modrinth"
        );
    }
}
