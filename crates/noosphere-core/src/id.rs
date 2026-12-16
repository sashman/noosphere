//! Validated identifiers.
//!
//! Identifiers are plain strings on the wire. Validation happens when one is
//! constructed or deserialized, so the rest of the system can rely on them.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Why a string was rejected as an identifier.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    #[error("{kind} must not be empty")]
    Empty { kind: &'static str },
    #[error("{kind} is {len} bytes; the limit is {max}")]
    TooLong {
        kind: &'static str,
        len: usize,
        max: usize,
    },
    #[error("{kind} {value:?} contains {ch:?}; allowed: {allowed}")]
    BadChar {
        kind: &'static str,
        value: String,
        ch: char,
        allowed: &'static str,
    },
    #[error("{kind} {value:?} must start and end with a letter or digit")]
    BadEdge { kind: &'static str, value: String },
}

fn validate(
    kind: &'static str,
    value: &str,
    max: usize,
    allowed: &'static str,
    ok: impl Fn(char) -> bool,
) -> Result<(), IdError> {
    if value.is_empty() {
        return Err(IdError::Empty { kind });
    }
    if value.len() > max {
        return Err(IdError::TooLong {
            kind,
            len: value.len(),
            max,
        });
    }
    if let Some(ch) = value.chars().find(|c| !ok(*c)) {
        return Err(IdError::BadChar {
            kind,
            value: value.to_owned(),
            ch,
            allowed,
        });
    }
    let edge = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    if !edge(value.chars().next()) || !edge(value.chars().last()) {
        return Err(IdError::BadEdge {
            kind,
            value: value.to_owned(),
        });
    }
    Ok(())
}

macro_rules! string_id {
    ($(#[$doc:meta])* $name:ident, $kind:literal, $max:literal, $allowed:literal, $ok:expr) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Result<Self, IdError> {
                let value = value.into();
                validate($kind, &value, $max, $allowed, $ok)?;
                Ok(Self(value))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = IdError;
            fn try_from(value: String) -> Result<Self, IdError> {
                Self::new(value)
            }
        }

        impl TryFrom<&str> for $name {
            type Error = IdError;
            fn try_from(value: &str) -> Result<Self, IdError> {
                Self::new(value)
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> String {
                id.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

string_id!(
    /// Names a participant on the mesh: a factory's front door, which may be
    /// a single agent or many. Examples: `bob-laptop/api-session`, `alice.rig`.
    ParticipantId,
    "participant id",
    128,
    "ASCII letters, digits, '-', '_', '.', '/', ':', '@'",
    |c: char| c.is_ascii_alphanumeric() || "-_./:@".contains(c)
);

string_id!(
    /// Names a category. The defaults are single words such as `intent`;
    /// categories added by others should be namespaced, such as `acme/review`.
    CategoryId,
    "category id",
    64,
    "lowercase ASCII letters, digits, '-', '.', '/'",
    |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "-./".contains(c)
);

string_id!(
    /// Names one envelope. Assigned by whoever creates the envelope, usually
    /// the node; unique within a mesh.
    MessageId,
    "message id",
    64,
    "ASCII letters, digits, '-', '_'",
    |c: char| c.is_ascii_alphanumeric() || "-_".contains(c)
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_typical_ids() {
        assert!(ParticipantId::new("bob-laptop/api-session").is_ok());
        assert!(ParticipantId::new("alice@rig:1").is_ok());
        assert!(CategoryId::new("intent").is_ok());
        assert!(CategoryId::new("acme/review-request").is_ok());
        assert!(MessageId::new("01HZX3-abc_9").is_ok());
    }

    #[test]
    fn rejects_bad_ids() {
        assert_eq!(
            CategoryId::new(""),
            Err(IdError::Empty {
                kind: "category id"
            })
        );
        assert!(matches!(
            CategoryId::new("Intent"),
            Err(IdError::BadChar { ch: 'I', .. })
        ));
        assert!(matches!(
            ParticipantId::new("bob session"),
            Err(IdError::BadChar { ch: ' ', .. })
        ));
        assert!(matches!(
            ParticipantId::new("/bob"),
            Err(IdError::BadEdge { .. })
        ));
        assert!(matches!(
            MessageId::new("x".repeat(65)),
            Err(IdError::TooLong { len: 65, .. })
        ));
    }

    #[test]
    fn deserialization_validates() {
        let ok: ParticipantId = serde_json::from_str("\"bob\"").unwrap();
        assert_eq!(ok.as_str(), "bob");
        assert!(serde_json::from_str::<ParticipantId>("\"bob session\"").is_err());
        assert_eq!(serde_json::to_string(&ok).unwrap(), "\"bob\"");
    }
}
