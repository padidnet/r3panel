//! No-follow, directory-relative filesystem operations for the root helper.
//!
//! A privileged process must never follow a path component controlled by the
//! panel or a tenant. Every operation here starts from an opened directory and
//! uses `openat2` with `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS`.

use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;

use rustix::fs::{
    fchmod, fchown, mkdirat, open, openat2, unlinkat, AtFlags, Gid, Mode, OFlags, ResolveFlags, Uid,
};
use rustix::io::Errno;

const OPEN_DIR: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::CLOEXEC);
const OPEN_FILE: OFlags = OFlags::WRONLY
    .union(OFlags::CREATE)
    .union(OFlags::TRUNC)
    .union(OFlags::CLOEXEC);
const RESOLVE: ResolveFlags = ResolveFlags::BENEATH.union(ResolveFlags::NO_SYMLINKS);

/// An opened directory used as a trusted anchor.
pub struct Dir {
    fd: OwnedFd,
}

impl Dir {
    /// Open an anchor directory, rejecting a symlink at the final component.
    pub fn open(path: &Path) -> Result<Self, String> {
        let fd = open(
            path,
            OPEN_DIR.union(OFlags::NOFOLLOW),
            Mode::from_raw_mode(0o755),
        )
        .map_err(|error| format!("{}: {error}", path.display()))?;
        Ok(Self { fd })
    }

    /// Open an existing child directory without following symlinks.
    pub fn child(&self, name: &str) -> Result<Self, String> {
        let fd = openat2(&self.fd, name, OPEN_DIR, Mode::empty(), RESOLVE)
            .map_err(|error| format!("{name}: {error}"))?;
        Ok(Self { fd })
    }

    /// Create or open a child directory and apply exact mode/ownership.
    pub fn ensure_child(
        &self,
        name: &str,
        mode: u32,
        owner: Option<(u32, u32)>,
    ) -> Result<Self, String> {
        match mkdirat(&self.fd, name, Mode::from_raw_mode(mode)) {
            Ok(()) => {}
            Err(Errno::EXIST) => {}
            Err(error) => return Err(format!("{name}: {error}")),
        }
        let child = self.child(name)?;
        apply(&child.fd, mode, owner)?;
        Ok(child)
    }

    /// Create or truncate a child file without following symlinks.
    pub fn write(
        &self,
        name: &str,
        bytes: &[u8],
        mode: u32,
        owner: Option<(u32, u32)>,
    ) -> Result<(), String> {
        let fd = openat2(
            &self.fd,
            name,
            OPEN_FILE,
            Mode::from_raw_mode(mode),
            RESOLVE,
        )
        .map_err(|error| format!("{name}: {error}"))?;
        let mut file = File::from(fd);
        file.write_all(bytes)
            .map_err(|error| format!("{name}: {error}"))?;
        file.flush().map_err(|error| format!("{name}: {error}"))?;
        apply(&file, mode, owner)?;
        Ok(())
    }

    /// Remove a child file; a missing file is not an error.
    pub fn remove_file(&self, name: &str) -> Result<(), String> {
        match unlinkat(&self.fd, name, AtFlags::empty()) {
            Ok(()) | Err(Errno::NOENT) => Ok(()),
            Err(error) => Err(format!("{name}: {error}")),
        }
    }

    /// Remove a child of a child, treating a missing child as success.
    pub fn remove_in_child(&self, child: &str, name: &str) -> Result<(), String> {
        match openat2(&self.fd, child, OPEN_DIR, Mode::empty(), RESOLVE) {
            Ok(fd) => Dir { fd }.remove_file(name),
            Err(Errno::NOENT) => Ok(()),
            Err(error) => Err(format!("{child}: {error}")),
        }
    }
}

fn apply<Fd: AsFd>(fd: Fd, mode: u32, owner: Option<(u32, u32)>) -> Result<(), String> {
    if let Some((uid, gid)) = owner {
        fchown(&fd, Some(Uid::from_raw(uid)), Some(Gid::from_raw(gid)))
            .map_err(|error| format!("chown: {error}"))?;
    }
    fchmod(&fd, Mode::from_raw_mode(mode)).map_err(|error| format!("chmod: {error}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn temp(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("r3panel-safe-fs-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn child_and_file_symlinks_are_rejected() {
        let root = temp("symlinks");
        let anchor = Dir::open(&root).unwrap();
        let target = root.join("target");
        std::fs::write(&target, b"unchanged").unwrap();
        symlink(&target, root.join("ready")).unwrap();
        assert!(anchor.write("ready", b"overwritten", 0o644, None).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"unchanged");

        std::fs::create_dir(root.join("real")).unwrap();
        symlink(root.join("real"), root.join("link")).unwrap();
        assert!(anchor.child("link").is_err());
        assert!(anchor.ensure_child("link", 0o750, None).is_err());
        let ready = root.join("nested/ready");
        std::fs::create_dir_all(root.join("nested")).unwrap();
        std::fs::write(&ready, b"unchanged").unwrap();
        symlink(root.join("nested"), root.join("nested-link")).unwrap();
        assert!(anchor.remove_in_child("nested-link", "ready").is_err());
        assert_eq!(std::fs::read(&ready).unwrap(), b"unchanged");
    }

    #[test]
    fn anchored_directories_and_files_are_created() {
        let root = temp("create");
        let anchor = Dir::open(&root).unwrap();
        let child = anchor.ensure_child("30000", 0o750, None).unwrap();
        child.write("ready", b"", 0o644, None).unwrap();
        assert!(root.join("30000/ready").exists());
        assert_eq!(
            std::fs::metadata(root.join("30000"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o750
        );
    }
}
