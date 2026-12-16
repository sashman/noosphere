//! Where the node keeps the envelopes that pass through it.
//!
//! The node needs recent envelopes for two things: building each
//! participant's profile for the relevance check, and answering inspection
//! requests. Held messages and presence live in the node itself.

use std::collections::VecDeque;

use noosphere_core::{CategoryId, Envelope, MessageId, ParticipantId};

pub trait Store: Send {
    fn append(&mut self, envelope: Envelope);

    /// Newest first, optionally only one category, at most `limit`.
    fn recent(&self, category: Option<&CategoryId>, limit: usize) -> Vec<Envelope>;

    /// Newest first: what one participant has published, at most `limit`.
    fn published_by(&self, who: &ParticipantId, limit: usize) -> Vec<Envelope>;

    /// One envelope by id, if it is still kept.
    fn get(&self, id: &MessageId) -> Option<Envelope>;
}

/// Keeps the most recent envelopes in memory. Lost when the node stops.
#[derive(Debug)]
pub struct MemoryStore {
    log: VecDeque<Envelope>,
    capacity: usize,
}

impl MemoryStore {
    pub fn new(capacity: usize) -> Self {
        Self {
            log: VecDeque::new(),
            capacity: capacity.max(1),
        }
    }
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self::new(10_000)
    }
}

impl Store for MemoryStore {
    fn append(&mut self, envelope: Envelope) {
        if self.log.len() == self.capacity {
            self.log.pop_front();
        }
        self.log.push_back(envelope);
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
        self.log.iter().rev().find(|e| &e.id == id).cloned()
    }
}
