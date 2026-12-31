use crate::{Cancel, Error, Result, check};
use same_file::Handle;
use sha2::{Digest, Sha256};
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Seek, Write};
use std::path::Path;
use tempfile::NamedTempFile;

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(text, "{b:02x}");
    }
    text
}

pub fn open(path: &Path) -> Result<File> {
    if !fs::metadata(path)?.is_file() {
        return Err(Error::argument("输入必须是普通文件"));
    }
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(Error::changed());
    }
    Ok(file)
}

/// Keep the original handle open so a recycled inode cannot pass as the source.
pub struct Identity {
    handle: Handle,
    pub meta: Metadata,
}
impl Identity {
    pub fn capture(f: &File) -> Result<Self> {
        Ok(Self {
            handle: Handle::from_file(f.try_clone()?)?,
            meta: f.metadata()?,
        })
    }
    pub fn matches(&self, other: &Self) -> Result<bool> {
        Ok(self.handle == other.handle
            && self.meta.len() == other.meta.len()
            && self.meta.modified()? == other.meta.modified()?)
    }
    pub fn verify(&self, path: &Path) -> Result<()> {
        let now = open(path)
            .and_then(|f| Self::capture(&f))
            .map_err(|_| Error::changed())?;
        if !self.matches(&now)? {
            return Err(Error::changed());
        }
        Ok(())
    }
}

pub fn stream(
    mut file: &File,
    cancel: &Cancel,
    mut update: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    file.rewind()?;
    let mut buf = vec![0; 128 * 1024];
    loop {
        check(cancel)?;
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        update(&buf[..n])?;
    }
}

pub struct Snapshot {
    pub file: File,
    pub sha256: String,
    pub source: Identity,
}

impl Snapshot {
    pub fn capture(path: &Path, cancel: &Cancel) -> Result<Self> {
        Self::capture_checked(path, cancel, || Ok(()))
    }

    pub fn capture_checked(
        path: &Path,
        cancel: &Cancel,
        check_budget: impl Fn() -> Result<()>,
    ) -> Result<Self> {
        let original = open(path)?;
        let source = Identity::capture(&original)?;
        let mut file = tempfile::tempfile().map_err(Error::write)?;
        let mut sha = Sha256::new();
        stream(&original, cancel, |chunk| {
            check_budget()?;
            file.write_all(chunk).map_err(Error::write)?;
            sha.update(chunk);
            Ok(())
        })?;
        source.verify(path)?;
        if file.metadata()?.len() != source.meta.len() {
            return Err(Error::changed());
        }
        file.rewind()?;
        Ok(Self {
            file,
            source,
            sha256: hex(&sha.finalize()),
        })
    }
}

// An explicit replacement may target only the same regular file seen at admission.
// An absent destination always uses a create-only commit, including in replace mode.
pub struct Target<'a> {
    path: &'a Path,
    original: Option<Identity>,
    in_place: bool,
}
impl<'a> Target<'a> {
    pub fn plan(path: &'a Path, source: &Identity, replace: bool, in_place: bool) -> Result<Self> {
        Self::admit(path, Some(source), replace, in_place)
    }

    pub fn new_output(path: &'a Path, replace: bool) -> Result<Self> {
        Self::admit(path, None, replace, false)
    }

    fn admit(
        path: &'a Path,
        source: Option<&Identity>,
        replace: bool,
        in_place: bool,
    ) -> Result<Self> {
        let original = match fs::symlink_metadata(path) {
            Ok(meta) => {
                if !meta.is_file() {
                    return Err(Error::conflict("拒绝覆盖目录、符号链接或特殊文件"));
                }
                if !replace && !in_place {
                    return Err(Error::write(io::ErrorKind::AlreadyExists.into()));
                }
                if meta.permissions().readonly() {
                    return Err(Error::new("E_ACCESS_DENIED", "目标只读"));
                }
                let old = Identity::capture(&File::open(path)?)?;
                if in_place {
                    if !source.ok_or_else(Error::changed)?.matches(&old)? {
                        return Err(Error::changed());
                    }
                } else if source.is_some_and(|s| old.handle == s.handle) {
                    return Err(Error::conflict(
                        "输出与输入指向同一文件。原地压缩请使用 --in-place",
                    ));
                }
                Some(old)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound && !in_place => None,
            Err(e) => return Err(Error::write(e)),
        };
        Ok(Self {
            path,
            original,
            in_place,
        })
    }

    pub fn protect(&self, file: &File) -> Result<()> {
        if let Some(old) = &self.original
            && old.handle == Handle::from_file(file.try_clone()?)?
        {
            return Err(Error::conflict("输出与源帧、图片水印或字体指向同一文件"));
        }
        Ok(())
    }

    pub fn stage(&self) -> Result<NamedTempFile> {
        let parent = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent).map_err(Error::write)?;
        tempfile::Builder::new()
            .prefix(".itb-stage-")
            .tempfile_in(parent)
            .map_err(Error::write)
    }

    pub fn commit(self, tmp: NamedTempFile, cancel: &Cancel) -> Result<()> {
        #[cfg(unix)]
        if let Some(old) = &self.original {
            use std::os::unix::fs::PermissionsExt;
            // Never copy privilege bits to a freshly encoded file.
            tmp.as_file()
                .set_permissions(fs::Permissions::from_mode(
                    old.meta.permissions().mode() & 0o777,
                ))
                .map_err(Error::write)?;
        }
        tmp.as_file().sync_all().map_err(Error::write)?;
        if let Some(old) = &self.original {
            let current = fs::symlink_metadata(self.path).ok();
            if !current.is_some_and(|m| m.is_file() && m.permissions() == old.meta.permissions())
                || old.verify(self.path).is_err()
            {
                return Err(if self.in_place {
                    Error::changed()
                } else {
                    Error::conflict("提交前目标文件发生变化")
                });
            }
        }
        check(cancel)?;
        if self.original.is_some() {
            // MoveFileExW cannot replace a destination we still have open.
            // Keep its identity pinned until after the final recheck above.
            #[cfg(windows)]
            drop(self.original);
            tmp.persist(self.path)
        } else {
            tmp.persist_noclobber(self.path)
        }
        .map_err(|e| Error::write(e.error))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replace_existing_after_final_identity_check() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("替换.png");
        fs::write(&path, b"before").unwrap();
        let plan = Target::new_output(&path, true).unwrap();
        let mut stage = plan.stage().unwrap();
        stage.write_all(b"after").unwrap();
        plan.commit(stage, &Cancel::new(false)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"after");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn changes_and_cancellation_do_not_publish() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a");
        fs::write(&path, b"one").unwrap();
        let snap = Snapshot::capture(&path, &Cancel::new(false)).unwrap();
        let plan = Target::plan(&path, &snap.source, false, true).unwrap();
        let stage = plan.stage().unwrap();
        fs::rename(&path, dir.path().join("old")).unwrap();
        fs::write(&path, b"two").unwrap();
        assert_eq!(
            plan.commit(stage, &Cancel::new(false)).unwrap_err().code,
            "E_SOURCE_CHANGED"
        );
        assert_eq!(fs::read(&path).unwrap(), b"two");
        let out = dir.path().join("out");
        let plan = Target::plan(&out, &snap.source, false, false).unwrap();
        let stage = plan.stage().unwrap();
        assert_eq!(
            plan.commit(stage, &Cancel::new(true)).unwrap_err().code,
            "E_CANCELLED"
        );
        assert!(!out.exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
