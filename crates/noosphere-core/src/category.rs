//! Categories: the kinds of information exchanged on the mesh.
//!
//! The six defaults ship with every registry. Anyone can register more.
//! A participant that meets an envelope whose category it does not know
//! still carries and stores it, and simply does not act on it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::id::CategoryId;

/// The default categories, by id.
pub mod defaults {
    pub const PRESENCE: &str = "presence";
    pub const INTENT: &str = "intent";
    pub const IN_FLIGHT: &str = "in-flight";
    pub const DECISION: &str = "decision";
    pub const ASK: &str = "ask";
    pub const FINDING: &str = "finding";
    pub const RECEIPT: &str = "receipt";
    pub const REPORT: &str = "report";
}

/// What a category declares about itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryDef {
    pub id: CategoryId,
    /// One line on what an envelope of this category carries.
    pub description: String,
    /// Whether the relevance check runs on it before delivery. Categories
    /// sent to a named participant, such as a reply, usually skip it.
    #[serde(default)]
    pub relevance_checked: bool,
    /// Whether it asks for an answer, and so goes to the receiver's front
    /// door (its ambassador, when one is running) rather than straight to
    /// its human's session. Replies to the receiver's own messages always
    /// go to the session.
    #[serde(default)]
    pub front_door: bool,
}

impl CategoryDef {
    fn builtin(id: &str, description: &str, relevance_checked: bool, front_door: bool) -> Self {
        Self {
            id: CategoryId::new(id).expect("built-in category ids are valid"),
            description: description.to_owned(),
            relevance_checked,
            front_door,
        }
    }
}

/// Whether registering a category replaced an existing definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Registered {
    New,
    Replaced,
}

/// The categories a participant or node understands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryRegistry {
    defs: BTreeMap<CategoryId, CategoryDef>,
}

impl CategoryRegistry {
    /// A registry with no categories at all.
    pub fn empty() -> Self {
        Self {
            defs: BTreeMap::new(),
        }
    }

    /// A registry holding the seven default categories.
    pub fn with_defaults() -> Self {
        use defaults::*;
        let mut r = Self::empty();
        for def in [
            CategoryDef::builtin(
                PRESENCE,
                "Who a participant is, what it is for, and how to reach its front door.",
                false,
                false,
            ),
            CategoryDef::builtin(
                INTENT,
                "What a participant is about to build and what that touches.",
                true,
                true,
            ),
            CategoryDef::builtin(
                IN_FLIGHT,
                "What a participant is working on now.",
                true,
                false,
            ),
            CategoryDef::builtin(
                DECISION,
                "A durable choice others should build against, such as an interface or convention.",
                true,
                false,
            ),
            CategoryDef::builtin(ASK, "A question or need put to the mesh.", true, true),
            CategoryDef::builtin(
                RECEIPT,
                "A short answer that needs no reply: nothing to say, accepted, declined, or waiting.",
                false,
                false,
            ),
            CategoryDef::builtin(
                FINDING,
                "The outcome of a conversation: an overlap, an incompatibility, or a chance to reuse.",
                false,
                false,
            ),
            CategoryDef::builtin(
                REPORT,
                "What a node counted at its edges, for its org node: counts, with no message text.",
                false,
                false,
            ),
        ] {
            r.register(def);
        }
        r
    }

    /// Adds a category, or replaces the definition of one with the same id.
    pub fn register(&mut self, def: CategoryDef) -> Registered {
        match self.defs.insert(def.id.clone(), def) {
            None => Registered::New,
            Some(_) => Registered::Replaced,
        }
    }

    pub fn get(&self, id: &CategoryId) -> Option<&CategoryDef> {
        self.defs.get(id)
    }

    pub fn understands(&self, id: &CategoryId) -> bool {
        self.defs.contains_key(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &CategoryDef> {
        self.defs.values()
    }
}

impl Default for CategoryRegistry {
    fn default() -> Self {
        Self::with_defaults()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cat(s: &str) -> CategoryId {
        CategoryId::new(s).unwrap()
    }

    #[test]
    fn defaults_are_present() {
        let r = CategoryRegistry::with_defaults();
        let ids: Vec<_> = r.iter().map(|d| d.id.as_str()).collect();
        for id in [
            "presence",
            "intent",
            "in-flight",
            "decision",
            "ask",
            "finding",
            "receipt",
            "report",
        ] {
            assert!(ids.contains(&id), "missing {id}");
        }
        assert_eq!(ids.len(), 8);
        assert!(r.get(&cat("intent")).unwrap().relevance_checked);
        assert!(!r.get(&cat("finding")).unwrap().relevance_checked);
        let front: Vec<_> = r
            .iter()
            .filter(|d| d.front_door)
            .map(|d| d.id.as_str())
            .collect();
        assert_eq!(front, ["ask", "intent"]);
    }

    #[test]
    fn categories_can_be_added_and_replaced() {
        let mut r = CategoryRegistry::with_defaults();
        let review = CategoryDef {
            id: cat("acme/review"),
            description: "Asks for a design review.".into(),
            relevance_checked: true,
            front_door: true,
        };
        assert!(!r.understands(&review.id));
        assert_eq!(r.register(review.clone()), Registered::New);
        assert!(r.understands(&review.id));
        assert_eq!(r.register(review), Registered::Replaced);
    }
}
