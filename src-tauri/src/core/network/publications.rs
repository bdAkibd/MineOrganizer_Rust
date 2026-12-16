//! SHA-1 publication index. Only the hash list and algorithm leave the machine.
use super::modrinth::{ModrinthDependency, ModrinthVersion, create_client, parse_version};
use crate::core::storage::user_data_service::default_user_data_path;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
};
use tokio::{fs, sync::Mutex};

const ENDPOINT: &str = "https://api.modrinth.com/v2/version_files";
const BATCH: usize = 100;
const HIT_TTL: i64 = 7 * 86400;
const MISS_TTL: i64 = 12 * 3600;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Publication {
    pub project_id: String,
    pub version_id: String,
    pub version_number: String,
    pub version_type: String,
    pub date_published: DateTime<Utc>,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub dependencies: Vec<ModrinthDependency>,
    pub source: String,
    pub checked_at: DateTime<Utc>,
}

impl Publication {
    pub fn from_version(v: &ModrinthVersion, sha1: &str) -> Result<Self, String> {
        if v.project_id.is_empty()
            || v.version_id.is_empty()
            || v.version_number.is_empty()
            || v.version_type.is_empty()
            || v.game_versions.is_empty()
            || v.loaders.is_empty()
            || !v.files.iter().any(|f| f.sha1.eq_ignore_ascii_case(sha1))
        {
            return Err("invalid_publication".into());
        }
        Ok(Self {
            project_id: v.project_id.clone(),
            version_id: v.version_id.clone(),
            version_number: v.version_number.clone(),
            version_type: v.version_type.clone(),
            date_published: v
                .date_published
                .parse()
                .map_err(|_| "invalid_publication")?,
            game_versions: v.game_versions.clone(),
            loaders: v.loaders.clone(),
            dependencies: v.dependencies.clone(),
            source: "Modrinth".into(),
            checked_at: Utc::now(),
        })
    }
}

#[derive(Serialize, Deserialize, Clone)]
enum Entry {
    Found(Box<Publication>),
    Missing(DateTime<Utc>),
}
impl Entry {
    fn fresh(&self) -> bool {
        let (stamp, ttl) = match self {
            Self::Found(v) => (v.checked_at, HIT_TTL),
            Self::Missing(at) => (*at, MISS_TTL),
        };
        (0..ttl).contains(&(Utc::now() - stamp).num_seconds())
    }
}
type Index = HashMap<String, Entry>;

#[derive(Serialize)]
pub struct Lookup {
    pub publications: HashMap<String, Publication>,
    pub error: Option<&'static str>,
}

fn path() -> PathBuf {
    default_user_data_path().with_file_name("modrinth_publications_v1.json")
}
/// Offline metadata for blocking deployment checks. No network or cache updates.
pub(crate) fn cached_publications() -> HashMap<String, Publication> {
    std::fs::read(path())
        .ok()
        .and_then(|b| serde_json::from_slice::<Index>(&b).ok())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(h, e)| match e {
            Entry::Found(p) => Some((h, *p)),
            Entry::Missing(_) => None,
        })
        .collect()
}

async fn read(file: &Path) -> Index {
    fs::read(file)
        .await
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

async fn save(file: &Path, entries: &Index) -> Result<(), String> {
    let bytes = serde_json::to_vec(entries).map_err(|e| e.to_string())?;
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)
            .await
            .map_err(|e| e.to_string())?;
    }
    let temp = file.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let write = async {
        fs::write(&temp, bytes).await?;
        fs::rename(&temp, file).await
    }
    .await;
    if write.is_err() {
        let _ = fs::remove_file(temp).await;
    }
    write.map_err(|e| e.to_string())
}

// One batch at a time across scan requests. Cache reads never wait for the network.
static REQUESTS: Mutex<Option<Instant>> = Mutex::const_new(None);
static WRITE: Mutex<()> = Mutex::const_new(());

async fn persist(file: &Path, changes: Index) -> Result<(), String> {
    let _guard = WRITE.lock().await;
    let mut index = read(file).await;
    index.extend(changes);
    index.retain(|_, entry| matches!(entry, Entry::Found(_)) || entry.fresh());
    save(file, &index).await
}

pub async fn remember(sha1: String, publication: Publication) -> Result<(), String> {
    persist(
        &path(),
        HashMap::from([(sha1, Entry::Found(Box::new(publication)))]),
    )
    .await
}

pub async fn lookup(hashes: Vec<String>, online: bool, force: bool) -> Result<Lookup, String> {
    lookup_at(&path(), ENDPOINT, hashes, online, force, &REQUESTS).await
}

async fn lookup_at(
    file: &Path,
    url: &str,
    hashes: Vec<String>,
    online: bool,
    force: bool,
    requests: &Mutex<Option<Instant>>,
) -> Result<Lookup, String> {
    if hashes
        .iter()
        .any(|s| s.len() != 40 || !s.bytes().all(|c| c.is_ascii_hexdigit()))
    {
        return Err("invalid_hash".into());
    }
    let hashes: BTreeSet<_> = hashes.into_iter().map(|s| s.to_ascii_lowercase()).collect();
    let mut guard = if online {
        Some(requests.lock().await)
    } else {
        None
    };
    let mut index = read(file).await;
    let mut error = None;
    if let Some(ref mut locked) = guard {
        let pending: Vec<_> = hashes
            .iter()
            .filter(|h| force || !index.get(*h).is_some_and(Entry::fresh))
            .collect();
        let mut changes = Index::new();
        let client = create_client()?;
        for chunk in pending.chunks(BATCH) {
            if locked.is_some_and(|until| until > Instant::now()) {
                error = Some("rate_limited");
                break;
            }
            let response = client
                .post(url)
                .json(&serde_json::json!({"algorithm":"sha1","hashes":chunk}))
                .send()
                .await;
            let Ok(response) = response else {
                error = Some("lookup_failed");
                **locked = Some(Instant::now() + Duration::from_secs(30));
                break;
            };
            let limited = response.status() == 429;
            if limited
                || response
                    .headers()
                    .get("x-ratelimit-remaining")
                    .is_some_and(|v| v == "0")
            {
                let wait = response
                    .headers()
                    .get("retry-after")
                    .or_else(|| response.headers().get("x-ratelimit-reset"))
                    .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
                    .unwrap_or(60);
                **locked = Some(Instant::now() + Duration::from_secs(wait.clamp(1, 86400)));
            }
            if !response.status().is_success() {
                error = Some(if limited {
                    "rate_limited"
                } else {
                    "lookup_failed"
                });
                break;
            }
            let Ok(data) = response.json::<HashMap<String, serde_json::Value>>().await else {
                error = Some("lookup_failed");
                break;
            };
            if data.keys().any(|key| !chunk.contains(&key)) {
                error = Some("lookup_failed");
                break;
            }
            for &hash in chunk {
                let entry = match data.get(hash) {
                    Some(raw) => match Publication::from_version(&parse_version(raw), hash) {
                        Ok(p) => Entry::Found(Box::new(p)),
                        Err(_) => {
                            error = Some("lookup_failed");
                            continue;
                        }
                    },
                    None => Entry::Missing(Utc::now()),
                };
                changes.insert(hash.clone(), entry.clone());
                index.insert(hash.clone(), entry);
            }
        }
        if !changes.is_empty() && persist(file, changes).await.is_err() {
            error = Some("cache_failed");
        }
    }
    let publications = hashes
        .into_iter()
        .filter_map(|hash| match index.remove(&hash) {
            Some(Entry::Found(p)) => Some((hash, *p)),
            _ => None,
        })
        .collect();
    Ok(Lookup {
        publications,
        error,
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::core::network::modrinth::{ModrinthVersionFile, download_verified};
    use crate::core::scanners::mod_parser::scan_mods_dir_parallel;
    use crate::core::versions::compatibility::{Candidate, Context, Status, evaluate};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    const FIXTURE: &str = include_str!("../../../tests/fixtures/modrinth_version_files.json");

    pub(crate) async fn serve(
        status: u16,
        body: &'static str,
    ) -> (String, tokio::task::JoinHandle<String>) {
        serve_bytes(status, body.as_bytes().to_vec()).await
    }

    async fn serve_bytes(status: u16, body: Vec<u8>) -> (String, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let reply = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            let request = loop {
                let mut buf = [0; 8192];
                let n = socket.read(&mut buf).await.unwrap();
                assert!(n > 0);
                data.extend_from_slice(&buf[..n]);
                let raw = String::from_utf8_lossy(&data);
                if let Some((head, input)) = raw.split_once("\r\n\r\n") {
                    let len = head
                        .to_lowercase()
                        .lines()
                        .find_map(|s| s.strip_prefix("content-length: ")?.parse::<usize>().ok())
                        .unwrap_or_default();
                    if input.len() >= len {
                        break input.to_string();
                    }
                }
            };
            let response = format!(
                "HTTP/1.1 {status} Test\r\nRetry-After: 30\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.write_all(&body).await.unwrap();
            request
        });
        (endpoint, reply)
    }

    #[tokio::test]
    async fn repository_files_use_exact_publications_and_preserve_local_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("publications.json");
        let files =
            scan_mods_dir_parallel(&Path::new(env!("CARGO_MANIFEST_DIR")).join("mods_library"));
        let known: HashMap<String, serde_json::Value> = serde_json::from_str(FIXTURE).unwrap();
        let mut hashes: Vec<_> = known.keys().cloned().collect();
        let miss = "0".repeat(40);
        hashes.extend([miss.clone(), miss.clone()]);
        let requests = Mutex::new(None);
        let (url, reply) = serve(200, FIXTURE).await;
        let result = lookup_at(&path, &url, hashes.clone(), true, false, &requests)
            .await
            .unwrap();
        assert!(result.error.is_none());
        let body: serde_json::Value = serde_json::from_str(&reply.await.unwrap()).unwrap();
        assert_eq!(body.as_object().unwrap().len(), 2);
        assert_eq!(body["algorithm"], "sha1");
        assert_eq!(body["hashes"].as_array().unwrap().len(), 5);
        let candidates: Vec<_> = files
            .into_iter()
            .filter(|f| known.contains_key(&f.sha1))
            .map(|f| Candidate {
                publication: Some(result.publications[&f.sha1].clone()),
                hash: f.sha256.unwrap(),
                sha1: f.sha1,
                metadata: f.metadata,
                overrides: vec![],
            })
            .collect();
        assert_eq!(candidates.len(), 4);
        let jei = candidates.iter().find(|f| f.metadata.id == "jei").unwrap();
        assert_eq!(jei.metadata.provides["mezz_config"], "0.6.10");
        let emb = candidates
            .iter()
            .find(|f| f.metadata.id == "embeddium")
            .unwrap();
        let profile = Context {
            version: Some("1.20.1".into()),
            loader: Some("fabric".into()),
            selected: Some(Default::default()),
            ..Default::default()
        };
        assert_eq!(
            evaluate(std::slice::from_ref(emb), &profile)[0].status,
            Status::Supported
        );
        let ctx = Context {
            version: Some("1.20.1".into()),
            loader: Some("Fabric".into()),
            filter_version: Some("1.20.1".into()),
            ..Default::default()
        };
        for r in evaluate(&candidates, &ctx) {
            assert_eq!(r.status, Status::Supported);
            assert_eq!(r.filter_match, Some(true));
        }
        let cached = lookup_at(&path, "", hashes.clone(), true, false, &requests)
            .await
            .unwrap();
        assert!(cached.error.is_none());
        assert_eq!(cached.publications.len(), 4);
        assert!(matches!(read(&path).await[&miss], Entry::Missing(_)));
        assert!(!Entry::Missing(Utc::now() - chrono::Duration::hours(13)).fresh());
        let (url, _) = serve(429, "{}").await;
        let limited = lookup_at(&path, &url, hashes.clone(), true, true, &requests)
            .await
            .unwrap();
        assert_eq!(limited.error, Some("rate_limited"));
        assert_eq!(limited.publications.len(), 4);
        assert_eq!(
            lookup_at(&path, "", hashes.clone(), true, true, &requests)
                .await
                .unwrap()
                .error,
            Some("rate_limited")
        );
        assert_eq!(
            lookup_at(&path, "", hashes, false, true, &requests)
                .await
                .unwrap()
                .publications
                .len(),
            4
        );
    }

    #[tokio::test]
    async fn malformed_response_does_not_poison_cache() {
        let path = tempfile::tempdir().unwrap();
        let file = path.path().join("pub.json");
        let requests = Mutex::new(None);
        let hashes = vec!["a".repeat(40)];
        for body in [
            "<html>",
            r#"{"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa":{"id":"mismatch"}}"#,
        ] {
            let (url, _) = serve(200, body).await;
            let response = lookup_at(&file, &url, hashes.clone(), true, false, &requests)
                .await
                .unwrap();
            assert_eq!(response.error, Some("lookup_failed"));
            assert!(read(&file).await.is_empty());
        }
        assert!(
            lookup_at(
                &file,
                "",
                vec!["C:/mods/a.jar".into()],
                true,
                false,
                &requests
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn verify_before_replacing_file() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("mod.jar");
        fs::write(&dest, "installed").await.unwrap();
        let (url, _) = serve(200, "abc").await;
        let mut file = ModrinthVersionFile {
            url,
            filename: "mod.jar".into(),
            size: 3,
            primary: true,
            sha1: "0".repeat(40),
            sha512: String::new(),
        };
        assert!(download_verified(&file, &dest).await.is_err());
        assert_eq!(fs::read(&dest).await.unwrap(), b"installed");
        file.sha1 = "a9993e364706816aba3e25717850c26c9cd0d89d".into();
        file.url = serve(200, "abc").await.0;
        assert_eq!(
            download_verified(&file, &dest).await.unwrap_err(),
            "invalid_jar"
        );
        assert_eq!(fs::read(&dest).await.unwrap(), b"installed");
        use sha2::{Digest, Sha512};
        use std::io::{Cursor, Write};
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"{}").unwrap();
        let body = zip.finish().unwrap().into_inner();
        file.size = body.len() as u64;
        file.sha1.clear();
        file.sha512 = hex::encode(Sha512::digest(&body));
        file.url = serve_bytes(200, body.clone()).await.0;
        assert!(
            download_verified(&file, &dir.path().join("wrong.jar"))
                .await
                .is_err()
        );
        download_verified(&file, &dest).await.unwrap();
        assert_eq!(fs::read(&dest).await.unwrap(), body);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
