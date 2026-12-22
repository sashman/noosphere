//! One node per state folder. A node holds an exclusive lock on a file in
//! its state folder while it runs, so a second node started on the same key
//! and state, such as a new pod while the old one is still stopping, cannot
//! write the same files at the same time.

use std::fs::File;
use std::path::Path;

/// The held lock; it is released when this is dropped or the process ends,
/// however it ends.
#[derive(Debug)]
pub struct StateLock {
    _file: File,
}

/// Takes the lock at `path`, making the file if needed. `Ok(None)`: another
/// process holds it.
pub fn try_lock(path: &Path) -> std::io::Result<Option<StateLock>> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    match rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(Some(StateLock { _file: file })),
        Err(rustix::io::Errno::WOULDBLOCK) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_holder_is_refused_until_the_first_lets_go() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("node-key.lock");
        let first = try_lock(&path).unwrap().expect("the first takes it");
        assert!(try_lock(&path).unwrap().is_none(), "the second must wait");
        drop(first);
        assert!(try_lock(&path).unwrap().is_some(), "free again");
    }
}
