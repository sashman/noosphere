//! `noosphere trace <id>`: what happened to one conversation, as this
//! node's journal recorded it.

use std::path::PathBuf;

use anyhow::{Result, bail};
use noosphere_client::{call, connect_anon, format};
use noosphere_core::MessageId;
use noosphere_transport::protocol::JournalEntry;
use noosphere_transport::{Request, Response};
use serde_json::Value;

async fn journal(
    c: &mut noosphere_transport::Client<tokio::net::UnixStream>,
    conversation: Option<&MessageId>,
) -> Result<(bool, Vec<JournalEntry>)> {
    let mut all = Vec::new();
    let mut after = None;
    loop {
        match call(
            c,
            Request::Journal {
                after,
                wait_ms: 0,
                conversation: conversation.cloned(),
                limit: None,
            },
        )
        .await?
        {
            Response::Journal {
                on, items, next, ..
            } => {
                if !on {
                    return Ok((false, vec![]));
                }
                let done = items.is_empty() || Some(next) == after;
                all.extend(items);
                if done {
                    return Ok((true, all));
                }
                after = Some(next);
            }
            other => bail!("unexpected answer {other:?}"),
        }
    }
}

fn list(v: &Value) -> String {
    match v.as_array() {
        Some(a) if a.is_empty() => "nobody".into(),
        Some(a) => a
            .iter()
            .map(|x| x.as_str().map_or_else(|| x.to_string(), str::to_owned))
            .collect::<Vec<_>>()
            .join(", "),
        None => "nobody".into(),
    }
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("?")
}

/// One entry as a line of plain words.
fn describe(e: &JournalEntry) -> String {
    // As a value, so a missing field reads as null instead of panicking.
    let d = &Value::Object(e.data.clone());
    match e.kind.as_str() {
        "published" => {
            let mut out = format!("{} from {}", s(&d["category"]), s(&d["from"]));
            match d["to"].as_str() {
                Some("mesh") => out.push_str(" to the mesh"),
                Some(to) => out.push_str(&format!(" to {to}")),
                None => {}
            }
            if let Some(r) = d["in_reply_to"].as_str() {
                out.push_str(&format!(", answering {r}"));
            }
            out.push_str(&format!("; delivered here to {}", list(&d["delivered"])));
            match d["plan"].as_str() {
                Some("sent") => out.push_str("; the plan went with it"),
                Some("on-match") => out.push_str("; the plan stays here until someone matches"),
                Some("kept") => out.push_str("; the plan never leaves this machine"),
                _ => {}
            }
            out
        }
        "checked" => {
            let checks = d["checks"].as_array().cloned().unwrap_or_default();
            if checks.is_empty() {
                return "checked: nobody here to consider".into();
            }
            let parts: Vec<String> = checks
                .iter()
                .map(|c| {
                    let score = c["score"]
                        .as_f64()
                        .map_or("-".to_owned(), |x| format!("{x:.2}"));
                    let why = c["reasons"]
                        .as_array()
                        .map(|r| {
                            r.iter()
                                .filter_map(|x| x.as_str())
                                .collect::<Vec<_>>()
                                .join("; ")
                        })
                        .filter(|r| !r.is_empty())
                        .map(|r| format!(" ({r})"))
                        .unwrap_or_default();
                    let outcome = match c["outcome"].as_str() {
                        Some("delivered") => "heard it".to_owned(),
                        Some("below") => format!(
                            "below its threshold of {:.2}",
                            c["threshold"].as_f64().unwrap_or(0.0)
                        ),
                        Some("excluded") => "left out by its own rule".into(),
                        Some("over-budget") => "over its hourly budget".into(),
                        Some(o) => o.to_owned(),
                        None => "?".into(),
                    };
                    format!("{} {score}, {outcome}{why}", s(&c["to"]))
                })
                .collect();
            format!("checked: {}", parts.join("; "))
        }
        "passed-on" => match d["direction"].as_str() {
            Some("out") => format!(
                "passed on to {}; reached {}",
                list(&d["to"]),
                list(&d["reached"])
            ),
            _ if d.get("refused").is_some() => match d.get("from") {
                Some(from) => format!(
                    "{} from {} refused, passed on by {}: {}",
                    s(&d["id"]),
                    s(from),
                    s(&d["via"]),
                    s(&d["refused"])
                ),
                None => format!("refused from {}: {}", s(&d["via"]), s(&d["refused"])),
            },
            _ => {
                let via = if d["via"] == d["origin"] {
                    String::new()
                } else {
                    format!(" through {}", s(&d["via"]))
                };
                format!(
                    "{} from {} came in from {}{via}; delivered to {}",
                    s(&d["category"]),
                    s(&d["from"]),
                    s(&d["origin"]),
                    list(&d["delivered"])
                )
            }
        },
        "plan-fetched" => match (d["direction"].as_str(), d["ok"].as_bool()) {
            (Some("out"), Some(true)) => format!("plan fetched by {}", s(&d["by"])),
            (Some("out"), _) => format!(
                "plan refused to {}: {}",
                s(&d["by"]),
                d["reason"].as_str().unwrap_or("refused")
            ),
            (Some("via"), ok) => format!(
                "{} {} the plan from {} through this node",
                s(&d["by"]),
                if ok == Some(true) {
                    "fetched"
                } else {
                    "could not fetch"
                },
                s(&d["from"])
            ),
            (_, Some(true)) => format!("plan fetched from {}", s(&d["from"])),
            _ => format!(
                "could not fetch the plan from {}; delivered without it",
                s(&d["from"])
            ),
        },
        "collected" => format!(
            "{} collected {} ({})",
            s(&d["by"]),
            s(&d["id"]),
            s(&d["seat"])
        ),
        "reported" => format!(
            "report {} {}: {} plans announced",
            if d["direction"] == "in" { "from" } else { "to" },
            if d["direction"] == "in" {
                s(&d["node"]).to_owned()
            } else {
                list(&d["to"])
            },
            d["plans"].get("announced").unwrap_or(&d["plans"])
        ),
        "held" => match d["ended"].as_str() {
            Some("nobody-heard") => format!("{} did not hold: nobody heard the plan", s(&d["by"])),
            Some("no-window") => format!("{} did not hold: its wait window is 0", s(&d["by"])),
            ended => format!(
                "{}'s {} held the plan {:.1} s of {} s: {}; {} of {} answered{}",
                s(&d["by"]),
                d["holder"].as_str().unwrap_or("hold"),
                d["after_ms"].as_f64().unwrap_or(0.0) / 1_000.0,
                d["window_s"],
                match ended {
                    Some("all-answered") => "everyone answered",
                    Some("timed-out") => "the window closed",
                    _ => "ended",
                },
                d["answered"],
                d["waited_for"],
                if d["stopped"] == true {
                    "; the plan was stopped"
                } else {
                    "; the plan ran"
                }
            ),
        },
        "judged" => {
            let cost = d["cost_usd"]
                .as_f64()
                .map(|c| format!(", ${c:.3}"))
                .unwrap_or_default();
            let answer = match d["answer"].as_str() {
                Some("nothing") => "nothing to say".to_owned(),
                Some("replied") => format!("replied with {}", s(&d["reply"])),
                Some("drafted") => "drafted a reply for its person".into(),
                Some("noted") => "no reply; a note for its person".into(),
                Some("error") => format!("could not judge: {}", d["error"].as_str().unwrap_or("?")),
                other => other.unwrap_or("?").to_owned(),
            };
            format!(
                "{}'s ambassador judged it with {} in {:.1} s{cost}: {answer}",
                s(&d["by"]),
                s(&d["engine"]),
                d["secs"].as_f64().unwrap_or(0.0)
            )
        }
        "shown" => format!(
            "{} shown to {}'s person in the {}, {}",
            s(&d["id"]),
            s(&d["by"]),
            d["where"].as_str().unwrap_or("session"),
            d["how"].as_str().unwrap_or("")
        ),
        "approval" => format!(
            "{}: {} {}",
            s(&d["by"]),
            d["send"].as_str().unwrap_or("a send"),
            match d["answer"].as_str() {
                Some("asked") => "waits for its person's approval",
                Some("approved") => "approved by its person",
                _ => "refused",
            }
        ),
        "waiting" => format!(
            "{} from {}, offered by {}, waits: {}; dropped {} unless {}",
            s(&d["id"]),
            s(&d["from"]),
            s(&d["via"]),
            s(&d["reason"]),
            d["drop_at_ms"]
                .as_u64()
                .map(|at| format!(
                    "in {} min",
                    at.saturating_sub(noosphere_client::now_ms())
                        .div_ceil(60_000)
                ))
                .unwrap_or_else(|| "later".into()),
            if d["untrusted"] == true {
                format!("{}'s line goes in this node's trust list", s(&d["origin"]))
            } else {
                "it can be taken by then".into()
            }
        ),
        "gave-up" => format!(
            "{} from {} dropped after waiting: {}",
            s(&d["id"]),
            s(&d["from"]),
            s(&d["reason"])
        ),
        other => format!("{other} {d}"),
    }
}

pub async fn run(socket: PathBuf, id: &str, json: bool) -> Result<()> {
    let id = MessageId::new(id)?;
    let mut c = connect_anon(socket).await?;
    let (on, mut entries) = journal(&mut c, Some(&id)).await?;
    if !on {
        bail!("this node keeps no journal (it was started with --journal off)");
    }
    let mut conversation = id.clone();
    if entries.is_empty() {
        // An id from the middle of a conversation: find which one.
        let (_, all) = journal(&mut c, None).await?;
        if let Some(found) = all
            .iter()
            .find(|e| e.data.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
            .and_then(|e| e.conversation.clone())
        {
            conversation = found;
            entries = journal(&mut c, Some(&conversation)).await?.1;
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&entries)?);
        return Ok(());
    }
    if entries.is_empty() {
        bail!("this node's journal has nothing for {id}");
    }
    let messages = match call(
        &mut c,
        Request::Messages {
            category: None,
            limit: Some(1_000),
        },
    )
    .await?
    {
        Response::Messages { items } => items,
        _ => vec![],
    };
    println!("Conversation {conversation}");
    if let Some(first) = messages.iter().find(|l| l.envelope.id == conversation) {
        let e = &first.envelope;
        println!("  {} from {}: {}", e.category, e.from, format::gist(e));
    }
    let t0 = entries[0].at_ms;
    println!("  began {}", crate::ago(t0));
    println!();
    for e in &entries {
        let dt = (e.at_ms - t0) as f64 / 1_000.0;
        println!("  +{dt:>8.3} s  {}", describe(e));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(kind: &str, data: Value) -> JournalEntry {
        JournalEntry {
            seq: 1,
            at_ms: 0,
            kind: kind.into(),
            conversation: None,
            data: data.as_object().unwrap().clone(),
        }
    }

    #[test]
    fn entries_read_as_sentences() {
        let checked = entry(
            "checked",
            json!({"checks": [
                {"to": "alice", "score": 0.62, "threshold": 0.35, "outcome": "delivered", "reasons": ["same repo"]},
                {"to": "carol", "score": 0.0, "threshold": 0.35, "outcome": "below"},
            ]}),
        );
        assert_eq!(
            describe(&checked),
            "checked: alice 0.62, heard it (same repo); carol 0.00, below its threshold of 0.35"
        );
        let out = entry(
            "passed-on",
            json!({"direction": "out", "to": ["alpha"], "reached": []}),
        );
        assert_eq!(describe(&out), "passed on to alpha; reached nobody");
        let published = entry(
            "published",
            json!({"category": "intent", "from": "bob", "to": "mesh", "delivered": [], "plan": "on-match"}),
        );
        assert_eq!(
            describe(&published),
            "intent from bob to the mesh; delivered here to nobody; the plan stays here until someone matches"
        );
    }
}
