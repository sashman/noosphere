//! Typed bodies for the default categories.
//!
//! These are conveniences for code that understands a category. On the wire
//! a body is plain JSON, so the shapes can grow: unknown fields are ignored
//! when reading, and new optional fields can be added without breaking
//! older participants.

use serde::{Deserialize, Serialize};

use crate::category::defaults;
use crate::id::MessageId;

/// A body that belongs to one category.
pub trait Body: Serialize {
    const CATEGORY: &'static str;
}

/// Who a participant is and what it is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presence {
    /// Human-readable name, such as "Bob's API session".
    pub name: String,
    /// What this participant works on, in a sentence.
    #[serde(default)]
    pub purpose: Option<String>,
    /// Repositories it works in.
    #[serde(default)]
    pub repos: Vec<String>,
    /// Repositories it depends on: libraries it imports, services it
    /// calls. Work announced in one of them reaches it.
    #[serde(default)]
    pub uses: Vec<String>,
    /// The person who owns it, if they choose to say.
    #[serde(default)]
    pub owner: Option<String>,
    /// The harness its session runs in and what that can do. A join that
    /// leaves it out keeps the one already known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<crate::Harness>,
}

impl Body for Presence {
    const CATEGORY: &'static str = defaults::PRESENCE;
}

/// What a participant is about to build and what that touches.
///
/// Decided 16 December 2026: a one-line summary, the repo, the paths touched,
/// and the plan text. Topics added 18 December 2026, after the disclosure
/// evaluation: other machines get the interests first and the plan only on
/// a match.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Intent {
    pub summary: String,
    #[serde(default)]
    pub repo: Option<String>,
    /// Paths or path prefixes the work will touch, relative to the repo.
    #[serde(default)]
    pub paths: Vec<String>,
    /// The plan as the agent wrote it.
    #[serde(default)]
    pub plan: Option<String>,
    /// Short terms naming what the plan builds, calls or changes: services,
    /// APIs, events, libraries, fields, mechanisms. What other machines
    /// match on when the plan itself is withheld.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<String>,
    /// Set on the copy another machine receives when the sender's node keeps
    /// the plan back until a participant there matches.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plan_withheld: bool,
    /// Set on the copy another machine receives when the sender never lets
    /// a plan leave its machine (`share-plans: never`): there is nothing to
    /// fetch.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plan_private: bool,
    /// How far along the work is, if the sender says. A hint for how
    /// loudly to raise a finding, never for whether one applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<crate::work::Progress>,
    /// The sender's own items this work is, such as a ticket or a work item.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<crate::work::NativeRef>,
}

impl Body for Intent {
    const CATEGORY: &'static str = defaults::INTENT;
}

/// What a participant is working on now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InFlight {
    pub summary: String,
    #[serde(default)]
    pub repo: Option<String>,
    #[serde(default)]
    pub paths: Vec<String>,
    /// The intent this work came from, if it was published.
    #[serde(default)]
    pub intent: Option<MessageId>,
    /// Short terms for what the work touches, as in an intent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<String>,
    /// Inferred from what the factory did (its telemetry), not said by it.
    /// The node keeps an observation for the relevance check for a day.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub observed: bool,
}

impl Body for InFlight {
    const CATEGORY: &'static str = defaults::IN_FLIGHT;
}

/// A durable choice others should build against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub summary: String,
    #[serde(default)]
    pub rationale: Option<String>,
    /// Where it is written down: a file, an ADR, a URL.
    #[serde(default)]
    pub reference: Option<String>,
}

impl Body for Decision {
    const CATEGORY: &'static str = defaults::DECISION;
}

/// A question or need put to the mesh.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub question: String,
    #[serde(default)]
    pub context: Option<String>,
}

impl Body for Ask {
    const CATEGORY: &'static str = defaults::ASK;
}

/// What a finding is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FindingKind {
    /// Two pieces of work duplicate each other.
    Overlap,
    /// Two pieces of work will not fit together.
    Incompatibility,
    /// Existing work could be used instead of building something new.
    Reuse,
    /// Anything else; the summary says what.
    #[serde(untagged)]
    Other(String),
}

/// Whether a finding should interrupt its human or wait for a digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Urgency {
    /// Affects work in flight; raise it now.
    Interrupt,
    /// Useful but not urgent.
    #[default]
    Digest,
}

/// The outcome of a conversation between participants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub kind: FindingKind,
    pub summary: String,
    #[serde(default)]
    pub recommendation: Option<String>,
    /// The envelopes the finding is about, such as the intent that started it.
    #[serde(default)]
    pub about: Vec<MessageId>,
    #[serde(default)]
    pub urgency: Urgency,
    /// Items in either factory the finding concerns, so each human can find
    /// the work in their own system.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<crate::work::NativeRef>,
}

impl Body for Finding {
    const CATEGORY: &'static str = defaults::FINDING;
}

/// What a receipt says about the message it answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReceiptStatus {
    /// Looked at it; nothing to say. Lets a sender stop waiting early.
    Nothing,
    /// The finding or answer is taken up.
    Accepted,
    /// Considered and not taken up.
    Declined,
    /// The sender is waiting on the receiver before going on.
    Waiting,
    /// Anything else; the note says what.
    #[serde(untagged)]
    Other(String),
}

/// A short answer to a message that needs no reply of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub status: ReceiptStatus,
    #[serde(default)]
    pub note: Option<String>,
}

impl Body for Receipt {
    const CATEGORY: &'static str = defaults::RECEIPT;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_bodies_parse_with_defaults() {
        let i: Intent = serde_json::from_str(r#"{"summary": "x"}"#).unwrap();
        assert!(i.paths.is_empty() && i.repo.is_none() && i.plan.is_none());
        let f: Finding = serde_json::from_str(r#"{"kind": "reuse", "summary": "x"}"#).unwrap();
        assert_eq!(f.urgency, Urgency::Digest);
    }

    #[test]
    fn receipts_read_known_and_new_statuses() {
        let r: Receipt = serde_json::from_str(r#"{"status": "nothing"}"#).unwrap();
        assert_eq!(r.status, ReceiptStatus::Nothing);
        let r: Receipt = serde_json::from_str(r#"{"status": "on-hold", "note": "x"}"#).unwrap();
        assert_eq!(r.status, ReceiptStatus::Other("on-hold".into()));
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let i: Intent = serde_json::from_str(r#"{"summary": "x", "estimate_hours": 3}"#).unwrap();
        assert_eq!(i.summary, "x");
    }

    #[test]
    fn finding_kind_accepts_new_kinds() {
        let f: Finding =
            serde_json::from_str(r#"{"kind": "security-concern", "summary": "x"}"#).unwrap();
        assert_eq!(f.kind, FindingKind::Other("security-concern".into()));
        let v = serde_json::to_value(&f).unwrap();
        assert_eq!(v["kind"], "security-concern");
    }
}
