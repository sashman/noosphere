//! A Linear agent: the adapter for a shared tracker (DESIGN.md, Pattern 2).
//!
//! In Linear, work goes to an agent by delegation: the issue's `delegate`
//! is set to an app, and the person stays its assignee. The workspace's
//! webhooks report each issue as it changes, so the adapter sees a
//! delegation to any agent, not only to itself. That is a piece of work: it
//! tells the mesh about it, with an intent made from the issue (see
//! `hosted`), and by default comments on the issue. Optionally, an issue
//! moving into a started state counts too, for work people take on.
//!
//! Installed as an agent (OAuth with `actor=app`), it can itself be
//! mentioned or delegated to. Each agent session it is given is a request to
//! ask the mesh about the issue: it acknowledges at once, as Linear asks of
//! an agent, and what comes back from the mesh becomes the session's
//! response. Elsewhere, what comes back is a comment on the issue.
//!
//! Linear has no block of its own. Holding is opt-in: `hold-state` names a
//! workflow state to park held work in, as Symphony's factories do, and
//! releasing puts the issue back in the state it was in.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use noosphere_core::{NativeRef, Progress, Scope, WorkEvent};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::hosted::{Mesh, Targets};
use crate::queue::{OnNewWork, Seen, WorkQueue, ref_of};

pub const ISSUE: &str = "linear/issue";
pub const SESSION: &str = "linear/agent-session";
/// Linear's own id for the issue, beside its readable identifier.
const ISSUE_ID: &str = "linear/issue-id";

/// The `linear` section of `.noosphere.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct LinearConfig {
    /// Days a record of announced work is kept after it was last used,
    /// then dropped from `.noosphere/<system>-targets.json`. 0 keeps every
    /// record.
    #[serde(default = "crate::hosted::default_keep_days")]
    pub keep_days: u32,
    /// The environment variable holding the token: the agent's OAuth token,
    /// or a personal API key to try it out.
    #[serde(default = "default_token_env")]
    pub token_env: String,
    /// The environment variable holding the webhook's signing secret.
    #[serde(default = "default_secret_env")]
    pub secret_env: String,
    #[serde(default = "default_listen")]
    pub listen: String,
    #[serde(default = "default_api")]
    pub api: String,
    /// Count an issue moving into a started state as work, not only an issue
    /// delegated to an agent.
    #[serde(default)]
    pub started: bool,
    /// Only these teams, by key (`ENG`). Empty: every team the webhook sees.
    #[serde(default)]
    pub teams: Vec<String>,
    /// The id of a workflow state to park held work in. Holding needs it.
    #[serde(default)]
    pub hold_state: Option<String>,
    #[serde(default = "default_hold_minutes")]
    pub hold_minutes: u32,
    /// Annotate by default: holding changes the workspace's workflow, and
    /// needs its consent.
    #[serde(default = "annotate")]
    pub on_new_work: OnNewWork,
}

fn default_token_env() -> String {
    "NOOSPHERE_LINEAR_TOKEN".into()
}
fn default_secret_env() -> String {
    "NOOSPHERE_LINEAR_WEBHOOK_SECRET".into()
}
fn default_listen() -> String {
    "127.0.0.1:8789".into()
}
fn default_api() -> String {
    "https://api.linear.app/graphql".into()
}
fn default_hold_minutes() -> u32 {
    60
}
fn annotate() -> OnNewWork {
    OnNewWork::Annotate
}

/// Checks a delivery's `Linear-Signature`, and that it was sent within the
/// last minute, as Linear advises.
pub fn verify(secret: &str, body: &[u8], header: &str, now_ms: u64) -> bool {
    if !crate::hosted::verify_hmac(secret.as_bytes(), body, header) {
        return false;
    }
    let sent = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| v["webhookTimestamp"].as_f64())
        .unwrap_or(0.0) as u64;
    now_ms.abs_diff(sent) <= 60_000
}

/// Where an announced piece of work lives.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Target {
    pub key: String,
    pub issue_id: String,
    /// The agent session Noosphere was given for it, if any.
    pub session: Option<String>,
    /// The state to put it back in, while held.
    pub held_from: Option<String>,
}

/// Reads one delivery, `{"event", "payload"}`, as work.
pub fn read_event(cfg: &LinearConfig, ev: &Value) -> Seen {
    let p = &ev["payload"];
    let action = p["action"].as_str().unwrap_or_default();
    match p["type"].as_str().unwrap_or_default() {
        "Issue" if matches!(action, "create" | "update") => {
            let d = &p["data"];
            let changed = |k: &str| action == "create" || p["updatedFrom"].get(k).is_some();
            if !in_teams(cfg, d) {
                return Seen::Nothing;
            }
            let (progress, native) = if d["delegateId"].is_string() && changed("delegateId") {
                (Progress::Planned, "linear/issue.delegated")
            } else if cfg.started && d["state"]["type"] == "started" && changed("stateId") {
                (Progress::Active, "linear/issue.started")
            } else {
                return Seen::Nothing;
            };
            issue_work(d, progress, native, None)
        }
        "AgentSessionEvent" => match action {
            "created" => {
                let s = &p["agentSession"];
                let Some(sid) = s["id"].as_str() else {
                    return Seen::Nothing;
                };
                if !in_teams(cfg, &s["issue"]) {
                    return Seen::Nothing;
                }
                issue_work(
                    &s["issue"],
                    Progress::Planned,
                    "linear/agent-session.created",
                    Some(sid),
                )
            }
            "prompted" => Seen::Inside(format!(
                "a reply in agent session {}",
                p["agentSession"]["id"].as_str().unwrap_or("?")
            )),
            _ => Seen::Nothing,
        },
        _ => Seen::Nothing,
    }
}

/// Whether the issue is in one of the teams the adapter is limited to.
fn in_teams(cfg: &LinearConfig, issue: &Value) -> bool {
    cfg.teams.is_empty()
        || issue["team"]["key"]
            .as_str()
            .is_some_and(|k| cfg.teams.iter().any(|t| t == k))
}

fn issue_work(d: &Value, progress: Progress, native: &str, session: Option<&str>) -> Seen {
    let text = |v: &Value| {
        v.as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
    };
    let (Some(id), Some(ident)) = (text(&d["id"]), text(&d["identifier"])) else {
        return Seen::Nothing;
    };
    let mut r = NativeRef::new(ISSUE, &ident);
    r.url = text(&d["url"]);
    let mut refs = vec![r, NativeRef::new(ISSUE_ID, &id)];
    if let Some(s) = session {
        refs.push(NativeRef::new(SESSION, s));
    }
    let topics = d["labels"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|l| l["name"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    Seen::Work(Box::new(WorkEvent {
        // Sub-issues are part of their parent's work.
        key: format!("linear:{}", text(&d["parentId"]).unwrap_or(id)),
        scope: Scope {
            summary: format!(
                "{ident}: {}",
                text(&d["title"]).unwrap_or_else(|| "(untitled)".into())
            ),
            topics,
            ..Default::default()
        },
        progress: Some(progress),
        native: Some(native.into()),
        refs,
        owner: text(&d["delegate"]["name"]).or_else(|| text(&d["assignee"]["name"])),
        source: text(&d["creator"]["name"]),
        detail: text(&d["description"]),
    }))
}

pub struct LinearQueue {
    pub cfg: LinearConfig,
    mesh: Mesh,
    http: reqwest::Client,
    targets: Targets<Target>,
    /// Each issue's state when last seen, to put held work back.
    states: Mutex<HashMap<String, String>>,
}

impl LinearQueue {
    pub fn new(cfg: LinearConfig, mesh: Mesh, dir: &std::path::Path) -> Self {
        let keep_days = cfg.keep_days;
        Self {
            cfg,
            mesh,
            http: reqwest::Client::builder()
                .user_agent("noosphere")
                .timeout(Duration::from_secs(20))
                .build()
                .expect("an HTTP client"),
            targets: Targets::load(dir, "linear").keeping_for(keep_days),
            states: Mutex::new(HashMap::new()),
        }
    }

    async fn graphql(&self, query: &str, variables: Value) -> Result<Value, String> {
        let token = crate::hosted::secret_from_env(&self.cfg.token_env)?;
        // A personal API key goes bare; an OAuth token as a bearer.
        let auth = if token.starts_with("lin_api_") {
            token
        } else {
            format!("Bearer {token}")
        };
        let resp = self
            .http
            .post(&self.cfg.api)
            .header("Authorization", auth)
            .json(&json!({ "query": query, "variables": variables }))
            .send()
            .await
            .map_err(|e| format!("Linear: {e}"))?;
        let status = resp.status();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() || v.get("errors").is_some_and(|e| !e.is_null()) {
            return Err(format!(
                "Linear answered {status}: {}",
                v["errors"]
                    .to_string()
                    .chars()
                    .take(300)
                    .collect::<String>()
            ));
        }
        Ok(v["data"].clone())
    }

    async fn comment(&self, issue_id: &str, body: &str) -> Result<String, String> {
        let v = self
            .graphql(
                "mutation($input: CommentCreateInput!) { commentCreate(input: $input) { success comment { id } } }",
                json!({ "input": { "issueId": issue_id, "body": body } }),
            )
            .await?;
        Ok(v["commentCreate"]["comment"]["id"]
            .as_str()
            .unwrap_or("?")
            .to_owned())
    }

    async fn activity(&self, session: &str, content: Value) -> Result<String, String> {
        let v = self
            .graphql(
                "mutation($input: AgentActivityCreateInput!) { agentActivityCreate(input: $input) { success agentActivity { id } } }",
                json!({ "input": { "agentSessionId": session, "content": content } }),
            )
            .await?;
        Ok(v["agentActivityCreate"]["agentActivity"]["id"]
            .as_str()
            .unwrap_or("?")
            .to_owned())
    }

    /// The id of the workflow state the issue is in now.
    async fn state_of(&self, issue_id: &str) -> Result<String, String> {
        let v = self
            .graphql(
                "query($id: String!) { issue(id: $id) { state { id } } }",
                json!({ "id": issue_id }),
            )
            .await?;
        v["issue"]["state"]["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| "Linear did not say the issue's state".to_owned())
    }

    async fn set_state(&self, issue_id: &str, state: &str) -> Result<(), String> {
        self.graphql(
            "mutation($id: String!, $input: IssueUpdateInput!) { issueUpdate(id: $id, input: $input) { success } }",
            json!({ "id": issue_id, "input": { "stateId": state } }),
        )
        .await
        .map(drop)
    }
}

impl WorkQueue for LinearQueue {
    fn system(&self) -> &str {
        "linear"
    }

    async fn read(&self, ev: &Value) -> Result<Seen, String> {
        let p = &ev["payload"];
        if p["type"] == "Issue"
            && let (Some(id), Some(state)) =
                (p["data"]["id"].as_str(), p["data"]["stateId"].as_str())
            && let Ok(mut m) = self.states.lock()
        {
            m.insert(id.to_owned(), state.to_owned());
        }
        let seen = read_event(&self.cfg, ev);
        if let Seen::Work(w) = &seen
            && let Some(session) = ref_of(w, SESSION).map(|r| r.id.clone())
        {
            // Linear marks a session unresponsive after ten seconds without
            // an activity.
            if let Err(e) = self
                .activity(
                    &session,
                    json!({ "type": "thought", "body": "Asking the mesh whether another factory is building this or something it touches." }),
                )
                .await
            {
                eprintln!("noosphere linear: acknowledging session {session}: {e}");
            }
            // Work already announced gets its answers in this session now.
            if let Some((handle, mut t)) = self.targets.find(|t| t.key == w.key) {
                t.session = Some(session);
                self.targets.put(&handle, t);
            }
        }
        Ok(seen)
    }

    async fn announce(&self, work: &WorkEvent, _on: OnNewWork) -> Result<String, String> {
        let handle = self.mesh.announce(work).await?;
        self.targets.put(
            &handle,
            Target {
                key: work.key.clone(),
                issue_id: ref_of(work, ISSUE_ID)
                    .map(|r| r.id.clone())
                    .unwrap_or_default(),
                session: ref_of(work, SESSION).map(|r| r.id.clone()),
                held_from: None,
            },
        );
        Ok(handle)
    }

    async fn hold(&self, _work: &WorkEvent, handle: &str) -> Result<(), String> {
        let Some(hold) = &self.cfg.hold_state else {
            return Err(
                "Linear has no block of its own: set linear.hold-state to a state to park held work in, or on-new-work to annotate"
                    .into(),
            );
        };
        let mut t = self.targets.get(handle).ok_or("no record of the work")?;
        let seen = self
            .states
            .lock()
            .ok()
            .and_then(|m| m.get(&t.issue_id).cloned());
        // Not seen since a restart, or first seen through an agent session:
        // ask Linear, so the hold can be undone.
        let from = match seen {
            Some(s) => s,
            None => self.state_of(&t.issue_id).await.map_err(|e| {
                format!(
                    "not held: the issue's state is not known, so it could not be put back ({e})"
                )
            })?,
        };
        self.set_state(&t.issue_id, hold).await?;
        t.held_from = Some(from);
        self.targets.put(handle, t);
        Ok(())
    }

    async fn annotate(&self, work: &WorkEvent, note: &str) -> Result<(), String> {
        if let Some(s) = ref_of(work, SESSION) {
            return self
                .activity(&s.id, json!({ "type": "thought", "body": note }))
                .await
                .map(drop);
        }
        let id = ref_of(work, ISSUE_ID).ok_or("the work has no issue")?;
        self.comment(&id.id, note).await.map(drop)
    }

    async fn release(&self, handle: &str, resolution: &str) -> Result<(), String> {
        let Some(mut t) = self.targets.get(handle) else {
            return Ok(());
        };
        let Some(from) = t.held_from.take() else {
            return Ok(());
        };
        if !from.is_empty() {
            self.set_state(&t.issue_id, &from).await?;
        }
        let _ = self
            .comment(&t.issue_id, &format!("**Noosphere:** {resolution}"))
            .await;
        self.targets.put(handle, t);
        Ok(())
    }

    fn backstop(&self) -> Option<Duration> {
        Some(Duration::from_secs(
            u64::from(self.cfg.hold_minutes.max(1)) * 60,
        ))
    }

    async fn tell(
        &self,
        about: Option<&str>,
        _summary: &str,
        body: &str,
    ) -> Result<String, String> {
        let t = about
            .and_then(|h| self.targets.get(h))
            .ok_or("it is about no announced work")?;
        match &t.session {
            Some(s) => self
                .activity(s, json!({ "type": "response", "body": body }))
                .await
                .map(|id| format!("session {s} activity {id}")),
            None => self
                .comment(&t.issue_id, body)
                .await
                .map(|id| format!("comment {id}")),
        }
    }

    fn collects(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> LinearConfig {
        serde_json::from_value(json!({})).unwrap()
    }

    fn issue(extra: Value) -> Value {
        let mut d = json!({
            "id": "uuid-1", "identifier": "ENG-12", "title": "Retry uploads",
            "description": "Backoff on 503.", "url": "https://linear.app/x/issue/ENG-12",
            "stateId": "s-todo", "state": {"type": "unstarted", "name": "Todo"},
            "team": {"key": "ENG"}, "labels": [{"name": "uploads"}],
            "delegateId": null
        });
        for (k, v) in extra.as_object().unwrap() {
            d[k] = v.clone();
        }
        d
    }

    fn ev(action: &str, data: Value, updated_from: Value) -> Value {
        json!({"event": "Issue", "payload": {
            "type": "Issue", "action": action, "data": data, "updatedFrom": updated_from
        }})
    }

    #[test]
    fn delegating_to_an_agent_is_work() {
        let d = issue(json!({"delegateId": "app-1", "delegate": {"name": "Codex"}}));
        let Seen::Work(w) = read_event(&cfg(), &ev("update", d, json!({"delegateId": null})))
        else {
            panic!()
        };
        assert_eq!(w.key, "linear:uuid-1");
        assert_eq!(w.scope.summary, "ENG-12: Retry uploads");
        assert_eq!(w.owner.as_deref(), Some("Codex"));
        assert_eq!(w.progress, Some(Progress::Planned));
        assert_eq!(w.scope.topics, vec!["uploads"]);
        assert_eq!(ref_of(&w, ISSUE).unwrap().id, "ENG-12");
    }

    #[test]
    fn other_changes_to_a_delegated_issue_are_not_new_work() {
        let d = issue(json!({"delegateId": "app-1"}));
        assert_eq!(
            read_event(&cfg(), &ev("update", d, json!({"title": "old"}))),
            Seen::Nothing
        );
    }

    #[test]
    fn starting_counts_only_when_asked() {
        let d = issue(json!({"state": {"type": "started"}, "parentId": "uuid-0"}));
        let e = ev("update", d, json!({"stateId": "s-todo"}));
        assert_eq!(read_event(&cfg(), &e), Seen::Nothing);
        let mut c = cfg();
        c.started = true;
        let Seen::Work(w) = read_event(&c, &e) else {
            panic!()
        };
        assert_eq!(w.key, "linear:uuid-0", "a sub-issue is its parent's work");
        assert_eq!(w.progress, Some(Progress::Active));
        c.teams = vec!["OPS".into()];
        assert_eq!(read_event(&c, &e), Seen::Nothing);
    }

    #[test]
    fn an_agent_session_for_noosphere_is_work_with_its_session() {
        let e = json!({"event": "AgentSessionEvent", "payload": {
            "type": "AgentSessionEvent", "action": "created",
            "agentSession": {"id": "sess-1", "issue": issue(json!({}))}
        }});
        let Seen::Work(w) = read_event(&cfg(), &e) else {
            panic!()
        };
        assert_eq!(ref_of(&w, SESSION).unwrap().id, "sess-1");
        assert_eq!(w.native.as_deref(), Some("linear/agent-session.created"));
    }

    #[test]
    fn an_agent_session_outside_the_teams_is_not_work() {
        let e = json!({"event": "AgentSessionEvent", "payload": {
            "type": "AgentSessionEvent", "action": "created",
            "agentSession": {"id": "sess-1", "issue": issue(json!({}))}
        }});
        let mut c = cfg();
        c.teams = vec!["OPS".into()];
        assert_eq!(read_event(&c, &e), Seen::Nothing);
        c.teams = vec!["ENG".into()];
        assert!(matches!(read_event(&c, &e), Seen::Work(_)));
    }

    /// A Linear API that answers the state query and records each state
    /// it is asked to set.
    async fn fake_linear() -> (String, std::sync::Arc<Mutex<Vec<String>>>) {
        use axum::{Json, Router, routing::post};
        let set = std::sync::Arc::new(Mutex::new(Vec::new()));
        let rec = set.clone();
        let app = Router::new().route(
            "/graphql",
            post(move |Json(q): Json<Value>| {
                let rec = rec.clone();
                async move {
                    if let Some(state) = q["variables"]["input"]["stateId"].as_str() {
                        rec.lock().unwrap().push(state.to_owned());
                        return Json(json!({"data": {"issueUpdate": {"success": true}}}));
                    }
                    if q["query"]
                        .as_str()
                        .unwrap_or_default()
                        .contains("commentCreate")
                    {
                        return Json(json!({"data": {"commentCreate": {"comment": {"id": "c1"}}}}));
                    }
                    Json(json!({"data": {"issue": {"state": {"id": "s-todo"}}}}))
                }
            }),
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (format!("http://{addr}/graphql"), set)
    }

    #[tokio::test]
    async fn a_hold_after_a_restart_is_still_put_back() {
        let (api, set) = fake_linear().await;
        let dir = tempfile::tempdir().unwrap();
        let mut c = cfg();
        c.api = api;
        // Any variable that is set: the fake takes any token.
        c.token_env = "PATH".into();
        c.hold_state = Some("s-held".into());
        // Announced before the restart; this run has seen no state for it.
        Targets::load(dir.path(), "linear").put(
            "h1",
            Target {
                key: "linear:uuid-1".into(),
                issue_id: "uuid-1".into(),
                ..Default::default()
            },
        );
        let q = LinearQueue::new(c, Mesh::unreachable(), dir.path());
        let Seen::Work(w) = read_event(
            &cfg(),
            &ev(
                "update",
                issue(json!({"delegateId": "app-1"})),
                json!({"delegateId": null}),
            ),
        ) else {
            panic!()
        };
        q.hold(&w, "h1").await.unwrap();
        q.release("h1", "done").await.unwrap();
        assert_eq!(*set.lock().unwrap(), vec!["s-held", "s-todo"]);
    }

    #[test]
    fn signatures_and_their_age() {
        let body = br#"{"type":"Issue","webhookTimestamp":1000000}"#;
        let sig = crate::hosted::sign_hmac(b"k", body);
        assert!(verify("k", body, &sig, 1_030_000));
        assert!(!verify("k", body, &sig, 1_090_000), "older than a minute");
        assert!(!verify("j", body, &sig, 1_000_000));
    }
}
