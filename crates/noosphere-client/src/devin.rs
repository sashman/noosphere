//! Devin: a vendor's hosted agent, through its session API (DESIGN.md,
//! Pattern 3).
//!
//! Devin's v3 API is generally available. It has no webhooks, so the
//! adapter polls the organization's sessions. Each new session is a piece
//! of work: the adapter speaks for it, as for any hosted factory, with an
//! intent made from the session's title and the prompt it was given (its
//! first message from a person). A session started from another (a child)
//! is part of its parent's work.
//!
//! What comes back from the mesh is sent into the session as a message,
//! which Devin reads while it works: a session can be steered, not held. A
//! message goes only to a session that is working. Sending one to a
//! suspended session resumes it, which costs, so that is opt-in
//! (`wake-suspended`). Nothing else is sent into a session: the note other
//! adapters add when they raise work would be read by the agent, so it is
//! off unless asked for (`note-in-session`).

use std::time::Duration;

use noosphere_core::{NativeRef, Progress, Scope, WorkEvent};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::hosted::{Mesh, Targets};
use crate::queue::{OnNewWork, Seen, WorkQueue, ref_of};

pub const SESSION: &str = "devin/session";

/// The `devin` section of `.noosphere.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct DevinConfig {
    /// Days a record of announced work is kept after it was last used,
    /// then dropped from `.noosphere/<system>-targets.json`. 0 keeps every
    /// record.
    #[serde(default = "crate::hosted::default_keep_days")]
    pub keep_days: u32,
    /// The environment variable holding a service user's key (`cog_…`),
    /// with permission to view the organization's sessions, and to manage
    /// them if messages are to be sent in.
    #[serde(default = "default_token_env")]
    pub token_env: String,
    /// The organization's id (`org-…`). Default: `$NOOSPHERE_DEVIN_ORG`.
    #[serde(default)]
    pub org: Option<String>,
    #[serde(default = "default_api")]
    pub api: String,
    #[serde(default = "default_poll_secs")]
    pub poll_secs: u32,
    /// Only sessions with one of these tags. Empty: every session.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Only sessions on these repositories (`owner/repo`). Empty: all.
    #[serde(default)]
    pub repos: Vec<String>,
    /// Only sessions started from these places (`webapp`, `slack`, `api`,
    /// `linear`, …). Empty: all.
    #[serde(default)]
    pub origins: Vec<String>,
    /// Send a message to a suspended session too, which resumes it.
    #[serde(default)]
    pub wake_suspended: bool,
    /// Send the note other adapters add when they raise work into the
    /// session, where the agent reads it.
    #[serde(default)]
    pub note_in_session: bool,
    /// Devin has no block: new work is announced and left running.
    #[serde(default = "annotate")]
    pub on_new_work: OnNewWork,
}

fn default_token_env() -> String {
    "NOOSPHERE_DEVIN_TOKEN".into()
}
fn default_api() -> String {
    "https://api.devin.ai/v3".into()
}
fn default_poll_secs() -> u32 {
    60
}
fn annotate() -> OnNewWork {
    OnNewWork::Annotate
}

impl Default for DevinConfig {
    fn default() -> Self {
        serde_json::from_value(json!({})).expect("defaults")
    }
}

/// Where an announced piece of work lives.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Target {
    pub key: String,
    pub session: String,
}

/// What the adapter remembers between polls.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PollState {
    /// The newest `created_at` seen, in the API's own unit.
    newest: Option<i64>,
}

/// The repository a pull request's URL is in: `github.com/owner/repo`.
fn repo_of_pr(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let mut parts = rest.split('/');
    let (host, owner, repo) = (parts.next()?, parts.next()?, parts.next()?);
    (!host.is_empty() && !owner.is_empty() && !repo.is_empty())
        .then(|| format!("{host}/{owner}/{repo}"))
}

/// Reads one polled session, `{"session", "prompt"}`, as work.
pub fn read_session(ev: &Value) -> Seen {
    let s = &ev["session"];
    let text = |v: &Value| {
        v.as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let Some(id) = text(&s["session_id"]) else {
        return Seen::Nothing;
    };
    if s["is_archived"] == true {
        return Seen::Nothing;
    }
    // Finished before it was seen: no longer something being built.
    if matches!(s["status"].as_str(), Some("exit" | "error")) {
        return Seen::Nothing;
    }
    let prompt = text(&ev["prompt"]);
    let summary = text(&s["title"])
        .or_else(|| {
            prompt
                .as_deref()
                .and_then(|p| p.lines().find(|l| !l.trim().is_empty()))
                .map(|l| l.trim().chars().take(140).collect())
        })
        .unwrap_or_else(|| format!("Devin session {id}"));
    let mut r = NativeRef::new(SESSION, &id);
    r.url = text(&s["url"]);
    let mut refs = vec![r];
    let mut repo = None;
    for pr in s["pull_requests"].as_array().into_iter().flatten() {
        if let Some(url) = text(&pr["pr_url"]) {
            repo = repo.or_else(|| repo_of_pr(&url));
            let mut r = NativeRef::new(crate::github::PULL, &url);
            r.url = Some(url);
            refs.push(r);
        }
    }
    let topics = s["tags"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|t| t.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    Seen::Work(Box::new(WorkEvent {
        // A child session is part of its parent's work.
        key: format!("devin:{}", text(&s["parent_session_id"]).unwrap_or(id)),
        scope: Scope {
            summary,
            repo,
            topics,
            ..Default::default()
        },
        progress: Some(Progress::Active),
        native: Some("devin/session.created".into()),
        refs,
        owner: text(&s["user_id"]).or_else(|| text(&s["service_user_id"])),
        source: text(&s["origin"]),
        detail: prompt,
    }))
}

/// Whether a session can take a message now.
fn can_take(status: &str, wake_suspended: bool) -> bool {
    match status {
        "new" | "claimed" | "running" | "resuming" => true,
        "suspended" => wake_suspended,
        _ => false,
    }
}

/// `created_after` a little before the newest session seen, in the same
/// unit, so a session created as the last poll ran is not missed.
fn created_after(newest: i64) -> i64 {
    // Milliseconds if the API counts them, else seconds.
    let hour = if newest > 100_000_000_000 {
        3_600_000
    } else {
        3_600
    };
    newest - hour
}

pub struct DevinQueue {
    pub cfg: DevinConfig,
    mesh: Mesh,
    http: reqwest::Client,
    targets: Targets<Target>,
    /// Sessions already raised or passed over, by id.
    seen: Targets<bool>,
    state: Targets<PollState>,
}

impl DevinQueue {
    pub fn new(cfg: DevinConfig, mesh: Mesh, dir: &std::path::Path) -> Self {
        let keep_days = cfg.keep_days;
        Self {
            cfg,
            mesh,
            http: reqwest::Client::builder()
                .user_agent("noosphere")
                .timeout(Duration::from_secs(30))
                .build()
                .expect("an HTTP client"),
            targets: Targets::load(dir, "devin").keeping_for(keep_days),
            seen: Targets::load(dir, "devin-seen"),
            state: Targets::load(dir, "devin-state"),
        }
    }

    pub fn org(&self) -> Result<String, String> {
        match &self.cfg.org {
            Some(o) if !o.trim().is_empty() => Ok(o.trim().to_owned()),
            _ => crate::hosted::secret_from_env("NOOSPHERE_DEVIN_ORG")
                .map_err(|_| "set devin.org or $NOOSPHERE_DEVIN_ORG".to_owned()),
        }
    }

    fn url(&self, path: &str) -> Result<String, String> {
        Ok(format!(
            "{}/organizations/{}{path}",
            self.cfg.api.trim_end_matches('/'),
            self.org()?
        ))
    }

    async fn call(&self, req: reqwest::RequestBuilder) -> Result<Value, String> {
        let token = crate::hosted::secret_from_env(&self.cfg.token_env)?;
        let resp = req
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| format!("Devin: {e}"))?;
        let status = resp.status();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let why = ["detail", "title"]
                .iter()
                .find_map(|k| v[*k].as_str())
                .unwrap_or_default();
            return Err(format!("Devin answered {status}: {why}"));
        }
        Ok(v)
    }

    async fn get(&self, path: &str, query: &[(String, String)]) -> Result<Value, String> {
        self.call(self.http.get(self.url(path)?).query(query)).await
    }

    /// The sessions created since the last poll, newest last, up to ten
    /// pages.
    async fn sessions(&self, newest: Option<i64>) -> Result<Vec<Value>, String> {
        let mut base: Vec<(String, String)> = vec![("first".into(), "100".into())];
        if let Some(n) = newest {
            base.push(("created_after".into(), created_after(n).to_string()));
        }
        for (k, list) in [
            ("tags", &self.cfg.tags),
            ("repo_names", &self.cfg.repos),
            ("origins", &self.cfg.origins),
        ] {
            base.extend(list.iter().map(|v| (k.to_owned(), v.clone())));
        }
        let mut out = Vec::new();
        let mut after: Option<String> = None;
        for _ in 0..10 {
            let mut q = base.clone();
            if let Some(a) = &after {
                q.push(("after".into(), a.clone()));
            }
            let page = self.get("/sessions", &q).await?;
            out.extend(page["items"].as_array().cloned().unwrap_or_default());
            match page["end_cursor"].as_str() {
                Some(c) if page["has_next_page"] == true => after = Some(c.to_owned()),
                _ => break,
            }
        }
        out.sort_by_key(|s| s["created_at"].as_i64().unwrap_or(0));
        Ok(out)
    }

    /// The prompt a session was given: its first message from a person.
    async fn prompt(&self, session: &str) -> Option<String> {
        let q = [("first".to_owned(), "10".to_owned())];
        let page = self
            .get(&format!("/sessions/{session}/messages"), &q)
            .await
            .ok()?;
        page["items"]
            .as_array()?
            .iter()
            .find(|m| m["source"] == "user")
            .and_then(|m| m["message"].as_str())
            .map(str::to_owned)
    }

    async fn send(&self, session: &str, message: &str) -> Result<String, String> {
        let s = self.get(&format!("/sessions/{session}"), &[]).await?;
        let status = s["status"].as_str().unwrap_or_default();
        if !can_take(status, self.cfg.wake_suspended) {
            return Err(format!(
                "session {session} is {status}{}",
                if status == "suspended" {
                    "; devin.wake-suspended would resume it"
                } else {
                    ""
                }
            ));
        }
        let url = self.url(&format!("/sessions/{session}/messages"))?;
        self.call(self.http.post(url).json(&json!({ "message": message })))
            .await?;
        Ok(format!("a message in Devin session {session}"))
    }
}

impl WorkQueue for DevinQueue {
    fn system(&self) -> &str {
        "devin"
    }

    /// The sessions not seen before, each with its prompt. The first poll
    /// only takes note of the sessions already there. A session counts as
    /// seen once the driver has [`handled`](WorkQueue::handled) it, so one
    /// that could not be announced (the mesh was away) comes again on the
    /// next poll; the poll's cursor stays at or before it until then.
    async fn ready(&self) -> Result<Vec<Value>, String> {
        let st = self.state.get("poll");
        let first = st.is_none();
        let newest = st.as_ref().and_then(|s| s.newest);
        let sessions = self.sessions(newest).await?;
        let mut newest_now = newest;
        // The oldest session given out but not yet handled.
        let mut oldest_open: Option<i64> = None;
        let mut out = Vec::new();
        for s in sessions {
            let Some(id) = s["session_id"].as_str().map(str::to_owned) else {
                continue;
            };
            let created = s["created_at"].as_i64();
            if let Some(c) = created {
                newest_now = Some(newest_now.map_or(c, |n| n.max(c)));
            }
            if self.seen.get(&id).is_some() {
                continue;
            }
            if first {
                self.seen.put(&id, true);
                continue;
            }
            if let Some(c) = created {
                oldest_open = Some(oldest_open.map_or(c, |o| o.min(c)));
            }
            let prompt = self.prompt(&id).await;
            out.push(json!({ "id": id, "session": s, "prompt": prompt }));
        }
        let cursor = match (newest_now, oldest_open) {
            (Some(n), Some(o)) => Some(n.min(o)),
            (n, _) => n,
        };
        self.state.put("poll", PollState { newest: cursor });
        Ok(out)
    }

    async fn handled(&self, ev: &Value) {
        if let Some(id) = ev["id"].as_str() {
            self.seen.put(id, true);
        }
    }

    async fn read(&self, ev: &Value) -> Result<Seen, String> {
        Ok(read_session(ev))
    }

    async fn announce(&self, work: &WorkEvent, _on: OnNewWork) -> Result<String, String> {
        let handle = self.mesh.announce(work).await?;
        self.targets.put(
            &handle,
            Target {
                key: work.key.clone(),
                session: ref_of(work, SESSION)
                    .map(|r| r.id.clone())
                    .unwrap_or_default(),
            },
        );
        Ok(handle)
    }

    async fn hold(&self, _work: &WorkEvent, _handle: &str) -> Result<(), String> {
        Err("Devin has no block of its own: a session can be steered, not held; set devin.on-new-work to annotate".into())
    }

    async fn annotate(&self, work: &WorkEvent, note: &str) -> Result<(), String> {
        if !self.cfg.note_in_session {
            return Err(
                "not sent into the session, where the agent would read it (devin.note-in-session)"
                    .into(),
            );
        }
        let s = ref_of(work, SESSION).ok_or("the work has no session")?;
        self.send(&s.id, note).await.map(drop)
    }

    async fn release(&self, _handle: &str, _resolution: &str) -> Result<(), String> {
        Ok(())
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
        self.send(&t.session, body).await
    }

    fn collects(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(extra: Value) -> Value {
        let mut s = json!({
            "session_id": "devin-abc", "url": "https://app.devin.ai/sessions/devin-abc",
            "status": "running", "status_detail": "working", "title": "Add refund webhooks",
            "tags": ["payments"], "org_id": "org-1", "created_at": 1_797_700_000,
            "updated_at": 1_797_700_100, "acus_consumed": 1.5, "pull_requests": [],
            "user_id": "user-9", "origin": "slack", "is_archived": false
        });
        for (k, v) in extra.as_object().unwrap() {
            s[k] = v.clone();
        }
        s
    }

    #[test]
    fn a_session_is_work_made_from_its_title_and_prompt() {
        let ev = json!({"session": session(json!({})), "prompt": "Add webhooks for refunds.\nUse the ledger events."});
        let Seen::Work(w) = read_session(&ev) else {
            panic!("not work")
        };
        assert_eq!(w.key, "devin:devin-abc");
        assert_eq!(w.scope.summary, "Add refund webhooks");
        assert_eq!(w.scope.topics, vec!["payments"]);
        assert_eq!(
            w.detail.as_deref(),
            Some("Add webhooks for refunds.\nUse the ledger events.")
        );
        assert_eq!(w.owner.as_deref(), Some("user-9"));
        assert_eq!(w.source.as_deref(), Some("slack"));
        let r = ref_of(&w, SESSION).unwrap();
        assert_eq!(
            r.url.as_deref(),
            Some("https://app.devin.ai/sessions/devin-abc")
        );
    }

    #[test]
    fn untitled_sessions_use_the_prompt_and_prs_give_the_repo() {
        let s = session(json!({
            "title": null, "parent_session_id": "devin-parent",
            "pull_requests": [{"pr_url": "https://github.com/acme/payments/pull/7", "pr_state": "open"}]
        }));
        let Seen::Work(w) =
            read_session(&json!({"session": s, "prompt": "\n  Fix the refund rounding\nmore"}))
        else {
            panic!("not work")
        };
        assert_eq!(w.scope.summary, "Fix the refund rounding");
        assert_eq!(w.key, "devin:devin-parent");
        assert_eq!(w.scope.repo.as_deref(), Some("github.com/acme/payments"));
        assert!(ref_of(&w, crate::github::PULL).is_some());
    }

    #[test]
    fn finished_and_archived_sessions_are_not_work() {
        for extra in [
            json!({"status": "exit"}),
            json!({"status": "error"}),
            json!({"is_archived": true}),
        ] {
            assert_eq!(
                read_session(&json!({"session": session(extra)})),
                Seen::Nothing
            );
        }
    }

    /// A Devin API with one session in its organization.
    async fn fake_devin() -> String {
        use axum::{Json, Router, routing::get};
        let app = Router::new()
            .route(
                "/organizations/org-1/sessions",
                get(|| async {
                    Json(json!({"items": [session(json!({}))], "has_next_page": false}))
                }),
            )
            .route(
                "/organizations/org-1/sessions/devin-abc/messages",
                get(|| async {
                    Json(json!({"items": [{"source": "user", "message": "Add refund webhooks."}]}))
                }),
            );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn a_session_the_mesh_did_not_hear_of_comes_again() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = DevinConfig {
            api: fake_devin().await,
            org: Some("org-1".into()),
            // Any variable that is set: the fake takes any token.
            token_env: "PATH".into(),
            ..Default::default()
        };
        // Not the first poll: the session is new.
        Targets::load(dir.path(), "devin-state").put(
            "poll",
            PollState {
                newest: Some(1_797_600_000),
            },
        );
        let q = DevinQueue::new(cfg, Mesh::unreachable(), dir.path());
        let ready = q.ready().await.unwrap();
        assert_eq!(ready.len(), 1);
        let known = Default::default();
        let raised = crate::queue::process(&q, OnNewWork::Annotate, &known, &ready[0]).await;
        assert!(raised.is_err(), "the mesh is away");
        // Not handled: it comes again, and the cursor has not passed it.
        let again = q.ready().await.unwrap();
        assert_eq!(again.len(), 1);
        assert!(q.state.get("poll").unwrap().newest <= Some(1_797_700_000));
        q.handled(&again[0]).await;
        assert!(q.ready().await.unwrap().is_empty());
    }

    #[test]
    fn messages_go_only_to_sessions_that_take_them() {
        assert!(can_take("running", false));
        assert!(!can_take("suspended", false));
        assert!(can_take("suspended", true));
        assert!(!can_take("exit", true));
        assert_eq!(created_after(1_797_700_000), 1_797_696_400);
        assert_eq!(created_after(1_797_700_000_000), 1_797_696_400_000);
    }
}
