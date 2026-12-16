//! All entry points stage data on the destination volume and publish without replacement.
use super::modpack_service::{ModpackImportResult, inspect_modpack, is_safe_relative_path};
use crate::core::{
    network::modrinth::{ModrinthVersionFile, download_verified, valid_jar},
    virtualization::rollback_guard::file_hash,
};
use serde_json::Value;
use sha1::Sha1;
use sha2::{Digest, Sha512};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;
use zip::ZipArchive;

fn fail(reason: &str) -> io::Error {
    io::Error::other(reason.to_owned())
}

fn matching(path: &Path, file: &ModrinthVersionFile) -> bool {
    if !path.is_file() || path.is_symlink() || !path.metadata().is_ok_and(|m| m.len() == file.size)
    {
        return false;
    }
    let Ok(mut input) = File::open(path) else {
        return false;
    };
    let mut sha1 = Sha1::new();
    let mut sha512 = Sha512::new();
    let mut buf = [0; 65536];
    loop {
        let Ok(n) = input.read(&mut buf) else {
            return false;
        };
        if n == 0 {
            break;
        }
        sha1.update(&buf[..n]);
        sha512.update(&buf[..n]);
    }
    (!file.sha1.is_empty() || !file.sha512.is_empty())
        && (file.sha1.is_empty() || hex::encode(sha1.finalize()).eq_ignore_ascii_case(&file.sha1))
        && (file.sha512.is_empty()
            || hex::encode(sha512.finalize()).eq_ignore_ascii_case(&file.sha512))
}

fn existing_match(dest: &Path, file: &ModrinthVersionFile, jar: bool) -> Option<PathBuf> {
    let stem = dest.file_stem()?.to_str()?;
    let mut path = dest.to_owned();
    for suffix in 2u64.. {
        if !path.exists() {
            return None;
        }
        if matching(&path, file) {
            return Some(path);
        }
        if !jar {
            return None;
        }
        path = dest.with_file_name(format!("{stem} ({suffix}).jar"));
    }
    None
}

fn publish(
    mut tmp: NamedTempFile,
    dest: &Path,
    hash: &str,
    jar: bool,
) -> io::Result<(PathBuf, bool)> {
    tmp.as_file().sync_all()?;
    let stem = dest
        .file_stem()
        .and_then(|v| v.to_str())
        .ok_or_else(|| fail("invalid_filename"))?;
    let mut path = dest.to_owned();
    for suffix in 2u64.. {
        match tmp.persist_noclobber(&path) {
            Ok(_) => return Ok((path, false)),
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => {
                tmp = e.file;
                if !path.is_symlink() && path.is_file() && file_hash(&path)? == hash {
                    return Ok((path, true));
                }
                if !jar {
                    return Err(fail("Conflict"));
                }
                path = dest.with_file_name(format!("{stem} ({suffix}).jar"));
            }
            Err(e) => return Err(e.error),
        }
    }
    unreachable!()
}

struct Importer<'a> {
    library: &'a Path,
    instance: Option<PathBuf>,
    result: ModpackImportResult,
    saves: HashSet<String>,
}

impl<'a> Importer<'a> {
    fn new(library: &'a Path, instance: Option<&Path>) -> Self {
        Self {
            library,
            instance: instance.map(|p| {
                [".minecraft", "minecraft"]
                    .iter()
                    .map(|n| p.join(n))
                    .find(|d| d.is_dir())
                    .unwrap_or_else(|| p.into())
            }),
            result: Default::default(),
            saves: Default::default(),
        }
    }

    fn finish(mut self) -> ModpackImportResult {
        let r = &mut self.result;
        r.imported_mod_hashes.sort();
        r.imported_mod_hashes.dedup();
        r.imported_mods_count = r.imported_mod_hashes.len();
        r.success = r.errors.is_empty()
            && r.skipped.is_empty()
            && (!r.imported.is_empty() || !r.reused.is_empty());
        self.result
    }

    fn entry(&mut self, raw: &str, source: Source<'_>) {
        let name = raw.replace('\\', "/");
        if let Err(e) = self.install(&name, source) {
            self.result.errors.push(format!("{name} · {e}"));
        }
    }

    fn install(&mut self, name: &str, source: Source<'_>) -> io::Result<()> {
        if !is_safe_relative_path(self.library, name) {
            return Err(fail("invalid_filename"));
        }
        let rel = ["overrides/", "client-overrides/"]
            .iter()
            .find_map(|prefix| name.strip_prefix(prefix))
            .unwrap_or(name);
        let jar = rel.to_lowercase().ends_with(".jar");
        let filename = Path::new(rel)
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or_else(|| fail("invalid_filename"))?;
        let category = rel.split('/').next().unwrap_or_default();
        let asset = matches!(
            category,
            "config" | "resourcepacks" | "shaderpacks" | "saves"
        ) && rel.contains('/');
        if name.starts_with("server-overrides/")
            || name.starts_with("__MACOSX/")
            || (!jar && (!asset || self.instance.is_none()))
        {
            self.result.skipped.push(name.into());
            return Ok(());
        }
        let dest = if jar {
            self.library.join(filename)
        } else {
            let root = self.instance.as_ref().unwrap();
            if !is_safe_relative_path(root, rel) {
                return Err(fail("invalid_filename"));
            }
            root.join(rel)
        };
        let parent = dest.parent().unwrap();
        fs::create_dir_all(parent)?;
        let mut stage = NamedTempFile::new_in(parent)?;
        match source {
            Source::Local(reader) => {
                io::copy(reader, &mut stage)?;
            }
            Source::Remote(item) => {
                let mut file = ModrinthVersionFile {
                    filename: filename.into(),
                    primary: true,
                    url: String::new(),
                    size: item["fileSize"].as_u64().unwrap_or_default(),
                    sha1: item["hashes"]["sha1"].as_str().unwrap_or_default().into(),
                    sha512: item["hashes"]["sha512"].as_str().unwrap_or_default().into(),
                };
                if file.size == 0 || (file.sha1.is_empty() && file.sha512.is_empty()) {
                    return Err(fail("download_hash_mismatch"));
                }
                if let Some(dest) = existing_match(&dest, &file, jar) {
                    if jar && !valid_jar(&dest) {
                        return Err(fail("invalid_jar"));
                    }
                    let hash = file_hash(&dest)?;
                    self.record(&dest, hash, jar, rel, true);
                    return Ok(());
                }
                let folder = tempfile::tempdir_in(parent)?;
                let mut reason = "Download failed".to_owned();
                let mut downloaded = None;
                for url in item["downloads"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    file.url = url.into();
                    match tokio::runtime::Handle::current()
                        .block_on(download_verified(&file, &folder.path().join(filename)))
                    {
                        Ok(path) => {
                            downloaded = Some(path);
                            break;
                        }
                        Err(e) => reason = e,
                    }
                }
                let path = downloaded.ok_or_else(|| fail(&reason))?;
                io::copy(&mut File::open(path)?, &mut stage)?;
            }
        }
        if jar && !valid_jar(stage.path()) {
            return Err(fail("invalid_jar"));
        }
        let hash = file_hash(stage.path())?;
        let (actual, reused) = publish(stage, &dest, &hash, jar)?;
        self.record(&actual, hash, jar, rel, reused);
        Ok(())
    }

    fn record(&mut self, path: &Path, hash: String, jar: bool, rel: &str, reused: bool) {
        let r = &mut self.result;
        let label = if jar {
            path.file_name().unwrap().to_string_lossy().into_owned()
        } else {
            rel.into()
        };
        if reused {
            r.reused.push(label);
        } else {
            r.imported.push(label);
        }
        if jar {
            r.imported_mod_hashes.push(hash);
            return;
        }
        let mut parts = rel.split('/');
        match parts.next() {
            Some("config") => r.imported_configs_count += 1,
            Some("resourcepacks") => r.imported_resourcepacks_count += 1,
            Some("shaderpacks") => r.imported_shaderpacks_count += 1,
            Some("saves") => {
                self.saves.insert(parts.next().unwrap_or_default().into());
                r.imported_saves_count = self.saves.len();
            }
            _ => {}
        }
    }

    fn archive(&mut self, file: impl Read + Seek) -> Result<(), String> {
        let mut zip = ZipArchive::new(file).map_err(|e| e.to_string())?;
        if zip.index_for_name("modrinth.index.json").is_some() {
            let index: Value = serde_json::from_reader(
                zip.by_name("modrinth.index.json")
                    .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            let items = index["files"].as_array().ok_or("modrinth.index.json")?;
            for item in items {
                let name = item["path"].as_str().unwrap_or_default();
                if item["env"]["client"] == "unsupported" {
                    self.result.skipped.push(name.into());
                    continue;
                }
                self.entry(name, Source::Remote(item));
            }
        }
        if let Ok(mut manifest) = zip.by_name("manifest.json") {
            // A CurseForge reference alone provides no verified download.
            if let Ok(data) = serde_json::from_reader::<_, Value>(&mut manifest) {
                for file in data["files"].as_array().into_iter().flatten() {
                    self.result.skipped.push(format!(
                        "CurseForge {}/{}",
                        file["projectID"], file["fileID"]
                    ));
                }
            } else {
                self.result.errors.push("manifest.json".into());
            }
        }
        for i in 0..zip.len() {
            let mut item = match zip.by_index(i) {
                Ok(f) => f,
                Err(e) => {
                    self.result.errors.push(format!("#{i} · {e}"));
                    continue;
                }
            };
            let name = item.name().to_owned();
            if item.is_dir()
                || matches!(
                    name.as_str(),
                    "modrinth.index.json" | "modpack.json" | "manifest.json"
                )
            {
                continue;
            }
            if item.enclosed_name().is_none() || item.is_symlink() {
                self.result.errors.push(name);
                continue;
            }
            self.entry(&name, Source::Local(&mut item));
        }
        Ok(())
    }

    fn read_input(&mut self, name: &str, mut input: impl Read + Seek) {
        if Path::new(name).file_name().and_then(|v| v.to_str()) != Some(name)
            || name.contains(['\\', '/'])
        {
            self.result.errors.push(name.into());
            return;
        }
        let lower = name.to_lowercase();
        if lower.ends_with(".jar") {
            self.entry(name, Source::Local(&mut input));
        } else if [".zip", ".mrpack", ".morgpack"]
            .iter()
            .any(|e| lower.ends_with(e))
        {
            let count = |r: &ModpackImportResult| {
                r.imported.len() + r.reused.len() + r.skipped.len() + r.errors.len()
            };
            let before = count(&self.result);
            if let Err(e) = self.archive(input) {
                self.result.errors.push(format!("{name} · {e}"));
            } else if count(&self.result) == before {
                self.result.skipped.push(name.to_owned());
            }
        } else {
            self.result.skipped.push(name.into());
        }
    }
}
enum Source<'a> {
    Local(&'a mut dyn Read),
    Remote(&'a Value),
}

pub fn import_paths(paths: Vec<String>, library: &Path) -> ModpackImportResult {
    let mut importer = Importer::new(library, None);
    for path in paths {
        let path = Path::new(&path);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        match File::open(path) {
            Ok(input) => importer.read_input(&name, input),
            Err(e) => importer.result.errors.push(format!("{name} · {e}")),
        }
    }
    importer.finish()
}

pub fn import_bytes(name: &str, bytes: Vec<u8>, library: &Path) -> ModpackImportResult {
    let mut importer = Importer::new(library, None);
    importer.read_input(name, io::Cursor::new(bytes));
    importer.finish()
}

pub async fn import_modpack(
    archive_path: &Path,
    library_dir: &Path,
    target_instance_path: Option<&Path>,
) -> Result<ModpackImportResult, String> {
    let archive = archive_path.to_owned();
    let library = library_dir.to_owned();
    let target = target_instance_path.map(Path::to_owned);
    tokio::task::spawn_blocking(move || {
        let inspect = inspect_modpack(&archive)?;
        let mut importer = Importer::new(&library, target.as_deref());
        importer.result.name = inspect.name;
        importer.result.format = inspect.format;
        importer.result.minecraft_version = inspect.minecraft_version;
        importer.result.loader = inspect.loader;
        importer.result.loader_version = inspect.loader_version;
        importer.archive(File::open(archive).map_err(|e| e.to_string())?)?;
        Ok(importer.finish())
    })
    .await
    .map_err(|e| e.to_string())?
}
