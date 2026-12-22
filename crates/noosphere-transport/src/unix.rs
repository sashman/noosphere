//! Unix domain socket transport, for a node and clients on one machine.
//!
//! The socket lives in a directory only the user can enter, and the socket
//! file itself is readable and writable only by the user. On one machine
//! that is the whole access control for now. Both ends check the directory
//! first (see `check_socket_dir`), so another local user cannot plant the
//! fallback folder in the shared temp directory and listen there first.

use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use tokio::net::{UnixListener, UnixStream};

use crate::{Acceptor, Dialer};

/// Where the node's socket is, unless configured otherwise:
/// `$NOOSPHERE_SOCKET`, else `node.sock` in [`runtime_dir`].
pub fn default_socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("NOOSPHERE_SOCKET") {
        return PathBuf::from(p);
    }
    runtime_dir().join("node.sock")
}

/// The user's folder for the socket and what hooks keep between runs:
/// `$XDG_RUNTIME_DIR/noosphere`, else `<temp dir>/noosphere-$USER`.
pub fn runtime_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        return Path::new(&dir).join("noosphere");
    }
    fallback_dir()
}

#[derive(Debug, Clone)]
pub struct UnixDialer {
    path: PathBuf,
}

impl UnixDialer {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Dialer for UnixDialer {
    type Stream = UnixStream;

    async fn dial(&self) -> io::Result<UnixStream> {
        if let Some(dir) = self.path.parent() {
            check_socket_dir(dir, false)?;
        }
        check_socket_file(&self.path)?;
        UnixStream::connect(&self.path).await
    }
}

/// Listens on a socket file and removes it when dropped.
#[derive(Debug)]
pub struct UnixAcceptor {
    listener: UnixListener,
    path: PathBuf,
}

impl UnixAcceptor {
    /// Binds the socket, creating its directory with owner-only access.
    /// A leftover socket file from a node that is no longer running is
    /// replaced; one that a live node is listening on is an error.
    pub async fn bind(path: impl Into<PathBuf>) -> io::Result<Self> {
        let path = path.into();
        if let Some(dir) = path.parent() {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)?;
            check_socket_dir(dir, true)?;
        }
        if std::fs::symlink_metadata(&path).is_ok() {
            check_socket_file(&path)?;
            if UnixStream::connect(&path).await.is_ok() {
                return Err(io::Error::new(
                    io::ErrorKind::AddrInUse,
                    format!("a node is already listening on {}", path.display()),
                ));
            }
            std::fs::remove_file(&path)?;
        }
        let listener = UnixListener::bind(&path)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        Ok(Self { listener, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Refuses a socket directory another local user could have planted.
/// The folder Noosphere picks itself in the shared temp directory,
/// `<temp dir>/noosphere-$USER`, must be a real folder owned by the user
/// that nobody else can enter (`bind` tightens one the user owns). A folder
/// given explicitly (`--socket`, `$NOOSPHERE_SOCKET`) or under
/// `$XDG_RUNTIME_DIR` is the person's or the platform's choice, such as a
/// container volume owned by root and shared by group: only a symlink in
/// its place is refused. A missing directory is left for the connect to
/// report.
fn check_socket_dir(dir: &Path, binding: bool) -> io::Result<()> {
    check_dir(dir, binding, dir == fallback_dir())
}

fn check_dir(dir: &Path, binding: bool, strict: bool) -> io::Result<()> {
    // An empty parent is the current directory, as `node.sock` alone means.
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let meta = match std::fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if meta.file_type().is_symlink() {
        return Err(unsafe_place(dir, "is a symlink"));
    }
    if !meta.is_dir() {
        return Err(unsafe_place(dir, "is not a directory"));
    }
    if !strict {
        return Ok(());
    }
    if meta.uid() != rustix::process::getuid().as_raw() {
        return Err(unsafe_place(dir, "is owned by another user"));
    }
    if meta.mode() & 0o077 != 0 {
        if !binding {
            return Err(unsafe_place(dir, "can be entered by other users"));
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(meta.mode() & 0o700))?;
    }
    Ok(())
}

/// Refuses a socket file that is a symlink or belongs to another user.
fn check_socket_file(path: &Path) -> io::Result<()> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if !meta.file_type().is_socket() && !meta.is_file() {
        return Err(unsafe_place(path, "is not a socket"));
    }
    if !owned_by_me_or_root(&meta) {
        return Err(unsafe_place(path, "is owned by another user"));
    }
    Ok(())
}

fn fallback_dir() -> PathBuf {
    let user = std::env::var("USER").unwrap_or_else(|_| "user".into());
    std::env::temp_dir().join(format!("noosphere-{user}"))
}

fn owned_by_me_or_root(meta: &std::fs::Metadata) -> bool {
    meta.uid() == rustix::process::getuid().as_raw() || meta.uid() == 0
}

fn unsafe_place(path: &Path, why: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!(
            "{} {why}, so another local user could listen in it; refusing to use it. \
             Set $XDG_RUNTIME_DIR to a private folder, or pass a socket path \
             with --socket",
            path.display()
        ),
    )
}

impl Acceptor for UnixAcceptor {
    type Stream = UnixStream;

    async fn accept(&mut self) -> io::Result<UnixStream> {
        let (stream, _) = self.listener.accept().await?;
        Ok(stream)
    }
}

impl Drop for UnixAcceptor {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn private_dir(parent: &Path, name: &str, mode: u32) -> PathBuf {
        let dir = parent.join(name);
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode)).unwrap();
        dir
    }

    #[tokio::test]
    async fn a_private_directory_works() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = private_dir(tmp.path(), "ok", 0o700);
        let sock = dir.join("node.sock");
        let _acceptor = UnixAcceptor::bind(&sock).await.unwrap();
        UnixDialer::new(&sock).dial().await.unwrap();
        // A directory bind creates itself is private too.
        let fresh = tmp.path().join("new/node.sock");
        let _second = UnixAcceptor::bind(&fresh).await.unwrap();
        let mode = std::fs::metadata(tmp.path().join("new")).unwrap().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn the_fallback_folder_must_be_private_and_the_users_own() {
        let tmp = tempfile::tempdir().unwrap();
        let open = private_dir(tmp.path(), "open", 0o755);
        let err = check_dir(&open, false, true).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert!(err.to_string().contains("XDG_RUNTIME_DIR"), "{err}");
        // Binding tightens one the user owns.
        check_dir(&open, true, true).unwrap();
        assert_eq!(std::fs::metadata(&open).unwrap().mode() & 0o777, 0o700);
        check_dir(&open, false, true).unwrap();
        // One another user owns is refused (`/` is root's).
        if std::fs::metadata("/").unwrap().uid() != std::fs::metadata(&open).unwrap().uid() {
            let err = check_dir(Path::new("/"), true, true).unwrap_err();
            assert!(err.to_string().contains("another user"), "{err}");
        }
    }

    #[tokio::test]
    async fn an_explicit_shared_folder_is_accepted() {
        // A container volume: group- or world-writable, chosen on purpose
        // with --socket or $NOOSPHERE_SOCKET.
        let tmp = tempfile::tempdir().unwrap();
        let dir = private_dir(tmp.path(), "volume", 0o777);
        let sock = dir.join("node.sock");
        let _acceptor = UnixAcceptor::bind(&sock).await.unwrap();
        UnixDialer::new(&sock).dial().await.unwrap();
    }

    #[tokio::test]
    async fn a_symlinked_directory_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let real = private_dir(tmp.path(), "real", 0o700);
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let err = UnixAcceptor::bind(link.join("node.sock"))
            .await
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);

        let _acceptor = UnixAcceptor::bind(real.join("node.sock")).await.unwrap();
        let err = UnixDialer::new(link.join("node.sock"))
            .dial()
            .await
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    }

    #[tokio::test]
    async fn a_symlinked_socket_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let a = private_dir(tmp.path(), "a", 0o700);
        let _acceptor = UnixAcceptor::bind(a.join("node.sock")).await.unwrap();
        let b = private_dir(tmp.path(), "b", 0o700);
        std::os::unix::fs::symlink(a.join("node.sock"), b.join("node.sock")).unwrap();
        let err = UnixDialer::new(b.join("node.sock"))
            .dial()
            .await
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    }

    #[tokio::test]
    async fn a_missing_socket_is_still_not_found() {
        let tmp = tempfile::tempdir().unwrap();
        let err = UnixDialer::new(tmp.path().join("gone/node.sock"))
            .dial()
            .await
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }
}
