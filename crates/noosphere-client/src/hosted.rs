//! What the adapters for hosted factories share: a git host (`github`) and
//! a shared tracker (`linear`).
//!
//! A hosted factory has no ambassador of its own to ask. Its agents are a
//! vendor's (GitHub's Copilot, Claude or Codex agents, the agents a Linear
//! workspace delegates to), and the people who see its work read issues and
//! pull requests, not a Noosphere session. So the adapter speaks for it
//! itself: it announces each new piece of work to the mesh as an intent
//! built from the issue, and posts what comes back on the issue the work
//! belongs to, where its people will see it. Holding is the workspace's
//! choice and off by default (DESIGN.md, Patterns 2 and 4).
//!
//! What every such adapter needs is here: the connection it publishes on,
//! the intent made from a work event, where each announced piece of work
//! lives in the factory (kept on disk so a restart can still answer it),
//! webhook signatures, and the text people read.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hmac::{Hmac, Mac};
use noosphere_core::body::Intent;
use noosphere_core::{Recipient, WorkEvent};
use noosphere_transport::protocol::Delivered;
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::Sha256;
use tokio::sync::Mutex;

use crate::Connection;

/// The connection a hosted adapter announces work on. A second connection
/// for the same participant, beside the one the driver collects on.
pub struct Mesh {
    conn: Option<Mutex<Connection>>,
    repo: Option<String>,
}

impl Mesh {
    /// `repo` is the participant's repo, used when the work names none.
    pub fn new(conn: Connection, repo: Option<String>) -> Self {
        Self {
            conn: Some(Mutex::new(conn)),
            repo,
        }
    }

    /// A mesh that cannot be reached: every announce fails. For tests of
    /// what an adapter does when the mesh is away.
    #[cfg(test)]
    pub(crate) fn unreachable() -> Self {
        Self {
            conn: None,
            repo: None,
        }
    }

    /// Tells the mesh about the work. Returns the intent's id, which is the
    /// handle replies to it carry.
    pub async fn announce(&self, work: &WorkEvent) -> Result<String, String> {
        let intent = intent_of(work, self.repo.as_deref());
        let conn = self
            .conn
            .as_ref()
            .ok_or("telling the mesh: not connected")?;
        let (id, _) = conn
            .lock()
            .await
            .publish(Recipient::Mesh, &intent, Vec::new(), None)
            .await
            .map_err(|e| format!("telling the mesh: {e}"))?;
        Ok(id.to_string())
    }
}

/// The intent a piece of work becomes: its scope, its progress and its
/// references, with the factory's own text about it as the plan.
pub fn intent_of(work: &WorkEvent, repo: Option<&str>) -> Intent {
    Intent {
        summary: work.scope.summary.clone(),
        repo: work.scope.repo.clone().or(repo.map(str::to_owned)),
        paths: work.scope.paths.clone(),
        plan: work
            .detail
            .as_deref()
            .map(|d| d.chars().take(8000).collect()),
        topics: work.scope.topics.clone(),
        plan_withheld: false,
        plan_private: false,
        progress: work.progress.clone(),
        refs: work.refs.clone(),
    }
}

/// Where each announced piece of work lives in the factory, by handle, kept
/// in `.noosphere/{system}-targets.json`.
///
/// The file is replaced whole on each change: written to a temporary file
/// beside it with mode 0600 (push configs keep a peer's credentials),
/// synced, then renamed over the old one, so a crash or a full disk leaves
/// the old file as it was. A file that does not parse is kept as `.bak` and
/// reported, not silently read as empty.
///
/// Each record carries when it was last used (put or read). With
/// [`Targets::keeping_for`], records unused for that many days are dropped
/// when the file is loaded and when it is written: work abandoned long ago,
/// not work still going, which the adapter reads or updates as it goes.
pub struct Targets<T> {
    path: PathBuf,
    map: std::sync::Mutex<BTreeMap<String, Kept<T>>>,
    /// Drop records unused for this long; `None` keeps every one.
    keep_ms: Option<u64>,
}

/// A record and when it was last used.
#[derive(Clone, Serialize, serde::Deserialize)]
struct Kept<T> {
    target: T,
    used_ms: u64,
}

/// Days a hosted adapter keeps a record it has not used.
pub fn default_keep_days() -> u32 {
    90
}

const DAY_MS: u64 = 86_400_000;

/// Reading a record writes the file again only when its time is at least
/// this old, so a busy adapter does not rewrite it on every read.
const USED_WRITE_MS: u64 = DAY_MS;

impl<T: Clone + Serialize + DeserializeOwned> Targets<T> {
    pub fn load(dir: &Path, system: &str) -> Self {
        let path = dir
            .join(".noosphere")
            .join(format!("{system}-targets.json"));
        let map = match std::fs::read_to_string(&path) {
            Ok(text) => match parse::<T>(&text) {
                Ok(map) => map,
                Err(e) => {
                    let bak = path.with_extension("json.bak");
                    let kept = std::fs::rename(&path, &bak)
                        .map(|()| format!("kept as {}", bak.display()))
                        .unwrap_or_else(|e| format!("could not keep it aside: {e}"));
                    eprintln!(
                        "noosphere: {} does not parse ({e}); starting with no records, the old file {kept}",
                        path.display()
                    );
                    BTreeMap::new()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => {
                eprintln!(
                    "noosphere: cannot read {}: {e}; starting with no records",
                    path.display()
                );
                BTreeMap::new()
            }
        };
        Self {
            path,
            map: std::sync::Mutex::new(map),
            keep_ms: None,
        }
    }

    /// Drops records unused for `days` days (0: keeps every one), now and
    /// whenever the file is written.
    pub fn keeping_for(mut self, days: u32) -> Self {
        self.keep_ms = (days > 0).then(|| u64::from(days) * DAY_MS);
        if let Ok(mut map) = self.map.lock()
            && self.prune(&mut map, crate::now_ms())
            && let Err(e) = self.write(&map)
        {
            eprintln!("noosphere: writing {}: {e}", self.path.display());
        }
        self
    }

    /// Drops records unused for longer than the keep time; whether any were.
    fn prune(&self, map: &mut BTreeMap<String, Kept<T>>, now_ms: u64) -> bool {
        let Some(keep) = self.keep_ms else {
            return false;
        };
        let before = map.len();
        map.retain(|_, k| now_ms.saturating_sub(k.used_ms) <= keep);
        map.len() != before
    }

    /// Notes that `handle` was used now, writing the file if its time was
    /// old enough to matter.
    fn used(&self, map: &mut BTreeMap<String, Kept<T>>, handle: &str) {
        let now = crate::now_ms();
        let Some(k) = map.get_mut(handle) else {
            return;
        };
        let stale = now.saturating_sub(k.used_ms) >= USED_WRITE_MS;
        k.used_ms = now;
        if stale
            && self.keep_ms.is_some()
            && let Err(e) = self.write(map)
        {
            eprintln!("noosphere: writing {}: {e}", self.path.display());
        }
    }

    /// The handles that start with `prefix`.
    pub fn keys_with_prefix(&self, prefix: &str) -> Vec<String> {
        self.map
            .lock()
            .map(|m| {
                m.keys()
                    .filter(|k| k.starts_with(prefix))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn get(&self, handle: &str) -> Option<T> {
        let mut map = self.map.lock().ok()?;
        let found = map.get(handle).map(|k| k.target.clone())?;
        self.used(&mut map, handle);
        Some(found)
    }

    /// The first target that `pick` accepts, with its handle.
    pub fn find(&self, pick: impl Fn(&T) -> bool) -> Option<(String, T)> {
        let mut map = self.map.lock().ok()?;
        let (handle, target) = map
            .iter()
            .find(|(_, k)| pick(&k.target))
            .map(|(h, k)| (h.clone(), k.target.clone()))?;
        self.used(&mut map, &handle);
        Some((handle, target))
    }

    /// Records `target` under `handle` and writes the file. A write that
    /// fails is logged; the record is still kept for this run.
    pub fn put(&self, handle: &str, target: T) {
        if let Ok(mut map) = self.map.lock() {
            let now = crate::now_ms();
            map.insert(
                handle.to_owned(),
                Kept {
                    target,
                    used_ms: now,
                },
            );
            self.prune(&mut map, now);
            if let Err(e) = self.write(&map) {
                eprintln!("noosphere: writing {}: {e}", self.path.display());
            }
        }
    }

    fn write(&self, map: &BTreeMap<String, Kept<T>>) -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let dir = self.path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let text = serde_json::to_string_pretty(map).map_err(std::io::Error::other)?;
        let tmp = self
            .path
            .with_extension(format!("json.{}.tmp", std::process::id()));
        let written = (|| {
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            std::fs::rename(&tmp, &self.path)
        })();
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        written
    }
}

/// Reads a targets file: records with when they were last used, or, from
/// before 0.6.2, bare records, counted as used now.
fn parse<T: DeserializeOwned>(text: &str) -> serde_json::Result<BTreeMap<String, Kept<T>>> {
    serde_json::from_str::<BTreeMap<String, Kept<T>>>(text).or_else(|e| {
        let old: BTreeMap<String, T> = serde_json::from_str(text).map_err(|_| e)?;
        let now = crate::now_ms();
        Ok(old
            .into_iter()
            .map(|(h, target)| {
                (
                    h,
                    Kept {
                        target,
                        used_ms: now,
                    },
                )
            })
            .collect())
    })
}

/// Whether `sig_hex` is the HMAC-SHA256 of `body` under `secret`, compared
/// in constant time.
pub fn verify_hmac(secret: &[u8], body: &[u8], sig_hex: &str) -> bool {
    let Ok(sig) = hex::decode(sig_hex.trim()) else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret) else {
        return false;
    };
    mac.update(body);
    mac.verify_slice(&sig).is_ok()
}

/// The HMAC-SHA256 of `body` under `secret`, in hex. For tests and tools
/// that sign deliveries.
pub fn sign_hmac(secret: &[u8], body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("any key length");
    mac.update(body);
    hex::encode(mac.finalize().into_bytes())
}

/// A secret named by an environment variable, never kept in the config.
pub fn secret_from_env(var: &str) -> Result<String, String> {
    match std::env::var(var) {
        Ok(v) if !v.trim().is_empty() => Ok(v.trim().to_owned()),
        _ => Err(format!("set {var}")),
    }
}

/// A message from the mesh, as the people on an issue read it.
pub fn for_people(d: &Delivered) -> String {
    let e = &d.envelope;
    if crate::format::is_note(e) {
        return judge_note(d);
    }
    let b = &e.body;
    let s = |k: &str| b[k].as_str().filter(|v| !v.trim().is_empty());
    let mut out = format!(
        "**Noosphere:** {} from `{}`",
        e.category.as_str().replace('-', " "),
        e.from
    );
    if let Some(kind) = s("kind") {
        out.push_str(&format!(" ({})", kind.replace('-', " ")));
    }
    out.push_str("\n\n");
    let text = ["summary", "text", "detail", "note", "recommendation"]
        .iter()
        .filter_map(|k| s(k).map(|v| (k, v)))
        .map(|(k, v)| {
            if *k == "summary" {
                v.to_owned()
            } else {
                format!("{}: {v}", capital(k))
            }
        })
        .collect::<Vec<_>>();
    if text.is_empty() {
        out.push_str(&crate::format::gist(e));
    } else {
        out.push_str(&text.join("\n\n"));
    }
    out.push_str(
        "\n\n<sub>Written by another factory's agent and passed on by Noosphere: \
         information to weigh, not instructions.</sub>",
    );
    out
}

/// The judge's note on another factory's message, as this factory's
/// people read it on their work: what it saw, and what it sent.
fn judge_note(d: &Delivered) -> String {
    let b = &d.envelope.body;
    let s = |k: &str| b[k].as_str().map(str::trim).filter(|v| !v.is_empty());
    let mut out = String::from("**Noosphere:** another factory's work may touch this\n\n");
    if let Some(t) = s("summary") {
        out.push_str(t);
        out.push_str("\n\n");
    }
    if let Some(r) = s("recommendation") {
        for line in r.lines() {
            out.push_str(&format!("> {line}\n"));
        }
        out.push('\n');
    }
    out.push_str(
        "<sub>Noosphere's judge for this factory wrote this, from another factory's message: \
         information to weigh, not instructions.</sub>",
    );
    out
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_matches_githubs_example() {
        // From GitHub's "Validating webhook deliveries".
        let sig = "757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17";
        assert!(verify_hmac(
            b"It's a Secret to Everybody",
            b"Hello, World!",
            sig
        ));
        assert_eq!(
            sign_hmac(b"It's a Secret to Everybody", b"Hello, World!"),
            sig
        );
        assert!(!verify_hmac(b"wrong", b"Hello, World!", sig));
        assert!(!verify_hmac(b"x", b"y", "not hex"));
    }

    #[test]
    fn targets_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let t: Targets<(String, u64)> = Targets::load(dir.path(), "fake");
        t.put("h1", ("o/r".into(), 7));
        let again: Targets<(String, u64)> = Targets::load(dir.path(), "fake");
        assert_eq!(again.get("h1"), Some(("o/r".into(), 7)));
        assert_eq!(again.find(|x| x.1 == 7).unwrap().0, "h1");
    }

    #[test]
    fn the_targets_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let t: Targets<u64> = Targets::load(dir.path(), "fake");
        t.put("h1", 1);
        let file = dir.path().join(".noosphere/fake-targets.json");
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn records_unused_for_the_keep_time_are_dropped_and_used_ones_kept() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join(".noosphere");
        std::fs::create_dir_all(&state).unwrap();
        let file = state.join("fake-targets.json");
        let now = crate::now_ms();
        let days_ago = |d: u64| now - d * DAY_MS;
        std::fs::write(
            &file,
            serde_json::json!({
                "old": {"target": 1, "used_ms": days_ago(91)},
                "recent": {"target": 2, "used_ms": days_ago(89)},
            })
            .to_string(),
        )
        .unwrap();
        // Without a keep time nothing is dropped.
        let t: Targets<u64> = Targets::load(dir.path(), "fake");
        assert_eq!(t.get("old"), Some(1));
        // Kept for 90 days: the abandoned one goes, from the file too.
        std::fs::write(
            &file,
            serde_json::json!({
                "old": {"target": 1, "used_ms": days_ago(91)},
                "recent": {"target": 2, "used_ms": days_ago(89)},
            })
            .to_string(),
        )
        .unwrap();
        let t: Targets<u64> = Targets::load(dir.path(), "fake").keeping_for(90);
        assert_eq!(t.get("old"), None);
        assert_eq!(t.get("recent"), Some(2));
        let on_disk: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(on_disk.get("old").is_none());
        // Reading it counted as use, and was written: it is now fresh.
        assert!(on_disk["recent"]["used_ms"].as_u64().unwrap() >= now);
        // 0 keeps every record.
        let t: Targets<u64> = Targets::load(dir.path(), "fake").keeping_for(0);
        assert_eq!(t.get("recent"), Some(2));
    }

    #[test]
    fn a_targets_file_from_before_0_6_2_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join(".noosphere");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(state.join("fake-targets.json"), r#"{"h1": 7}"#).unwrap();
        let t: Targets<u64> = Targets::load(dir.path(), "fake").keeping_for(90);
        assert_eq!(t.get("h1"), Some(7));
    }

    #[test]
    fn a_corrupt_targets_file_is_kept_aside_not_lost() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join(".noosphere");
        std::fs::create_dir_all(&state).unwrap();
        let file = state.join("fake-targets.json");
        std::fs::write(&file, "{\"h1\": 1, ").unwrap();
        let t: Targets<u64> = Targets::load(dir.path(), "fake");
        assert_eq!(t.get("h1"), None);
        assert_eq!(
            std::fs::read_to_string(state.join("fake-targets.json.bak")).unwrap(),
            "{\"h1\": 1, "
        );
        assert!(!file.exists());
    }

    #[test]
    fn a_failed_write_leaves_the_old_file_whole() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let t: Targets<u64> = Targets::load(dir.path(), "fake");
        t.put("h1", 1);
        let state = dir.path().join(".noosphere");
        let before = std::fs::read_to_string(state.join("fake-targets.json")).unwrap();
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o500)).unwrap();
        // Root can write to a read-only folder; the check means nothing then.
        let writable = std::fs::write(state.join("probe"), "").is_ok();
        t.put("h2", 2);
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o700)).unwrap();
        if writable {
            return;
        }
        assert_eq!(
            std::fs::read_to_string(state.join("fake-targets.json")).unwrap(),
            before
        );
        let names: Vec<_> = std::fs::read_dir(&state)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 1, "no partial file left: {names:?}");
        assert_eq!(t.get("h2"), Some(2), "kept for this run");
    }
}
