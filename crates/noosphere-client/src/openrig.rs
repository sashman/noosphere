//! Talking to an OpenRig rig through its `rig` command.
//!
//! A rig joins the mesh as one participant through an ambassador seat
//! (DESIGN.md, "Factories of many agents: OpenRig"). Two processes act for
//! that seat: `noosphere rig`, which reads the daemon's events and turns
//! them into work items for the seat, and the seat's MCP server, which asks
//! a human seat before anything is sent. Both write to the rig's queue with
//! the `rig` command, as the ambassador seat, so OpenRig records who did
//! what. Nothing here types into a seat's terminal.

use std::path::{Path, PathBuf};
use std::time::Duration;

use noosphere_core::{NativeRef, Progress, Scope, WorkEvent};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::queue::{OnNewWork, Seen, WorkQueue, ref_of};

/// The `openrig` section of a rig's `.noosphere.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct RigConfig {
    /// The rig's name, as `rig ps` shows it.
    pub rig: String,
    /// The ambassador seat, such as `amb-seat@my-rig`. Mesh traffic goes to
    /// it as work items, and the adapter writes to the queue as it.
    pub seat: String,
    /// OpenRig's address for the person who approves sends: `human@host`,
    /// or `human-<name>@host`. OpenRig treats only these as human seats; a
    /// terminal seat in the rig spec is not one. Without it, sends are
    /// approved as for any Claude Code session.
    #[serde(default)]
    pub human: Option<String>,
    /// Longest a piece of work is held while the mesh is asked about it.
    /// OpenRig wakes the work's owner when it runs out.
    #[serde(default = "default_hold")]
    pub hold_minutes: u32,
    /// Longest a send waits for the human seat.
    #[serde(default = "default_approval")]
    pub approval_minutes: u32,
    /// What happens to new work while the ambassador asks the mesh: `hold`
    /// (the default; the rig is its owner's own) or `annotate`.
    #[serde(default)]
    pub on_new_work: OnNewWork,
}

fn default_hold() -> u32 {
    15
}

fn default_approval() -> u32 {
    10
}

impl RigConfig {
    /// Whether a session belongs to this rig.
    pub fn owns(&self, session: &str) -> bool {
        session
            .rsplit_once('@')
            .is_some_and(|(_, rig)| rig == self.rig)
    }

    /// The source the adapter's own work items carry, so it can tell them
    /// from the rig's.
    pub fn source(&self) -> String {
        format!("noosphere@{}", self.rig)
    }
}

/// The `rig` executable: `$NOOSPHERE_RIG_BIN`, else `rig` on the PATH.
fn rig_bin() -> String {
    std::env::var("NOOSPHERE_RIG_BIN").unwrap_or_else(|_| "rig".into())
}

/// Runs `rig <args> --json` as `seat` and parses what it prints.
pub async fn rig_json(seat: &str, args: &[&str]) -> Result<Value, String> {
    let out = tokio::process::Command::new(rig_bin())
        .args(args)
        .arg("--json")
        .env("OPENRIG_SESSION_NAME", seat)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|e| format!("cannot run `rig`: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let start = text.find(['{', '[']);
    let parsed = start.and_then(|i| serde_json::from_str::<Value>(text[i..].trim()).ok());
    match parsed {
        Some(v) if out.status.success() && v.get("error").is_none() => Ok(v),
        Some(v) => Err(format!(
            "`rig {}` refused: {}",
            args.first().copied().unwrap_or_default(),
            v.get("message").or(v.get("error")).unwrap_or(&v)
        )),
        None => Err(format!(
            "`rig {}` failed: {}{}",
            args.join(" "),
            text.trim(),
            String::from_utf8_lossy(&out.stderr).trim()
        )),
    }
}

/// A new work item.
pub struct NewItem<'a> {
    pub source: Option<&'a str>,
    pub destination: &'a str,
    pub summary: &'a str,
    pub body_file: &'a Path,
    /// Required by OpenRig for an item routed to a human seat.
    pub evidence_ref: Option<&'a Path>,
    pub tags: &'a str,
}

/// An id for an item the adapter creates, so a retry after an unknown
/// outcome reuses it.
pub fn new_item_id(kind: &str) -> String {
    let n = crate::now_ms();
    let r = std::process::id();
    format!("qitem-noosphere-{kind}-{n}-{r}")
}

/// Creates a work item as `seat`, with the given id.
pub async fn create(seat: &str, id: &str, item: &NewItem<'_>) -> Result<(), String> {
    let body = item.body_file.to_string_lossy();
    let mut args = vec![
        "queue",
        "create",
        "--id",
        id,
        "--destination",
        item.destination,
        "--summary",
        item.summary,
        "--body-file",
        &body,
        "--tags",
        item.tags,
    ];
    if let Some(s) = item.source {
        args.extend(["--source", s]);
    }
    let evidence = item.evidence_ref.map(|p| p.to_string_lossy().into_owned());
    if let Some(e) = &evidence {
        args.extend(["--evidence-ref", e]);
    }
    rig_json(seat, &args).await.map(drop)
}

/// One work item, in full.
pub async fn show(seat: &str, id: &str) -> Result<Value, String> {
    rig_json(seat, &["queue", "show", id, "--full"]).await
}

/// The item itself from what `rig queue show --json` prints, which wraps it
/// in some versions.
pub fn item_of(v: &Value) -> &Value {
    v.get("qitem").or(v.get("item")).unwrap_or(v)
}

/// Parks `work` until `blocker` closes, or `minutes` pass.
pub async fn hold(
    seat: &str,
    work: &str,
    blocker: &str,
    continuation: &str,
    minutes: u32,
) -> Result<(), String> {
    let after = format!("{minutes}m");
    rig_json(
        seat,
        &[
            "queue",
            "block",
            work,
            "--on",
            blocker,
            "--continuation",
            continuation,
            "--wake-after",
            &after,
        ],
    )
    .await
    .map(drop)
}

/// Adds a note to an item's audit log without changing its state.
pub async fn note(seat: &str, id: &str, text: &str) -> Result<(), String> {
    rig_json(seat, &["queue", "update", id, "--note", text])
        .await
        .map(drop)
}

/// Closes an item with a resolution.
pub async fn close(seat: &str, id: &str, state: &str, resolution: &str) -> Result<(), String> {
    let mut args = vec!["queue", "update", id, "--state", state];
    if state == "done" {
        args.extend(["--closure-reason", "no-follow-on"]);
    }
    args.extend(["--resolution", resolution]);
    rig_json(seat, &args).await.map(drop)
}

/// How the human answered a request for approval.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    Approved,
    Refused(String),
}

/// Reads the answer from an approval item's transitions: approved only if
/// the human seat itself closed it as done. Anyone else closing it, in any
/// state, is a refusal. `None` while it is still open.
pub fn answer_of(transitions: &Value, human: &str) -> Option<Answer> {
    let list = transitions
        .as_array()
        .or(transitions.get("transitions").and_then(Value::as_array))?;
    let last = list.iter().rev().find(|t| {
        matches!(
            t["state"].as_str(),
            Some("done" | "denied" | "canceled" | "failed" | "handed-off")
        )
    })?;
    let actor = last["actorSession"].as_str().unwrap_or("someone");
    Some(match (last["state"].as_str(), actor == human) {
        (Some("done"), true) => Answer::Approved,
        (Some("done"), false) => Answer::Refused(format!(
            "the request was closed by {actor}, not by the human seat {human}"
        )),
        (state, _) => Answer::Refused(format!(
            "{actor} closed the request as {}",
            state.unwrap_or("closed")
        )),
    })
}

/// Where approval requests are kept, as the durable evidence OpenRig asks a
/// human-routed item to point to.
pub fn approvals_dir(project_dir: &Path) -> PathBuf {
    project_dir.join(".noosphere").join("approvals")
}

/// Asks the human seat to approve one send, and waits for the answer.
pub async fn approve_on_human_seat(
    cfg: &RigConfig,
    human: &str,
    project_dir: &Path,
    what: &str,
) -> Result<(), String> {
    let seat = std::env::var("OPENRIG_SESSION_NAME").unwrap_or_else(|_| cfg.seat.clone());
    let id = new_item_id("approval");
    let dir = approvals_dir(project_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot write {}: {e}", dir.display()))?;
    let file = dir.join(format!("{id}.md"));
    let body = format!(
        "# Send this to the mesh?\n\nThe rig's ambassador seat ({seat}) wants to send:\n\n{what}\n\n\
         To send it, close this item as done from the human seat:\n\n    \
         rig queue update {id} --state done --closure-reason no-follow-on --resolution send\n\n\
         To keep it back, deny it:\n\n    rig queue update {id} --state denied --resolution \"<why>\"\n\n\
         Only a close by {human} counts as approval. It is refused if nobody answers within {} minutes.\n",
        cfg.approval_minutes
    );
    std::fs::write(&file, body).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    let summary = approval_summary(what);
    create(
        &seat,
        &id,
        &NewItem {
            source: None,
            destination: human,
            summary: &summary,
            body_file: &file,
            evidence_ref: Some(&file),
            tags: "noosphere,approval",
        },
    )
    .await?;
    let deadline =
        tokio::time::Instant::now() + Duration::from_secs(u64::from(cfg.approval_minutes) * 60);
    loop {
        let t = rig_json(&seat, &["queue", "transitions", &id]).await?;
        match answer_of(&t, human) {
            Some(Answer::Approved) => return Ok(()),
            Some(Answer::Refused(why)) => return Err(format!("Not sent: {why}.")),
            None => {}
        }
        if tokio::time::Instant::now() >= deadline {
            let _ = close(&seat, &id, "canceled", "nobody answered in time").await;
            return Err(format!(
                "Not sent: the human seat {human} did not answer within {} minutes.",
                cfg.approval_minutes
            ));
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

/// One line for the approval item: the kind of message and its gist.
fn approval_summary(what: &str) -> String {
    let mut lines = what.lines().map(str::trim).filter(|l| !l.is_empty());
    let head = lines.next().unwrap_or("A message").trim_end_matches(':');
    let gist: String = lines.next().unwrap_or("").chars().take(160).collect();
    format!("Approve? Noosphere would send {head}: {gist}")
}

/// The first token that looks like a ticket, such as `ABC-123`.
pub fn ticket_in(summary: &str) -> Option<&str> {
    summary
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .find(|t| {
            let Some((prefix, number)) = t.split_once('-') else {
                return false;
            };
            (2..=10).contains(&prefix.len())
                && prefix.starts_with(|c: char| c.is_ascii_uppercase())
                && prefix
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
                && !number.is_empty()
                && number.chars().all(|c| c.is_ascii_digit())
        })
}

/// The mission and slice a work item is tagged with, as one key.
pub fn scope_in(tags: &Value) -> Option<String> {
    let tags: Vec<&str> = tags.as_array()?.iter().filter_map(Value::as_str).collect();
    let pick = |p: &str| tags.iter().find_map(|t| t.strip_prefix(p));
    match (pick("mission:"), pick("slice:")) {
        (Some(m), Some(s)) => Some(format!("mission:{m}/slice:{s}")),
        (Some(m), None) => Some(format!("mission:{m}")),
        (None, Some(s)) => Some(format!("slice:{s}")),
        (None, None) => None,
    }
}

/// What a new work item is to the adapter.
#[derive(Debug, PartialEq)]
pub enum Work {
    /// Not the rig's, or the adapter's own, or a human's: nothing to do.
    Ignore,
    /// A piece of work, under this key.
    Piece(String),
    /// A handoff inside the rig that names no piece of work.
    Handoff,
}

/// Sorts a `queue.created` event. `tags` are the item's, which the event
/// does not carry; without them a handoff cannot be told from new work
/// tagged with a mission or slice.
pub fn classify(cfg: &RigConfig, ev: &Value, tags: Option<&Value>) -> Work {
    let s = |k: &str| ev[k].as_str().unwrap_or_default();
    let (id, src, dst) = (s("qitemId"), s("sourceSession"), s("destinationSession"));
    if !cfg.owns(dst)
        || dst == cfg.seat
        || cfg.human.as_deref() == Some(dst)
        || src == cfg.source()
        || id.starts_with("qitem-noosphere-")
    {
        return Work::Ignore;
    }
    if let Some(t) = ticket_in(s("summary")) {
        return Work::Piece(format!("ticket:{t}"));
    }
    if let Some(scope) = tags.and_then(scope_in) {
        return Work::Piece(scope);
    }
    if !cfg.owns(src) {
        return Work::Piece(format!("item:{id}"));
    }
    Work::Handoff
}

/// The kind of reference an OpenRig work item gets.
pub const QITEM: &str = "openrig/qitem";

/// One rig's queue, behind the work-queue interface. It writes to the
/// queue as the ambassador seat, and keeps the notes it gives that seat in
/// `notes`.
pub struct RigQueue {
    pub cfg: RigConfig,
    pub notes: PathBuf,
}

impl RigQueue {
    fn note_file(&self, id: &str) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&self.notes)
            .map_err(|e| format!("cannot write {}: {e}", self.notes.display()))?;
        Ok(self.notes.join(format!("{id}.md")))
    }
}

impl WorkQueue for RigQueue {
    fn system(&self) -> &str {
        "openrig"
    }

    async fn read(&self, ev: &Value) -> Result<Seen, String> {
        if ev["type"] != "queue.created" {
            return Ok(Seen::Nothing);
        }
        let id = ev["qitemId"].as_str().unwrap_or_default();
        let mut kind = classify(&self.cfg, ev, None);
        let mut item = Value::Null;
        if kind != Work::Ignore {
            // The event carries neither the body nor the tags; the item does.
            if let Ok(v) = show(&self.cfg.seat, id).await {
                item = item_of(&v).clone();
            }
            let needs_tags =
                kind == Work::Handoff || matches!(&kind, Work::Piece(k) if k.starts_with("item:"));
            if needs_tags && !item.is_null() {
                kind = classify(&self.cfg, ev, Some(&item["tags"]));
            }
        }
        let key = match kind {
            Work::Ignore => return Ok(Seen::Nothing),
            Work::Handoff => return Ok(Seen::Inside(format!("{id} is a handoff inside the rig"))),
            Work::Piece(k) => k,
        };
        let s = |k: &str| ev[k].as_str().map(str::to_owned);
        let summary = s("summary").unwrap_or_default();
        let mut refs = vec![NativeRef::new(QITEM, id)];
        if let Some(t) = ticket_in(&summary) {
            refs.push(NativeRef::new("ticket", t));
        }
        Ok(Seen::Work(Box::new(WorkEvent {
            key,
            scope: Scope {
                summary,
                ..Default::default()
            },
            // Handed to a seat, which starts on it when nudged.
            progress: Some(Progress::Planned),
            native: Some("openrig/queue.created".into()),
            refs,
            owner: s("destinationSession"),
            source: s("sourceSession"),
            detail: item["body"].as_str().map(str::to_owned),
        })))
    }

    async fn announce(&self, w: &WorkEvent, on_new: OnNewWork) -> Result<String, String> {
        let seat = &self.cfg.seat;
        let id = ref_of(w, QITEM).map(|r| r.id.as_str()).unwrap_or("?");
        let owner = w.owner.as_deref().unwrap_or("?");
        let source = w.source.as_deref().unwrap_or("?");
        let body = w
            .detail
            .as_deref()
            .unwrap_or("(the body could not be read)");
        let refs = serde_json::to_string(&w.refs).unwrap_or_default();
        let check = new_item_id("work");
        let file = self.note_file(&check)?;
        let kept = match on_new {
            OnNewWork::Hold => format!(
                "This work is held until you close this item, for at most {} minutes. Closing it releases the work.",
                self.cfg.hold_minutes
            ),
            OnNewWork::Annotate => {
                "This work is not held: it runs while you ask. A note on it points here.".to_owned()
            }
        };
        let text = format!(
            "# New work in the rig: {key}\n\nWork item `{id}`, from {source} to {owner}:\n\n> {summary}\n\n{body}\n\n---\n\n{kept} Decide whether the mesh should hear about it. If so, announce it with noosphere_publish_intent (one-line summary, the plan, the paths it touches), with progress \"planned\" and refs {refs}, so a finding can name the rig's own item. It waits for replies. If a reply says the work should change, add a note to `{id}` for {owner} (and, if it is held, do not release it as it is), and park it on the human seat if a person must decide. Close this item with a one-line resolution.\n\nBody file (the evidence for a human decision): {}\n",
            file.display(),
            key = w.key,
            summary = w.scope.summary,
        );
        std::fs::write(&file, text).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
        let short: String = w.scope.summary.chars().take(150).collect();
        create(
            seat,
            &check,
            &NewItem {
                source: Some(&self.cfg.source()),
                destination: seat,
                summary: &format!("Tell the mesh before {owner} starts? {short}"),
                body_file: &file,
                evidence_ref: None,
                tags: "noosphere,work",
            },
        )
        .await?;
        Ok(check)
    }

    async fn hold(&self, w: &WorkEvent, handle: &str) -> Result<(), String> {
        let id = ref_of(w, QITEM).ok_or("the work names no OpenRig item")?;
        hold(
            &self.cfg.seat,
            &id.id,
            handle,
            "Noosphere: the rig's ambassador is asking the mesh about this work first",
            self.cfg.hold_minutes,
        )
        .await
    }

    async fn annotate(&self, w: &WorkEvent, text: &str) -> Result<(), String> {
        let id = ref_of(w, QITEM).ok_or("the work names no OpenRig item")?;
        note(&self.cfg.seat, &id.id, text).await
    }

    async fn release(&self, handle: &str, resolution: &str) -> Result<(), String> {
        close(&self.cfg.seat, handle, "done", resolution).await
    }

    async fn tell(
        &self,
        _about: Option<&str>,
        summary: &str,
        body: &str,
    ) -> Result<String, String> {
        let id = new_item_id("mesh");
        let dir = self
            .notes
            .parent()
            .map(|p| p.join("inbox"))
            .unwrap_or_else(|| self.notes.clone());
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("cannot write {}: {e}", dir.display()))?;
        let file = dir.join(format!("{id}.md"));
        let text = format!(
            "{body}\nIf it concerns work in the rig, pass it to the seat that owns that work with \
             `rig queue create`, or park that work on the human seat if a person must decide. \
             Then close this item with a one-line resolution.\n"
        );
        std::fs::write(&file, text).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
        let summary: String = summary.chars().take(200).collect();
        create(
            &self.cfg.seat,
            &id,
            &NewItem {
                source: Some(&self.cfg.source()),
                destination: &self.cfg.seat,
                summary: &summary,
                body_file: &file,
                evidence_ref: None,
                tags: "noosphere,mesh",
            },
        )
        .await?;
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cfg() -> RigConfig {
        serde_json::from_value(json!({"rig": "r", "seat": "amb-seat@r", "human": "ops-human@r"}))
            .unwrap()
    }

    fn created(src: &str, dst: &str, summary: &str) -> Value {
        json!({"type": "queue.created", "qitemId": "qitem-1", "sourceSession": src,
               "destinationSession": dst, "summary": summary})
    }

    #[test]
    fn sorts_new_work_from_handoffs() {
        let c = cfg();
        let w = |ev: &Value, tags: Option<&Value>| classify(&c, ev, tags);
        assert_eq!(
            w(
                &created("orch-lead@r", "dev-build@r", "DEMO-1 add retries"),
                None
            ),
            Work::Piece("ticket:DEMO-1".into())
        );
        assert_eq!(
            w(
                &created("dev-build@r", "dev-qa@r", "please test the client"),
                None
            ),
            Work::Handoff
        );
        assert_eq!(
            w(
                &created("dev-build@r", "dev-qa@r", "please test"),
                Some(&json!(["mission:m1"]))
            ),
            Work::Piece("mission:m1".into())
        );
        assert_eq!(
            w(
                &created("alice@elsewhere", "dev-build@r", "a request"),
                None
            ),
            Work::Piece("item:qitem-1".into())
        );
        // Not the rig's, the adapter's own, the ambassador's or the human's.
        assert_eq!(w(&created("a@x", "b@x", "X-1"), None), Work::Ignore);
        assert_eq!(
            w(&created("noosphere@r", "amb-seat@r", "X-1"), None),
            Work::Ignore
        );
        assert_eq!(
            w(&created("dev@r", "ops-human@r", "X-1"), None),
            Work::Ignore
        );
    }

    #[test]
    fn finds_tickets_and_scopes() {
        assert_eq!(ticket_in("SAS-460 • quarry siting"), Some("SAS-460"));
        assert_eq!(ticket_in("fix: DEMO-1 retry"), Some("DEMO-1"));
        assert_eq!(ticket_in("utf-8 and x-1 are not tickets"), None);
        assert_eq!(ticket_in("Retry the fetch client"), None);
        assert_eq!(
            scope_in(&json!(["mission:m1", "slice:01-build"])).as_deref(),
            Some("mission:m1/slice:01-build")
        );
        assert_eq!(scope_in(&json!(["urgent"])), None);
        assert_eq!(scope_in(&Value::Null), None);
    }

    #[test]
    fn only_the_human_seat_approves() {
        let t = |state: &str, actor: &str| {
            json!([
                {"state": "pending", "actorSession": "amb-seat@r"},
                {"state": state, "actorSession": actor}
            ])
        };
        let human = "ops-human@r";
        assert_eq!(answer_of(&t("done", human), human), Some(Answer::Approved));
        assert!(matches!(
            answer_of(&t("done", "amb-seat@r"), human),
            Some(Answer::Refused(_))
        ));
        assert!(matches!(
            answer_of(&t("denied", human), human),
            Some(Answer::Refused(_))
        ));
        assert_eq!(answer_of(&t("in-progress", human), human), None);
    }

    #[test]
    fn approval_summaries_name_the_message() {
        assert_eq!(
            approval_summary("An intent, to everyone it concerns:\nAdd retries\n\nPlan:\n1."),
            "Approve? Noosphere would send An intent, to everyone it concerns: Add retries"
        );
    }

    #[test]
    fn rig_membership() {
        let cfg: RigConfig =
            serde_json::from_value(json!({"rig": "r", "seat": "amb-seat@r"})).unwrap();
        assert!(cfg.owns("dev-build@r"));
        assert!(!cfg.owns("dev-build@other"));
        assert_eq!(cfg.hold_minutes, 15);
        assert_eq!(cfg.on_new_work, OnNewWork::Hold);
        let cfg: RigConfig = serde_json::from_value(
            json!({"rig": "r", "seat": "amb-seat@r", "on-new-work": "annotate"}),
        )
        .unwrap();
        assert_eq!(cfg.on_new_work, OnNewWork::Annotate);
    }
}
