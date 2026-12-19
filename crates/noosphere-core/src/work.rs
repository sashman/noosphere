//! Work events: what a factory is working on, in a shape that assumes no
//! workflow (DESIGN.md, "Work events assume no workflow").
//!
//! Factories do not announce intent; adapters infer it from whatever seam a
//! factory has, such as a queue, a tracker, a session or a git host. Each
//! adapter turns its own events into a [`WorkEvent`]. The scope is what the
//! mesh matches on. [`Progress`] is a coarse hint with no order, and the
//! factory's own event and items travel with it, namespaced and untouched.
//! Words like ticket, branch or pull request belong to the adapters that
//! use them, never to this module.

use serde::{Deserialize, Serialize};

/// Roughly how far along a piece of work is. An open set with no order: any
/// value can come first and any can be missing. It may shape how loudly a
/// finding is raised; it never decides whether two pieces of work relate.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Progress {
    /// Decided on or assigned, not started.
    Planned,
    /// Being worked on.
    Active,
    /// Changed since it was last seen.
    Changed,
    /// Put forward for others to take, review or merge.
    Proposed,
    /// Finished and in place.
    Landed,
    /// Dropped.
    Withdrawn,
    /// Any other word a factory needs.
    #[serde(untagged)]
    Other(String),
}

/// A reference to an item in a factory's own system, so a person can find
/// it: `openrig/qitem` `qitem-123`, `ticket` `ABC-12`, `git/branch` `fix-x`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NativeRef {
    /// What kind of item, namespaced by the system that owns it where the
    /// kind is not shared across systems.
    pub kind: String,
    pub id: String,
    /// Where a person can open it, if there is such a place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

impl NativeRef {
    pub fn new(kind: impl Into<String>, id: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            id: id.into(),
            url: None,
        }
    }
}

/// What a piece of work touches: the part the mesh matches on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope {
    /// One line: what the work is.
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// Paths or path prefixes it touches, relative to the repo.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Short terms naming what it builds, calls or changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<String>,
}

/// One thing an adapter saw happen to a piece of work in its factory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkEvent {
    /// Names the piece of work inside the factory, so later events about
    /// the same work are seen as more of it. Only the adapter knows how its
    /// factory groups work.
    pub key: String,
    #[serde(flatten)]
    pub scope: Scope,
    /// How far along the work is, if the factory says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
    /// The factory's own event, namespaced: `openrig/queue.created`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native: Option<String>,
    /// The factory's items this event is about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<NativeRef>,
    /// Who in the factory owns the work, in the factory's own terms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// Who or what it came from, in the factory's own terms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The longer text that came with it, such as the item's body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// What a gate inside a factory answers before an agent acts on something
/// the mesh has a finding about. Findings advise; only the factory's own
/// gate turns one of these into a block, under a policy its owner picks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "kebab-case")]
pub enum Verdict {
    /// Go ahead.
    Allow,
    /// Ask the factory's human first.
    Ask {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Do not go ahead.
    Deny {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Wait; ask again with this token, so a retry is the same decision.
    Defer { token: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_open() {
        let p: Progress = serde_json::from_str(r#""proposed""#).unwrap();
        assert_eq!(p, Progress::Proposed);
        let p: Progress = serde_json::from_str(r#""in-review""#).unwrap();
        assert_eq!(p, Progress::Other("in-review".into()));
        assert_eq!(serde_json::to_string(&p).unwrap(), r#""in-review""#);
    }

    #[test]
    fn a_bare_event_needs_only_a_key_and_summary() {
        let e: WorkEvent = serde_json::from_str(r#"{"key": "k", "summary": "s"}"#).unwrap();
        assert_eq!(e.scope.summary, "s");
        assert!(e.progress.is_none() && e.refs.is_empty() && e.native.is_none());
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v, serde_json::json!({"key": "k", "summary": "s"}));
    }

    #[test]
    fn events_keep_native_words_out_of_the_shape() {
        let e = WorkEvent {
            key: "ticket:ABC-1".into(),
            scope: Scope {
                summary: "Add retries".into(),
                ..Default::default()
            },
            progress: Some(Progress::Planned),
            native: Some("linear/issue.assigned".into()),
            refs: vec![NativeRef::new("ticket", "ABC-1")],
            owner: None,
            source: None,
            detail: None,
        };
        let back: WorkEvent = serde_json::from_value(serde_json::to_value(&e).unwrap()).unwrap();
        assert_eq!(back, e);
    }

    #[test]
    fn verdicts_round_trip() {
        let v: Verdict = serde_json::from_str(r#"{"verdict": "defer", "token": "t1"}"#).unwrap();
        assert_eq!(v, Verdict::Defer { token: "t1".into() });
        let v: Verdict = serde_json::from_str(r#"{"verdict": "ask"}"#).unwrap();
        assert_eq!(v, Verdict::Ask { reason: None });
    }
}
