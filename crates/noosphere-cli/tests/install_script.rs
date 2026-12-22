//! install.sh and scripts/release.sh, run as people run them: against a
//! release served on this machine, into scratch folders.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The archive name install.sh will ask for on this machine.
fn target() -> String {
    let os = match std::env::consts::OS {
        "linux" => "unknown-linux-musl",
        "macos" => "apple-darwin",
        other => panic!("no build for {other}"),
    };
    format!("{}-{os}", std::env::consts::ARCH)
}

/// A release folder `<root>/download/v9.9.9/` with a fake archive and its
/// SHA256SUMS.
fn fake_release(root: &Path) {
    use sha2::{Digest, Sha256};
    let target = target();
    let build = root.join("build");
    let inner = build.join(format!("noosphere-{target}"));
    std::fs::create_dir_all(inner.join("integrations/claude-code")).unwrap();
    for b in ["noosphere", "noosphere-mcp"] {
        let p = inner.join(b);
        std::fs::write(&p, "#!/bin/sh\necho \"noosphere 9.9.9\"\n").unwrap();
        std::fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
    std::fs::write(
        inner.join("integrations/claude-code/setup-project.sh"),
        "#!/bin/sh\n",
    )
    .unwrap();
    let dl = root.join("download/v9.9.9");
    std::fs::create_dir_all(&dl).unwrap();
    let asset = format!("noosphere-{target}.tar.gz");
    assert!(
        Command::new("tar")
            .arg("-czf")
            .arg(dl.join(&asset))
            .arg("-C")
            .arg(&build)
            .arg(format!("noosphere-{target}"))
            .status()
            .unwrap()
            .success()
    );
    let sum: String = Sha256::digest(std::fs::read(dl.join(&asset)).unwrap())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    std::fs::write(dl.join("SHA256SUMS"), format!("{sum}  {asset}\n")).unwrap();
}

/// Serves `root` over plain http on loopback; returns its URL.
fn serve(root: PathBuf) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader, Write};
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
                    break;
                }
            }
            let file = root.join(path.trim_start_matches('/'));
            let mut out = &stream;
            match std::fs::read(&file) {
                Ok(body) if !path.contains("..") => {
                    let _ = write!(
                        out,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = out.write_all(&body);
                }
                _ => {
                    let _ = write!(
                        out,
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                }
            }
        }
    });
    format!("http://127.0.0.1:{}", addr.port())
}

fn install(scratch: &Path, share: &Path, from: &str, extra: &[&str]) -> Output {
    Command::new("sh")
        .arg(repo().join("install.sh"))
        .args([
            "--version",
            "9.9.9",
            "--attestation",
            "skip",
            "--from",
            from,
        ])
        .arg("--bin-dir")
        .arg(scratch.join("bin"))
        .arg("--share-dir")
        .arg(share)
        .args(extra)
        .env("HOME", scratch)
        .env_remove("NOOSPHERE_RELEASES_URL")
        .env_remove("NOOSPHERE_BIN_DIR")
        .env_remove("NOOSPHERE_SHARE_DIR")
        .output()
        .unwrap()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn plain_http_to_another_host_is_refused() {
    let scratch = tempfile::tempdir().unwrap();
    let share = scratch.path().join("share");
    for from in [
        "http://example.com/releases",
        "ftp://example.com/releases",
        "http://127.evil.com/releases",
        "http://127.0.0.1.nip.io/releases",
        "http://127.0.0.1@example.com/releases",
    ] {
        let o = install(scratch.path(), &share, from, &[]);
        assert!(!o.status.success(), "{from} was accepted");
        assert!(stderr(&o).contains("--from"), "{}", stderr(&o));
    }
    // Refused before anything is downloaded or written.
    assert!(!scratch.path().join("bin").exists());
    // On this machine, http is allowed; nothing answers on port 1.
    for from in ["http://127.0.0.1:1", "http://127.1.2.3:1/releases"] {
        let o = install(scratch.path(), &share, from, &[]);
        assert!(!o.status.success());
        assert!(stderr(&o).contains("could not download"), "{}", stderr(&o));
    }
}

#[test]
fn installs_from_this_machine_and_leaves_others_folders_alone() {
    let scratch = tempfile::tempdir().unwrap();
    let release = scratch.path().join("release");
    fake_release(&release);
    let from = serve(release);

    // A folder of the person's own that happens to be called integrations.
    let theirs = scratch.path().join("work");
    std::fs::create_dir_all(theirs.join("integrations")).unwrap();
    std::fs::write(theirs.join("integrations/notes.txt"), "mine").unwrap();
    let o = install(scratch.path(), &theirs, &from, &[]);
    assert!(!o.status.success());
    assert!(stderr(&o).contains("left alone"), "{}", stderr(&o));
    assert_eq!(
        std::fs::read_to_string(theirs.join("integrations/notes.txt")).unwrap(),
        "mine"
    );

    // Noosphere's own share folder: installed, then replaced on a second run.
    let share = scratch.path().join("share");
    for _ in 0..2 {
        let o = install(scratch.path(), &share, &from, &[]);
        assert!(o.status.success(), "{}", stderr(&o));
        assert!(
            share
                .join("integrations/claude-code/setup-project.sh")
                .exists()
        );
        assert!(share.join("integrations/.installed-by-noosphere").exists());
        assert!(!share.join(".integrations.new").exists());
    }
    assert!(scratch.path().join("bin/noosphere").exists());
}

#[test]
fn release_help_is_only_the_header() {
    let o = Command::new("sh")
        .arg(repo().join("scripts/release.sh"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(o.status.success());
    let text = String::from_utf8_lossy(&o.stdout);
    let last = text.lines().last().unwrap_or_default();
    assert!(!last.contains("set -eu"), "{text}");
    assert!(text.contains("Refuses unless on main"), "{text}");
    assert!(!text.contains("set -eu"), "{text}");
}
