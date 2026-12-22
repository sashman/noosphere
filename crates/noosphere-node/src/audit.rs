//! The audit journal (DESIGN.md, Sign-in): who enrolled, renewed or was
//! revoked, and who opened the org console, one JSON object per line,
//! appended and never rewritten. Kept apart from the node's journal, which
//! is pruned after days and holds the mesh's traffic: a company keeps this
//! for as long as its rules say, and ships it to its own log store.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// How the audit journal is split into files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Split {
    /// One file, as named.
    #[default]
    None,
    /// A file a day: `audit-2026-12-22.jsonl` beside `audit.jsonl`.
    Daily,
    /// A file a month: `audit-2026-12.jsonl`.
    Monthly,
}

/// An append-only file of audit entries, or nowhere.
///
/// Noosphere never deletes or rewrites one. Before each entry it checks the
/// file it holds open is still the one at the journal's path, so a log
/// rotator may move the file away (logrotate's default) and the next entry
/// starts a new one; with a [`Split`], each day's or month's entries go to a
/// file of their own.
#[derive(Default)]
pub struct Audit {
    file: Option<Mutex<Open>>,
}

struct Open {
    /// The journal's path as configured.
    base: PathBuf,
    split: Split,
    /// The file being appended to, and its path and identity.
    current: Option<(PathBuf, std::fs::File, Identity)>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
struct Identity(u64, u64);

fn identity(m: &std::fs::Metadata) -> Identity {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Identity(m.dev(), m.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = m;
        Identity(0, 0)
    }
}

fn open_append(path: &Path) -> std::io::Result<(std::fs::File, Identity)> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(path)?;
    let id = identity(&file.metadata()?);
    Ok((file, id))
}

/// The file entries written at `at_ms` go to.
pub fn file_for(base: &Path, split: Split, at_ms: u64) -> PathBuf {
    let (y, m, d) = civil_date(at_ms);
    let suffix = match split {
        Split::None => return base.to_owned(),
        Split::Daily => format!("{y:04}-{m:02}-{d:02}"),
        Split::Monthly => format!("{y:04}-{m:02}"),
    };
    let stem = base
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = match base.extension() {
        Some(ext) => format!("{stem}-{suffix}.{}", ext.to_string_lossy()),
        None => format!("{stem}-{suffix}"),
    };
    base.with_file_name(name)
}

/// The UTC calendar date of a time in milliseconds since 1970.
fn civil_date(at_ms: u64) -> (i64, u32, u32) {
    // Howard Hinnant's days-to-civil algorithm.
    let z = i64::try_from(at_ms / 86_400_000).unwrap_or(i64::MAX / 2) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let m = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

impl Audit {
    /// Keeps no audit journal.
    pub fn off() -> Self {
        Self::default()
    }

    /// Appends to `path`, made readable by its owner only.
    pub fn open(path: &Path) -> std::io::Result<Self> {
        Self::open_split(path, Split::None)
    }

    /// Appends to `path`, or with `split` to a dated file beside it.
    /// Opens the file for now at once, so a path that cannot be written is
    /// found at start.
    pub fn open_split(path: &Path, split: Split) -> std::io::Result<Self> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
            .unwrap_or_default();
        let first = file_for(path, split, now);
        let (file, id) = open_append(&first)?;
        Ok(Self {
            file: Some(Mutex::new(Open {
                base: path.to_owned(),
                split,
                current: Some((first, file, id)),
            })),
        })
    }

    pub fn is_on(&self) -> bool {
        self.file.is_some()
    }

    /// Appends one entry: `at_ms`, `by` (the node or console writing it),
    /// `kind`, then `data`'s other fields. A failed write is logged, not fatal.
    pub fn write(&self, at_ms: u64, by: &str, kind: &str, data: serde_json::Value) {
        let Some(open) = &self.file else {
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
        // One write per entry, under the lock, so entries from the node and
        // the console appending to the same file never interleave.
        let mut open = open.lock().unwrap_or_else(|e| e.into_inner());
        let target = file_for(&open.base, open.split, at_ms);
        // Still the file at the path? A rotator may have moved it away.
        let same = open.current.as_ref().is_some_and(|(p, _, id)| {
            *p == target && std::fs::metadata(&target).is_ok_and(|m| identity(&m) == *id)
        });
        if !same {
            match open_append(&target) {
                Ok((file, id)) => open.current = Some((target.clone(), file, id)),
                Err(e) => {
                    tracing::warn!(path = %target.display(), error = %e, "audit journal cannot be opened; entry not written");
                    return;
                }
            }
        }
        let written = match open.current.as_mut() {
            Some((_, file, _)) => file.write_all(line.as_bytes()),
            None => return,
        };
        if let Err(e) = written {
            tracing::warn!(path = %target.display(), error = %e, "audit entry not written");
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

    #[test]
    fn a_journal_moved_away_is_started_again_with_nothing_lost() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let a = Audit::open(&path).unwrap();
        a.write(1, "org", "enroll", serde_json::json!({"n": 1}));
        // What logrotate does by default: rename, then let the writer go on.
        let rotated = dir.path().join("audit.jsonl.1");
        std::fs::rename(&path, &rotated).unwrap();
        a.write(2, "org", "enroll", serde_json::json!({"n": 2}));
        assert_eq!(read(&rotated).len(), 1);
        assert_eq!(read(&path)[0]["n"], 2);
        // Deleted outright: a new file, made private.
        std::fs::remove_file(&path).unwrap();
        a.write(3, "org", "enroll", serde_json::json!({"n": 3}));
        assert_eq!(read(&path)[0]["n"], 3);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn a_split_journal_has_a_file_a_day_or_a_month() {
        // 2026-12-22T10:00Z and 2027-01-01T00:00:01Z.
        let dec = 1_797_933_600_000;
        let jan = 1_798_761_601_000;
        assert_eq!(civil_date(dec), (2026, 12, 22));
        assert_eq!(civil_date(jan), (2027, 1, 1));
        assert_eq!(civil_date(0), (1970, 1, 1));
        assert_eq!(civil_date(951_782_400_000), (2000, 2, 29));
        let base = Path::new("/s/audit.jsonl");
        assert_eq!(file_for(base, Split::None, dec), base);
        assert_eq!(
            file_for(base, Split::Daily, dec),
            Path::new("/s/audit-2026-12-22.jsonl")
        );
        assert_eq!(
            file_for(base, Split::Monthly, jan),
            Path::new("/s/audit-2027-01.jsonl")
        );
        assert_eq!(
            file_for(Path::new("/s/audit"), Split::Monthly, dec),
            Path::new("/s/audit-2026-12")
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let a = Audit::open_split(&path, Split::Monthly).unwrap();
        a.write(dec, "org", "enroll", serde_json::json!({}));
        a.write(jan, "org", "enroll", serde_json::json!({}));
        assert_eq!(read(&dir.path().join("audit-2026-12.jsonl")).len(), 1);
        assert_eq!(read(&dir.path().join("audit-2027-01.jsonl")).len(), 1);
    }
}
