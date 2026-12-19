//! Claude Code's task list behind the work-queue interface: Pattern 2 in
//! DESIGN.md, for an agent team or a single session.
//!
//! Claude Code documents no format for its task files and no way for
//! another process to change a task. What it documents is the `TaskCreated`
//! hook, which sees each task as it is created and can refuse it: Claude
//! Code then deletes the task and hands the hook's reason to the model. So
//! the adapter is fed by that hook, one event per run, and it differs from
//! OpenRig and Beads in two ways:
//!
//! - **No separate ambassador.** The session creating the tasks has the
//!   Noosphere tools, and a team is one factory whose lead speaks for it.
//!   `announce` creates nothing; the handle names the piece of work.
//! - **No parking.** A hold is the refusal itself: the first task of new
//!   work is refused with a reason asking the session to announce the work
//!   with `noosphere_publish_intent` and create the task again. The second
//!   time it is known work and passes. `release` has nothing to do.
//!
//! A task list is one piece of work: every task in it is a step of what the
//! session or its team set out to do. When the session's plan already went
//! to the mesh through the plan-mode hook, its tasks are steps inside it.

use noosphere_core::{NativeRef, Progress, Scope, WorkEvent};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::queue::{OnNewWork, Seen, WorkQueue};

/// The `claude-tasks` section of a participant's `.noosphere.json`.
/// Without one, new work in a task list is held, since the session is its
/// owner's own.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct TasksConfig {
    /// `hold` (refuse the first task until the work is announced) or
    /// `annotate` (let it through and tell the human the mesh has not heard).
    #[serde(default)]
    pub on_new_work: OnNewWork,
}

/// The kind of reference a task gets.
pub const TASK: &str = "claude-code/task";

/// The kind of reference a task list gets. A refused task is deleted, so
/// the list is what an intent can name.
pub const TASK_LIST: &str = "claude-code/task-list";

/// The task list a hook input belongs to: the team's, else the one named by
/// `CLAUDE_CODE_TASK_LIST_ID`, else the session's.
pub fn list_of(input: &Value, list_env: Option<&str>) -> Option<String> {
    input["team_name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or(list_env.filter(|s| !s.is_empty()))
        .or(input["session_id"].as_str())
        .map(str::to_owned)
}

/// One session's task list, behind the work-queue interface.
pub struct ClaudeTasks {
    /// The list's id, as [`list_of`] gives it.
    pub list: String,
    /// Whether the session's plan already went to the mesh.
    pub plan_shared: bool,
}

impl WorkQueue for ClaudeTasks {
    fn system(&self) -> &str {
        "claude-code"
    }

    async fn read(&self, input: &Value) -> Result<Seen, String> {
        if input["hook_event_name"].as_str() != Some("TaskCreated") {
            return Ok(Seen::Nothing);
        }
        let Some(id) = input["task_id"].as_str() else {
            return Ok(Seen::Nothing);
        };
        if self.plan_shared {
            return Ok(Seen::Inside(format!(
                "task {id} is a step of the plan the session already announced"
            )));
        }
        let s = |k: &str| {
            input[k]
                .as_str()
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
        };
        Ok(Seen::Work(Box::new(WorkEvent {
            key: format!("claude-tasks:{}", self.list),
            scope: Scope {
                summary: s("task_subject").unwrap_or_else(|| format!("task {id}")),
                ..Default::default()
            },
            progress: Some(Progress::Planned),
            native: Some("claude-code/TaskCreated".into()),
            refs: vec![
                NativeRef::new(TASK_LIST, &self.list),
                NativeRef::new(TASK, id),
            ],
            owner: s("teammate_name"),
            source: s("session_id"),
            detail: s("task_description"),
        })))
    }

    async fn announce(&self, w: &WorkEvent, _: OnNewWork) -> Result<String, String> {
        Ok(w.key.clone())
    }

    async fn hold(&self, _: &WorkEvent, _: &str) -> Result<(), String> {
        Ok(())
    }

    async fn annotate(&self, _: &WorkEvent, _: &str) -> Result<(), String> {
        Ok(())
    }

    async fn release(&self, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
}

/// Why the first task of new work is refused: what the model reads.
pub fn refusal(w: &WorkEvent) -> String {
    let list: Vec<_> = w.refs.iter().filter(|r| r.kind == TASK_LIST).collect();
    let refs = serde_json::to_string(&list).unwrap_or_default();
    format!(
        "Noosphere: this task starts work the mesh has not heard of, so it was not created yet. \
         Before building, announce the work with noosphere_publish_intent: a one-line summary of \
         the whole piece of work (not only this task), the plan the tasks will carry out, the \
         paths it touches, progress \"planned\" and refs {refs}. If a reply says the work should \
         change, tell the user and stop. Otherwise create this task again (\"{}\"): it will not \
         be refused a second time.",
        w.scope.summary
    )
}

/// What the human sees when new work is only annotated.
pub fn note(w: &WorkEvent) -> String {
    format!(
        "Noosphere: \"{}\" starts work the mesh has not heard of. It runs anyway (on-new-work is \
         annotate); ask the session to announce it with noosphere_publish_intent if others should know.",
        w.scope.summary
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::{Outcome, process};
    use serde_json::json;
    use std::collections::BTreeMap;

    /// The `TaskCreated` input from Claude Code's hooks reference.
    fn created(id: &str) -> Value {
        json!({"session_id": "abc123", "transcript_path": "/x.jsonl", "cwd": "/w",
               "hook_event_name": "TaskCreated", "task_id": id,
               "task_subject": "Implement user authentication",
               "task_description": "Add login and signup endpoints",
               "teammate_name": "implementer", "team_name": "session-a1b2c3d4"})
    }

    #[test]
    fn a_list_is_the_team_the_named_list_or_the_session() {
        assert_eq!(list_of(&created("1"), None).unwrap(), "session-a1b2c3d4");
        let solo = json!({"session_id": "s1", "task_id": "1"});
        assert_eq!(list_of(&solo, Some("proj")).unwrap(), "proj");
        assert_eq!(list_of(&solo, None).unwrap(), "s1");
    }

    #[tokio::test]
    async fn the_first_task_of_a_list_is_new_work_and_the_rest_are_more() {
        let q = ClaudeTasks {
            list: "session-a1b2c3d4".into(),
            plan_shared: false,
        };
        let mut known = BTreeMap::new();
        let o = process(&q, OnNewWork::Hold, &known, &created("1"))
            .await
            .unwrap();
        let Outcome::Raised {
            key,
            handle,
            failed,
            ..
        } = o
        else {
            panic!("{o:?}")
        };
        assert_eq!(
            (key.as_str(), failed),
            ("claude-tasks:session-a1b2c3d4", None)
        );
        known.insert(key, handle);
        assert!(matches!(
            process(&q, OnNewWork::Hold, &known, &created("2"))
                .await
                .unwrap(),
            Outcome::More { .. }
        ));
        let Seen::Work(w) = q.read(&created("1")).await.unwrap() else {
            panic!()
        };
        assert_eq!(w.owner.as_deref(), Some("implementer"));
        assert!(
            refusal(&w)
                .contains(r#"refs [{"kind":"claude-code/task-list","id":"session-a1b2c3d4"}]"#)
        );
    }

    #[tokio::test]
    async fn tasks_of_an_announced_plan_are_steps_inside_it() {
        let q = ClaudeTasks {
            list: "s".into(),
            plan_shared: true,
        };
        assert!(matches!(
            q.read(&created("1")).await.unwrap(),
            Seen::Inside(_)
        ));
        let other = json!({"hook_event_name": "TaskCompleted", "task_id": "1"});
        assert_eq!(q.read(&other).await.unwrap(), Seen::Nothing);
    }
}
