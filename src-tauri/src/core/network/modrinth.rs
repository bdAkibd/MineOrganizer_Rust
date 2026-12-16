pub use super::updates::{Channel, ModUpdateInfo, check_mod_updates};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha512};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

pub const APP_USER_AGENT: &str =
    "MineOrganizer/2.0.0 (https://github.com/bdAkibd/MineOrganizer_Rust)";
pub const API_CONNECT_TIMEOUT_SECS: u64 = 5;
pub const API_REQUEST_TIMEOUT_SECS: u64 = 15;
pub const CONNECTIVITY_TIMEOUT_SECS: u64 = 5;
pub const DOWNLOAD_CONNECT_TIMEOUT_SECS: u64 = 10;
pub const DOWNLOAD_TIMEOUT_SECS: u64 = 120;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModrinthConnectivityStatus {
    pub reachable: bool,
    pub offline: bool,
    pub error_kind: Option<String>, // "network" | "timeout" | "api" | "client"
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModrinthSearchResult {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub author: String,
    #[serde(default)]
    pub icon_url: String,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub follows: u64,
    #[serde(default)]
    pub versions: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModrinthSearchResponse {
    pub hits: Vec<ModrinthSearchResult>,
    pub total_hits: usize,
    pub offset: usize,
    pub limit: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModrinthVersionFile {
    pub url: String,
    pub filename: String,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub sha1: String,
    #[serde(default)]
    pub sha512: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModrinthDependency {
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    #[serde(default = "default_dep_type")]
    pub dependency_type: String, // "required", "optional", "incompatible"
    #[serde(default)]
    pub file_name: String,
}

fn default_dep_type() -> String {
    "required".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModrinthVersion {
    pub version_type: String,
    pub date_published: String,
    pub version_id: String,
    pub project_id: String,
    pub name: String,
    pub version_number: String,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
    #[serde(default)]
    pub files: Vec<ModrinthVersionFile>,
    #[serde(default)]
    pub dependencies: Vec<ModrinthDependency>,
    #[serde(default)]
    pub changelog: String,
}

fn create_client_with_timeouts(
    connect_secs: u64,
    request_secs: u64,
) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(APP_USER_AGENT)
        .connect_timeout(Duration::from_secs(connect_secs))
        .timeout(Duration::from_secs(request_secs))
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {}", e))
}

pub(super) fn create_client() -> Result<reqwest::Client, String> {
    create_client_with_timeouts(API_CONNECT_TIMEOUT_SECS, API_REQUEST_TIMEOUT_SECS)
}

fn create_download_client() -> Result<reqwest::Client, String> {
    create_client_with_timeouts(DOWNLOAD_CONNECT_TIMEOUT_SECS, DOWNLOAD_TIMEOUT_SECS)
}

fn format_reqwest_error(context: &str, err: &reqwest::Error) -> String {
    if err.is_timeout() {
        format!("[NETWORK_TIMEOUT] {}: request timed out ({})", context, err)
    } else if err.is_connect() || err.is_request() {
        format!(
            "[NETWORK_OFFLINE] {}: network unreachable ({})",
            context, err
        )
    } else {
        format!("{}: {}", context, err)
    }
}

/// Check whether a returned error string represents a network/offline failure.
pub fn is_network_error_message(message: &str) -> bool {
    let upper = message.to_uppercase();
    upper.contains("[NETWORK_OFFLINE]")
        || upper.contains("[NETWORK_TIMEOUT]")
        || upper.contains("NETWORK UNREACHABLE")
        || upper.contains("TIMED OUT")
        || upper.contains("DNS ERROR")
}

/// Lightweight check verifying internet and Modrinth API availability.
pub async fn check_modrinth_connectivity() -> ModrinthConnectivityStatus {
    check_modrinth_connectivity_at_url("https://api.modrinth.com/").await
}

/// Testable helper for checking Modrinth API reachability against an arbitrary endpoint URL.
pub async fn check_modrinth_connectivity_at_url(url: &str) -> ModrinthConnectivityStatus {
    let client =
        match create_client_with_timeouts(API_CONNECT_TIMEOUT_SECS, CONNECTIVITY_TIMEOUT_SECS) {
            Ok(c) => c,
            Err(e) => {
                return ModrinthConnectivityStatus {
                    reachable: false,
                    offline: false,
                    error_kind: Some("client".to_string()),
                    message: Some(e),
                };
            }
        };

    match client.get(url).send().await {
        Ok(res) if res.status().is_success() => ModrinthConnectivityStatus {
            reachable: true,
            offline: false,
            error_kind: None,
            message: None,
        },
        Ok(res) => ModrinthConnectivityStatus {
            reachable: false,
            offline: false,
            error_kind: Some("api".to_string()),
            message: Some(format!("Modrinth API error: status {}", res.status())),
        },
        Err(e) => {
            let kind = if e.is_timeout() { "timeout" } else { "network" };
            ModrinthConnectivityStatus {
                reachable: false,
                offline: true,
                error_kind: Some(kind.to_string()),
                message: Some(format_reqwest_error(
                    "Modrinth connectivity check failed",
                    &e,
                )),
            }
        }
    }
}

/// Search Modrinth projects matching query, loader, and Minecraft version.
pub async fn search_modrinth(
    query: &str,
    loader: &str,
    minecraft_version: &str,
    limit: usize,
    offset: usize,
) -> Result<ModrinthSearchResponse, String> {
    let client = create_client()?;

    let mut facets: Vec<Vec<String>> = vec![vec!["project_type:mod".to_string()]];

    let ldr_clean = loader.trim().to_lowercase();
    if !ldr_clean.is_empty() && ldr_clean != "all" && ldr_clean != "all loaders" && ldr_clean != "—"
    {
        facets.push(vec![format!("categories:{}", ldr_clean)]);
    }

    let mc_clean = minecraft_version.trim();
    if !mc_clean.is_empty() && mc_clean != "all" && mc_clean != "all versions" && mc_clean != "—"
    {
        facets.push(vec![format!("versions:{}", mc_clean)]);
    }

    let facets_json = serde_json::to_string(&facets).map_err(|e| e.to_string())?;

    let sort_index = if query.trim().is_empty() {
        "downloads"
    } else {
        "relevance"
    };

    let res = client
        .get("https://api.modrinth.com/v2/search")
        .query(&[
            ("query", query),
            ("index", sort_index),
            ("limit", &limit.to_string()),
            ("offset", &offset.to_string()),
            ("facets", &facets_json),
        ])
        .send()
        .await
        .map_err(|e| format_reqwest_error("Modrinth search request failed", &e))?;

    if !res.status().is_success() {
        return Err(format!("Modrinth API error: status {}", res.status()));
    }

    let body: serde_json::Value = res
        .json()
        .await
        .map_err(|e| format!("Failed to parse Modrinth search JSON: {}", e))?;

    let total_hits = body.get("total_hits").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let resp_offset = body
        .get("offset")
        .and_then(|v| v.as_u64())
        .unwrap_or(offset as u64) as usize;
    let resp_limit = body
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(limit as u64) as usize;

    let hits = body
        .get("hits")
        .and_then(|h| h.as_array())
        .ok_or("No hits in response")?;

    let mut results = Vec::new();
    for hit in hits {
        let project_id = hit
            .get("project_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let slug = hit
            .get("slug")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let title = hit
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let description = hit
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let author = hit
            .get("author")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let icon_url = hit
            .get("icon_url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let downloads = hit.get("downloads").and_then(|v| v.as_u64()).unwrap_or(0);
        let follows = hit.get("follows").and_then(|v| v.as_u64()).unwrap_or(0);

        let versions: Vec<String> = hit
            .get("versions")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();

        let loaders: Vec<String> = hit
            .get("categories")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();

        results.push(ModrinthSearchResult {
            project_id,
            slug,
            title,
            description,
            author,
            icon_url,
            downloads,
            follows,
            versions,
            loaders,
        });
    }

    Ok(ModrinthSearchResponse {
        hits: results,
        total_hits,
        offset: resp_offset,
        limit: resp_limit,
    })
}

/// Fetch version list for a specific project filtered by loader and version.
pub async fn get_project_versions(
    project_id_or_slug: &str,
    loader: &str,
    minecraft_version: &str,
) -> Result<Vec<ModrinthVersion>, String> {
    let client = create_client()?;
    let url = format!(
        "https://api.modrinth.com/v2/project/{}/version",
        project_id_or_slug
    );

    let mut req = client.get(&url);

    let ldr_clean = loader.trim().to_lowercase();
    if !ldr_clean.is_empty() && ldr_clean != "all" && ldr_clean != "all loaders" && ldr_clean != "—"
    {
        let loaders_json = serde_json::to_string(&[ldr_clean]).unwrap_or_default();
        req = req.query(&[("loaders", loaders_json)]);
    }

    let mc_clean = minecraft_version.trim();
    if !mc_clean.is_empty() && mc_clean != "all" && mc_clean != "all versions" && mc_clean != "—"
    {
        let mc_json = serde_json::to_string(&[mc_clean]).unwrap_or_default();
        req = req.query(&[("game_versions", mc_json)]);
    }

    let res = req
        .send()
        .await
        .map_err(|e| format_reqwest_error("Modrinth get versions request failed", &e))?;

    if !res.status().is_success() {
        return Err(format!("Modrinth API error: status {}", res.status()));
    }

    let body: Vec<serde_json::Value> = res
        .json()
        .await
        .map_err(|e| format!("Failed to parse version list JSON: {}", e))?;

    Ok(body.iter().map(parse_version).collect())
}

pub(super) fn parse_version(item: &serde_json::Value) -> ModrinthVersion {
    let version_id = item
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let project_id = item
        .get("project_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let name = item
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let version_number = item
        .get("version_number")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let changelog = item
        .get("changelog")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let game_versions = item
        .get("game_versions")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let loaders = item
        .get("loaders")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let mut files = Vec::new();
    if let Some(arr) = item.get("files").and_then(|f| f.as_array()) {
        for f in arr {
            let url = f
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let filename = f
                .get("filename")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let primary = f.get("primary").and_then(|v| v.as_bool()).unwrap_or(false);
            let size = f.get("size").and_then(|v| v.as_u64()).unwrap_or(0);

            let hashes = f.get("hashes");
            let sha1 = hashes
                .and_then(|h| h.get("sha1"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let sha512 = hashes
                .and_then(|h| h.get("sha512"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            files.push(ModrinthVersionFile {
                url,
                filename,
                primary,
                size,
                sha1,
                sha512,
            });
        }
    }

    let mut dependencies = Vec::new();
    if let Some(arr) = item.get("dependencies").and_then(|d| d.as_array()) {
        for d in arr {
            let p_id = d
                .get("project_id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let v_id = d
                .get("version_id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let dep_type = d
                .get("dependency_type")
                .and_then(|v| v.as_str())
                .unwrap_or("required")
                .to_string();
            let f_name = d
                .get("file_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            dependencies.push(ModrinthDependency {
                project_id: p_id,
                version_id: v_id,
                dependency_type: dep_type,
                file_name: f_name,
            });
        }
    }

    ModrinthVersion {
        version_type: item
            .get("version_type")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .into(),
        date_published: item
            .get("date_published")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .into(),
        version_id,
        project_id,
        name,
        version_number,
        game_versions,
        loaders,
        files,
        dependencies,
        changelog,
    }
}

pub(crate) fn valid_jar(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let Ok(mut jar) = zip::ZipArchive::new(file) else {
        return false;
    };
    // Check entry data and CRC off the async executor, with a bounded expansion.
    let mut remaining = 1024 * 1024 * 1024u64;
    let mut nonempty = false;
    for i in 0..jar.len() {
        let Ok(entry) = jar.by_index(i) else {
            return false;
        };
        let size = entry.size();
        if size > remaining {
            return false;
        }
        if entry.is_dir() {
            continue;
        }
        let mut reader = std::io::Read::take(entry, size + 1);
        if std::io::copy(&mut reader, &mut std::io::sink()).ok() != Some(size) {
            return false;
        }
        nonempty |= size > 0;
        remaining -= size;
    }
    nonempty
}

pub async fn download_verified(
    file: &ModrinthVersionFile,
    destination: &Path,
) -> Result<PathBuf, String> {
    if destination.file_name().and_then(|n| n.to_str()) != Some(file.filename.as_str())
        || file.size == 0
        || (file.sha1.is_empty() && file.sha512.is_empty())
    {
        return Err("download_hash_mismatch".into());
    }
    if let Some(parent) = destination.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| e.to_string())?;
    }
    let response = create_download_client()?
        .get(&file.url)
        .send()
        .await
        .map_err(|e| format_reqwest_error("Download request failed", &e))?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    let temp = destination.with_extension(format!("{}.download_tmp", uuid::Uuid::new_v4()));
    let result = async {
        let mut output = tokio::fs::File::create_new(&temp)
            .await
            .map_err(|e| e.to_string())?;
        let mut stream = response.bytes_stream();
        let mut sha1 = Sha1::new();
        let mut sha512 = Sha512::new();
        let mut size = 0u64;
        while let Some(item) = stream.next().await {
            let bytes = item.map_err(|e| format_reqwest_error("Download failed", &e))?;
            size += bytes.len() as u64;
            if size > file.size {
                return Err("download_hash_mismatch".into());
            }
            sha1.update(&bytes);
            sha512.update(&bytes);
            output.write_all(&bytes).await.map_err(|e| e.to_string())?;
        }
        output.flush().await.map_err(|e| e.to_string())?;
        drop(output);
        if size != file.size
            || (!file.sha1.is_empty()
                && !hex::encode(sha1.finalize()).eq_ignore_ascii_case(&file.sha1))
            || (!file.sha512.is_empty()
                && !hex::encode(sha512.finalize()).eq_ignore_ascii_case(&file.sha512))
        {
            return Err("download_hash_mismatch".into());
        }
        if file.filename.to_ascii_lowercase().ends_with(".jar") {
            let path = temp.clone();
            if !tokio::task::spawn_blocking(move || valid_jar(&path))
                .await
                .unwrap_or(false)
            {
                return Err("invalid_jar".into());
            }
        }
        tokio::fs::rename(&temp, destination)
            .await
            .map_err(|e| e.to_string())?;
        Ok(destination.to_path_buf())
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(temp).await;
    }
    result
}
