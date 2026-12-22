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
}
