//! The audit journal (DESIGN.md, Sign-in): who enrolled, renewed or was
//! revoked, and who opened the org console, one JSON object per line,
//! appended and never rewritten. Kept apart from the node's journal, which
//! is pruned after days and holds the mesh's traffic: a company keeps this
//! for as long as its rules say, and ships it to its own log store.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// An append-only file of audit entries, or nowhere.
#[derive(Default)]
pub struct Audit {
    file: Option<(PathBuf, Mutex<std::fs::File>)>,
}

impl Audit {
    /// Keeps no audit journal.
    pub fn off() -> Self {
        Self::default()
    }

    /// Appends to `path`, made readable by its owner only.
    pub fn open(path: &Path) -> std::io::Result<Self> {
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(path)?;
        Ok(Self {
            file: Some((path.to_owned(), Mutex::new(file))),
        })
    }

    pub fn is_on(&self) -> bool {
        self.file.is_some()
    }

    /// Appends one entry: `at_ms`, `by` (the node or console writing it),
    /// `kind`, then `data`'s other fields. A failed write is logged, not fatal.
    pub fn write(&self, at_ms: u64, by: &str, kind: &str, data: serde_json::Value) {
        let Some((path, file)) = &self.file else {
            return;
        };
        let mut entry = serde_json::json!({"at_ms": at_ms, "by": by, "kind": kind});
        if let serde_json::Value::Object(fields) = data {
            for (k, v) in fields {
                // `at_ms`, `by` and `kind` are the entry's own.
                if entry.get(&k).is_none() {
                    entry[k] = v;
                }
            }
        }
        let mut line = entry.to_string();
        line.push('\n');
        // One write per entry, so entries from the node and the console
        // appending to the same file never interleave.
        let written = file
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .write_all(line.as_bytes());
        if let Err(e) = written {
            tracing::warn!(path = %path.display(), error = %e, "audit entry not written");
        }
    }
}

/// Reads an audit journal: each entry that parses.
pub fn read(path: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_are_appended_and_read_back() {
        let dir = std::env::temp_dir().join(format!("noosphere-audit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("audit.jsonl");
        let _ = std::fs::remove_file(&path);
        let a = Audit::open(&path).unwrap();
        a.write(1, "org", "enroll", serde_json::json!({"node": "laptop"}));
        drop(a);
        let b = Audit::open(&path).unwrap();
        b.write(2, "console", "console", serde_json::json!({"who": "ann"}));
        let all = read(&path);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0]["node"], "laptop");
        assert_eq!(all[1]["by"], "console");
        Audit::off().write(3, "x", "y", serde_json::json!({}));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
