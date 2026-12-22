//! A GitHub App: the git-host adapter (DESIGN.md, Pattern 4).
//!
//! GitHub's own agents (Copilot's, and Claude and Codex when a repository
//! lets them in) take work as an issue assigned to them, and land it as a
//! pull request. The App sees both through webhooks. For each new piece of
//! work it tells the mesh itself, with an intent made from the issue or
//! pull request (see `hosted`), and by default leaves a comment saying so.
//! What comes back from the mesh about the work is posted on its issue.
//!
//! Holding is opt-in (`on-new-work: hold`) and works only once a pull
//! request exists: GitHub can hold nothing before code. The hold is a check
//! run named "Noosphere" that asks for action, with a "Go ahead" button; it
//! keeps a pull request from merging only if the organisation makes the
//! check required. It ends when someone presses the button or the hold runs
//! out.
//!
//! The App reads these events: `issues` (assigned, opened), `pull_request`
//! (opened, reopened, ready for review), `push` (a new branch, off by
//! default) and `check_run` (the button). It needs Issues and Pull requests
//! (write, for comments), Checks (write, for the hold) and Metadata (read).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use noosphere_core::{NativeRef, Progress, Scope, WorkEvent};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::hosted::{Mesh, Targets};
use crate::queue::{OnNewWork, Seen, WorkQueue, ref_of};

pub const ISSUE: &str = "github/issue";
pub const PULL: &str = "github/pull_request";
pub const COMMIT: &str = "git/commit";
pub const BRANCH: &str = "git/branch";
/// The check run's name, and its button's identifier.
pub const CHECK: &str = "Noosphere";
const RELEASE: &str = "release";

/// The `github` section of `.noosphere.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct GithubConfig {
    /// Days a record of announced work is kept after it was last used,
    /// then dropped from `.noosphere/<system>-targets.json`. 0 keeps every
    /// record.
    #[serde(default = "crate::hosted::default_keep_days")]
    pub keep_days: u32,
    /// The App's client ID (or app ID), which signs its tokens. With
    /// `private-key`; leave both out to use a token from `token-env`.
    #[serde(default)]
    pub app_id: Option<String>,
    /// The App's private key, a PEM file.
    #[serde(default)]
    pub private_key: Option<PathBuf>,
    /// An environment variable holding a token to use instead of the App's,
    /// for trying it out with a personal token. Check runs need the App.
    #[serde(default = "default_token_env")]
    pub token_env: String,
    /// The environment variable holding the webhook secret.
    #[serde(default = "default_secret_env")]
    pub secret_env: String,
    /// Where the webhook receiver listens. Put a tunnel or a proxy in front
    /// of it; GitHub must reach it.
    #[serde(default = "default_listen")]
    pub listen: String,
    #[serde(default = "default_api")]
    pub api: String,
    /// Logins that count as agents. Any bot counts too, except `not-agents`.
    /// `"*"` counts everyone.
    #[serde(default = "default_agents")]
    pub agents: Vec<String>,
    /// Bots whose work is not an agent's.
    #[serde(default = "default_not_agents")]
    pub not_agents: Vec<String>,
    /// Count every pull request, not only agents'.
    #[serde(default)]
    pub all_pull_requests: bool,
    /// Count a new branch pushed by anyone as work, for teams without pull
    /// requests.
    #[serde(default)]
    pub branches: bool,
    /// An issue (`owner/repo#12`) for mesh messages about no announced work,
    /// such as another factory's plan in this repo. Without one they are
    /// only logged.
    #[serde(default)]
    pub inbox_issue: Option<String>,
    #[serde(default = "default_hold_minutes")]
    pub hold_minutes: u32,
    /// Annotate by default: holding changes the team's workflow.
    #[serde(default = "annotate")]
    pub on_new_work: OnNewWork,
}

fn default_token_env() -> String {
    "NOOSPHERE_GITHUB_TOKEN".into()
}
fn default_secret_env() -> String {
    "NOOSPHERE_GITHUB_WEBHOOK_SECRET".into()
}
fn default_listen() -> String {
    "127.0.0.1:8788".into()
}
fn default_api() -> String {
    "https://api.github.com".into()
}
fn default_agents() -> Vec<String> {
    vec!["Copilot".into()]
}
fn default_not_agents() -> Vec<String> {
    ["dependabot[bot]", "renovate[bot]", "github-actions[bot]"]
        .map(String::from)
        .to_vec()
}
fn default_hold_minutes() -> u32 {
    60
}
fn annotate() -> OnNewWork {
    OnNewWork::Annotate
}

/// Checks a delivery's `X-Hub-Signature-256`.
pub fn verify(secret: &str, body: &[u8], header: &str) -> bool {
    header
        .strip_prefix("sha256=")
        .is_some_and(|sig| crate::hosted::verify_hmac(secret.as_bytes(), body, sig))
}

/// Where an announced piece of work lives.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Target {
    pub key: String,
    pub repo: String,
    /// The issue or pull request comments go on.
    pub number: Option<u64>,
    pub installation: Option<u64>,
    /// The hold's check run, while it holds.
    pub check: Option<u64>,
}

fn is_agent(cfg: &GithubConfig, user: &Value) -> bool {
    let login = user["login"].as_str().unwrap_or_default();
    if login.is_empty() || cfg.not_agents.iter().any(|n| n.eq_ignore_ascii_case(login)) {
        return false;
    }
    cfg.agents
        .iter()
        .any(|a| a == "*" || a.eq_ignore_ascii_case(login))
        || user["type"] == "Bot"
}

/// The issue a pull request says it closes, as GitHub's keywords do.
pub fn closes(body: &str) -> Option<u64> {
    let re =
        regex_lite::Regex::new(r"(?i)\b(?:close[sd]?|fix(?:e[sd])?|resolve[sd]?)\s*:?\s+#(\d+)")
            .expect("valid");
    re.captures(body)?.get(1)?.as_str().parse().ok()
}

fn topics_of(item: &Value) -> Vec<String> {
    item["labels"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|l| l["name"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Reads one delivery, `{"event", "payload"}`, as work.
pub fn read_event(cfg: &GithubConfig, ev: &Value) -> Seen {
    let p = &ev["payload"];
    let event = ev["event"].as_str().unwrap_or_default();
    let action = p["action"].as_str().unwrap_or_default();
    let Some(repo) = p["repository"]["full_name"].as_str() else {
        return Seen::Nothing;
    };
    let text = |v: &Value| {
        v.as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
    };
    match event {
        "issues" => {
            let issue = &p["issue"];
            let agent = match action {
                "assigned" => Some(&p["assignee"]).filter(|a| is_agent(cfg, a)),
                "opened" => issue["assignees"]
                    .as_array()
                    .and_then(|a| a.iter().find(|u| is_agent(cfg, u))),
                _ => None,
            };
            let (Some(agent), Some(n)) = (agent, issue["number"].as_u64()) else {
                return Seen::Nothing;
            };
            let mut r = NativeRef::new(ISSUE, format!("{repo}#{n}"));
            r.url = text(&issue["html_url"]);
            Seen::Work(Box::new(WorkEvent {
                key: format!("github:{repo}#{n}"),
                scope: Scope {
                    summary: text(&issue["title"]).unwrap_or_else(|| format!("{repo}#{n}")),
                    repo: Some(repo.to_owned()),
                    topics: topics_of(issue),
                    ..Default::default()
                },
                progress: Some(Progress::Planned),
                native: Some(format!("github/issues.{action}")),
                refs: vec![r],
                owner: text(&agent["login"]),
                source: text(&p["sender"]["login"]),
                detail: text(&issue["body"]),
            }))
        }
        "pull_request" => {
            if !matches!(action, "opened" | "reopened" | "ready_for_review") {
                return Seen::Nothing;
            }
            let pr = &p["pull_request"];
            let by_agent = is_agent(cfg, &pr["user"])
                || pr["assignees"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|u| is_agent(cfg, u)));
            let Some(n) = pr["number"].as_u64() else {
                return Seen::Nothing;
            };
            if !by_agent && !cfg.all_pull_requests {
                return Seen::Nothing;
            }
            let body = text(&pr["body"]);
            let issue = body.as_deref().and_then(closes);
            let mut r = NativeRef::new(PULL, format!("{repo}#{n}"));
            r.url = text(&pr["html_url"]);
            let mut refs = vec![r];
            if let Some(i) = issue {
                refs.push(NativeRef::new(ISSUE, format!("{repo}#{i}")));
            }
            if let Some(sha) = text(&pr["head"]["sha"]) {
                refs.push(NativeRef::new(COMMIT, sha));
            }
            if let Some(b) = text(&pr["head"]["ref"]) {
                refs.push(NativeRef::new(BRANCH, b));
            }
            Seen::Work(Box::new(WorkEvent {
                key: format!("github:{repo}#{}", issue.unwrap_or(n)),
                scope: Scope {
                    summary: text(&pr["title"]).unwrap_or_else(|| format!("{repo}#{n}")),
                    repo: Some(repo.to_owned()),
                    topics: topics_of(pr),
                    ..Default::default()
                },
                progress: Some(if pr["draft"] == true {
                    Progress::Active
                } else {
                    Progress::Proposed
                }),
                native: Some(format!("github/pull_request.{action}")),
                refs,
                owner: text(&pr["user"]["login"]),
                source: text(&p["sender"]["login"]),
                detail: body,
            }))
        }
        "push" if cfg.branches => {
            let Some(branch) = p["ref"]
                .as_str()
                .and_then(|r| r.strip_prefix("refs/heads/"))
            else {
                return Seen::Nothing;
            };
            if p["created"] != true
                || p["deleted"] == true
                || p["repository"]["default_branch"].as_str() == Some(branch)
            {
                return Seen::Nothing;
            }
            let mut refs = vec![NativeRef::new(BRANCH, branch)];
            if let Some(sha) = text(&p["after"]) {
                refs.push(NativeRef::new(COMMIT, sha));
            }
            Seen::Work(Box::new(WorkEvent {
                key: format!("github:{repo}@{branch}"),
                scope: Scope {
                    summary: text(&p["head_commit"]["message"])
                        .and_then(|m| m.lines().next().map(str::to_owned))
                        .unwrap_or_else(|| format!("branch {branch}")),
                    repo: Some(repo.to_owned()),
                    ..Default::default()
                },
                progress: Some(Progress::Active),
                native: Some("github/push.created".into()),
                refs,
                owner: text(&p["pusher"]["name"]),
                source: text(&p["sender"]["login"]),
                detail: None,
            }))
        }
        _ => Seen::Nothing,
    }
}

/// `owner/repo#12` as its two parts.
fn split_ref(id: &str) -> Option<(String, u64)> {
    let (repo, n) = id.rsplit_once('#')?;
    Some((repo.to_owned(), n.parse().ok()?))
}

pub struct GithubQueue {
    pub cfg: GithubConfig,
    mesh: Mesh,
    http: reqwest::Client,
    targets: Targets<Target>,
    /// The App's installation for each repo, from the last delivery.
    installs: Mutex<HashMap<String, u64>>,
    tokens: tokio::sync::Mutex<HashMap<u64, (String, Instant)>>,
}

impl GithubQueue {
    pub fn new(cfg: GithubConfig, mesh: Mesh, dir: &std::path::Path) -> Self {
        let keep_days = cfg.keep_days;
        Self {
            cfg,
            mesh,
            http: reqwest::Client::builder()
                .user_agent("noosphere")
                .timeout(Duration::from_secs(20))
                .build()
                .expect("an HTTP client"),
            targets: Targets::load(dir, "github").keeping_for(keep_days),
            installs: Mutex::new(HashMap::new()),
            tokens: tokio::sync::Mutex::new(HashMap::new()),
        }
    }

    async fn token(&self, installation: Option<u64>) -> Result<String, String> {
        if let Ok(t) = std::env::var(&self.cfg.token_env)
            && !t.trim().is_empty()
        {
            return Ok(t.trim().to_owned());
        }
        let (Some(app), Some(key)) = (&self.cfg.app_id, &self.cfg.private_key) else {
            return Err(format!(
                "no credentials: set github.app-id and github.private-key, or {}",
                self.cfg.token_env
            ));
        };
        let inst = installation.ok_or("the delivery named no installation of the App")?;
        if let Some((t, until)) = self.tokens.lock().await.get(&inst)
            && Instant::now() < *until
        {
            return Ok(t.clone());
        }
        let pem = std::fs::read(key).map_err(|e| format!("reading {}: {e}", key.display()))?;
        let jwt = app_jwt(app, &pem)?;
        let v = self
            .send(
                reqwest::Method::POST,
                &format!("/app/installations/{inst}/access_tokens"),
                &jwt,
                None,
            )
            .await?;
        let t = v["token"]
            .as_str()
            .ok_or("GitHub gave no installation token")?
            .to_owned();
        // Tokens last an hour; renew well before.
        self.tokens.lock().await.insert(
            inst,
            (t.clone(), Instant::now() + Duration::from_secs(50 * 60)),
        );
        Ok(t)
    }

    async fn send(
        &self,
        method: reqwest::Method,
        path: &str,
        bearer: &str,
        body: Option<&Value>,
    ) -> Result<Value, String> {
        let url = format!("{}{path}", self.cfg.api.trim_end_matches('/'));
        let mut req = self
            .http
            .request(method, &url)
            .bearer_auth(bearer)
            .header("Accept", "application/vnd.github+json");
        if let Some(b) = body {
            req = req.json(b);
        }
        let resp = req.send().await.map_err(|e| format!("{path}: {e}"))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!(
                "{path}: GitHub answered {status}: {}",
                text.chars().take(300).collect::<String>()
            ));
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    async fn api(
        &self,
        method: reqwest::Method,
        repo: &str,
        path: &str,
        body: &Value,
    ) -> Result<Value, String> {
        let inst = self.installs.lock().ok().and_then(|m| m.get(repo).copied());
        let token = self.token(inst).await?;
        self.send(method, &format!("/repos/{repo}{path}"), &token, Some(body))
            .await
    }

    async fn comment(&self, repo: &str, number: u64, body: &str) -> Result<u64, String> {
        let v = self
            .api(
                reqwest::Method::POST,
                repo,
                &format!("/issues/{number}/comments"),
                &json!({ "body": body }),
            )
            .await?;
        Ok(v["id"].as_u64().unwrap_or_default())
    }

    /// The issue or pull request a piece of work's comments go on.
    fn place_of(work: &WorkEvent) -> Option<(String, u64)> {
        ref_of(work, ISSUE)
            .or_else(|| ref_of(work, PULL))
            .and_then(|r| split_ref(&r.id))
    }

    /// The check run's button: releases the hold it belongs to.
    async fn button(&self, p: &Value) -> Result<Seen, String> {
        let run = &p["check_run"];
        if p["requested_action"]["identifier"] != RELEASE || run["name"] != CHECK {
            return Ok(Seen::Nothing);
        }
        let Some(handle) = run["external_id"].as_str() else {
            return Ok(Seen::Nothing);
        };
        let who = p["sender"]["login"].as_str().unwrap_or("someone");
        self.release(handle, &format!("Released by {who}.")).await?;
        Ok(Seen::Released {
            handle: handle.to_owned(),
            why: format!("{who} pressed Go ahead"),
        })
    }
}

/// The App's token: a JWT signed with its private key, valid ten minutes.
pub fn app_jwt(app: &str, pem: &[u8]) -> Result<String, String> {
    let now = crate::now_ms() / 1000;
    let claims = json!({ "iat": now - 60, "exp": now + 9 * 60, "iss": app });
    let key = jsonwebtoken::EncodingKey::from_rsa_pem(pem)
        .map_err(|e| format!("the App's private key: {e}"))?;
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256),
        &claims,
        &key,
    )
    .map_err(|e| format!("signing the App's token: {e}"))
}

impl WorkQueue for GithubQueue {
    fn system(&self) -> &str {
        "github"
    }

    async fn read(&self, ev: &Value) -> Result<Seen, String> {
        let p = &ev["payload"];
        if let (Some(repo), Some(inst)) = (
            p["repository"]["full_name"].as_str(),
            p["installation"]["id"].as_u64(),
        ) && let Ok(mut m) = self.installs.lock()
        {
            m.insert(repo.to_owned(), inst);
        }
        if ev["event"] == "check_run" && p["action"] == "requested_action" {
            return self.button(p).await;
        }
        Ok(read_event(&self.cfg, ev))
    }

    async fn announce(&self, work: &WorkEvent, _on: OnNewWork) -> Result<String, String> {
        let handle = self.mesh.announce(work).await?;
        let place = Self::place_of(work);
        let repo = work.scope.repo.clone().unwrap_or_default();
        let installation = self
            .installs
            .lock()
            .ok()
            .and_then(|m| m.get(&repo).copied());
        self.targets.put(
            &handle,
            Target {
                key: work.key.clone(),
                repo: place.as_ref().map(|p| p.0.clone()).unwrap_or(repo),
                number: place.map(|p| p.1),
                installation,
                check: None,
            },
        );
        Ok(handle)
    }

    async fn hold(&self, work: &WorkEvent, handle: &str) -> Result<(), String> {
        let mut t = self.targets.get(handle).ok_or("no record of the work")?;
        let Some(sha) = ref_of(work, COMMIT).map(|r| r.id.clone()) else {
            if let Some(n) = t.number {
                self.comment(
                    &t.repo,
                    n,
                    &format!(
                        "**Noosphere** told the mesh about this work (`{handle}`). \
                         Nothing can be held before a pull request exists; anything that \
                         comes back will be added here."
                    ),
                )
                .await?;
            }
            return Err("GitHub can hold only a pull request; noted instead".into());
        };
        let v = self
            .api(
                reqwest::Method::POST,
                &t.repo,
                "/check-runs",
                &json!({
                    "name": CHECK,
                    "head_sha": sha,
                    "status": "completed",
                    "conclusion": "action_required",
                    "external_id": handle,
                    "output": {
                        "title": "Held while the mesh is asked",
                        "summary": format!(
                            "Noosphere told the mesh about this work (`{handle}`) and is holding it \
                             for at most {} minutes, so other factories can say whether they are \
                             building the same thing. Anything that comes back is added to the \
                             conversation. Press **Go ahead** to release it now.",
                            self.cfg.hold_minutes
                        ),
                    },
                    "actions": [{
                        "label": "Go ahead",
                        "description": "Release the Noosphere hold",
                        "identifier": RELEASE,
                    }],
                }),
            )
            .await?;
        t.check = v["id"].as_u64();
        self.targets.put(handle, t);
        Ok(())
    }

    async fn annotate(&self, work: &WorkEvent, note: &str) -> Result<(), String> {
        let (repo, n) = Self::place_of(work).ok_or("the work has no issue or pull request")?;
        self.comment(&repo, n, note).await.map(drop)
    }

    async fn release(&self, handle: &str, resolution: &str) -> Result<(), String> {
        let Some(mut t) = self.targets.get(handle) else {
            return Ok(());
        };
        let Some(run) = t.check else {
            return Ok(());
        };
        self.api(
            reqwest::Method::PATCH,
            &t.repo,
            &format!("/check-runs/{run}"),
            &json!({
                "conclusion": "success",
                "output": { "title": "Released", "summary": resolution },
            }),
        )
        .await?;
        t.check = None;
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
        let place = about
            .and_then(|h| self.targets.get(h))
            .and_then(|t| Some((t.repo, t.number?)))
            .or_else(|| self.cfg.inbox_issue.as_deref().and_then(split_ref))
            .ok_or("it is about no announced work, and github.inbox-issue is not set")?;
        let id = self.comment(&place.0, place.1, body).await?;
        Ok(format!("{}#{} comment {id}", place.0, place.1))
    }

    fn collects(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> GithubConfig {
        serde_json::from_value(json!({})).unwrap()
    }

    fn work(seen: Seen) -> WorkEvent {
        match seen {
            Seen::Work(w) => *w,
            other => panic!("not work: {other:?}"),
        }
    }

    #[test]
    fn an_issue_assigned_to_an_agent_is_work() {
        let ev = json!({"event": "issues", "payload": {
            "action": "assigned",
            "assignee": {"login": "Copilot", "type": "Bot"},
            "issue": {"number": 7, "title": "Retry uploads", "body": "Use backoff.",
                      "html_url": "https://github.com/o/r/issues/7", "labels": [{"name": "retry"}]},
            "repository": {"full_name": "o/r"},
            "sender": {"login": "ann"}
        }});
        let w = work(read_event(&cfg(), &ev));
        assert_eq!(w.key, "github:o/r#7");
        assert_eq!(w.progress, Some(Progress::Planned));
        assert_eq!(w.scope.topics, vec!["retry"]);
        assert_eq!(w.owner.as_deref(), Some("Copilot"));
        assert_eq!(w.native.as_deref(), Some("github/issues.assigned"));
        assert_eq!(
            w.refs[0].url.as_deref(),
            Some("https://github.com/o/r/issues/7")
        );
    }

    #[test]
    fn a_person_assigned_is_not_work() {
        let ev = json!({"event": "issues", "payload": {
            "action": "assigned", "assignee": {"login": "ann", "type": "User"},
            "issue": {"number": 7, "title": "x"}, "repository": {"full_name": "o/r"}
        }});
        assert_eq!(read_event(&cfg(), &ev), Seen::Nothing);
        let mut c = cfg();
        c.agents = vec!["*".into()];
        assert!(matches!(read_event(&c, &ev), Seen::Work(_)));
        let bot = json!({"event": "issues", "payload": {
            "action": "assigned", "assignee": {"login": "dependabot[bot]", "type": "Bot"},
            "issue": {"number": 7, "title": "x"}, "repository": {"full_name": "o/r"}
        }});
        assert_eq!(read_event(&cfg(), &bot), Seen::Nothing);
    }

    #[test]
    fn an_agents_pull_request_joins_the_issue_it_closes() {
        let ev = json!({"event": "pull_request", "payload": {
            "action": "opened",
            "pull_request": {"number": 9, "title": "Retry uploads", "draft": true,
                "body": "Work in progress.\n\nFixes #7", "user": {"login": "Copilot", "type": "Bot"},
                "head": {"sha": "abc123", "ref": "copilot/retry"}},
            "repository": {"full_name": "o/r"}
        }});
        let w = work(read_event(&cfg(), &ev));
        assert_eq!(w.key, "github:o/r#7");
        assert_eq!(w.progress, Some(Progress::Active));
        assert_eq!(ref_of(&w, COMMIT).unwrap().id, "abc123");
        assert_eq!(ref_of(&w, PULL).unwrap().id, "o/r#9");
        // A person's pull request counts only when asked for.
        let mine = json!({"event": "pull_request", "payload": {
            "action": "opened",
            "pull_request": {"number": 10, "title": "x", "user": {"login": "ann", "type": "User"}},
            "repository": {"full_name": "o/r"}
        }});
        assert_eq!(read_event(&cfg(), &mine), Seen::Nothing);
    }

    #[test]
    fn closing_keywords() {
        assert_eq!(closes("Closes #12"), Some(12));
        assert_eq!(closes("this resolves: #3."), Some(3));
        assert_eq!(closes("see #4"), None);
        assert_eq!(closes("prefix#4"), None);
    }

    #[test]
    fn new_branches_count_only_when_asked() {
        let ev = json!({"event": "push", "payload": {
            "ref": "refs/heads/fix-retry", "created": true, "deleted": false, "after": "def",
            "head_commit": {"message": "Retry uploads\n\nmore"}, "pusher": {"name": "ann"},
            "repository": {"full_name": "o/r", "default_branch": "main"}
        }});
        assert_eq!(read_event(&cfg(), &ev), Seen::Nothing);
        let mut c = cfg();
        c.branches = true;
        let w = work(read_event(&c, &ev));
        assert_eq!(w.key, "github:o/r@fix-retry");
        assert_eq!(w.scope.summary, "Retry uploads");
    }

    #[test]
    fn signatures() {
        let body = b"{\"zen\":\"x\"}";
        let sig = format!("sha256={}", crate::hosted::sign_hmac(b"s3", body));
        assert!(verify("s3", body, &sig));
        assert!(!verify("s4", body, &sig));
        assert!(!verify("s3", body, sig.trim_start_matches("sha256=")));
    }

    #[test]
    fn the_app_token_is_rs256() {
        // A throwaway key in GitHub's format (PKCS#1), made for this test.
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("app.pem");
        let made = std::process::Command::new("openssl")
            .args(["genrsa", "-traditional", "-out"])
            .arg(&file)
            .arg("2048")
            .output();
        if !made.is_ok_and(|o| o.status.success()) {
            eprintln!("no openssl here; skipped");
            return;
        }
        let pem = std::fs::read(&file).unwrap();
        let jwt = app_jwt("Iv1.test", &pem).unwrap();
        let head = jwt.split('.').next().unwrap();
        let head = String::from_utf8(base64_url_decode(head)).unwrap();
        assert!(head.contains("RS256"), "{head}");
    }

    fn base64_url_decode(s: &str) -> Vec<u8> {
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut bits = 0u32;
        let mut n = 0;
        let mut out = Vec::new();
        for c in s.bytes() {
            let v = alphabet.iter().position(|a| *a == c).unwrap() as u32;
            bits = (bits << 6) | v;
            n += 6;
            if n >= 8 {
                n -= 8;
                out.push((bits >> n) as u8);
            }
        }
        out
    }
}
