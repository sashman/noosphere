//! `noosphere upgrade`: installs a release over the running program, with
//! the same checks as install.sh, and moves the running node to it.
//!
//! 1. Finds the release: the latest, or `--version`.
//! 2. Downloads the archive for this machine and the release's SHA256SUMS,
//!    and checks the archive against it.
//! 3. Checks its build provenance with `gh attestation verify` when gh is
//!    signed in (`--attestation`).
//! 4. Puts `noosphere` and `noosphere-mcp` next to this program, each by
//!    copying it beside the old one and renaming it into place, so a
//!    running process keeps its old file; and the setup scripts in the
//!    share folder, as install.sh does.
//! 5. Asks the node on this socket to restart, waits for it to answer on
//!    the new release, and names the other Noosphere processes still
//!    running the old one.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use noosphere_client::{call, connect_anon};
use noosphere_transport::{Request, Response};
use sha2::{Digest, Sha256};

const REPO: &str = "sashman/noosphere";
const BINARIES: [&str; 2] = ["noosphere", "noosphere-mcp"];

#[derive(clap::Args, Debug)]
pub struct Args {
    /// The release to install, such as 0.3.0. Defaults to the latest.
    #[arg(long)]
    version: Option<String>,
    /// Check the build's provenance with `gh attestation verify`: `auto`
    /// when gh is signed in, `require`, or `skip`. The checksum is always
    /// checked.
    #[arg(long, value_enum, default_value = "auto")]
    attestation: Attestation,
    /// After installing, restart the node on this socket (`node`), or
    /// leave running processes alone (`none`).
    #[arg(long, value_enum, default_value = "node")]
    restart: Restart,
    /// Where to put the binaries. Defaults to the folder this program is in.
    #[arg(long)]
    bin_dir: Option<PathBuf>,
    /// Where to put the setup scripts. Defaults to
    /// $XDG_DATA_HOME/noosphere (~/.local/share/noosphere).
    #[arg(long)]
    share_dir: Option<PathBuf>,
    /// The releases page to download from: https, or http only on this
    /// machine (localhost).
    #[arg(long, default_value = "https://github.com/sashman/noosphere/releases")]
    from: String,
    /// Only say which release is installed, which is the latest, and which
    /// the node runs.
    #[arg(long)]
    check: bool,
    /// Upgrade even inside a container (Kubernetes, Docker, Podman), where
    /// the files are replaced when the container next starts from its image:
    /// there, change the image's tag instead.
    #[arg(long)]
    in_container: bool,
}

/// Whether this process runs in a container, where an upgrade belongs in
/// the image.
fn in_container() -> bool {
    std::env::var_os("KUBERNETES_SERVICE_HOST").is_some()
        || std::path::Path::new("/.dockerenv").exists()
        || std::path::Path::new("/run/.containerenv").exists()
}

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum Attestation {
    Auto,
    Require,
    Skip,
}

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum Restart {
    Node,
    None,
}

pub async fn run(args: &Args, socket: PathBuf) -> Result<()> {
    let installed = env!("CARGO_PKG_VERSION");
    if !args.check && !args.in_container && in_container() {
        anyhow::bail!(
            "this runs in a container: change the image's tag to the new release instead \
             (on Kubernetes, `helm upgrade --set image.tag=...`), or pass --in-container to upgrade the files anyway"
        );
    }
    let from = args.from.trim_end_matches('/');
    check_from(from)?;
    let http = reqwest::Client::builder()
        .user_agent(concat!("noosphere-upgrade/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(120))
        // GitHub sends downloads elsewhere; never to plain http.
        .redirect(reqwest::redirect::Policy::custom(|a| {
            if a.url().scheme() != "https" {
                a.error("a redirect away from https")
            } else if a.previous().len() >= 10 {
                a.stop()
            } else {
                a.follow()
            }
        }))
        .build()?;
    let wanted = match &args.version {
        Some(v) => v.trim_start_matches('v').to_owned(),
        None => latest(&http, from).await?,
    };
    let running = node_release(&socket).await;
    if args.check {
        println!("this program: noosphere {installed}");
        println!("latest release: {wanted}");
        match &running {
            Some(r) => println!("node at {}: noosphere {r}", socket.display()),
            None => println!("no node answering at {}", socket.display()),
        }
        return Ok(());
    }

    let bin_dir = bin_dir(args)?;
    let there = installed_in(&bin_dir);
    if there.as_deref() == Some(wanted.as_str()) {
        println!(
            "noosphere {wanted} is already installed in {}.",
            bin_dir.display()
        );
    } else {
        if args.version.is_none() && newer(installed, &wanted) {
            println!(
                "This build ({installed}) is newer than the latest release ({wanted}); nothing to install."
            );
            return Ok(());
        }
        install(args, &http, from, &wanted).await?;
    }

    if args.restart == Restart::None {
        if running.as_deref().is_some_and(|r| r != wanted) {
            println!(
                "The node still runs {}; restart it to move it to {wanted}.",
                running.unwrap_or_default()
            );
        }
    } else {
        match running.as_deref() {
            None => println!("No node is running at {}.", socket.display()),
            Some(r) if r == wanted => println!("The node already runs {wanted}."),
            Some(r) => restart_node(&socket, r, &wanted).await?,
        }
    }
    report_old_processes(&bin_dir);
    Ok(())
}

/// Refuses a releases page the archive and its checksum could both be
/// replaced on the way from: anything but https, except on this machine.
fn check_from(from: &str) -> Result<()> {
    let url = reqwest::Url::parse(from).with_context(|| format!("--from {from} is not a URL"))?;
    let host = url.host_str().unwrap_or_default();
    let local = host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|a| a.is_loopback());
    match url.scheme() {
        "https" => Ok(()),
        "http" if local => Ok(()),
        _ => bail!(
            "--from {from}: the archive and its checksum come from the same place, so it must be https (http only on this machine)"
        ),
    }
}

/// The latest release's version: where `<releases>/latest` leads.
async fn latest(http: &reqwest::Client, from: &str) -> Result<String> {
    let url = format!("{from}/latest");
    let r = http
        .get(&url)
        .send()
        .await
        .with_context(|| format!("asking {url} for the latest release"))?;
    tag_of(r.url().as_str())
        .with_context(|| format!("{url} led to {}, which names no release", r.url()))
}

/// `0.3.0` from a link to a release, `…/releases/tag/v0.3.0`.
fn tag_of(url: &str) -> Option<String> {
    let (_, tag) = url.trim_end_matches('/').rsplit_once("/tag/")?;
    let v = tag.strip_prefix('v')?;
    v.split('.')
        .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .then(|| v.to_owned())
}

/// Whether version `a` is newer than `b`, comparing the numbers of
/// `major.minor.patch`.
fn newer(a: &str, b: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> {
        v.split(['.', '-'])
            .take(3)
            .map(|p| p.parse().unwrap_or(0))
            .collect()
    };
    parse(a) > parse(b)
}

/// The release archive's name for this machine.
fn asset() -> Result<String> {
    let os = match std::env::consts::OS {
        "linux" => "unknown-linux-musl",
        "macos" => "apple-darwin",
        other => bail!("no release build for {other}; build from source (README.md)"),
    };
    let arch = match std::env::consts::ARCH {
        a @ ("x86_64" | "aarch64") => a,
        other => bail!("no release build for {other}; build from source (README.md)"),
    };
    Ok(format!("noosphere-{arch}-{os}.tar.gz"))
}

/// The checksum SHA256SUMS gives for `asset`.
fn sum_for(sums: &str, asset: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut parts = l.split_whitespace();
        let (sum, name) = (parts.next()?, parts.next()?);
        (name.trim_start_matches('*') == asset).then(|| sum.to_ascii_lowercase())
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

async fn download(http: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    let r = http
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .with_context(|| format!("downloading {url}"))?;
    Ok(r.bytes().await?.to_vec())
}

async fn install(args: &Args, http: &reqwest::Client, from: &str, version: &str) -> Result<()> {
    let asset = asset()?;
    let base = format!("{from}/download/v{version}");
    println!("Downloading {asset} (v{version})");
    let archive = download(http, &format!("{base}/{asset}"))
        .await
        .with_context(|| {
            if asset.contains("apple-darwin") {
                "a new release gets its macOS archives a little after the Linux ones; try again in a while"
            } else {
                "the release has no archive for this machine"
            }
        })?;
    let sums = String::from_utf8(download(http, &format!("{base}/SHA256SUMS")).await?)
        .context("SHA256SUMS is not text")?;
    let want =
        sum_for(&sums, &asset).with_context(|| format!("SHA256SUMS has no line for {asset}"))?;
    if sha256_hex(&archive) != want {
        bail!("checksum mismatch for {asset}; not installing");
    }
    println!("Checksum OK");

    let tmp = tempfile::tempdir()?;
    let archive_path = tmp.path().join(&asset);
    std::fs::write(&archive_path, &archive)?;
    attest(args.attestation, &archive_path)?;

    let status = Command::new("tar")
        .arg("-xzf")
        .arg(&archive_path)
        .arg("-C")
        .arg(tmp.path())
        .status()
        .context("running tar")?;
    if !status.success() {
        bail!("could not unpack {asset}");
    }
    let src = tmp.path().join(asset.trim_end_matches(".tar.gz"));
    for b in BINARIES {
        if !src.join(b).is_file() {
            bail!("the archive is missing {b}");
        }
    }
    // The new program must run here before it replaces the old one.
    let said = Command::new(src.join("noosphere"))
        .arg("--version")
        .output()
        .context("running the downloaded noosphere")?;
    let said = String::from_utf8_lossy(&said.stdout);
    if said.split_whitespace().nth(1) != Some(version) {
        bail!(
            "the downloaded noosphere says {:?}, not {version}",
            said.trim()
        );
    }

    let bin_dir = bin_dir(args)?;
    std::fs::create_dir_all(&bin_dir)?;
    for b in BINARIES {
        replace(&src.join(b), &bin_dir.join(b))
            .with_context(|| format!("installing {b} in {}", bin_dir.display()))?;
    }
    let share_dir = args.share_dir.clone().unwrap_or_else(default_share_dir);
    let scripts = src.join("integrations");
    if scripts.is_dir() {
        install_scripts(&scripts, &share_dir)?;
    }
    println!(
        "Installed noosphere {version} to {}; setup scripts in {}",
        bin_dir.display(),
        share_dir.join("integrations").display()
    );
    Ok(())
}

/// The release of the noosphere in `bin_dir`, if there is one that runs.
fn installed_in(bin_dir: &Path) -> Option<String> {
    let out = Command::new(bin_dir.join("noosphere"))
        .arg("--version")
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .nth(1)
        .map(str::to_owned)
}

/// Where the binaries go: --bin-dir, or the folder this program is in.
fn bin_dir(args: &Args) -> Result<PathBuf> {
    Ok(match &args.bin_dir {
        Some(d) => d.clone(),
        None => std::env::current_exe()?
            .parent()
            .context("this program has no folder")?
            .to_owned(),
    })
}

fn attest(mode: Attestation, archive: &Path) -> Result<()> {
    if mode == Attestation::Skip {
        return Ok(());
    }
    let signed_in = Command::new("gh")
        .args(["auth", "status"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !signed_in {
        if mode == Attestation::Require {
            bail!("--attestation require needs gh, signed in (gh auth login)");
        }
        println!(
            "Skipped the build-provenance check (needs gh, signed in); the checksum still matched"
        );
        return Ok(());
    }
    let ok = Command::new("gh")
        .args(["attestation", "verify"])
        .arg(archive)
        .args(["--repo", REPO])
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        bail!(
            "build provenance did not verify for {}; not installing",
            archive.display()
        );
    }
    println!("Build provenance OK (built by {REPO}'s release workflow)");
    Ok(())
}

/// Copies `from` beside `to` and renames it into place: a process running
/// the old file keeps it until it restarts.
fn replace(from: &Path, to: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let name = to.file_name().context("no file name")?.to_string_lossy();
    let pending = to.with_file_name(format!(".{name}.new"));
    std::fs::copy(from, &pending)?;
    std::fs::set_permissions(&pending, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(&pending, to)?;
    Ok(())
}

/// The file install.sh and upgrade leave in the integrations folder they
/// write, so a later run knows the folder is theirs to replace.
const MARK: &str = ".installed-by-noosphere";

/// Puts the setup scripts in `<share_dir>/integrations`: copied beside it,
/// then swapped in, so a failed copy leaves the old ones. A folder there
/// that neither install.sh nor an earlier release wrote is left alone.
fn install_scripts(scripts: &Path, share_dir: &Path) -> Result<()> {
    let to = share_dir.join("integrations");
    if to.exists() && !to.join(MARK).exists() && !to.join("claude-code/setup-project.sh").is_file()
    {
        bail!(
            "{} is not Noosphere's setup scripts, so it is left alone; choose another --share-dir",
            to.display()
        );
    }
    let pending = share_dir.join(".integrations.new");
    let _ = std::fs::remove_dir_all(&pending);
    copy_dir(scripts, &pending)
        .and_then(|()| std::fs::write(pending.join(MARK), ""))
        .with_context(|| format!("installing the setup scripts in {}", to.display()))?;
    if to.exists() {
        std::fs::remove_dir_all(&to)?;
    }
    std::fs::rename(&pending, &to)?;
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn default_share_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("noosphere")
}

/// The release the node on `socket` runs, if one answers. A node older than
/// 0.3.1 answers without its release: "older".
async fn node_release(socket: &Path) -> Option<String> {
    let mut c = connect_anon(socket.to_owned()).await.ok()?;
    match call(&mut c, Request::Ping).await.ok()? {
        Response::Pong { release, .. } => Some(release.unwrap_or_else(|| "older".into())),
        _ => None,
    }
}

async fn restart_node(socket: &Path, from: &str, to: &str) -> Result<()> {
    let mut c = connect_anon(socket.to_owned()).await?;
    match call(&mut c, Request::Restart).await {
        Ok(Response::Restarting { .. }) => {}
        // A node from before `restart` does not know it.
        _ => {
            println!(
                "The node at {} runs {from}, which cannot restart itself: stop it and start it again to run {to}.",
                socket.display()
            );
            return Ok(());
        }
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if let Some(r) = node_release(socket).await
            && r == to
        {
            println!(
                "Restarted the node at {}: {from} -> {to}.",
                socket.display()
            );
            return Ok(());
        }
        if tokio::time::Instant::now() > deadline {
            bail!(
                "the node at {} did not come back on {to} within 20 s; see its log",
                socket.display()
            );
        }
    }
}

/// Names the processes still running a Noosphere program in `bin_dir`
/// that has been replaced. Linux only: there the old file shows as deleted.
fn report_old_processes(bin_dir: &Path) {
    let old = old_processes(bin_dir);
    if old.is_empty() {
        return;
    }
    println!("Still running the old version; restart these when convenient:");
    for (pid, line) in old {
        println!("  {pid}  {line}");
    }
}

fn old_processes(bin_dir: &Path) -> Vec<(u32, String)> {
    let bin_dir = std::fs::canonicalize(bin_dir).unwrap_or_else(|_| bin_dir.to_owned());
    let me = std::process::id();
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in dir.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        if pid == me {
            continue;
        }
        let Ok(exe) = std::fs::read_link(entry.path().join("exe")) else {
            continue;
        };
        let exe = exe.to_string_lossy();
        let Some(path) = exe.strip_suffix(" (deleted)") else {
            continue;
        };
        let path = Path::new(path);
        let ours = BINARIES.iter().any(|b| path == bin_dir.join(b).as_path());
        if !ours {
            continue;
        }
        let line = std::fs::read(entry.path().join("cmdline"))
            .map(|b| {
                b.split(|c| *c == 0)
                    .filter(|a| !a.is_empty())
                    .map(|a| String::from_utf8_lossy(a).into_owned())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        out.push((pid, line));
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_release_is_read_from_where_its_link_leads() {
        assert_eq!(
            tag_of("https://github.com/sashman/noosphere/releases/tag/v0.3.0").as_deref(),
            Some("0.3.0")
        );
        assert_eq!(
            tag_of("https://github.com/sashman/noosphere/releases"),
            None
        );
        assert_eq!(tag_of("https://example.com/tag/v0.3.0/../x"), None);
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("0.10.0", "0.9.9"));
        assert!(newer("1.0.0", "0.99.0"));
        assert!(!newer("0.3.0", "0.3.0"));
        assert!(!newer("0.2.1", "0.3.0"));
    }

    #[test]
    fn the_checksum_is_the_one_for_this_archive() {
        let sums = "aa11  noosphere-x86_64-unknown-linux-musl.tar.gz\nBB22 *noosphere-aarch64-apple-darwin.tar.gz\n";
        assert_eq!(
            sum_for(sums, "noosphere-aarch64-apple-darwin.tar.gz").as_deref(),
            Some("bb22")
        );
        assert_eq!(sum_for(sums, "noosphere-x86_64-apple-darwin.tar.gz"), None);
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn releases_come_over_https_or_from_this_machine() {
        assert!(check_from("https://github.com/sashman/noosphere/releases").is_ok());
        assert!(check_from("http://127.0.0.1:8000/releases").is_ok());
        assert!(check_from("http://localhost:8000").is_ok());
        assert!(check_from("http://[::1]:8000").is_ok());
        assert!(check_from("http://example.com/releases").is_err());
        assert!(check_from("file:///tmp/releases").is_err());
    }

    #[test]
    fn setup_scripts_replace_only_their_own_folder() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::create_dir_all(src.join("claude-code")).unwrap();
        std::fs::write(src.join("claude-code/setup-project.sh"), "new").unwrap();
        // Someone's own folder called integrations.
        let theirs = dir.path().join("work");
        std::fs::create_dir_all(theirs.join("integrations")).unwrap();
        std::fs::write(theirs.join("integrations/notes.txt"), "mine").unwrap();
        assert!(install_scripts(&src, &theirs).is_err());
        assert!(theirs.join("integrations/notes.txt").exists());
        // Noosphere's own, written twice.
        let share = dir.path().join("share");
        std::fs::create_dir_all(&share).unwrap();
        install_scripts(&src, &share).unwrap();
        install_scripts(&src, &share).unwrap();
        assert!(share.join("integrations").join(MARK).exists());
        assert!(!share.join(".integrations.new").exists());
    }

    #[test]
    fn a_replaced_file_is_renamed_into_place() {
        let dir = tempfile::tempdir().unwrap();
        let (new, old) = (dir.path().join("new"), dir.path().join("noosphere"));
        std::fs::write(&new, "two").unwrap();
        std::fs::write(&old, "one").unwrap();
        let before = std::fs::File::open(&old).unwrap();
        replace(&new, &old).unwrap();
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "two");
        // An open handle, like a running program's, still reads the old file.
        let mut kept = String::new();
        std::io::Read::read_to_string(&mut &before, &mut kept).unwrap();
        assert_eq!(kept, "one");
        assert!(!dir.path().join(".noosphere.new").exists());
    }
}
