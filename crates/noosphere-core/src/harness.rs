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
    /// A factory of many agents announces pieces of its work, read from its
    /// own queue (an OpenRig rig's work items), and holds the work item.
    Work,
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
    /// A person on a human seat of the factory approves each send (an
    /// OpenRig rig). The factory's records show who approved, but its
    /// seats are not kept apart, so a seat could act as the human.
    HumanSeat,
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
            // Mesh messages never start a worker's turn in a rig: they go to
            // the ambassador seat as work items, so there is no turn to guard.
            "openrig" => (Plans::Work, true, false, Approval::HumanSeat),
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
            Plans::Work => "pieces of work announced and held from the rig's queue",
        };
        let approval = match self.approval {
            Approval::Dialog => "sends approved in a dialog",
            Approval::Permission => "sends approved by the harness's permission prompt",
            Approval::HumanSeat => "sends approved on a human seat",
            Approval::None => "sends not approved",
        };
        let mut parts = vec![plans, approval];
        if !self.wake {
            parts.push("not woken when idle");
        }
        // A rig's mesh traffic never starts a worker's turn, so it has none
        // to guard.
        if !self.guard && self.plans != Plans::Work {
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
        let rig = Harness::builtin("openrig").unwrap();
        let v = serde_json::to_value(&rig).unwrap();
        assert_eq!(
            (v["plans"].as_str(), v["approval"].as_str()),
            (Some("work"), Some("human-seat"))
        );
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
