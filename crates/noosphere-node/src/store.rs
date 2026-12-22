//! Where the node keeps the envelopes that pass through it, and who has
//! collected each.
//!
//! The node needs recent envelopes for building each participant's profile
//! for the relevance check, for recognising an envelope it already has, and
//! for answering inspection requests. Who collected what lets a node that
//! restarts give a participant what they had not collected yet, and nothing
//! they had. Held queues and presence live in the node itself.

use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::PathBuf;

use noosphere_core::{CategoryId, Envelope, MessageId, ParticipantId};
use noosphere_transport::protocol::Collected;
use serde::{Deserialize, Serialize};

/// How many envelopes a store keeps unless told otherwise.
pub const DEFAULT_STORE_MAX: usize = 10_000;

pub trait Store: Send {
    /// Keeps `envelope`. One whose id the store already keeps is ignored:
    /// the first copy stays.
    fn append(&mut self, envelope: Envelope);

    /// Newest first, optionally only one category, at most `limit`.
    fn recent(&self, category: Option<&CategoryId>, limit: usize) -> Vec<Envelope>;

    /// Newest first: what one participant has published, at most `limit`.
    fn published_by(&self, who: &ParticipantId, limit: usize) -> Vec<Envelope>;

    /// One envelope by id, if it is still kept.
    fn get(&self, id: &MessageId) -> Option<Envelope>;

    /// Records that a kept envelope was collected.
    fn mark_collected(&mut self, id: &MessageId, collected: Collected);

    /// Who has collected an envelope, oldest first.
    fn collected(&self, id: &MessageId) -> Vec<Collected>;
}

/// Keeps the most recent envelopes in memory. Lost when the node stops.
#[derive(Debug)]
pub struct MemoryStore {
    log: VecDeque<Envelope>,
    index: HashMap<MessageId, Envelope>,
    collected: HashMap<MessageId, Vec<Collected>>,
    capacity: usize,
}

impl MemoryStore {
    pub fn new(capacity: usize) -> Self {
        Self {
            log: VecDeque::new(),
            index: HashMap::new(),
            collected: HashMap::new(),
            capacity: capacity.max(1),
        }
    }

    /// Appends, unless the id is kept already; the envelope dropped for
    /// room, with its collections. Keeping one id once matters: dropping
    /// the older of two copies would take the index entry of the newer.
    fn push(&mut self, envelope: Envelope) -> Option<(Envelope, usize)> {
        if self.index.contains_key(&envelope.id) {
            return None;
        }
        let dropped = if self.log.len() == self.capacity {
            self.log.pop_front().map(|old| {
                self.index.remove(&old.id);
                let n = self.collected.remove(&old.id).map_or(0, |c| c.len());
                (old, n)
            })
        } else {
            None
        };
        self.index.insert(envelope.id.clone(), envelope.clone());
        self.log.push_back(envelope);
        dropped
    }

    fn collect(&mut self, id: &MessageId, collected: Collected) -> bool {
        if !self.index.contains_key(id) {
            return false;
        }
        self.collected
            .entry(id.clone())
            .or_default()
            .push(collected);
        true
    }
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self::new(DEFAULT_STORE_MAX)
    }
}

impl Store for MemoryStore {
    fn append(&mut self, envelope: Envelope) {
        self.push(envelope);
    }

    fn recent(&self, category: Option<&CategoryId>, limit: usize) -> Vec<Envelope> {
        self.log
            .iter()
            .rev()
            .filter(|e| category.is_none_or(|c| &e.category == c))
            .take(limit)
            .cloned()
            .collect()
    }

    fn published_by(&self, who: &ParticipantId, limit: usize) -> Vec<Envelope> {
        self.log
            .iter()
            .rev()
            .filter(|e| &e.from == who)
            .take(limit)
            .cloned()
            .collect()
    }

    fn get(&self, id: &MessageId) -> Option<Envelope> {
        self.index.get(id).cloned()
    }

    fn mark_collected(&mut self, id: &MessageId, collected: Collected) {
        self.collect(id, collected);
    }

    fn collected(&self, id: &MessageId) -> Vec<Collected> {
        self.collected.get(id).cloned().unwrap_or_default()
    }
}

/// One line of a store file.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Line {
    Envelope(Envelope),
    Collected { id: MessageId, by: Collected },
}

/// A [`MemoryStore`] that is also written to a file, one line per envelope
/// or collection, so it outlives a restart. Lines are not synced one by
/// one: a crash of the machine can lose the last few.
pub struct FileStore {
    mem: MemoryStore,
    path: PathBuf,
    out: Option<std::fs::File>,
    /// Lines in the file for what the store no longer keeps.
    stale: usize,
}

impl FileStore {
    /// The store kept in `path`. A missing file starts an empty store; one
    /// that cannot be written leaves the store in memory only.
    pub fn open(path: impl Into<PathBuf>, capacity: usize) -> Self {
        let path = path.into();
        // It holds message text: an older release may have left it readable.
        noosphere_transport::private::make_private(&path);
        let mut mem = MemoryStore::new(capacity);
        let mut bad = 0usize;
        if let Ok(text) = std::fs::read_to_string(&path) {
            for line in text.lines() {
                match serde_json::from_str::<Line>(line) {
                    Ok(Line::Envelope(e)) => {
                        mem.push(e);
                    }
                    Ok(Line::Collected { id, by }) => {
                        mem.collect(&id, by);
                    }
                    // A torn last line, from a crash mid-write.
                    Err(_) => bad += 1,
                }
            }
        }
        if bad > 0 {
            tracing::warn!(path = %path.display(), lines = bad, "skipped unreadable store lines");
        }
        let mut store = Self {
            mem,
            path,
            out: None,
            stale: 0,
        };
        match store.rewrite() {
            Ok(()) => {
                tracing::info!(path = %store.path.display(), envelopes = store.mem.log.len(), "message store")
            }
            Err(e) => {
                tracing::warn!(path = %store.path.display(), error = %e, "message store kept in memory only")
            }
        }
        store
    }

    /// Writes what is kept afresh and opens the file to append to.
    fn rewrite(&mut self) -> std::io::Result<()> {
        let tmp = self.path.with_extension("tmp");
        {
            let mut w =
                std::io::BufWriter::new(noosphere_transport::private::create_private(&tmp)?);
            for e in &self.mem.log {
                serde_json::to_writer(&mut w, &Line::Envelope(e.clone()))?;
                w.write_all(b"\n")?;
                for c in self.mem.collected.get(&e.id).into_iter().flatten() {
                    serde_json::to_writer(
                        &mut w,
                        &Line::Collected {
                            id: e.id.clone(),
                            by: c.clone(),
                        },
                    )?;
                    w.write_all(b"\n")?;
                }
            }
            w.flush()?;
        }
        std::fs::rename(&tmp, &self.path)?;
        self.out = Some(noosphere_transport::private::append_private(&self.path)?);
        self.stale = 0;
        Ok(())
    }

    fn write(&mut self, line: &Line) {
        let Some(out) = &mut self.out else { return };
        let mut bytes = serde_json::to_vec(line).expect("a store line serialises");
        bytes.push(b'\n');
        if let Err(e) = out.write_all(&bytes) {
            tracing::warn!(path = %self.path.display(), error = %e, "message store kept in memory only from now");
            self.out = None;
        }
    }
}

impl Store for FileStore {
    fn append(&mut self, envelope: Envelope) {
        if self.mem.index.contains_key(&envelope.id) {
            return;
        }
        self.write(&Line::Envelope(envelope.clone()));
        if let Some((_, collections)) = self.mem.push(envelope) {
            self.stale += 1 + collections;
        }
        // Rewritten once what was dropped is as much as what is kept.
        if self.out.is_some()
            && self.stale >= self.mem.capacity.max(100)
            && let Err(e) = self.rewrite()
        {
            tracing::warn!(path = %self.path.display(), error = %e, "could not compact the message store");
        }
    }

    fn recent(&self, category: Option<&CategoryId>, limit: usize) -> Vec<Envelope> {
        self.mem.recent(category, limit)
    }

    fn published_by(&self, who: &ParticipantId, limit: usize) -> Vec<Envelope> {
        self.mem.published_by(who, limit)
    }

    fn get(&self, id: &MessageId) -> Option<Envelope> {
        self.mem.get(id)
    }

    fn mark_collected(&mut self, id: &MessageId, collected: Collected) {
        if self.mem.collect(id, collected.clone()) {
            self.write(&Line::Collected {
                id: id.clone(),
                by: collected,
            });
        }
    }

    fn collected(&self, id: &MessageId) -> Vec<Collected> {
        self.mem.collected(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noosphere_transport::protocol::Seat;
    use std::path::Path;

    fn env(n: u64) -> Envelope {
        serde_json::from_value(serde_json::json!({
            "id": format!("{n:011x}-0-a"),
            "from": "p/a/x",
            "to": {"kind": "mesh"},
            "category": "intent",
            "sent_at_ms": n,
            "body": {"summary": "s"}
        }))
        .unwrap()
    }

    fn by(who: &str) -> Collected {
        Collected {
            by: ParticipantId::new(who).unwrap(),
            seat: Seat::Session,
            at_ms: 1,
        }
    }

    fn lines(path: &Path) -> usize {
        std::fs::read_to_string(path).unwrap().lines().count()
    }

    #[test]
    fn a_file_store_outlives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("messages.jsonl");
        let mut s = FileStore::open(&path, 100);
        s.append(env(1));
        s.append(env(2));
        s.mark_collected(&env(1).id, by("bob"));
        // Not kept, so not recorded.
        s.mark_collected(&env(9).id, by("bob"));
        drop(s);

        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("{\"envelope\":{\"id\"");
        std::fs::write(&path, text).unwrap();

        let s = FileStore::open(&path, 100);
        assert!(s.get(&env(1).id).is_some() && s.get(&env(2).id).is_some());
        assert_eq!(s.collected(&env(1).id), vec![by("bob")]);
        assert!(s.collected(&env(2).id).is_empty());
        assert_eq!(s.recent(None, 10)[0].id, env(2).id, "newest first");
        assert_eq!(lines(&path), 3, "rewritten without the torn line");
    }

    #[test]
    fn an_id_kept_twice_is_kept_once() {
        let mut s = MemoryStore::new(2);
        s.append(env(1));
        let mut again = env(1);
        again.sent_at_ms = 99;
        s.append(again);
        assert_eq!(s.recent(None, 10).len(), 1, "the second copy is ignored");
        assert_eq!(s.get(&env(1).id).unwrap().sent_at_ms, 1, "the first stays");
        // Filling the store drops the one copy, and leaves the rest whole.
        s.append(env(2));
        s.append(env(3));
        assert!(s.get(&env(1).id).is_none());
        assert!(s.get(&env(2).id).is_some() && s.get(&env(3).id).is_some());
        // Appended again after it was dropped, it is kept again.
        s.append(env(1));
        s.append(env(1));
        s.append(env(4));
        assert!(s.get(&env(1).id).is_some(), "{:?}", s.recent(None, 10));

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("messages.jsonl");
        let mut f = FileStore::open(&path, 10);
        f.append(env(1));
        f.append(env(1));
        assert_eq!(lines(&path), 1, "written once");
    }

    #[test]
    fn a_full_file_store_drops_the_oldest_and_compacts_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("messages.jsonl");
        let mut s = FileStore::open(&path, 100);
        for n in 1..=350 {
            s.append(env(n));
            s.mark_collected(&env(n).id, by("bob"));
        }
        assert!(s.get(&env(250).id).is_none());
        assert!(s.get(&env(251).id).is_some());
        assert!(lines(&path) <= 4 * 100, "compacted: {}", lines(&path));
        drop(s);
        let s = FileStore::open(&path, 100);
        let kept = s.recent(None, 1_000);
        assert_eq!(kept.len(), 100);
        assert_eq!(kept.last().unwrap().id, env(251).id);
        assert_eq!(s.collected(&env(300).id).len(), 1);
    }
}
