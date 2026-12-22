//! An intent's topics: short terms naming what a plan builds, calls or
//! changes. Other machines match on them when the plan itself stays on the
//! sender's machine until someone matches.
//!
//! By default a small model makes them from the plan, as in the disclosure
//! evaluation (`eval/disclosure`). Without one, or if it fails, they are
//! picked from the plan's text: code spans, identifiers, endpoints, event
//! names and acronyms.

use std::collections::BTreeSet;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// How a project's intents get their topics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TopicsFrom {
    /// A short headless Claude Code run with a small model, falling back to
    /// words from the plan if it fails.
    #[default]
    Model,
    /// Words picked from the plan, with no model call.
    Words,
}

/// Most topics an intent carries.
pub const MAX_TOPICS: usize = 12;

const SCHEMA: &str = r#"{"type":"object","additionalProperties":false,"properties":{"topics":{"type":"array","items":{"type":"string"}}},"required":["topics"]}"#;

const PROMPT: &str = "A coding agent is about to carry out the plan below. Before it starts, \
other teams' agents are told only the plan's interests, so that those whose work it touches \
can ask for details. List 4 to 10 interests: short terms naming the services, APIs, \
endpoints, events, libraries, data fields and mechanisms the plan builds, calls or changes. \
Terms only, no sentences, no secrets, no numbers or settings.";

/// Topics for a plan, made as `from` says.
pub async fn topics_for(from: TopicsFrom, summary: &str, plan: &str) -> Vec<String> {
    if from == TopicsFrom::Model
        && let Some(t) = from_model("claude", summary, plan, Duration::from_secs(30)).await
        && !t.is_empty()
    {
        return t;
    }
    words(summary, plan)
}

/// Asks a small model for the topics. `None` if it cannot be run or
/// answers out of shape.
pub async fn from_model(
    command: &str,
    summary: &str,
    plan: &str,
    within: Duration,
) -> Option<Vec<String>> {
    use tokio::io::AsyncWriteExt;
    let mut child = command_for(command)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let text = format!("{PROMPT}\n\nSummary: {summary}\nPlan:\n{plan}");
    stdin.write_all(text.as_bytes()).await.ok()?;
    drop(stdin);
    let out = tokio::time::timeout(within, child.wait_with_output())
        .await
        .ok()?
        .ok()?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let topics = v["structured_output"]["topics"].as_array()?;
    Some(tidy(topics.iter().filter_map(|t| t.as_str())))
}

/// The headless run: a small model, no tools, no MCP servers, and
/// `--restricted`, so the person's settings files and the hooks in them
/// (Noosphere's own among them) are not loaded either.
fn command_for(command: &str) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(command);
    cmd.args([
        "-p",
        "--model",
        "haiku",
        "--restricted",
        "--strict-mcp-config",
        "--tools=",
        "--permission-mode",
        "dontAsk",
        "--no-session-persistence",
        "--output-format",
        "json",
        "--json-schema",
        SCHEMA,
    ])
    .current_dir(std::env::temp_dir())
    .env(crate::HEADLESS, "1");
    cmd
}

fn tidy<'a>(items: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    items
        .map(|t| t.trim().chars().take(60).collect::<String>())
        .filter(|t| !t.is_empty() && seen.insert(t.to_lowercase()))
        .take(MAX_TOPICS)
        .collect()
}

/// Topics picked from the text without a model: code spans, identifiers
/// with `_`, `.` or inner capitals, endpoint paths, and acronyms.
pub fn words(summary: &str, plan: &str) -> Vec<String> {
    let text = format!("{summary}\n{plan}");
    let mut found: Vec<&str> = Vec::new();
    // Code spans first: they name things exactly.
    for (i, part) in text.split('`').enumerate() {
        if i % 2 == 1 && !part.contains('\n') && part.len() <= 60 {
            found.push(part);
        }
    }
    for raw in text.split(|c: char| c.is_whitespace() || "`'\",;[]<>{}()".contains(c)) {
        let t = raw.trim_end_matches(['.', ':', '!', '?']);
        if t.len() < 3 || t.len() > 60 || t.contains("://") {
            continue;
        }
        let alpha = t.chars().any(|c| c.is_ascii_alphabetic());
        let identifier = t.contains('_')
            || (t.contains('.') && !t.ends_with('.') && alpha)
            || (t.chars().skip(1).any(|c| c.is_ascii_uppercase())
                && t.chars().any(|c| c.is_ascii_lowercase()));
        let endpoint = t.starts_with('/') && alpha;
        let acronym = t.len() <= 8
            && t.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            && t.chars().filter(|c| c.is_ascii_uppercase()).count() >= 2;
        if identifier || endpoint || acronym {
            found.push(t);
        }
    }
    tidy(found.into_iter())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_run_loads_no_settings_or_hooks() {
        let cmd = command_for("claude");
        let args: Vec<_> = cmd.as_std().get_args().collect();
        assert!(
            args.contains(&std::ffi::OsStr::new("--restricted")),
            "{args:?}"
        );
        assert!(args.contains(&std::ffi::OsStr::new("--tools=")));
        assert!(
            cmd.as_std()
                .get_envs()
                .any(|(k, v)| k == crate::HEADLESS && v.is_some())
        );
    }

    #[test]
    fn words_pick_names_not_prose() {
        let t = words(
            "Check the JWT on every request",
            "1. Add middleware in `src/proxy/auth.ts` that reads the header.\n\
             2. Call jsonwebtoken.verify(token) with HS256 and read req.user.\n\
             3. Call GET /v1/users/{id} and publish order.placed with user_id.",
        );
        for want in [
            "src/proxy/auth.ts",
            "JWT",
            "HS256",
            "req.user",
            "/v1/users/",
            "order.placed",
            "user_id",
        ] {
            assert!(
                t.iter().any(|x| x.contains(want)),
                "{want} missing from {t:?}"
            );
        }
        assert!(
            !t.iter().any(|x| x == "middleware" || x == "every"),
            "{t:?}"
        );
        assert!(t.len() <= MAX_TOPICS);
    }

    #[tokio::test]
    async fn a_missing_model_falls_back_to_words() {
        let t = from_model("/nonexistent/claude", "s", "p", Duration::from_secs(1)).await;
        assert!(t.is_none());
    }
}
