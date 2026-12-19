//! The envelope: the one shape every message on the mesh takes.

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::body::Body;
use crate::id::{CategoryId, MessageId, ParticipantId};

/// Who an envelope is addressed to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "kebab-case")]
pub enum Recipient {
    /// Every participant the relevance check lets it through to.
    Mesh,
    /// One named participant. Replies and findings usually go this way.
    Participant(ParticipantId),
}

/// One message on the mesh.
///
/// The fields here are the fixed core. Everything category-specific lives
/// in `body`, which is kept as raw JSON so that envelopes of categories a
/// participant does not understand pass through unchanged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub id: MessageId,
    pub from: ParticipantId,
    pub to: Recipient,
    pub category: CategoryId,
    /// Short names of what the message is about, such as a component, an
    /// interface or a path prefix. Used for matching; may be empty.
    #[serde(default)]
    pub concerns: Vec<String>,
    /// The message this one answers, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<MessageId>,
    /// Milliseconds since the Unix epoch, set by the sender. Core reads no
    /// clock; callers supply the time.
    pub sent_at_ms: u64,
    pub body: serde_json::Value,
}

/// Why a body could not be read as the requested type.
#[derive(Debug, thiserror::Error)]
pub enum BodyError {
    #[error("envelope is category {actual}, not {expected}")]
    WrongCategory {
        expected: &'static str,
        actual: CategoryId,
    },
    #[error("body does not match category {category}: {source}")]
    Malformed {
        category: &'static str,
        #[source]
        source: serde_json::Error,
    },
}

/// Everything needed to build an envelope except its body.
#[derive(Debug, Clone)]
pub struct Header {
    pub id: MessageId,
    pub from: ParticipantId,
    pub to: Recipient,
    pub concerns: Vec<String>,
    pub in_reply_to: Option<MessageId>,
    pub sent_at_ms: u64,
}

impl Envelope {
    /// Builds an envelope from a typed body of a default category.
    pub fn new<B: Body>(header: Header, body: &B) -> Self {
        Self {
            id: header.id,
            from: header.from,
            to: header.to,
            category: CategoryId::new(B::CATEGORY).expect("body categories are valid ids"),
            concerns: header.concerns,
            in_reply_to: header.in_reply_to,
            sent_at_ms: header.sent_at_ms,
            body: serde_json::to_value(body).expect("bodies serialize to JSON"),
        }
    }

    /// Reads the body as a typed body, checking the category first.
    pub fn body_as<B: Body + DeserializeOwned>(&self) -> Result<B, BodyError> {
        if self.category.as_str() != B::CATEGORY {
            return Err(BodyError::WrongCategory {
                expected: B::CATEGORY,
                actual: self.category.clone(),
            });
        }
        serde_json::from_value(self.body.clone()).map_err(|source| BodyError::Malformed {
            category: B::CATEGORY,
            source,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::{Finding, FindingKind, Intent, Urgency};

    fn header() -> Header {
        Header {
            id: MessageId::new("m1").unwrap(),
            from: ParticipantId::new("bob").unwrap(),
            to: Recipient::Mesh,
            concerns: vec!["http-client".into()],
            in_reply_to: None,
            sent_at_ms: 1_765_900_000_000,
        }
    }

    fn intent() -> Intent {
        Intent {
            summary: "Add a retry wrapper to the HTTP client".into(),
            repo: Some("github.com/bob/api".into()),
            paths: vec!["src/http/".into()],
            plan: Some("1. Wrap send() with retries\n2. Exponential backoff".into()),
            ..Default::default()
        }
    }

    #[test]
    fn typed_round_trip_through_json() {
        let env = Envelope::new(header(), &intent());
        assert_eq!(env.category.as_str(), "intent");
        let json = serde_json::to_string(&env).unwrap();
        let back: Envelope = serde_json::from_str(&json).unwrap();
        assert_eq!(back, env);
        assert_eq!(back.body_as::<Intent>().unwrap(), intent());
    }

    #[test]
    fn wrong_category_is_refused() {
        let env = Envelope::new(header(), &intent());
        assert!(matches!(
            env.body_as::<Finding>(),
            Err(BodyError::WrongCategory {
                expected: "finding",
                ..
            })
        ));
    }

    #[test]
    fn unknown_categories_pass_through_unchanged() {
        let json = r#"{
            "id": "m9", "from": "carol", "to": {"kind": "mesh"},
            "category": "acme/review", "sent_at_ms": 1,
            "body": {"anything": ["the", "sender", "wants"], "n": 3}
        }"#;
        let env: Envelope = serde_json::from_str(json).unwrap();
        assert_eq!(env.category.as_str(), "acme/review");
        assert!(env.concerns.is_empty());
        let again: serde_json::Value = serde_json::to_value(&env).unwrap();
        assert_eq!(again["body"]["n"], 3);
    }

    #[test]
    fn addressed_finding() {
        let mut h = header();
        h.to = Recipient::Participant(ParticipantId::new("alice").unwrap());
        h.in_reply_to = Some(MessageId::new("m1").unwrap());
        let f = Finding {
            kind: FindingKind::Overlap,
            summary: "Bob's planned wrapper duplicates Alice's in-flight library.".into(),
            recommendation: Some("Bob consumes Alice's.".into()),
            about: vec![MessageId::new("m1").unwrap()],
            urgency: Urgency::Interrupt,
            refs: vec![],
        };
        let env = Envelope::new(h, &f);
        let v = serde_json::to_value(&env).unwrap();
        assert_eq!(v["to"]["kind"], "participant");
        assert_eq!(v["to"]["id"], "alice");
        assert_eq!(v["body"]["kind"], "overlap");
        assert_eq!(env.body_as::<Finding>().unwrap(), f);
    }
}
