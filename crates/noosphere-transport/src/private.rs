//! Files Noosphere writes hold message text, plans, keys and tokens, so only
//! their owner may read them, whatever the person's umask.

use std::path::Path;

/// Makes every file this process creates from now on `0600` and every folder
/// `0700`. Call it first thing in a binary; `noosphere upgrade`, which
/// installs programs for others to run, does not.
pub fn keep_new_files_private() {
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
}

/// Takes group and other access away from a file or folder that already
/// exists, as one written by an older release may. Missing paths are fine.
pub fn make_private(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    let mode = meta.permissions().mode();
    if mode & 0o077 != 0 {
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode & !0o077));
    }
}

/// Makes `dir`, and any missing parent, a folder only its owner can enter,
/// and checks that it is one: a real folder, not a symlink, owned by this
/// user. One the user owns that others may read is tightened. An error
/// says what is wrong, so another local user cannot plant the folder in a
/// shared temp directory and have files read from or written to it.
pub fn private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let meta = std::fs::symlink_metadata(dir)?;
    let refuse = |why: &str| {
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!(
                "{} {why}, so another local user could plant files in it; set \
                 $XDG_RUNTIME_DIR to a private folder",
                dir.display()
            ),
        ))
    };
    if meta.file_type().is_symlink() {
        return refuse("is a symlink");
    }
    if !meta.is_dir() {
        return refuse("is not a folder");
    }
    if meta.uid() != rustix::process::getuid().as_raw() {
        return refuse("is owned by another user");
    }
    if meta.mode() & 0o077 != 0 {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(meta.mode() & 0o700))?;
    }
    Ok(())
}

/// Checks that only this user could have written the file at `path`, as
/// one read for settings or commands to run must be: it is owned by this
/// user (or root), not writable by others, and writable by its group only
/// when that is the user's own primary group (as under a `002` umask with a
/// group per user). Says why not otherwise.
pub fn written_only_by_me(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let uid = meta.uid();
    if uid != rustix::process::getuid().as_raw() && uid != 0 {
        return Err("it is owned by another user".into());
    }
    let mode = meta.mode();
    if mode & 0o002 != 0 || (mode & 0o020 != 0 && meta.gid() != rustix::process::getgid().as_raw())
    {
        return Err("other users can write to it".into());
    }
    Ok(())
}

/// Opens `path` for writing, emptied, as a file only its owner can read,
/// whatever the umask. A file that already exists and is readable by others
/// is made private first.
pub fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    open_private(path, &mut options)
}

/// Opens `path` to append to, creating it if missing, as a file only its
/// owner can read, whatever the umask.
pub fn append_private(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    open_private(path, &mut options)
}

/// Writes `contents` to `path` as [`create_private`] opens it.
pub fn write_private(path: &Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    use std::io::Write;
    create_private(path)?.write_all(contents.as_ref())
}

fn open_private(path: &Path, options: &mut std::fs::OpenOptions) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let file = options.mode(0o600).open(path)?;
    let mode = file.metadata()?.permissions().mode();
    if mode & 0o077 != 0 {
        file.set_permissions(std::fs::Permissions::from_mode(mode & !0o077))?;
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn an_old_readable_file_is_made_private() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("messages.jsonl");
        std::fs::write(&f, "{}").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        make_private(&f);
        assert_eq!(
            std::fs::metadata(&f).unwrap().permissions().mode() & 0o777,
            0o600
        );
        make_private(&dir.path().join("missing"));
    }

    #[test]
    fn a_private_dir_is_made_and_checked() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("a/b");
        private_dir(&dir).unwrap();
        assert_eq!(mode(&dir), 0o700);
        // One of the user's own that others may read is tightened.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
        private_dir(&dir).unwrap();
        assert_eq!(mode(&dir), 0o700);
        // A symlink, even to a private folder, is refused.
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        let err = private_dir(&link).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        // So is a file.
        let file = tmp.path().join("file");
        std::fs::write(&file, "").unwrap();
        assert!(private_dir(&file).is_err());
        // And one owned by another user: `/` is root's.
        if rustix::process::getuid().as_raw() != 0 {
            let err = private_dir(Path::new("/")).unwrap_err();
            assert!(err.to_string().contains("another user"), "{err}");
        }
    }

    #[test]
    fn a_file_others_can_write_is_not_trusted() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("config.json");
        std::fs::write(&f, "{}").unwrap();
        for (m, ok) in [(0o600, true), (0o644, true), (0o664, true), (0o666, false)] {
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(m)).unwrap();
            assert_eq!(written_only_by_me(&f).is_ok(), ok, "{m:o}");
        }
    }

    fn mode(p: &Path) -> u32 {
        std::fs::metadata(p).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn helpers_create_private_files_whatever_the_umask() {
        // The umask is process-wide; 022 is what a program embedding the
        // node without `keep_new_files_private` would have.
        let old = rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o022));
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c) = (
            dir.path().join("a"),
            dir.path().join("b"),
            dir.path().join("c"),
        );
        create_private(&a).unwrap();
        append_private(&b).unwrap();
        write_private(&c, "x").unwrap();
        // An existing file readable by others is tightened too.
        std::fs::set_permissions(&c, std::fs::Permissions::from_mode(0o644)).unwrap();
        append_private(&c).unwrap();
        rustix::process::umask(old);
        for p in [&a, &b, &c] {
            assert_eq!(mode(p), 0o600, "{}", p.display());
        }
    }
}
