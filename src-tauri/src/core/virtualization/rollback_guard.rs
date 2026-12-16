use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestRecord {
    pub path: String,
    pub target: String,
    pub kind: String,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub file_id: Option<String>,
    #[serde(default)]
    pub target_id: Option<String>,
    #[serde(default)]
    pub link_target: Option<PathBuf>,
    #[serde(default)]
    pub undone: bool,
}

pub(crate) fn file_hash(path: &Path) -> io::Result<String> {
    let mut input = File::open(path)?;
    let mut hash = Sha256::new();
    io::copy(&mut input, &mut hash)?;
    Ok(hex::encode(hash.finalize()))
}

#[cfg(windows)]
fn identity(path: &Path) -> io::Result<String> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
    let file = File::options()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    handle_id(&file)
}

#[cfg(windows)]
fn handle_id(file: &File) -> io::Result<String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The handle remains open for the entire call and info is writable.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let time = info.ftCreationTime;
    Ok(format!(
        "{}:{}:{}:{}:{}",
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
        time.dwHighDateTime,
        time.dwLowDateTime
    ))
}
#[cfg(unix)]
fn identity(path: &Path) -> io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let m = fs::symlink_metadata(path)?;
    Ok(format!("{}:{}:{:?}", m.dev(), m.ino(), m.created().ok()))
}

fn check(value: bool) -> io::Result<()> {
    if value {
        Ok(())
    } else {
        Err(io::Error::other("rollback_changed"))
    }
}

impl ManifestRecord {
    pub fn capture(path: &Path, target: &Path, kind: &str) -> io::Result<Self> {
        let id = identity(path)?;
        let source_id = identity(target)?;
        let meta = fs::symlink_metadata(path)?;
        let link_target = if meta.is_symlink() {
            Some(fs::read_link(path)?)
        } else {
            None
        };
        let same = same_file::is_same_file(path, target)?;
        check(match kind {
            "symlink" => link_target.is_some() && same,
            "hardlink" => meta.is_file() && same,
            "copy" => meta.is_file() && !same,
            _ => false,
        })?;
        let hash = file_hash(path)?;
        if !same {
            check(hash == file_hash(target)?)?;
        }
        check(identity(path)? == id && identity(target)? == source_id)?;
        Ok(Self {
            path: path.to_string_lossy().into(),
            target: target.to_string_lossy().into(),
            kind: kind.into(),
            sha256: Some(hash),
            size: Some(path.metadata()?.len()),
            file_id: Some(id),
            target_id: Some(source_id),
            link_target,
            undone: false,
        })
    }

    fn verify_content(&self, path: &Path) -> io::Result<()> {
        check(
            Some(path.metadata()?.len()) == self.size
                && self.sha256.as_ref() == Some(&file_hash(path)?),
        )
    }

    pub(super) fn remove_owned(&self) -> io::Result<()> {
        let path = Path::new(&self.path);
        let target = Path::new(&self.target);
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
            Ok(_) => {}
        }
        // Never reconstruct the original identity from the current occupant.
        let Some(id) = &self.file_id else {
            return Err(io::Error::other("rollback_legacy"));
        };
        check(identity(path)? == *id)?;
        check(self.target_id.as_ref() == Some(&identity(target)?))?;
        let meta = fs::symlink_metadata(path)?;
        check(match self.kind.as_str() {
            "symlink" => {
                meta.is_symlink()
                    && self.link_target.as_ref() == Some(&fs::read_link(path)?)
                    && same_file::is_same_file(path, target)?
            }
            "hardlink" => meta.is_file() && same_file::is_same_file(path, target)?,
            "copy" => meta.is_file() && !same_file::is_same_file(path, target)?,
            _ => false,
        })?;
        #[cfg(windows)]
        {
            use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
            use windows_sys::Win32::Storage::FileSystem::{
                DELETE, FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ, FileDispositionInfo, SetFileInformationByHandle,
            };
            // Prevent rename or new writers between the final hash and deletion.
            // Open the link itself, never mark its symlink target for deletion.
            let handle = File::options()
                .access_mode(DELETE | FILE_READ_ATTRIBUTES)
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(path)?;
            check(handle_id(&handle)? == *id)?;
            self.verify_content(path)?;
            let info = FILE_DISPOSITION_INFO { DeleteFile: true };
            // Both the verified handle and the disposition buffer live through the call.
            if unsafe {
                SetFileInformationByHandle(
                    handle.as_raw_handle(),
                    FileDispositionInfo,
                    std::ptr::from_ref(&info).cast(),
                    std::mem::size_of_val(&info) as u32,
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
        #[cfg(unix)]
        {
            self.verify_content(path)?;
            check(identity(path)? == *id)?;
            fs::remove_file(path)
        }
    }

    fn restore(&self) -> io::Result<()> {
        let path = Path::new(&self.path);
        let source = Path::new(&self.target);
        if self.sha256.is_none() || self.target_id.is_none() {
            return Err(io::Error::other("rollback_legacy"));
        }
        if !source.is_file() {
            return Err(io::Error::other("rollback_missing"));
        }
        check(self.target_id.as_ref() == Some(&identity(source)?))?;
        self.verify_content(source)?;
        if fs::symlink_metadata(path).is_ok() {
            return Err(io::Error::other("rollback_changed"));
        }
        match self.kind.as_str() {
            "symlink" => symlink(self.link_target.as_deref().unwrap_or(source), path)?,
            "hardlink" => fs::hard_link(source, path)?,
            "copy" => copy_new(source, path)?,
            _ => return Err(io::Error::other("rollback_legacy")),
        }
        self.verify_content(path)
    }
}

#[cfg(unix)]
use std::os::unix::fs::symlink;
#[cfg(windows)]
use std::os::windows::fs::symlink_file as symlink;

fn copy_new(source: &Path, destination: &Path) -> io::Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(destination.parent().unwrap())?;
    io::copy(&mut File::open(source)?, &mut tmp)?;
    tmp.persist_noclobber(destination).map_err(|e| e.error)?;
    Ok(())
}

pub(super) fn create_reference_link(source: &Path, destination: &Path) -> io::Result<&'static str> {
    if symlink(source, destination).is_ok() {
        return Ok("symlink");
    }
    if fs::hard_link(source, destination).is_ok() {
        return Ok("hardlink");
    }
    copy_new(source, destination)?;
    Ok("copy")
}

#[derive(Default)]
pub struct RollbackGuard {
    pub created_links: Vec<ManifestRecord>,
    pub removed_links: Vec<ManifestRecord>,
    finished: bool,
}

impl RollbackGuard {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn record_create(
        &mut self,
        path: PathBuf,
        target: PathBuf,
        kind: String,
    ) -> io::Result<()> {
        self.created_links
            .push(ManifestRecord::capture(&path, &target, &kind)?);
        Ok(())
    }
    pub fn record_remove(
        &mut self,
        path: PathBuf,
        target: PathBuf,
        kind: String,
    ) -> io::Result<()> {
        self.removed_links
            .push(ManifestRecord::capture(&path, &target, &kind)?);
        Ok(())
    }
    pub fn commit(mut self) {
        self.finished = true;
    }
    pub fn execute_rollback(&mut self) -> Vec<String> {
        if self.finished {
            return vec![];
        }
        self.finished = true;
        let mut errors = Vec::new();
        for (rec, created) in self
            .created_links
            .iter_mut()
            .rev()
            .map(|r| (r, true))
            .chain(self.removed_links.iter_mut().map(|r| (r, false)))
        {
            if rec.undone {
                continue;
            }
            let result = if created {
                rec.remove_owned()
            } else {
                rec.restore()
            };
            match result {
                Ok(()) => rec.undone = true,
                Err(e) => {
                    let reason = match e.to_string().as_str() {
                        "rollback_legacy" => "rollback_legacy",
                        "rollback_missing" => "rollback_missing",
                        _ if e.kind() == ErrorKind::NotFound => "rollback_missing",
                        _ => "rollback_changed",
                    };
                    errors.push(format!("{reason}|{}", rec.path));
                }
            }
        }
        errors
    }
}
impl Drop for RollbackGuard {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.execute_rollback();
        }
    }
}
