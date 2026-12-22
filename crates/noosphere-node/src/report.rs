//! Reports to the org node: what a node counted at its edges.
//!
//! Every so often (fifteen minutes by default) a node linked to an org node
//! counts what happened to its participants' plans since its last report,
//! from its own journal, and sends the counts to the org node as an
//! envelope of category `report`, signed like any other. The org node sees
//! every mesh-wide envelope that crosses it already; a report adds only
//! what happened at the edges: how holds ended, what a person accepted,
//! how fast each door answered.
//!
//! `counts`, the default, sends no message ids and no text. `conversations`
//! adds a line per plan, with its id and how it ended. `off` sends nothing.
//! Only org nodes are sent reports, and an org node passes them on only to
//! other org nodes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use noosphere_core::category::defaults;
use noosphere_core::{CategoryId, Envelope, MessageId, ParticipantId, Recipient};
use noosphere_transport::protocol::JournalEntry;
use serde_json::{Value, json};

use crate::Node;

/// How often a node reports, by default.
pub const DEFAULT_REPORT_EVERY: Duration = Duration::from_secs(15 * 60);

/// The participant name a node's own reports are sent as.
pub const REPORTER: &str = "node";

/// What a node sends its org node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReportLevel {
    /// Nothing.
    Off,
    /// Counts only: no message ids, no text.
    #[default]
    Counts,
    /// Counts, and a line per plan with its id and how it ended.
    Conversations,
}

impl ReportLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            ReportLevel::Off => "off",
            ReportLevel::Counts => "counts",
            ReportLevel::Conversations => "conversations",
        }
    }
}

fn s<'a>(e: &'a JournalEntry, k: &str) -> Option<&'a str> {
    e.data.get(k).and_then(Value::as_str)
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// One plan announced here, as the journal tells it.
#[derive(Default)]
struct Plan {
    at: u64,
    category: String,
    /// When it first reached someone, and who it reached.
    reached_at: Option<u64>,
    reached: BTreeSet<String>,
    /// Replies to it: (at, category, id).
    replies: Vec<(u64, String, String)>,
    /// Receipts its sender sent for those replies: (at, receipt id).
    receipts: Vec<(u64, String)>,
    held: Option<JournalEntry>,
}

/// Counts what happened from `since` to `until`, both included, to the
/// plans of this node's participants and at its doors. Each event counts in
/// the report for the period it happened in: a plan when it was announced,
/// a finding when it arrived, a receipt when it was sent, so a late finding
/// counts in a later report than its plan. `entries` is the whole journal,
/// to find the plan an event belongs to. `status` reads a receipt's status
/// from the message store, by the receipt's id; `members` says which
/// participant has an ambassador.
pub(crate) fn build(
    entries: &[JournalEntry],
    level: ReportLevel,
    node: &str,
    since: u64,
    until: u64,
    status: impl Fn(&str) -> Option<String>,
    members: &BTreeMap<ParticipantId, bool>,
) -> Value {
    let all: Vec<&JournalEntry> = entries.iter().filter(|e| e.at_ms <= until).collect();
    let now = |at: u64| at >= since;
    // Plans announced here: intents and asks to the mesh, not replies.
    let mut plans: BTreeMap<String, Plan> = BTreeMap::new();
    for e in &all {
        if e.kind == "published"
            && matches!(s(e, "category"), Some(defaults::INTENT | defaults::ASK))
            && e.data.get("in_reply_to").is_none()
            && e.data.get("to").and_then(Value::as_str) == Some("mesh")
            && let Some(id) = s(e, "id")
        {
            let p = plans.entry(id.to_owned()).or_default();
            p.at = e.at_ms;
            p.category = s(e, "category").unwrap_or_default().to_owned();
            for d in e.data["delivered"].as_array().into_iter().flatten() {
                if let Some(d) = d.as_str() {
                    p.reached.insert(d.to_owned());
                    p.reached_at.get_or_insert(e.at_ms);
                }
            }
        }
    }
    // Which plan each reply answers, to file the receipts for it.
    let mut reply_of: BTreeMap<String, String> = BTreeMap::new();
    for e in &all {
        let Some(id) = s(e, "id") else { continue };
        match e.kind.as_str() {
            "passed-on" if s(e, "direction") == Some("out") => {
                if let Some(p) = plans.get_mut(id) {
                    for r in e.data["reached"].as_array().into_iter().flatten() {
                        if let Some(r) = r.as_str() {
                            p.reached.insert(r.to_owned());
                            p.reached_at.get_or_insert(e.at_ms);
                        }
                    }
                }
            }
            "held" => {
                if let Some(p) = plans.get_mut(id) {
                    p.held = Some((*e).clone());
                }
            }
            _ => {}
        }
        // A reply to a plan of ours, written here or arriving from a link;
        // or a receipt for one of those replies.
        let reply = (e.kind == "published"
            || (e.kind == "passed-on" && s(e, "direction") == Some("in")))
            && e.data.get("refused").is_none();
        let Some(to) = s(e, "in_reply_to").filter(|_| reply) else {
            continue;
        };
        if let Some(p) = plans.get_mut(to) {
            p.replies.push((
                e.at_ms,
                s(e, "category").unwrap_or_default().to_owned(),
                id.to_owned(),
            ));
            reply_of.insert(id.to_owned(), to.to_owned());
        } else if e.kind == "published"
            && s(e, "category") == Some(defaults::RECEIPT)
            && let Some(plan) = reply_of.get(to)
            && let Some(p) = plans.get_mut(plan)
        {
            p.receipts.push((e.at_ms, id.to_owned()));
        }
    }

    let (mut announced, mut reached, mut answered, mut stopped) = (0, 0, 0, 0);
    let (mut findings, mut accepted, mut declined, mut inside, mut late) = (0, 0, 0, 0, 0);
    let (mut replies_in_hold, mut replies_held) = (0, 0);
    let mut first_answer: Vec<f64> = Vec::new();
    let mut answer_times: Vec<f64> = Vec::new();
    let mut lines = Vec::new();
    for (id, p) in &plans {
        let window = p
            .held
            .as_ref()
            .and_then(|h| h.data.get("window_s"))
            .and_then(Value::as_f64)
            .filter(|w| *w > 0.0);
        let is_stopped = p
            .held
            .as_ref()
            .is_some_and(|h| h.data.get("stopped") == Some(&Value::Bool(true)));
        let held_now = p.held.as_ref().is_some_and(|h| now(h.at_ms));
        let after = |at: u64| at.saturating_sub(p.at) as f64 / 1e3;
        let mut active = now(p.at) || held_now;
        if now(p.at) {
            announced += 1;
        }
        if p.reached_at.is_some_and(now) {
            reached += 1;
        }
        if held_now && is_stopped {
            stopped += 1;
        }
        if let Some(first) = p.replies.iter().map(|r| r.0).min()
            && now(first)
        {
            first_answer.push(round1(after(first)));
        }
        if let Some(first) = p
            .replies
            .iter()
            .filter(|r| r.1 == defaults::FINDING)
            .map(|r| r.0)
            .min()
            && now(first)
        {
            answered += 1;
        }
        let (mut fs, mut lt) = (0, 0);
        for (at, cat, _) in p.replies.iter().filter(|r| now(r.0)) {
            active = true;
            answer_times.push(round1(after(*at)));
            if cat == defaults::FINDING {
                fs += 1;
            }
        }
        // Whether an answer came inside the hold is known once the hold
        // has ended: it counts in the report that covers the later of the two.
        if let (Some(w), Some(h)) = (window, &p.held) {
            for (at, cat, _) in p.replies.iter().filter(|r| now(r.0.max(h.at_ms))) {
                let t = after(*at);
                replies_held += 1;
                if t <= w {
                    replies_in_hold += 1;
                }
                if cat == defaults::FINDING {
                    if t > w {
                        lt += 1;
                    } else {
                        inside += 1;
                    }
                }
            }
        }
        let (mut acc, mut dec) = (0, 0);
        for (_, rid) in p.receipts.iter().filter(|r| now(r.0)) {
            active = true;
            match status(rid).as_deref() {
                Some("accepted") => acc += 1,
                Some("declined") => dec += 1,
                _ => {}
            }
        }
        findings += fs;
        late += lt;
        accepted += acc;
        declined += dec;
        if level == ReportLevel::Conversations && active {
            // How the plan stands now, all told: the org node keeps the
            // latest line for each.
            let all_f: Vec<_> = p
                .replies
                .iter()
                .filter(|r| r.1 == defaults::FINDING)
                .collect();
            let mut line = json!({
                "id": id,
                "category": p.category,
                "at_ms": p.at,
                "reached": p.reached.len(),
                "findings": all_f.len(),
                "late": window.map_or(0, |w| all_f.iter().filter(|r| after(r.0) > w).count()),
                "stopped": is_stopped,
            });
            if let Some(h) = &p.held {
                line["held"] = json!({
                    "window_s": h.data.get("window_s"),
                    "ended": h.data.get("ended"),
                    "after_ms": h.data.get("after_ms"),
                });
            }
            lines.push(line);
        }
    }

    // Each door here: what reached it, how fast it answered, what its
    // ambassador did.
    let mut doors: BTreeMap<String, (u64, Vec<f64>, u64, u64, f64)> = members
        .keys()
        .map(|p| (p.as_str().to_owned(), (0, vec![], 0, 0, 0.0)))
        .collect();
    let mut heard_at: BTreeMap<(String, String), u64> = BTreeMap::new();
    for e in &all {
        if e.kind == "checked" {
            let Some(id) = s(e, "id") else { continue };
            for k in e.data["checks"].as_array().into_iter().flatten() {
                if k["outcome"] == "delivered"
                    && let Some(to) = k["to"].as_str()
                    && let Some(d) = doors.get_mut(to)
                {
                    if now(e.at_ms) {
                        d.0 += 1;
                    }
                    heard_at.insert((to.to_owned(), id.to_owned()), e.at_ms);
                }
            }
        }
    }
    for e in all.iter().filter(|e| now(e.at_ms)) {
        match e.kind.as_str() {
            "published" => {
                if let (Some(from), Some(to)) = (s(e, "from"), s(e, "in_reply_to"))
                    && let Some(at) = heard_at.remove(&(from.to_owned(), to.to_owned()))
                    && let Some(d) = doors.get_mut(from)
                {
                    d.1.push(round1(e.at_ms.saturating_sub(at) as f64 / 1e3));
                }
            }
            "judged" => {
                if let Some(d) = s(e, "by").and_then(|b| doors.get_mut(b)) {
                    d.2 += 1;
                    if s(e, "answer") == Some("error") {
                        d.3 += 1;
                    }
                    d.4 += e
                        .data
                        .get("cost_usd")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                }
            }
            _ => {}
        }
    }
    let doors: Vec<Value> = doors
        .into_iter()
        .map(|(p, (heard, answers, judged, errors, cost))| {
            json!({
                "participant": format!("{node}/{p}"),
                "ambassador": members.iter().any(|(m, a)| m.as_str() == p && *a),
                "heard": heard,
                "answer_s": answers,
                "judged": judged,
                "errors": errors,
                "cost_usd": (cost * 1e4).round() / 1e4,
            })
        })
        .collect();

    let mut report = json!({
        "level": level.as_str(),
        "since_ms": since,
        "until_ms": until,
        "plans": {
            "announced": announced,
            "reached": reached,
            "answered": answered,
            "stopped": stopped,
        },
        "findings": {
            "received": findings,
            "accepted": accepted,
            "declined": declined,
            "inside_hold": inside,
            "late": late,
        },
        "answers": {
            "inside_hold": replies_in_hold,
            "with_hold": replies_held,
            "first_s": first_answer,
            "all_s": answer_times,
        },
        "doors": doors,
    });
    if level == ReportLevel::Conversations {
        report["conversations"] = json!(lines);
    }
    report
}

/// The most a report's body may take, as JSON. A day of plans at the
/// `conversations` level fits many times over.
pub const MAX_REPORT_BYTES: usize = 512 * 1024;

/// A report's body, as [`build`] writes it. A report that arrives is read
/// into it, so what an org node keeps in its journal has these fields and
/// no others; one missing (from an older node) reads as zero or empty.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct ReportBody {
    level: String,
    since_ms: u64,
    until_ms: u64,
    plans: PlanCounts,
    findings: FindingCounts,
    answers: AnswerTimes,
    doors: Vec<DoorCounts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    conversations: Option<Vec<ConversationLine>>,
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct PlanCounts {
    announced: u64,
    reached: u64,
    answered: u64,
    stopped: u64,
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct FindingCounts {
    received: u64,
    accepted: u64,
    declined: u64,
    inside_hold: u64,
    late: u64,
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct AnswerTimes {
    inside_hold: u64,
    with_hold: u64,
    first_s: Vec<f64>,
    all_s: Vec<f64>,
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct DoorCounts {
    participant: String,
    ambassador: bool,
    heard: u64,
    answer_s: Vec<f64>,
    judged: u64,
    errors: u64,
    cost_usd: f64,
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct ConversationLine {
    id: String,
    category: String,
    at_ms: u64,
    reached: u64,
    findings: u64,
    late: u64,
    stopped: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    held: Option<HeldLine>,
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct HeldLine {
    window_s: Value,
    ended: Value,
    after_ms: Value,
}

/// Checks the body of a report another node sent: no bigger than
/// [`MAX_REPORT_BYTES`], shaped as [`build`] writes it, and at the
/// `counts` level without a line per plan. The body as this node keeps
/// it: the fields a report has, and no others.
pub(crate) fn check_report(body: &Value) -> Result<Value, String> {
    let size = serde_json::to_vec(body).map_or(usize::MAX, |b| b.len());
    if size > MAX_REPORT_BYTES {
        return Err(format!(
            "a report of {size} bytes is over the {MAX_REPORT_BYTES} a report may take"
        ));
    }
    let report: ReportBody = serde_json::from_value(body.clone()).map_err(|e| e.to_string())?;
    match report.level.as_str() {
        "counts" if report.conversations.is_some() => {
            return Err("a report at the counts level has no lines per plan".into());
        }
        "counts" | "conversations" => {}
        other => return Err(format!("no report level {other:?}")),
    }
    Ok(serde_json::to_value(report).expect("a report serialises"))
}

impl Node {
    /// Sends a report every `every`, for as long as the node runs.
    pub fn start_reports(self: &Arc<Self>, level: ReportLevel, every: Duration) {
        if level == ReportLevel::Off || self.hub {
            return;
        }
        let node = self.clone();
        tokio::spawn(async move {
            let mut since = node.clock.now_ms();
            loop {
                tokio::time::sleep(every).await;
                since = node.report(level, since).await;
            }
        });
    }

    /// Counts what happened since `since` and sends it to each linked org
    /// node, logged for one that is away. Returns where the next report
    /// starts: just after this one ends. Nothing is sent when nothing
    /// happened.
    pub async fn report(self: &Arc<Self>, level: ReportLevel, since: u64) -> u64 {
        let until = self.clock.now_ms();
        if !self.journal.is_on() || self.key.is_none() {
            return until + 1;
        }
        let entries = self.journal.since(0);
        // A report counts what this node's participants did, so nothing to
        // say when the journal holds only links and reports.
        if !entries
            .iter()
            .filter(|e| e.at_ms >= since)
            .any(|e| !matches!(e.kind.as_str(), "link" | "caught-up" | "reported" | "trust"))
        {
            return until + 1;
        }
        let (body, from) = {
            let st = self.state.lock().await;
            let members: BTreeMap<ParticipantId, bool> = st
                .members
                .iter()
                .filter(|(_, m)| m.config.participate)
                .map(|(id, m)| (id.clone(), m.ambassador_present(until)))
                .collect();
            let status = |id: &str| {
                let r = st.store.get(&MessageId::new(id).ok()?)?;
                r.body.get("status")?.as_str().map(str::to_owned)
            };
            let body = build(
                &entries,
                level,
                self.prefix().trim_end_matches('/'),
                since,
                until,
                status,
                &members,
            );
            // Node and person names are short enough for this one.
            let from = self
                .qualify(&ParticipantId::new(REPORTER).expect("a valid name"))
                .expect("the reporter's full id is short enough");
            (body, from)
        };
        let envelope = Envelope {
            id: self.next_id(until),
            from,
            to: Recipient::Mesh,
            category: CategoryId::new(defaults::REPORT).expect("a valid category"),
            concerns: vec![],
            in_reply_to: None,
            sent_at_ms: until,
            body: body.clone(),
        };
        let orgs: Vec<_> = self
            .linked_peers()
            .into_iter()
            .filter(|p| p.name().is_some_and(|n| self.is_org(&n)))
            .collect();
        let names: Vec<String> = orgs.iter().filter_map(|p| p.name()).collect();
        self.relay(orgs, &envelope).await;
        self.note_node(
            "reported",
            json!({
                "direction": "out",
                "to": names,
                "level": level.as_str(),
                "since_ms": since,
                "until_ms": until,
                "plans": body["plans"]["announced"],
            }),
        );
        until + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(seq: u64, at: u64, kind: &str, data: Value) -> JournalEntry {
        JournalEntry {
            seq,
            at_ms: at,
            kind: kind.into(),
            conversation: None,
            data: data.as_object().unwrap().clone(),
        }
    }

    #[test]
    fn a_report_counts_plans_findings_and_doors_without_ids() {
        let entries = vec![
            entry(
                1,
                1_000,
                "published",
                json!({"id": "p1", "from": "billing", "category": "intent", "to": "mesh", "delivered": []}),
            ),
            entry(
                2,
                1_020,
                "passed-on",
                json!({"id": "p1", "direction": "out", "to": ["desk"], "reached": ["bea/desk/docs"]}),
            ),
            entry(
                3,
                1_500,
                "published",
                json!({"id": "p2", "from": "billing", "category": "intent", "to": "mesh", "delivered": []}),
            ),
            entry(
                4,
                21_000,
                "held",
                json!({"id": "p1", "by": "billing", "window_s": 20, "ended": "timed-out", "after_ms": 20_000, "stopped": false}),
            ),
            entry(
                5,
                30_000,
                "passed-on",
                json!({"id": "f1", "direction": "in", "from": "bea/desk/docs", "category": "finding", "in_reply_to": "p1"}),
            ),
            entry(
                9,
                31_000,
                "published",
                json!({"id": "rc1", "from": "billing", "category": "receipt", "to": "bea/desk/docs", "in_reply_to": "f1", "delivered": []}),
            ),
            entry(
                6,
                40_000,
                "checked",
                json!({"id": "x1", "checks": [{"to": "billing", "outcome": "delivered"}]}),
            ),
            entry(
                7,
                44_500,
                "published",
                json!({"id": "r1", "from": "billing", "category": "receipt", "to": "bea/desk/api", "in_reply_to": "x1", "delivered": []}),
            ),
            entry(
                8,
                44_600,
                "judged",
                json!({"id": "x1", "by": "billing", "answer": "replied", "cost_usd": 0.002}),
            ),
        ];
        let members = BTreeMap::from([(ParticipantId::new("billing").unwrap(), true)]);
        let status = |id: &str| (id == "rc1").then(|| "accepted".to_owned());
        let r = build(
            &entries,
            ReportLevel::Counts,
            "sam/laptop",
            0,
            100_000,
            status,
            &members,
        );
        assert_eq!(
            r["plans"],
            json!({"announced": 2, "reached": 1, "answered": 1, "stopped": 0})
        );
        assert_eq!(
            r["findings"],
            json!({"received": 1, "accepted": 1, "declined": 0, "inside_hold": 0, "late": 1})
        );
        assert_eq!(r["answers"]["first_s"], json!([29.0]));
        assert_eq!(r["doors"][0]["participant"], "sam/laptop/billing");
        assert_eq!(r["doors"][0]["heard"], 1);
        assert_eq!(r["doors"][0]["answer_s"], json!([4.5]));
        assert_eq!(r["doors"][0]["judged"], 1);
        assert!(r.get("conversations").is_none());
        assert_eq!(check_report(&r).unwrap(), r);
        let text = r.to_string();
        assert!(
            !text.contains("p1") && !text.contains("f1"),
            "counts carry no message ids: {text}"
        );

        let r = build(
            &entries,
            ReportLevel::Conversations,
            "sam/laptop",
            0,
            100_000,
            |_| None,
            &members,
        );
        assert_eq!(r["conversations"][0]["id"], "p1");
        assert_eq!(r["conversations"][0]["late"], 1);
        assert_eq!(r["conversations"][0]["held"]["ended"], "timed-out");
        // What a report holds is what an org node keeps of it, field for
        // field.
        assert_eq!(check_report(&r).unwrap(), r);

        // Split in two at 25 s: the plans and the hold count in the first,
        // the late finding and its receipt in the second.
        let a = build(
            &entries,
            ReportLevel::Counts,
            "sam/laptop",
            0,
            25_000,
            status,
            &members,
        );
        let b = build(
            &entries,
            ReportLevel::Counts,
            "sam/laptop",
            25_001,
            100_000,
            status,
            &members,
        );
        assert_eq!(a["plans"]["announced"], 2);
        assert_eq!(a["findings"]["received"], 0);
        assert_eq!(b["plans"]["announced"], 0);
        assert_eq!(b["plans"]["answered"], 1);
        assert_eq!(
            b["findings"],
            json!({"received": 1, "accepted": 1, "declined": 0, "inside_hold": 0, "late": 1})
        );

        // An answer before the hold ends, reported before it ends, counts
        // against the hold in the report where the hold ended.
        let mut quick = entries.clone();
        quick.push(entry(10, 6_000, "passed-on", json!({"id": "n1", "direction": "in", "from": "bea/desk/api", "category": "receipt", "in_reply_to": "p1"})));
        let a = build(
            &quick,
            ReportLevel::Counts,
            "sam/laptop",
            0,
            10_000,
            status,
            &members,
        );
        let b = build(
            &quick,
            ReportLevel::Counts,
            "sam/laptop",
            10_001,
            100_000,
            status,
            &members,
        );
        assert_eq!(a["answers"]["with_hold"], 0);
        assert_eq!(a["answers"]["all_s"], json!([5.0]));
        assert_eq!(b["answers"]["with_hold"], 2);
        assert_eq!(b["answers"]["inside_hold"], 1);
    }

    #[test]
    fn a_report_that_arrives_is_checked_and_trimmed() {
        let ok =
            json!({"level": "counts", "since_ms": 1, "until_ms": 2, "plans": {"announced": 1}});
        let kept = check_report(&ok).unwrap();
        assert_eq!(kept["plans"]["announced"], 1);
        assert_eq!(
            kept["findings"]["received"], 0,
            "missing fields read as zero"
        );

        // Fields a report does not have are not kept.
        let mut extra = ok.clone();
        extra["notes"] = json!("anything at all");
        extra["plans"]["names"] = json!(["a", "b"]);
        let kept = check_report(&extra).unwrap();
        assert!(kept.get("notes").is_none() && kept["plans"].get("names").is_none());

        // Refused: the wrong shape, an unknown level, lines per plan at the
        // counts level, or too big.
        for bad in [
            json!("a string"),
            json!({"level": "counts", "plans": {"announced": "many"}}),
            json!({"level": "everything"}),
            json!({"level": "counts", "conversations": [{"id": "p1"}]}),
            json!({"level": "counts", "padding": "x".repeat(MAX_REPORT_BYTES)}),
        ] {
            assert!(check_report(&bad).is_err(), "{bad}");
        }
    }
}
