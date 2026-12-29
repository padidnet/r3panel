//! No-follow, directory-relative filesystem operations for the root helper.
//!
//! A privileged process must never follow a path component controlled by the
//! panel or a tenant. Every operation here starts from an opened directory and
//! uses `openat2` with `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS`.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use rustix::fs::{
    fchmod, fchown, fstat, mkdirat, open, openat2, renameat, unlinkat, AtFlags, FileType, Gid,
    Mode, OFlags, RawDir, ResolveFlags, Uid, CWD,
};
use rustix::io::Errno;

const OPEN_DIR: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::CLOEXEC);
const OPEN_FILE: OFlags = OFlags::WRONLY
    .union(OFlags::CREATE)
    .union(OFlags::TRUNC)
    .union(OFlags::CLOEXEC);
const OPEN_CREATE: OFlags = OFlags::WRONLY.union(OFlags::CREATE).union(OFlags::CLOEXEC);
const OPEN_READ: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NONBLOCK);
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

    /// Create a child file if missing and apply exact mode/ownership without
    /// truncating or following symlinks.
    pub fn ensure_file(
        &self,
        name: &str,
        mode: u32,
        owner: Option<(u32, u32)>,
    ) -> Result<(), String> {
        let fd = openat2(
            &self.fd,
            name,
            OPEN_CREATE,
            Mode::from_raw_mode(mode),
            RESOLVE,
        )
        .map_err(|error| format!("{name}: {error}"))?;
        apply(&fd, mode, owner)?;
        Ok(())
    }

    /// Atomically replace a child file through a temporary name without
    /// following symlinks.
    pub fn write_atomic(
        &self,
        name: &str,
        temporary: &str,
        bytes: &[u8],
        mode: u32,
        owner: Option<(u32, u32)>,
    ) -> Result<(), String> {
        let _ = self.remove_file(temporary);
        self.write(temporary, bytes, mode, owner)?;
        self.rename(temporary, name)
    }

    /// Copy a regular child from another anchored directory into a child of
    /// this directory without following symlinks. Returns bytes copied.
    pub fn copy_from(
        &self,
        source: &Dir,
        source_name: &str,
        dest_name: &str,
        mode: u32,
        owner: Option<(u32, u32)>,
    ) -> Result<u64, String> {
        let src_fd = openat2(&source.fd, source_name, OPEN_READ, Mode::empty(), RESOLVE)
            .map_err(|error| format!("{source_name}: {error}"))?;
        let mut input = File::from(src_fd);
        let metadata = input
            .metadata()
            .map_err(|error| format!("{source_name}: {error}"))?;
        if !metadata.is_file() {
            return Err(format!("{source_name}: not a regular file"));
        }
        let _ = self.remove_file(dest_name);
        let dst_fd = openat2(
            &self.fd,
            dest_name,
            OPEN_FILE,
            Mode::from_raw_mode(mode),
            RESOLVE,
        )
        .map_err(|error| format!("{dest_name}: {error}"))?;
        let mut output = File::from(dst_fd);
        let copied = std::io::copy(&mut input, &mut output)
            .map_err(|error| format!("{dest_name}: {error}"))?;
        output
            .flush()
            .map_err(|error| format!("{dest_name}: {error}"))?;
        apply(&output, mode, owner)?;
        Ok(copied)
    }

    /// Read the newest `max_bytes` of a regular child file without following
    /// symlinks. Missing files return `None`.
    pub fn read_tail(&self, name: &str, max_bytes: u64) -> Result<Option<Vec<u8>>, String> {
        let fd = match openat2(&self.fd, name, OPEN_READ, Mode::empty(), RESOLVE) {
            Ok(fd) => fd,
            Err(Errno::NOENT) => return Ok(None),
            Err(error) => return Err(format!("{name}: {error}")),
        };
        let mut file = File::from(fd);
        let metadata = file
            .metadata()
            .map_err(|error| format!("{name}: {error}"))?;
        if !metadata.is_file() {
            return Err(format!("{name}: not a regular file"));
        }
        let length = metadata.len();
        if length > max_bytes {
            file.seek(SeekFrom::Start(length - max_bytes))
                .map_err(|error| format!("{name}: {error}"))?;
        }
        let mut bytes = Vec::new();
        file.take(max_bytes)
            .read_to_end(&mut bytes)
            .map_err(|error| format!("{name}: {error}"))?;
        Ok(Some(bytes))
    }

    /// Read a regular child file owned by `uid` without following symlinks.
    pub fn read_optional_owned(
        &self,
        name: &str,
        limit: usize,
        uid: u32,
    ) -> Result<Option<Vec<u8>>, String> {
        let fd = match openat2(&self.fd, name, OPEN_READ, Mode::empty(), RESOLVE) {
            Ok(fd) => fd,
            Err(Errno::NOENT) => return Ok(None),
            Err(error) => return Err(format!("{name}: {error}")),
        };
        let file = File::from(fd);
        let metadata = file
            .metadata()
            .map_err(|error| format!("{name}: {error}"))?;
        if !metadata.is_file() || metadata.uid() != uid {
            return Err(format!("{name}: must be a regular file owned by the user"));
        }
        let mut bytes = Vec::new();
        (&file)
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| format!("{name}: {error}"))?;
        if bytes.len() > limit {
            return Err(format!("{name}: file is too large"));
        }
        Ok(Some(bytes))
    }

    /// Read a regular child file without following symlinks.
    ///
    /// Missing files return `None`; files larger than `limit` are an error.
    pub fn read_optional(&self, name: &str, limit: usize) -> Result<Option<Vec<u8>>, String> {
        let fd = match openat2(&self.fd, name, OPEN_READ, Mode::empty(), RESOLVE) {
            Ok(fd) => fd,
            Err(Errno::NOENT) => return Ok(None),
            Err(error) => return Err(format!("{name}: {error}")),
        };
        let file = File::from(fd);
        let metadata = file
            .metadata()
            .map_err(|error| format!("{name}: {error}"))?;
        if !metadata.is_file() {
            return Err(format!("{name}: not a regular file"));
        }
        let mut bytes = Vec::new();
        (&file)
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| format!("{name}: {error}"))?;
        if bytes.len() > limit {
            return Err(format!("{name}: file is too large"));
        }
        Ok(Some(bytes))
    }

    /// Whether any child entry exists (regular file, directory or other),
    /// without following symlinks.
    pub fn exists(&self, name: &str) -> Result<bool, String> {
        match openat2(&self.fd, name, OPEN_READ, Mode::empty(), RESOLVE) {
            Ok(_) => Ok(true),
            Err(Errno::NOENT) => Ok(false),
            Err(error) => Err(format!("{name}: {error}")),
        }
    }

    /// Validate a child owned by `uid` and return whether it is a directory.
    pub fn stat_owned(&self, name: &str, uid: u32) -> Result<bool, String> {
        let fd = openat2(&self.fd, name, OPEN_READ, Mode::empty(), RESOLVE)
            .map_err(|error| format!("{name}: {error}"))?;
        let file = File::from(fd);
        let metadata = file
            .metadata()
            .map_err(|error| format!("{name}: {error}"))?;
        if metadata.uid() != uid || !(metadata.is_file() || metadata.is_dir()) {
            return Err(format!(
                "{name}: must be a regular file or directory owned by the user"
            ));
        }
        Ok(metadata.is_dir())
    }

    /// Change the mode of a regular child file or directory owned by `uid`
    /// without following symlinks.
    pub fn chmod_owned(&self, name: &str, mode: u32, uid: u32) -> Result<(), String> {
        let fd = openat2(&self.fd, name, OPEN_READ, Mode::empty(), RESOLVE)
            .map_err(|error| format!("{name}: {error}"))?;
        let metadata = fstat(&fd).map_err(|error| format!("{name}: {error}"))?;
        if metadata.st_uid != uid
            || !(metadata.st_mode & 0o170000 == 0o100000 || metadata.st_mode & 0o170000 == 0o040000)
        {
            return Err(format!(
                "{name}: must be a regular file or directory owned by the user"
            ));
        }
        fchmod(&fd, Mode::from_raw_mode(mode)).map_err(|error| format!("{name}: {error}"))
    }

    /// Whether a child is an existing regular file, without following symlinks.
    pub fn file_exists(&self, name: &str) -> Result<bool, String> {
        let fd = match openat2(&self.fd, name, OPEN_READ, Mode::empty(), RESOLVE) {
            Ok(fd) => fd,
            Err(Errno::NOENT) => return Ok(false),
            Err(error) => return Err(format!("{name}: {error}")),
        };
        let file = File::from(fd);
        let metadata = file
            .metadata()
            .map_err(|error| format!("{name}: {error}"))?;
        Ok(metadata.is_file())
    }

    /// Atomically rename a child without following symlinks.
    pub fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        renameat(&self.fd, from, &self.fd, to).map_err(|error| format!("{from} -> {to}: {error}"))
    }

    /// Names of direct children in this directory.
    pub fn entry_names(&self) -> Result<Vec<String>, String> {
        let mut names = Vec::new();
        let mut buffer = vec![std::mem::MaybeUninit::uninit(); 8192];
        let mut entries = RawDir::new(&self.fd, buffer.as_mut_slice());
        while let Some(entry) = entries.next() {
            let entry = entry.map_err(|error| format!("readdir: {error}"))?;
            let name = entry.file_name();
            let bytes = name.to_bytes();
            if bytes == b"." || bytes == b".." {
                continue;
            }
            if let Ok(text) = std::str::from_utf8(bytes) {
                names.push(text.to_string());
            }
        }
        names.sort();
        Ok(names)
    }

    /// Read a regular private child file without following symlinks.
    pub fn read_private(&self, name: &str, limit: usize) -> Result<Option<Vec<u8>>, String> {
        let fd = match openat2(&self.fd, name, OPEN_READ, Mode::empty(), RESOLVE) {
            Ok(fd) => fd,
            Err(Errno::NOENT) => return Ok(None),
            Err(error) => return Err(format!("{name}: {error}")),
        };
        let file = File::from(fd);
        let metadata = file
            .metadata()
            .map_err(|error| format!("{name}: {error}"))?;
        if !metadata.is_file() || metadata.permissions().mode() & 0o077 != 0 {
            return Err(format!("{name}: secret file must be regular and mode 0600"));
        }
        let mut bytes = Vec::new();
        (&file)
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| format!("{name}: {error}"))?;
        if bytes.len() > limit {
            return Err(format!("{name}: secret file is too large"));
        }
        Ok(Some(bytes))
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

    /// Remove a child directory recursively without following symlinks.
    ///
    /// A missing child is success. A child symlink or regular file is unlinked
    /// without being dereferenced.
    pub fn remove_tree(&self, name: &str) -> Result<(), String> {
        match openat2(&self.fd, name, OPEN_DIR, Mode::empty(), RESOLVE) {
            Ok(fd) => {
                let child = Dir { fd };
                child.remove_contents()?;
                unlinkat(&self.fd, name, AtFlags::REMOVEDIR)
                    .map_err(|error| format!("{name}: {error}"))
            }
            Err(Errno::NOENT) => Ok(()),
            Err(Errno::LOOP) | Err(Errno::NOTDIR) => self.remove_file(name),
            Err(error) => Err(format!("{name}: {error}")),
        }
    }

    fn remove_contents(&self) -> Result<(), String> {
        let mut buffer = vec![std::mem::MaybeUninit::uninit(); 8192];
        let mut entries = RawDir::new(&self.fd, buffer.as_mut_slice());
        while let Some(entry) = entries.next() {
            let entry = entry.map_err(|error| format!("readdir: {error}"))?;
            let name = entry.file_name();
            if name.to_bytes() == b"." || name.to_bytes() == b".." {
                continue;
            }
            match entry.file_type() {
                FileType::Directory | FileType::Unknown => {
                    match openat2(&self.fd, name, OPEN_DIR, Mode::empty(), RESOLVE) {
                        Ok(fd) => {
                            let child = Dir { fd };
                            child.remove_contents()?;
                            unlinkat(&self.fd, name, AtFlags::REMOVEDIR)
                                .map_err(|error| format!("{name:?}: {error}"))?;
                        }
                        Err(_) => {
                            unlinkat(&self.fd, name, AtFlags::empty())
                                .map_err(|error| format!("{name:?}: {error}"))?;
                        }
                    }
                }
                _ => {
                    unlinkat(&self.fd, name, AtFlags::empty())
                        .map_err(|error| format!("{name:?}: {error}"))?;
                }
            }
        }
        Ok(())
    }
}

/// Fail early on kernels without `openat2` (Linux < 5.6).
pub fn require_supported() -> Result<(), String> {
    openat2(CWD, ".", OPEN_DIR, Mode::empty(), RESOLVE)
        .map(|_| ())
        .map_err(|error| format!("helper requires Linux 5.6+ (openat2): {error}"))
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
    fn remove_tree_does_not_follow_nested_or_top_level_symlinks() {
        let root = temp("remove-tree");
        let anchor = Dir::open(&root).unwrap();
        let tree = anchor.ensure_child("30000", 0o750, None).unwrap();
        tree.ensure_child("nested", 0o750, None).unwrap();
        tree.write("nested/file", b"x", 0o600, None).unwrap();
        let outside = root.join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("keep"), b"keep").unwrap();
        symlink(&outside, root.join("30000/nested-link")).unwrap();
        anchor.remove_tree("30000").unwrap();
        assert!(!root.join("30000").exists());
        assert_eq!(std::fs::read(outside.join("keep")).unwrap(), b"keep");

        symlink(&outside, root.join("top-link")).unwrap();
        anchor.remove_tree("top-link").unwrap();
        assert!(!root.join("top-link").exists());
        assert_eq!(std::fs::read(outside.join("keep")).unwrap(), b"keep");
    }

    #[test]
    fn private_file_read_and_listing_are_no_follow() {
        let root = temp("read");
        let anchor = Dir::open(&root).unwrap();
        anchor.write("30000", b"secret", 0o600, None).unwrap();
        let names = anchor.entry_names().unwrap();
        assert_eq!(names, vec!["30000".to_string()]);
        assert_eq!(
            anchor.read_private("30000", 64).unwrap().unwrap(),
            b"secret"
        );
        assert!(anchor.read_private("30000", 2).is_err());
        std::fs::set_permissions(root.join("30000"), std::fs::Permissions::from_mode(0o644))
            .unwrap();
        assert!(anchor.read_private("30000", 64).is_err());
        let outside = root.join("outside");
        std::fs::write(&outside, b"outside").unwrap();
        symlink(&outside, root.join("30001")).unwrap();
        assert!(anchor.read_private("30001", 64).is_err());
    }

    #[test]
    fn openat2_is_available() {
        require_supported().unwrap();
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

    #[test]
    fn optional_read_and_rename_are_anchored() {
        let root = temp("read-rename");
        let anchor = Dir::open(&root).unwrap();
        assert_eq!(anchor.read_optional("missing", 64).unwrap(), None);
        anchor.write("one.tmp", b"first", 0o644, None).unwrap();
        assert_eq!(
            anchor.read_optional("one.tmp", 64).unwrap().unwrap(),
            b"first"
        );
        assert!(anchor.read_optional("one.tmp", 4).is_err());
        anchor.rename("one.tmp", "one").unwrap();
        assert!(!root.join("one.tmp").exists());
        assert_eq!(std::fs::read(root.join("one")).unwrap(), b"first");
        let outside = root.join("outside");
        std::fs::write(&outside, b"outside").unwrap();
        symlink(&outside, root.join("linked")).unwrap();
        assert!(anchor.read_optional("linked", 64).is_err());
        // renameat replaces the symlink itself without following the target.
        anchor.rename("linked", "renamed").unwrap();
        assert!(!root.join("linked").exists());
        assert!(root
            .join("renamed")
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(std::fs::read(&outside).unwrap(), b"outside");
    }

    #[test]
    fn ensure_file_atomic_write_and_read_tail_are_no_follow() {
        let root = temp("tail");
        let anchor = Dir::open(&root).unwrap();
        let child = anchor.ensure_child("30000", 0o711, None).unwrap();
        child.ensure_file("bot.log", 0o600, None).unwrap();
        std::fs::write(root.join("30000/bot.log"), b"line-1\nline-2\n").unwrap();
        assert_eq!(
            child.read_tail("bot.log", 7).unwrap().unwrap(),
            b"line-2\n".to_vec()
        );
        child
            .write_atomic("env", "env.tmp", b"SECRET=1\n", 0o600, None)
            .unwrap();
        assert_eq!(
            std::fs::read(root.join("30000/env")).unwrap(),
            b"SECRET=1\n"
        );
        let outside = root.join("outside.log");
        std::fs::write(&outside, b"unchanged").unwrap();
        symlink(&outside, root.join("30000/evil.log")).unwrap();
        assert!(child.ensure_file("evil.log", 0o600, None).is_err());
        assert!(child.read_tail("evil.log", 64).is_err());
        assert_eq!(std::fs::read(&outside).unwrap(), b"unchanged");
        child
            .write_atomic("evil.log", "evil.tmp", b"safe", 0o600, None)
            .unwrap();
        assert_eq!(std::fs::read(root.join("30000/evil.log")).unwrap(), b"safe");
        assert_eq!(std::fs::read(&outside).unwrap(), b"unchanged");
        let dest_dir = root.join("dest");
        std::fs::create_dir(&dest_dir).unwrap();
        let dest = Dir::open(&dest_dir).unwrap();
        let copied = dest
            .copy_from(&child, "bot.log", "copy.log", 0o600, None)
            .unwrap();
        assert_eq!(copied, 14);
        assert_eq!(
            std::fs::read(dest_dir.join("copy.log")).unwrap(),
            b"line-1\nline-2\n"
        );
        std::fs::remove_file(root.join("30000/bot.log")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("30000/bot.log")).unwrap();
        assert!(dest
            .copy_from(&child, "bot.log", "copy2.log", 0o600, None)
            .is_err());
        assert_eq!(std::fs::read(&outside).unwrap(), b"unchanged");
    }
}
