//! A purpose an agent keeps (`purpose-from: agent`): the sentence other
//! machines' relevance checks match this participant against, worked out
//! from the project by a headless run and kept in
//! `.noosphere/purpose.json`, so a project whose work moves on is still
//! found by the right messages. Every join presents it once it exists.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Longest purpose kept: it leaves the machine with every join.
pub const MAX_CHARS: usize = 240;

/// The kept purpose and what it was worked out from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Kept {
    pub purpose: String,
    /// When it was worked out.
    pub at_ms: u64,
    /// The commit the project was at, if it is a git repository.
    #[serde(default)]
    pub head: Option<String>,
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join(".noosphere").join("purpose.json")
}

impl Kept {
    /// The kept purpose for the project in `dir`, if there is a usable one.
    pub fn load(dir: &Path) -> Option<Self> {
        let k: Self = serde_json::from_str(&std::fs::read_to_string(path(dir)).ok()?).ok()?;
        Some(Self {
            purpose: clean(&k.purpose)?,
            ..k
        })
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let p = path(dir);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = p.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, p)
    }

    /// Whether to work it out again: never done, or older than
    /// `refresh_hours` with the project moved on since (or, outside git,
    /// older at all).
    pub fn stale(kept: Option<&Self>, now_ms: u64, refresh_hours: u32, head: Option<&str>) -> bool {
        let Some(k) = kept else { return true };
        let old = now_ms.saturating_sub(k.at_ms) >= u64::from(refresh_hours.max(1)) * 3_600_000;
        old && (head.is_none() || head != k.head.as_deref())
    }
}

/// One line, no control characters, at most [`MAX_CHARS`]; `None` if empty.
pub fn clean(s: &str) -> Option<String> {
    let one: String = s
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_CHARS)
        .collect();
    let one = one.trim().to_owned();
    (!one.is_empty()).then_some(one)
}

/// The commit `dir` is at, if it is a git repository.
pub fn git_head(dir: &Path) -> Option<String> {
    git(dir, &["rev-parse", "HEAD"]).map(|s| s.trim().to_owned())
}

/// Subjects of the latest commits, newest first: what the project is
/// working on now.
pub fn recent_commits(dir: &Path, n: usize) -> Vec<String> {
    git(dir, &["log", &format!("-n{n}"), "--format=%s"])
        .map(|s| s.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_round_trips_and_is_cleaned() {
        let d = tempfile::tempdir().unwrap();
        assert!(Kept::load(d.path()).is_none());
        Kept {
            purpose: "  The payments API,\n now adding retries\u{7}  ".into(),
            at_ms: 1,
            head: Some("abc".into()),
        }
        .save(d.path())
        .unwrap();
        let k = Kept::load(d.path()).unwrap();
        assert_eq!(k.purpose, "The payments API, now adding retries");
        assert_eq!(clean(&"x".repeat(1000)).unwrap().len(), MAX_CHARS);
        assert!(clean(" \n ").is_none());
    }

    #[test]
    fn stale_when_old_and_moved_on() {
        let hour = 3_600_000;
        let k = Kept {
            purpose: "p".into(),
            at_ms: 0,
            head: Some("a".into()),
        };
        assert!(Kept::stale(None, 0, 24, None), "never worked out");
        assert!(
            !Kept::stale(Some(&k), 23 * hour, 24, Some("b")),
            "too recent"
        );
        assert!(
            !Kept::stale(Some(&k), 25 * hour, 24, Some("a")),
            "nothing new"
        );
        assert!(
            Kept::stale(Some(&k), 25 * hour, 24, Some("b")),
            "old and moved on"
        );
        assert!(
            Kept::stale(Some(&k), 25 * hour, 24, None),
            "outside git, by age"
        );
    }
}
