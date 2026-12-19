//! What a participant's harness can do.
//!
//! A harness is the coding agent a session runs in: Claude Code, Codex,
//! opencode. The mesh does not depend on it; a participant is an id and a
//! presence whatever runs it. But harnesses differ in how well they can take
//! part, and the adapter contract (DESIGN.md, "Harness adapters") names five
//! jobs an adapter does, each with a fallback. A session says in its presence
//! which of them its harness does natively, so a person or a peer can see
//! what to expect from it.
//!
//! Specs are data, not code: the built-in ones cover the harnesses with an
//! adapter in this repository, and a project can declare its own under
//! `harness` in `.noosphere.json`.

use serde::{Deserialize, Serialize};

/// How plans reach the mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Plans {
    /// A hook publishes the plan as an intent and holds it before it runs.
    Hook,
    /// The session is told to announce work with `noosphere_publish_intent`,
    /// which holds for replies; nothing enforces that it does.
    #[default]
    Tool,
}

/// How the human approves what the session sends to the mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Approval {
    /// The MCP server asks in a dialog that no permission mode answers.
    Dialog,
    /// The harness's own permission prompt asks; a person can turn it off
    /// (an auto-approve mode), so this is weaker than a dialog.
    Permission,
    /// Nothing asks: the session sends on its own, or cannot send.
    #[default]
    None,
}

/// What one harness does natively. See the module docs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case", default)]
pub struct Harness {
    /// The harness's name, such as `claude-code`.
    pub name: String,
    pub plans: Plans,
    /// Whether an idle session is woken when something arrives for it.
    pub wake: bool,
    /// Whether a turn the mesh started is refused edits and commands until
    /// the human's next prompt.
    pub guard: bool,
    pub approval: Approval,
}

impl Harness {
    /// The spec for a harness with an adapter in this repository.
    pub fn builtin(name: &str) -> Option<Self> {
        let (plans, wake, guard, approval) = match name {
            "claude-code" => (Plans::Hook, true, true, Approval::Dialog),
            "codex" => (Plans::Tool, true, true, Approval::Dialog),
            "opencode" => (Plans::Hook, true, true, Approval::Permission),
            _ => return None,
        };
        Some(Self {
            name: name.into(),
            plans,
            wake,
            guard,
            approval,
        })
    }

    /// One line for a person: the harness and what it does.
    pub fn describe(&self) -> String {
        let plans = match self.plans {
            Plans::Hook => "plans held by a hook",
            Plans::Tool => "plans announced by the agent",
        };
        let approval = match self.approval {
            Approval::Dialog => "sends approved in a dialog",
            Approval::Permission => "sends approved by the harness's permission prompt",
            Approval::None => "sends not approved",
        };
        let mut parts = vec![plans, approval];
        if !self.wake {
            parts.push("not woken when idle");
        }
        if !self.guard {
            parts.push("woken turns not guarded");
        }
        format!("{} ({})", self.name, parts.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_specs_and_wire_shape() {
        let oc = Harness::builtin("opencode").unwrap();
        assert_eq!(oc.approval, Approval::Permission);
        assert!(Harness::builtin("unknown").is_none());
        let v = serde_json::to_value(&oc).unwrap();
        assert_eq!(v["approval"], "permission");
        // A spec a project declares may leave fields out.
        let h: Harness = serde_json::from_str(r#"{"name":"pi","plans":"tool"}"#).unwrap();
        assert_eq!(h.approval, Approval::None);
        assert!(!h.wake);
        assert_eq!(
            h.describe(),
            "pi (plans announced by the agent, sends not approved, not woken when idle, woken turns not guarded)"
        );
    }
}
