use serde_json::json;
use sha2::{Digest, Sha512};
use std::{
    fs,
    io::{Cursor, Write},
};
use tauri_app_lib::core::modpacks::{
    import::{import_bytes, import_paths},
    modpack_service::import_modpack,
};
use tempfile::tempdir;
use zip::{ZipWriter, write::SimpleFileOptions};

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[tokio::test]
async fn all_import_routes_reuse_or_rename_without_writing_through_links() {
    let t = tempdir().unwrap();
    let lib = t.path().join("lib");
    fs::create_dir_all(&lib).unwrap();
    let old = zip(&[("a", b"old")]);
    let new = zip(&[("b", b"new")]);
    let path = lib.join("mod.jar");
    fs::write(&path, &old).unwrap();
    let deployed = t.path().join("deployed.jar");
    fs::hard_link(&path, &deployed).unwrap();
    let archive = t.path().join("bundle.zip");
    fs::write(
        &archive,
        zip(&[("mods/mod.jar", &new), ("nested/mod.jar", &old)]),
    )
    .unwrap();
    let r = import_modpack(&archive, &lib, None).await.unwrap();
    assert!(r.success, "{:?}", r.errors);
    assert_eq!(r.imported_mods_count, 2);
    assert_eq!(r.imported, ["mod (2).jar"]);
    assert_eq!(r.reused, ["mod.jar"]);
    assert_eq!(fs::read(lib.join("mod (2).jar")).unwrap(), new);
    let r = import_bytes("mod.jar", new.clone(), &lib);
    assert_eq!(r.reused, ["mod (2).jar"]);
    let r = import_paths(vec![archive.to_string_lossy().into()], &lib);
    assert!(r.imported.is_empty());
    assert_eq!(r.reused.len(), 2);
    assert_eq!(fs::read_dir(&lib).unwrap().count(), 2);
    assert_eq!(fs::read(&path).unwrap(), old);
    assert_eq!(fs::read(&deployed).unwrap(), old);
    assert!(same_file::is_same_file(&path, &deployed).unwrap());
}

#[tokio::test]
async fn partial_archive_reports_every_problem_and_blocks_unsafe_paths() {
    let t = tempdir().unwrap();
    let lib = t.path().join("lib");
    let archive = t.path().join("bundle.zip");
    let jar = zip(&[("a", b"abc")]);
    let inst = t.path().join("game");
    fs::create_dir_all(inst.join("config")).unwrap();
    fs::write(inst.join("config/old.txt"), b"keep").unwrap();
    fs::write(
        &archive,
        zip(&[
            ("mods/mod.jar", &jar),
            ("../bad.jar", &jar),
            ("mods/corrupt.jar", b"not a zip"),
            ("overrides/config/new.txt", b"abc"),
            ("config/old.txt", b"replace"),
            ("readme.txt", b"text"),
        ]),
    )
    .unwrap();
    let r = import_modpack(&archive, &lib, Some(&inst)).await.unwrap();
    assert!(!r.success);
    assert_eq!(r.imported_mods_count, 1);
    assert_eq!(r.imported_configs_count, 1);
    assert_eq!(r.errors.len(), 3, "{:?}", r.errors);
    assert_eq!(r.skipped, ["readme.txt"]);
    assert!(!t.path().join("bad.jar").exists());
    assert_eq!(fs::read(inst.join("config/old.txt")).unwrap(), b"keep");
    assert_eq!(fs::read(inst.join("config/new.txt")).unwrap(), b"abc");
    assert!(!import_bytes("../bad.jar", jar, &lib).success);
}

#[tokio::test]
async fn mrpack_uses_verified_mirror_and_reports_failed_hashes() {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    let t = tempdir().unwrap();
    let lib = t.path().join("lib");
    fs::create_dir_all(&lib).unwrap();
    let jar = zip(&[("a", b"download")]);
    let old = zip(&[("a", b"old")]);
    fs::write(lib.join("same.jar"), &old).unwrap();
    fs::write(lib.join("cached.jar"), &jar).unwrap();
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", socket.local_addr().unwrap());
    let bytes = jar.clone();
    let server = tokio::spawn(async move {
        for code in [503, 200, 200] {
            let (mut client, _) = socket.accept().await.unwrap();
            assert!(client.read(&mut [0u8; 4096]).await.unwrap() > 0);
            let header = format!(
                "HTTP/1.1 {code} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            );
            client.write_all(header.as_bytes()).await.unwrap();
            let _ = client.write_all(&bytes).await;
        }
    });
    let sha = hex::encode(Sha512::digest(&jar));
    let index = json!({"name":"test","game":"minecraft","files":[
        {"path":"mods/same.jar","fileSize":jar.len(),"hashes":{"sha512":sha},"downloads":[url,url]},
        {"path":"mods/bad.jar","fileSize":jar.len(),"hashes":{"sha512":"0".repeat(128)},"downloads":[url]},
        {"path":"mods/cached.jar","fileSize":jar.len(),"hashes":{"sha512":sha},"downloads":[]},
        {"path":"mods/unavailable.jar","fileSize":jar.len(),"hashes":{"sha512":sha},"downloads":[]}
    ]});
    let path = t.path().join("test.mrpack");
    fs::write(
        &path,
        zip(&[("modrinth.index.json", index.to_string().as_bytes())]),
    )
    .unwrap();
    let r = import_modpack(&path, &lib, None).await.unwrap();
    assert!(!r.success);
    assert_eq!(r.imported, ["same (2).jar"], "{:?}", r.errors);
    assert_eq!(r.reused, ["cached.jar"]);
    assert_eq!(r.errors.len(), 2);
    assert!(r.errors[0].contains("download_hash_mismatch"));
    assert_eq!(fs::read(lib.join("same.jar")).unwrap(), old);
    assert_eq!(fs::read(lib.join("same (2).jar")).unwrap(), jar);
    assert!(!lib.join("bad.jar").exists());
    assert_eq!(fs::read_dir(&lib).unwrap().count(), 3);
    server.await.unwrap();
    let repeated = import_modpack(&path, &lib, None).await.unwrap();
    assert!(repeated.reused.contains(&"same (2).jar".to_owned()));
    assert_eq!(repeated.errors.len(), 2);
}
