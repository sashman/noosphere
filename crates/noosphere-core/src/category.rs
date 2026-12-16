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
}

impl CategoryDef {
    fn builtin(id: &str, description: &str, relevance_checked: bool) -> Self {
        Self {
            id: CategoryId::new(id).expect("built-in category ids are valid"),
            description: description.to_owned(),
            relevance_checked,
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

    /// A registry holding the six default categories.
    pub fn with_defaults() -> Self {
        use defaults::*;
        let mut r = Self::empty();
        for def in [
            CategoryDef::builtin(
                PRESENCE,
                "Who a participant is, what it is for, and how to reach its front door.",
                false,
            ),
            CategoryDef::builtin(
                INTENT,
                "What a participant is about to build and what that touches.",
                true,
            ),
            CategoryDef::builtin(IN_FLIGHT, "What a participant is working on now.", true),
            CategoryDef::builtin(
                DECISION,
                "A durable choice others should build against, such as an interface or convention.",
                true,
            ),
            CategoryDef::builtin(ASK, "A question or need put to the mesh.", true),
            CategoryDef::builtin(
                FINDING,
                "The outcome of a conversation: an overlap, an incompatibility, or a chance to reuse.",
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
        ] {
            assert!(ids.contains(&id), "missing {id}");
        }
        assert_eq!(ids.len(), 6);
        assert!(r.get(&cat("intent")).unwrap().relevance_checked);
        assert!(!r.get(&cat("finding")).unwrap().relevance_checked);
    }

    #[test]
    fn categories_can_be_added_and_replaced() {
        let mut r = CategoryRegistry::with_defaults();
        let review = CategoryDef {
            id: cat("acme/review"),
            description: "Asks for a design review.".into(),
            relevance_checked: true,
        };
        assert!(!r.understands(&review.id));
        assert_eq!(r.register(review.clone()), Registered::New);
        assert!(r.understands(&review.id));
        assert_eq!(r.register(review), Registered::Replaced);
    }
}
