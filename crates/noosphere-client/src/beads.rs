//! Beads (`bd`) behind the work-queue interface: Pattern 2 in DESIGN.md.
//!
//! Beads keeps a project's work as issues in a Dolt database and has no
//! event feed, so the adapter polls `bd list --json`. Agents take work with
//! `bd ready`, which leaves out any issue with an open blocker. The adapter
//! uses that: for each new piece of work it creates a check issue assigned
//! to the ambassador (`bd create`), and parks the work on it with a blocking
//! dependency (`bd dep add`). The ambassador releases the work by closing
//! the check issue. A blocking dependency never runs out, so the driver
//! closes the check itself once the hold time passes ([`WorkQueue::backstop`]).
//! `annotate` adds a comment instead (`bd comments add`).
//!
//! The adapter writes as its own actor (`--actor`, default `noosphere`) and
//! labels what it creates `noosphere`, so it can tell its issues from the
//! factory's. It reads only what `bd` prints with `--json`; the shapes are
//! those of Beads 1.4's contract corpus, flat or wrapped in `{"data": ...}`.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use noosphere_core::{NativeRef, Progress, Scope, WorkEvent};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::queue::{OnNewWork, Seen, WorkQueue, ref_of};

/// The `beads` section of a participant's `.noosphere.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct BeadsConfig {
    /// The assignee whose issues the ambassador takes with `bd ready
    /// --assignee`: an agent with the Noosphere tools, which tells the mesh
    /// about new work and answers it.
    pub ambassador: String,
    /// The directory `bd` runs in (`bd -C`), if not the project's.
    #[serde(default)]
    pub dir: Option<PathBuf>,
    /// The actor the adapter writes as, in Beads' audit trail.
    #[serde(default = "default_actor")]
    pub actor: String,
    /// Longest a piece of work is held while the mesh is asked about it.
    /// Beads' block has no time limit, so the adapter ends it.
    #[serde(default = "default_hold")]
    pub hold_minutes: u32,
    /// How often the adapter asks `bd` for new issues. Every call opens the
    /// database, so not too often.
    #[serde(default = "default_poll")]
    pub poll_secs: u32,
    /// `hold` (the default) or `annotate`, for a database other people
    /// share where a block would change their workflow.
    #[serde(default)]
    pub on_new_work: OnNewWork,
}

fn default_actor() -> String {
    "noosphere".into()
}

fn default_hold() -> u32 {
    15
}

fn default_poll() -> u32 {
    30
}

/// The label on every issue the adapter creates.
pub const LABEL: &str = "noosphere";

/// The kind of reference a Beads issue gets.
pub const ISSUE: &str = "beads/issue";

/// Issue types that are Beads' own machinery, not work.
const MACHINERY: &[&str] = &["gate", "molecule", "message", "event", "convoy"];

/// One Beads database, behind the work-queue interface.
pub struct BeadsQueue {
    pub cfg: BeadsConfig,
    /// The `bd` executable: `$NOOSPHERE_BD_BIN`, else `bd`.
    pub bin: String,
    /// The directory `bd` runs in when the config names none.
    pub project_dir: PathBuf,
    /// Issues already seen, so each is read once. The first poll only
    /// fills it: what was open before the adapter started is not new.
    seen: Mutex<Option<BTreeSet<String>>>,
}

impl BeadsQueue {
    pub fn new(cfg: BeadsConfig, project_dir: PathBuf) -> Self {
        let bin = std::env::var("NOOSPHERE_BD_BIN").unwrap_or_else(|_| "bd".into());
        Self::with_bin(cfg, project_dir, bin)
    }

    pub fn with_bin(cfg: BeadsConfig, project_dir: PathBuf, bin: String) -> Self {
        Self {
            cfg,
            bin,
            project_dir,
            seen: Mutex::new(None),
        }
    }

    /// Runs `bd <args> --json` and parses what it prints.
    async fn bd(&self, args: &[&str]) -> Result<Value, String> {
        let dir = self
            .cfg
            .dir
            .clone()
            .unwrap_or_else(|| self.project_dir.clone());
        let out = tokio::process::Command::new(&self.bin)
            .arg("-C")
            .arg(&dir)
            .args(["--actor", &self.cfg.actor])
            .args(args)
            .arg("--json")
            .env("BD_NO_DEP_TYPE_WARNING", "1")
            .stdin(std::process::Stdio::null())
            .output()
            .await
            .map_err(|e| format!("cannot run `{}`: {e}", self.bin))?;
        let text = String::from_utf8_lossy(&out.stdout);
        let parsed = text
            .find(['{', '['])
            .and_then(|i| serde_json::from_str::<Value>(text[i..].trim()).ok());
        let what = args.iter().take(2).copied().collect::<Vec<_>>().join(" ");
        match parsed {
            Some(v) if v.get("error").is_some() => Err(format!(
                "`bd {what}` refused: {}",
                v["error"].as_str().unwrap_or_default()
            )),
            Some(v) if out.status.success() => Ok(unwrap(v)),
            _ if out.status.success() => Ok(Value::Null),
            _ => Err(format!(
                "`bd {what}` failed: {}{}",
                text.trim(),
                String::from_utf8_lossy(&out.stderr).trim()
            )),
        }
    }

    fn issue_id<'a>(&self, w: &'a WorkEvent) -> Result<&'a str, String> {
        ref_of(w, ISSUE)
            .map(|r| r.id.as_str())
            .ok_or_else(|| "the work names no Beads issue".to_owned())
    }

    /// Creates an issue for the ambassador; returns its id.
    async fn create_for_ambassador(
        &self,
        title: &str,
        body: &str,
        label: &str,
    ) -> Result<String, String> {
        let labels = format!("{LABEL},{label}");
        let title: String = title.chars().take(200).collect();
        let v = self
            .bd(&[
                "create",
                &title,
                "--type",
                "task",
                "--priority",
                "1",
                "--assignee",
                &self.cfg.ambassador,
                "--labels",
                &labels,
                "--description",
                body,
            ])
            .await?;
        first(&v)["id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("`bd create` printed no id: {v}"))
    }
}

/// The payload of an enveloped reply, or the reply itself.
fn unwrap(v: Value) -> Value {
    match v {
        Value::Object(mut m) if m.contains_key("data") && m.contains_key("schema_version") => {
            m.remove("data").unwrap_or(Value::Null)
        }
        Value::Object(mut m) if m.len() == 1 && m.contains_key("data") => {
            m.remove("data").unwrap_or(Value::Null)
        }
        v => v,
    }
}

/// The first issue of a reply that may be a list.
fn first(v: &Value) -> &Value {
    v.as_array().and_then(|a| a.first()).unwrap_or(v)
}

/// The piece of work an issue belongs to: the top of its hierarchy, since
/// Beads numbers an epic's children under it (`bd-a3f8.1.1`).
pub fn key_of(id: &str) -> String {
    format!("beads:{}", id.split('.').next().unwrap_or(id))
}

/// Reads one issue, as `bd list --json` prints it.
pub fn read_issue(cfg: &BeadsConfig, row: &Value) -> Seen {
    let s = |k: &str| row[k].as_str().filter(|v| !v.is_empty());
    let Some(id) = s("id") else {
        return Seen::Nothing;
    };
    let labels: Vec<&str> = row["labels"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let status = s("status").unwrap_or("open");
    if labels.contains(&LABEL)
        || s("created_by") == Some(cfg.actor.as_str())
        || s("assignee") == Some(cfg.ambassador.as_str())
        || MACHINERY.contains(&s("issue_type").unwrap_or("task"))
        || matches!(status, "closed" | "deferred" | "tombstone")
    {
        return Seen::Nothing;
    }
    let progress = match status {
        "open" => Some(Progress::Planned),
        "in_progress" => Some(Progress::Active),
        other => Some(Progress::Other(other.replace('_', "-"))),
    };
    let mut refs = vec![NativeRef::new(ISSUE, id)];
    if let Some(ext) = s("external_ref") {
        refs.push(NativeRef::new("external", ext));
    }
    Seen::Work(Box::new(WorkEvent {
        key: key_of(id),
        scope: Scope {
            summary: s("title").unwrap_or(id).to_owned(),
            topics: labels.iter().map(|l| (*l).to_owned()).collect(),
            ..Default::default()
        },
        progress,
        native: Some("beads/issue.created".into()),
        refs,
        owner: s("assignee").map(str::to_owned),
        source: s("created_by").map(str::to_owned),
        detail: s("description").map(str::to_owned),
    }))
}

impl WorkQueue for BeadsQueue {
    fn system(&self) -> &str {
        "beads"
    }

    async fn ready(&self) -> Result<Vec<Value>, String> {
        let v = self
            .bd(&[
                "list",
                "--flat",
                "--status",
                "open,in_progress",
                "--limit",
                "0",
            ])
            .await?;
        let rows = v.as_array().cloned().unwrap_or_default();
        let mut seen = self.seen.lock().map_err(|_| "poisoned")?;
        let Some(known) = seen.as_mut() else {
            *seen = Some(
                rows.iter()
                    .filter_map(|r| r["id"].as_str().map(str::to_owned))
                    .collect(),
            );
            return Ok(Vec::new());
        };
        Ok(rows
            .into_iter()
            .filter(|r| {
                r["id"]
                    .as_str()
                    .is_some_and(|id| known.insert(id.to_owned()))
            })
            .collect())
    }

    async fn read(&self, row: &Value) -> Result<Seen, String> {
        Ok(read_issue(&self.cfg, row))
    }

    async fn announce(&self, w: &WorkEvent, on_new: OnNewWork) -> Result<String, String> {
        let id = self.issue_id(w)?;
        let owner = w.owner.as_deref().unwrap_or("whoever claims it");
        let kept = match on_new {
            OnNewWork::Hold => format!(
                "`{id}` is blocked on this issue, so `bd ready` leaves it out until you close this one, for at most {} minutes.",
                self.cfg.hold_minutes
            ),
            OnNewWork::Annotate => {
                format!(
                    "`{id}` is not held: it can be claimed while you ask. A comment on it points here."
                )
            }
        };
        let refs = serde_json::to_string(&w.refs).unwrap_or_default();
        let body = format!(
            "New work in Beads: {key}\n\nIssue `{id}`, for {owner}:\n\n> {summary}\n\n{detail}\n\n---\n\n{kept} Decide whether the mesh should hear about it. If so, announce it with noosphere_publish_intent (one-line summary, the plan, the paths it touches), with progress \"planned\" and refs {refs}, so a finding can name the issue. If a reply says the work should change, comment on `{id}` (`bd comments add`) and leave this issue open for a person to decide. Close this issue with a one-line reason (`bd close <this id> --reason ...`).",
            key = w.key,
            summary = w.scope.summary,
            detail = w.detail.as_deref().unwrap_or(""),
        );
        self.create_for_ambassador(
            &format!("Tell the mesh before {owner} starts? {}", w.scope.summary),
            &body,
            "noosphere-work",
        )
        .await
    }

    async fn hold(&self, w: &WorkEvent, handle: &str) -> Result<(), String> {
        let id = self.issue_id(w)?;
        self.bd(&["dep", "add", id, handle, "--type", "blocks"])
            .await
            .map(drop)
    }

    async fn annotate(&self, w: &WorkEvent, note: &str) -> Result<(), String> {
        let id = self.issue_id(w)?;
        self.bd(&["comments", "add", id, note]).await.map(drop)
    }

    async fn release(&self, handle: &str, resolution: &str) -> Result<(), String> {
        let v = self.bd(&["show", handle]).await?;
        if first(&v)["status"].as_str() == Some("closed") {
            return Ok(());
        }
        self.bd(&["close", handle, "--reason", resolution])
            .await
            .map(drop)
    }

    fn backstop(&self) -> Option<Duration> {
        Some(Duration::from_secs(u64::from(self.cfg.hold_minutes) * 60))
    }

    async fn tell(
        &self,
        _about: Option<&str>,
        summary: &str,
        body: &str,
    ) -> Result<String, String> {
        let body = format!(
            "{body}\nIf it concerns an issue here, comment on it (`bd comments add`). Then close this issue with a one-line reason."
        );
        self.create_for_ambassador(summary, &body, "noosphere-mesh")
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::{Outcome, process};
    use serde_json::json;
    use std::collections::BTreeMap;

    fn cfg() -> BeadsConfig {
        serde_json::from_value(json!({"ambassador": "amb"})).unwrap()
    }

    /// A row as Beads 1.4's contract corpus prints it.
    fn row(id: &str) -> Value {
        json!({"comment_count": 0, "created_at": "<TS>", "created_by": "alice",
               "dependency_count": 0, "dependent_count": 0,
               "description": "add retries to the fetch client", "id": id,
               "issue_type": "task", "owner": "alice@example.test", "priority": 2,
               "status": "open", "title": "Retry the fetch client", "updated_at": "<TS>"})
    }

    #[test]
    fn defaults() {
        let c = cfg();
        assert_eq!(
            (c.actor.as_str(), c.hold_minutes, c.poll_secs, c.on_new_work),
            ("noosphere", 15, 30, OnNewWork::Hold)
        );
    }

    #[test]
    fn reads_issues_as_work() {
        let Seen::Work(w) = read_issue(&cfg(), &row("bd-a3f8.1")) else {
            panic!("not work")
        };
        assert_eq!(w.key, "beads:bd-a3f8");
        assert_eq!(w.progress, Some(Progress::Planned));
        assert_eq!(w.refs, [NativeRef::new(ISSUE, "bd-a3f8.1")]);
        assert_eq!(w.scope.summary, "Retry the fetch client");
        let mut r = row("bd-1");
        r["status"] = json!("in_progress");
        r["labels"] = json!(["frontend"]);
        r["external_ref"] = json!("gh-9");
        let Seen::Work(w) = read_issue(&cfg(), &r) else {
            panic!("not work")
        };
        assert_eq!(w.progress, Some(Progress::Active));
        assert_eq!(w.scope.topics, ["frontend"]);
        assert_eq!(w.refs[1], NativeRef::new("external", "gh-9"));
    }

    #[test]
    fn leaves_its_own_and_machinery_alone() {
        let c = cfg();
        let with = |k: &str, v: Value| {
            let mut r = row("bd-1");
            r[k] = v;
            read_issue(&c, &r)
        };
        assert_eq!(with("labels", json!(["noosphere"])), Seen::Nothing);
        assert_eq!(with("created_by", json!("noosphere")), Seen::Nothing);
        assert_eq!(with("assignee", json!("amb")), Seen::Nothing);
        assert_eq!(with("issue_type", json!("gate")), Seen::Nothing);
        assert_eq!(with("status", json!("closed")), Seen::Nothing);
    }

    #[test]
    fn enveloped_and_flat_replies() {
        assert_eq!(
            unwrap(json!({"data": [1], "schema_version": 1})),
            json!([1])
        );
        assert_eq!(unwrap(json!({"id": "x", "schema_version": 1}))["id"], "x");
    }

    /// A stand-in `bd` that logs its arguments and answers as Beads 1.4
    /// does, keeping issues in a JSON file.
    fn fake_bd(dir: &std::path::Path) -> String {
        let script = dir.join("bd");
        std::fs::write(
            &script,
            r#"#!/usr/bin/env python3
import json, os, sys
d = os.path.dirname(os.path.abspath(__file__))
db = os.path.join(d, "db.json")
issues = json.load(open(db)) if os.path.exists(db) else {}
a = sys.argv[1:]
open(os.path.join(d, "log"), "a").write(" ".join(a) + "\n")
a = [x for x in a if x != "--json"]
i = a.index("--actor"); actor = a[i + 1]; a = a[i + 2:]
def save(): json.dump(issues, open(db, "w"))
def flag(n):
    return a[a.index(n) + 1] if n in a else None
if a[0] == "list":
    print(json.dumps([v for v in issues.values() if v["status"] in ("open", "in_progress")]))
elif a[0] == "create":
    n = "bd-n%d" % (len(issues) + 1)
    issues[n] = {"id": n, "title": a[1], "status": "open", "issue_type": flag("--type"),
                 "created_by": actor, "assignee": flag("--assignee"),
                 "labels": flag("--labels").split(","), "description": flag("--description")}
    save(); print(json.dumps(dict(issues[n], schema_version=1)))
elif a[0] == "dep":
    print(json.dumps({"issue_id": a[2], "depends_on_id": a[3], "status": "added", "type": "blocks", "schema_version": 1}))
elif a[0] == "comments":
    print(json.dumps({"issue_id": a[2], "text": a[3]}))
elif a[0] == "show":
    if a[1] not in issues:
        print(json.dumps({"error": "no issues found matching the provided IDs", "schema_version": 1})); sys.exit(1)
    print(json.dumps([issues[a[1]]]))
elif a[0] == "close":
    issues[a[1]]["status"] = "closed"; save(); print(json.dumps([issues[a[1]]]))
"#,
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        script.to_string_lossy().into_owned()
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "noosphere-beads-{name}-{}-{}",
            std::process::id(),
            crate::now_ms()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn seed(dir: &std::path::Path, rows: &[Value]) {
        let db: serde_json::Map<String, Value> = rows
            .iter()
            .map(|r| (r["id"].as_str().unwrap().to_owned(), r.clone()))
            .collect();
        std::fs::write(dir.join("db.json"), Value::Object(db).to_string()).unwrap();
    }

    #[tokio::test]
    async fn holds_new_work_on_a_check_for_the_ambassador() {
        let d = scratch("hold");
        seed(&d, &[row("bd-old")]);
        let q = BeadsQueue::with_bin(cfg(), d.clone(), fake_bd(&d));
        // What was open before the adapter started is not new.
        assert!(q.ready().await.unwrap().is_empty());
        let mut rows = vec![row("bd-old"), row("bd-7")];
        rows[1]["title"] = json!("Retry the fetch client, again");
        seed(&d, &rows);
        let new = q.ready().await.unwrap();
        assert_eq!(new.len(), 1);
        let out = process(&q, OnNewWork::Hold, &BTreeMap::new(), &new[0])
            .await
            .unwrap();
        let Outcome::Raised { handle, failed, .. } = out else {
            panic!("not raised: {out:?}")
        };
        assert_eq!(failed, None);
        let log = std::fs::read_to_string(d.join("log")).unwrap();
        assert!(log.contains("create Tell the mesh before whoever claims it starts?"));
        assert!(log.contains("--assignee amb --labels noosphere,noosphere-work"));
        assert!(log.contains(&format!("dep add bd-7 {handle} --type blocks")));
        // The check is the adapter's own, so the next poll does not raise it.
        let next = q.ready().await.unwrap();
        assert_eq!(next.len(), 1);
        assert_eq!(q.read(&next[0]).await.unwrap(), Seen::Nothing);
        q.release(&handle, "hold ran out").await.unwrap();
        q.release(&handle, "again").await.unwrap();
        let log = std::fs::read_to_string(d.join("log")).unwrap();
        assert_eq!(log.matches(&format!("close {handle}")).count(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn annotates_a_shared_database_and_tells_the_ambassador() {
        let d = scratch("note");
        let q = BeadsQueue::with_bin(cfg(), d.clone(), fake_bd(&d));
        let Seen::Work(w) = read_issue(&q.cfg, &row("bd-9")) else {
            panic!()
        };
        q.announce(&w, OnNewWork::Annotate).await.unwrap();
        q.annotate(&w, "Noosphere: asking the mesh").await.unwrap();
        let id = q
            .tell(None, "From the mesh: a finding", "Collect it.")
            .await
            .unwrap();
        let log = std::fs::read_to_string(d.join("log")).unwrap();
        assert!(log.contains("comments add bd-9 Noosphere: asking the mesh"));
        assert!(log.contains("--labels noosphere,noosphere-mesh"));
        assert!(!log.contains("dep add"));
        assert!(id.starts_with("bd-n"));
        assert!(q.bd(&["show", "bd-missing"]).await.is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
