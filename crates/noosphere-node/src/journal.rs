//! The node's journal: one line per thing that happened around a message,
//! kept for a few days, so a person can see what happened to a piece of
//! work between factories (DESIGN.md, Observability).
//!
//! An entry holds ids, scores, reasons, timings and kinds, never a
//! message's text: the text stays in the message store. A journal that
//! cannot be written never stops the node; it keeps going in memory.

use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use noosphere_core::MessageId;
use noosphere_transport::protocol::JournalEntry;
use tokio::sync::Notify;

/// How long a journal keeps entries unless told otherwise.
pub const DEFAULT_JOURNAL_DAYS: u64 = 7;
const DAY_MS: u64 = 24 * 3_600_000;
/// Most entries kept, however recent, so a busy node's journal stays small.
pub const JOURNAL_MAX: usize = 200_000;
/// Most entries one `journal` answer carries.
pub const JOURNAL_PAGE: usize = 5_000;

struct Sink {
    path: PathBuf,
    file: std::fs::File,
}

struct Inner {
    entries: VecDeque<JournalEntry>,
    next: u64,
    sink: Option<Sink>,
    /// Entries dropped since the file was last rewritten.
    stale: usize,
}

pub struct Journal {
    on: bool,
    keep_ms: u64,
    max: usize,
    inner: std::sync::Mutex<Inner>,
    /// Woken whenever an entry is written.
    pub(crate) written: Notify,
}

impl Default for Journal {
    /// In memory, for the default number of days.
    fn default() -> Self {
        Self::memory(DEFAULT_JOURNAL_DAYS * DAY_MS)
    }
}

impl Journal {
    fn new(on: bool, keep_ms: u64, max: usize, entries: VecDeque<JournalEntry>) -> Self {
        let next = entries.back().map_or(1, |e| e.seq + 1);
        Self {
            on,
            keep_ms,
            max: max.max(1),
            inner: std::sync::Mutex::new(Inner {
                entries,
                next,
                sink: None,
                stale: 0,
            }),
            written: Notify::new(),
        }
    }

    /// A journal that records nothing (`journal: off`).
    pub fn off() -> Self {
        Self::new(false, 0, 1, VecDeque::new())
    }

    /// Kept in memory only, for `keep_ms`.
    pub fn memory(keep_ms: u64) -> Self {
        Self::new(true, keep_ms, JOURNAL_MAX, VecDeque::new())
    }

    /// Kept in `path` as JSON lines, for `days` days; what is already there
    /// and still recent is read back, so a restart keeps the journal and
    /// its sequence numbers. Falls back to memory if the file cannot be
    /// written.
    pub fn open(path: &Path, days: u64, now_ms: u64) -> Self {
        Self::open_capped(path, days * DAY_MS, JOURNAL_MAX, now_ms)
    }

    fn open_capped(path: &Path, keep_ms: u64, max: usize, now_ms: u64) -> Self {
        noosphere_transport::private::make_private(path);
        let mut entries = VecDeque::new();
        let (mut bad, mut old) = (0, 0);
        if let Ok(f) = std::fs::File::open(path) {
            for line in std::io::BufReader::new(f).lines() {
                let Ok(line) = line else { break };
                if line.trim().is_empty() {
                    continue;
                }
                match serde_json::from_str::<JournalEntry>(&line) {
                    Ok(e) if e.at_ms + keep_ms >= now_ms => entries.push_back(e),
                    Ok(_) => old += 1,
                    Err(_) => bad += 1,
                }
            }
        }
        while entries.len() > max {
            entries.pop_front();
            old += 1;
        }
        if bad > 0 {
            tracing::warn!(path = %path.display(), lines = bad, "skipped unreadable journal lines");
        }
        let j = Self::new(true, keep_ms, max, entries);
        {
            let mut inner = j.inner.lock().unwrap_or_else(|e| e.into_inner());
            let opened = if old + bad > 0 {
                rewrite(path, &inner.entries)
            } else {
                append_to(path)
            };
            match opened {
                Ok(file) => {
                    tracing::info!(path = %path.display(), entries = inner.entries.len(), "journal");
                    inner.sink = Some(Sink {
                        path: path.to_owned(),
                        file,
                    });
                }
                Err(e) => {
                    tracing::warn!(path = %path.display(), error = %e, "journal kept in memory only")
                }
            }
        }
        j
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Writes an entry and returns its sequence number, 0 when the journal
    /// is off. Never fails: a file that cannot be written is dropped and
    /// the journal goes on in memory.
    pub fn record(
        &self,
        now_ms: u64,
        kind: &str,
        conversation: Option<&MessageId>,
        data: serde_json::Value,
    ) -> u64 {
        if !self.on {
            return 0;
        }
        let data = match data {
            serde_json::Value::Object(mut m) => {
                // The entry's own fields: a clash would make the entry
                // unreadable to every client.
                for own in ["seq", "at_ms", "kind", "conversation"] {
                    if m.remove(own).is_some() {
                        tracing::debug!(field = own, kind, "journal entry data clashes; dropped");
                    }
                }
                m
            }
            serde_json::Value::Null => serde_json::Map::new(),
            other => {
                let mut m = serde_json::Map::new();
                m.insert("value".into(), other);
                m
            }
        };
        let seq = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let seq = inner.next;
            let entry = JournalEntry {
                seq: inner.next,
                at_ms: now_ms,
                kind: kind.to_owned(),
                conversation: conversation.cloned(),
                data,
            };
            inner.next += 1;
            if let Some(sink) = &mut inner.sink {
                let line = serde_json::to_string(&entry).expect("entries serialise");
                if let Err(e) = writeln!(sink.file, "{line}") {
                    tracing::warn!(path = %sink.path.display(), error = %e, "journal kept in memory only from now");
                    inner.sink = None;
                }
            }
            inner.entries.push_back(entry);
            self.prune(&mut inner, now_ms);
            seq
        };
        self.written.notify_waiters();
        seq
    }

    fn prune(&self, inner: &mut Inner, now_ms: u64) {
        let mut dropped = 0;
        while inner
            .entries
            .front()
            .is_some_and(|e| e.at_ms + self.keep_ms < now_ms || inner.entries.len() > self.max)
        {
            inner.entries.pop_front();
            dropped += 1;
        }
        inner.stale += dropped;
        // Rewrite the file once it holds as many dropped lines as kept ones.
        if inner.stale > 0 && inner.stale >= inner.entries.len().max(1_000) {
            inner.stale = 0;
            if let Some(path) = inner.sink.as_ref().map(|s| s.path.clone()) {
                match rewrite(&path, &inner.entries) {
                    Ok(file) => inner.sink = Some(Sink { path, file }),
                    Err(e) => {
                        tracing::warn!(path = %path.display(), error = %e, "could not compact the journal")
                    }
                }
            }
        }
    }

    /// The entries written at `since_ms` or later, oldest first.
    pub fn since(&self, since_ms: u64) -> Vec<JournalEntry> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let start = inner.entries.partition_point(|e| e.at_ms < since_ms);
        inner.entries.range(start..).cloned().collect()
    }

    /// The entries after `after`, oldest first, at most `limit`, only
    /// `conversation`'s if given; with the oldest sequence number kept and
    /// the `after` to ask with next.
    pub fn read(
        &self,
        after: Option<u64>,
        conversation: Option<&MessageId>,
        limit: usize,
    ) -> (Vec<JournalEntry>, u64, u64) {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let first = inner.entries.front().map_or(inner.next, |e| e.seq);
        let after = after.unwrap_or(0);
        let start = inner.entries.partition_point(|e| e.seq <= after);
        let mut next = inner.next.saturating_sub(1).max(after);
        let mut items = Vec::new();
        for e in inner.entries.range(start..) {
            if conversation.is_some_and(|c| e.conversation.as_ref() != Some(c)) {
                continue;
            }
            if items.len() == limit {
                next = items.last().map_or(after, |e: &JournalEntry| e.seq);
                break;
            }
            items.push(e.clone());
        }
        (items, first, next)
    }
}

fn append_to(path: &Path) -> std::io::Result<std::fs::File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
}

/// Replaces the file with `entries`, through a file beside it, so a crash
/// leaves the old one whole. Returns the file opened for appending.
fn rewrite(path: &Path, entries: &VecDeque<JournalEntry>) -> std::io::Result<std::fs::File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("jsonl.tmp");
    {
        let mut f = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        for e in entries {
            writeln!(
                f,
                "{}",
                serde_json::to_string(e).expect("entries serialise")
            )?;
        }
        f.flush()?;
    }
    std::fs::rename(&tmp, path)?;
    append_to(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn id(s: &str) -> MessageId {
        MessageId::new(s).unwrap()
    }

    #[test]
    fn reads_after_a_sequence_number_and_by_conversation() {
        let j = Journal::memory(DAY_MS);
        j.record(1, "published", Some(&id("a")), json!({"from": "x"}));
        j.record(2, "published", Some(&id("b")), json!({}));
        j.record(3, "collected", Some(&id("a")), json!({"by": "y"}));
        let (items, first, next) = j.read(None, None, 100);
        assert_eq!((items.len(), first, next), (3, 1, 3));
        let (items, _, next) = j.read(Some(1), Some(&id("a")), 100);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, "collected");
        assert_eq!(items[0].data["by"], "y");
        assert_eq!(next, 3);
        let (items, _, next) = j.read(None, None, 2);
        assert_eq!((items.len(), next), (2, 2));
        let (items, _, next) = j.read(Some(3), None, 100);
        assert_eq!((items.len(), next), (0, 3));
    }

    #[test]
    fn off_records_nothing() {
        let j = Journal::off();
        j.record(1, "published", None, json!({}));
        assert!(j.read(None, None, 10).0.is_empty());
        assert!(!j.is_on());
    }

    #[test]
    fn a_journal_file_outlives_a_restart_and_drops_what_is_old() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.jsonl");
        {
            let j = Journal::open_capped(&path, 1_000, 100, 0);
            j.record(10, "published", Some(&id("a")), json!({}));
            j.record(2_000, "published", Some(&id("b")), json!({}));
            j.record(2_100, "checked", Some(&id("b")), json!({"checks": []}));
        }
        let j = Journal::open_capped(&path, 1_000, 100, 2_500);
        let (items, first, _) = j.read(None, None, 100);
        assert_eq!(items.len(), 2);
        assert_eq!(first, 2);
        j.record(2_600, "collected", Some(&id("b")), json!({}));
        let (items, _, next) = j.read(Some(3), None, 100);
        assert_eq!((items[0].seq, next), (4, 4));
        let lines = std::fs::read_to_string(&path).unwrap().lines().count();
        assert_eq!(lines, 3);
    }

    #[test]
    fn a_full_journal_drops_the_oldest() {
        let j = Journal::new(true, DAY_MS, 3, VecDeque::new());
        for t in 0..5 {
            j.record(t, "published", None, json!({}));
        }
        let (items, first, _) = j.read(None, None, 10);
        assert_eq!((items.len(), first), (3, 3));
    }

    #[test]
    fn data_never_clashes_with_an_entrys_own_fields() {
        let j = Journal::memory(60_000);
        j.record(
            1,
            "trust",
            None,
            serde_json::json!({"kind": "service", "seq": 9, "node": "ci-1"}),
        );
        let e = j.since(0).pop().unwrap();
        let line = serde_json::to_string(&e).unwrap();
        let back: JournalEntry = serde_json::from_str(&line).unwrap();
        assert_eq!(back.kind, "trust");
        assert_eq!(back.seq, e.seq);
        assert_eq!(back.data["node"], "ci-1");
    }
}
