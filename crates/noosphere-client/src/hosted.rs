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
    conn: Mutex<Connection>,
    repo: Option<String>,
}

impl Mesh {
    /// `repo` is the participant's repo, used when the work names none.
    pub fn new(conn: Connection, repo: Option<String>) -> Self {
        Self {
            conn: Mutex::new(conn),
            repo,
        }
    }

    /// Tells the mesh about the work. Returns the intent's id, which is the
    /// handle replies to it carry.
    pub async fn announce(&self, work: &WorkEvent) -> Result<String, String> {
        let intent = intent_of(work, self.repo.as_deref());
        let (id, _) = self
            .conn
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
pub struct Targets<T> {
    path: PathBuf,
    map: std::sync::Mutex<BTreeMap<String, T>>,
}

impl<T: Clone + Serialize + DeserializeOwned> Targets<T> {
    pub fn load(dir: &Path, system: &str) -> Self {
        let path = dir
            .join(".noosphere")
            .join(format!("{system}-targets.json"));
        let map = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Self {
            path,
            map: std::sync::Mutex::new(map),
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
        self.map.lock().ok()?.get(handle).cloned()
    }

    /// The first target that `pick` accepts, with its handle.
    pub fn find(&self, pick: impl Fn(&T) -> bool) -> Option<(String, T)> {
        let map = self.map.lock().ok()?;
        map.iter()
            .find(|(_, t)| pick(t))
            .map(|(h, t)| (h.clone(), t.clone()))
    }

    pub fn put(&self, handle: &str, target: T) {
        if let Ok(mut map) = self.map.lock() {
            map.insert(handle.to_owned(), target);
            if let Some(d) = self.path.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            if let Ok(text) = serde_json::to_string_pretty(&*map) {
                let _ = std::fs::write(&self.path, text);
            }
        }
    }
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
}
