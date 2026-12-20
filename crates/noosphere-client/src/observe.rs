//! The observer: what a factory was seen doing, from its telemetry
//! (DESIGN.md, Pattern 7).
//!
//! Most factories never say what they are about to build, but many already
//! report what they did: coding agents and agent frameworks export
//! OpenTelemetry, and CI and git hosts send CloudEvents. `noosphere
//! observe` receives both, keeps only which repository and which folders
//! the factory touched, and every few minutes hands the node one
//! observation per repository. The node keeps it as the participant's
//! in-flight work for a day, so other factories' intents that touch the
//! same place reach this one, though it never announced anything. An
//! observation reaches nobody by itself unless the owner shares it.
//!
//! What is kept is names and places, never prompts, code, commands or
//! output: the folder of each file a tool read or changed, the repository,
//! and the branch.

use std::collections::{BTreeMap, BTreeSet};

use noosphere_core::InFlight;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The `observe` section of `.noosphere.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ObserveConfig {
    /// Where to receive OTLP/HTTP and CloudEvents. The default is where
    /// OpenTelemetry exporters send by default.
    #[serde(default = "default_listen")]
    pub listen: String,
    /// The environment variable holding the bearer token senders must
    /// give. Required when `listen` is not a loopback address.
    #[serde(default = "default_token_env")]
    pub token_env: String,
    /// How often to hand the node what was seen.
    #[serde(default = "default_every")]
    pub every_minutes: u32,
    /// Folders the factory's files live under, stripped from absolute
    /// paths. Absolute paths under none of them are dropped. Default: the
    /// project's folder.
    #[serde(default)]
    pub roots: Vec<String>,
    /// The repository to assume when telemetry does not name one. Default:
    /// the project's `repo`.
    #[serde(default)]
    pub repo: Option<String>,
    /// The most folders one observation names, the busiest first.
    #[serde(default = "default_max_paths")]
    pub max_paths: usize,
    /// Also publish each observation to the mesh as in-flight work, so the
    /// participants it matches see it. Default false: it only feeds the
    /// relevance check here.
    #[serde(default)]
    pub share: bool,
}

fn default_listen() -> String {
    "127.0.0.1:4318".into()
}

fn default_token_env() -> String {
    "NOOSPHERE_OBSERVE_TOKEN".into()
}

fn default_every() -> u32 {
    10
}

fn default_max_paths() -> usize {
    12
}

impl Default for ObserveConfig {
    fn default() -> Self {
        serde_json::from_value(Value::Object(Default::default())).expect("defaults")
    }
}

/// One thing seen in telemetry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    pub repo: Option<String>,
    /// A file or folder, as the telemetry gave it.
    pub path: Option<String>,
    /// Whether the tool that touched it changes files.
    pub wrote: bool,
    /// A branch name.
    pub branch: Option<String>,
}

// ---------------------------------------------------------------------------
// OpenTelemetry (OTLP/HTTP, JSON encoding).

/// An OTLP `AnyValue` as text, when it is a plain value.
fn any_text(v: &Value) -> Option<String> {
    if let Some(s) = v["stringValue"].as_str() {
        return Some(s.to_owned());
    }
    for k in ["intValue", "doubleValue", "boolValue"] {
        match &v[k] {
            Value::Null => {}
            Value::String(s) => return Some(s.clone()),
            other => return Some(other.to_string()),
        }
    }
    None
}

fn attrs(list: &Value, into: &mut BTreeMap<String, String>) {
    for kv in list.as_array().into_iter().flatten() {
        if let (Some(k), Some(v)) = (kv["key"].as_str(), any_text(&kv["value"])) {
            into.insert(k.to_owned(), v);
        }
    }
}

/// Attributes holding a single file path.
const PATH_ATTRS: &[&str] = &["file_path", "code.filepath", "code.file.path", "file.path"];
/// Attributes holding a tool's arguments as JSON.
const ARG_ATTRS: &[&str] = &[
    "tool_input",
    "gen_ai.tool.call.arguments",
    "tool.arguments",
    "input.value",
    "tool_parameters",
];
/// Keys in a tool's arguments that name files.
const PATH_KEYS: &[&str] = &["file_path", "filePath", "path", "notebook_path", "filename"];
const PATH_LIST_KEYS: &[&str] = &["paths", "files", "file_paths"];
/// Tools that change files.
const WRITERS: &[&str] = &[
    "Write",
    "Edit",
    "MultiEdit",
    "NotebookEdit",
    "apply_patch",
    "*write*",
    "*edit*",
    "*patch*",
];

fn paths_in_args(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(v) = serde_json::from_str::<Value>(text) {
        for k in PATH_KEYS {
            if let Some(p) = v[*k].as_str() {
                out.push(p.to_owned());
            }
        }
        for k in PATH_LIST_KEYS {
            for p in v[*k].as_array().into_iter().flatten() {
                if let Some(p) = p.as_str() {
                    out.push(p.to_owned());
                }
            }
        }
        return out;
    }
    // Agents cut long arguments short, which leaves JSON that does not
    // parse: find the path keys in the text instead.
    let re = regex_lite::Regex::new(r#""(file_path|filePath|path|notebook_path)"\s*:\s*"([^"]+)""#)
        .expect("a valid pattern");
    for c in re.captures_iter(text) {
        out.push(c[2].to_owned());
    }
    out
}

fn seen_in(a: &BTreeMap<String, String>) -> Vec<Seen> {
    let repo = ["vcs.repository.url.full", "vcs.repository.name"]
        .iter()
        .find_map(|k| a.get(*k).filter(|v| !v.is_empty()).cloned());
    let branch = a.get("vcs.ref.head.name").cloned();
    let tool = ["gen_ai.tool.name", "tool_name", "tool.name"]
        .iter()
        .find_map(|k| a.get(*k).cloned())
        .unwrap_or_default();
    let wrote = !tool.is_empty() && WRITERS.iter().any(|p| crate::gate::matches(p, &tool));
    let mut paths: Vec<String> = PATH_ATTRS
        .iter()
        .filter_map(|k| a.get(*k).cloned())
        .collect();
    for k in ARG_ATTRS {
        if let Some(t) = a.get(*k) {
            paths.extend(paths_in_args(t));
        }
    }
    paths.sort();
    paths.dedup();
    if paths.is_empty() {
        if repo.is_none() && branch.is_none() {
            return vec![];
        }
        return vec![Seen {
            repo,
            path: None,
            wrote: false,
            branch,
        }];
    }
    paths
        .into_iter()
        .map(|p| Seen {
            repo: repo.clone(),
            path: Some(p),
            wrote,
            branch: branch.clone(),
        })
        .collect()
}

/// What an OTLP export request shows: traces (`resourceSpans`) or logs
/// (`resourceLogs`), in the JSON encoding.
pub fn from_otlp(body: &Value) -> Vec<Seen> {
    let mut out = Vec::new();
    for (resources, scopes, records) in [
        ("resourceSpans", "scopeSpans", "spans"),
        ("resourceLogs", "scopeLogs", "logRecords"),
    ] {
        for r in body[resources].as_array().into_iter().flatten() {
            let mut base = BTreeMap::new();
            attrs(&r["resource"]["attributes"], &mut base);
            for s in r[scopes].as_array().into_iter().flatten() {
                for rec in s[records].as_array().into_iter().flatten() {
                    let mut a = base.clone();
                    attrs(&rec["attributes"], &mut a);
                    out.extend(seen_in(&a));
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// OpenTelemetry (OTLP/HTTP, protobuf encoding: most exporters' default).

/// Which OTLP export a protobuf body is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    Traces,
    Logs,
}

fn pb_text(v: &opentelemetry_proto::tonic::common::v1::AnyValue) -> Option<String> {
    use opentelemetry_proto::tonic::common::v1::any_value::Value as V;
    match v.value.as_ref()? {
        V::StringValue(s) => Some(s.clone()),
        V::BoolValue(b) => Some(b.to_string()),
        V::IntValue(i) => Some(i.to_string()),
        V::DoubleValue(d) => Some(d.to_string()),
        _ => None,
    }
}

fn pb_attrs(
    list: &[opentelemetry_proto::tonic::common::v1::KeyValue],
    into: &mut BTreeMap<String, String>,
) {
    for kv in list {
        if let Some(v) = kv.value.as_ref().and_then(pb_text) {
            into.insert(kv.key.clone(), v);
        }
    }
}

/// What an OTLP export request in protobuf shows.
pub fn from_otlp_protobuf(signal: Signal, body: &[u8]) -> Result<Vec<Seen>, String> {
    use prost::Message;
    let mut out = Vec::new();
    match signal {
        Signal::Traces => {
            let req = opentelemetry_proto::tonic::collector::trace::v1::ExportTraceServiceRequest::decode(body)
                .map_err(|e| format!("not an OTLP trace export: {e}"))?;
            for r in &req.resource_spans {
                let mut base = BTreeMap::new();
                if let Some(res) = &r.resource {
                    pb_attrs(&res.attributes, &mut base);
                }
                for s in &r.scope_spans {
                    for span in &s.spans {
                        let mut a = base.clone();
                        pb_attrs(&span.attributes, &mut a);
                        out.extend(seen_in(&a));
                    }
                }
            }
        }
        Signal::Logs => {
            let req =
                opentelemetry_proto::tonic::collector::logs::v1::ExportLogsServiceRequest::decode(
                    body,
                )
                .map_err(|e| format!("not an OTLP log export: {e}"))?;
            for r in &req.resource_logs {
                let mut base = BTreeMap::new();
                if let Some(res) = &r.resource {
                    pb_attrs(&res.attributes, &mut base);
                }
                for s in &r.scope_logs {
                    for rec in &s.log_records {
                        let mut a = base.clone();
                        pb_attrs(&rec.attributes, &mut a);
                        out.extend(seen_in(&a));
                    }
                }
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// CloudEvents (structured or batched JSON).

fn repo_of(v: &Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        return Some(s.to_owned());
    }
    ["html_url", "url", "full_name", "name", "id"]
        .iter()
        .find_map(|k| v[*k].as_str().filter(|s| !s.is_empty()).map(str::to_owned))
}

fn seen_in_event(e: &Value) -> Vec<Seen> {
    let data = &e["data"];
    let content = &data["subject"]["content"];
    // GitHub-style payloads, then CDEvents (`dev.cdevents.*`).
    let repo = repo_of(&data["repository"])
        .or_else(|| repo_of(&content["repository"]))
        .or_else(|| content["url"].as_str().map(str::to_owned));
    let branch = data["ref"]
        .as_str()
        .map(|r| r.trim_start_matches("refs/heads/").to_owned())
        .or_else(|| repo_of(&content["branch"]))
        .or_else(|| content["source"].as_str().map(str::to_owned));
    let mut paths: Vec<String> = Vec::new();
    for c in data["commits"].as_array().into_iter().flatten() {
        for k in ["added", "modified", "removed"] {
            for p in c[k].as_array().into_iter().flatten() {
                if let Some(p) = p.as_str() {
                    paths.push(p.to_owned());
                }
            }
        }
    }
    for k in PATH_LIST_KEYS {
        for p in data[*k].as_array().into_iter().flatten() {
            if let Some(p) = p.as_str().or_else(|| p["filename"].as_str()) {
                paths.push(p.to_owned());
            }
        }
    }
    paths.sort();
    paths.dedup();
    if paths.is_empty() {
        return if repo.is_some() || branch.is_some() {
            vec![Seen {
                repo,
                path: None,
                wrote: false,
                branch,
            }]
        } else {
            vec![]
        };
    }
    paths
        .into_iter()
        .map(|p| Seen {
            repo: repo.clone(),
            path: Some(p),
            wrote: true,
            branch: branch.clone(),
        })
        .collect()
}

/// What CloudEvents show: one event in structured mode, or a batch.
pub fn from_cloudevents(body: &Value) -> Vec<Seen> {
    match body {
        Value::Array(events) => events.iter().flat_map(seen_in_event).collect(),
        e => seen_in_event(e),
    }
}

// ---------------------------------------------------------------------------
// The window.

/// The folder a path counts under, relative to one of `roots`; `None` for
/// an absolute path under none of them.
pub fn folder(path: &str, roots: &[String]) -> Option<String> {
    let mut p = path.trim().replace('\\', "/");
    if p.starts_with('/') {
        let root = roots
            .iter()
            .map(|r| r.trim_end_matches('/'))
            .filter(|r| !r.is_empty())
            .find(|r| p == *r || p.starts_with(&format!("{r}/")))?;
        p = p[root.len()..].to_owned();
    }
    let p = p.trim_start_matches("./").trim_start_matches('/');
    if p.is_empty() || p.split('/').any(|c| c == "..") {
        return None;
    }
    // A file counts as its folder, so work on api.rs and on handler.rs
    // next to it is the same place.
    let looks_like_file = p
        .rsplit('/')
        .next()
        .is_some_and(|last| last.contains('.') && !last.starts_with('.'));
    Some(match (looks_like_file, p.rsplit_once('/')) {
        (true, Some((dir, _))) => dir.to_owned(),
        _ => p.to_owned(),
    })
}

#[derive(Debug, Default)]
struct Place {
    touched: u32,
    wrote: u32,
}

/// What was seen since the last observation.
#[derive(Debug, Default)]
pub struct Window {
    /// Folders by repository ("" when unknown).
    repos: BTreeMap<String, BTreeMap<String, Place>>,
    branches: BTreeMap<String, BTreeSet<String>>,
    /// The last observations handed over, to skip ones that say nothing new.
    last: Vec<InFlight>,
    last_at_ms: u64,
}

/// How long an unchanged observation is not repeated. Under the node's day,
/// so steady work keeps counting.
const REPEAT_AFTER_MS: u64 = 6 * 3_600_000;

impl Window {
    pub fn add(&mut self, seen: impl IntoIterator<Item = Seen>, roots: &[String]) {
        for s in seen {
            let repo = s.repo.unwrap_or_default();
            if let Some(b) = s.branch.filter(|b| !b.is_empty()) {
                self.branches.entry(repo.clone()).or_default().insert(b);
            }
            let folders = self.repos.entry(repo).or_default();
            if let Some(f) = s.path.as_deref().and_then(|p| folder(p, roots)) {
                let place = folders.entry(f).or_default();
                place.touched += 1;
                if s.wrote {
                    place.wrote += 1;
                }
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.repos.values().all(BTreeMap::is_empty) && self.branches.is_empty()
    }

    /// The observations to hand the node now, one per repository, and
    /// empties the window. `None` when there is nothing new.
    pub fn take(
        &mut self,
        default_repo: Option<&str>,
        max_paths: usize,
        now_ms: u64,
    ) -> Option<Vec<InFlight>> {
        let repos = std::mem::take(&mut self.repos);
        let mut branches = std::mem::take(&mut self.branches);
        let mut out = Vec::new();
        for (repo, folders) in repos {
            let branch: Vec<String> = branches
                .remove(&repo)
                .unwrap_or_default()
                .into_iter()
                .collect();
            if folders.is_empty() && branch.is_empty() {
                continue;
            }
            let mut ranked: Vec<(String, Place)> = folders.into_iter().collect();
            ranked.sort_by(|a, b| {
                (b.1.wrote, b.1.touched)
                    .cmp(&(a.1.wrote, a.1.touched))
                    .then(a.0.cmp(&b.0))
            });
            ranked.truncate(max_paths.max(1));
            let changed: Vec<&str> = ranked
                .iter()
                .filter(|(_, p)| p.wrote > 0)
                .map(|(f, _)| f.as_str())
                .collect();
            let read: Vec<&str> = ranked
                .iter()
                .filter(|(_, p)| p.wrote == 0)
                .map(|(f, _)| f.as_str())
                .collect();
            let mut summary = String::from("Observed");
            if !changed.is_empty() {
                summary.push_str(&format!(" changing {}", changed.join(", ")));
            }
            if !read.is_empty() {
                summary.push_str(&format!(
                    "{} reading {}",
                    if changed.is_empty() { "" } else { ";" },
                    read.join(", ")
                ));
            }
            if !branch.is_empty() {
                summary.push_str(&format!(" on {}", branch.join(", ")));
            }
            let repo = if repo.is_empty() {
                default_repo.map(str::to_owned)
            } else {
                Some(repo)
            };
            let mut paths: Vec<String> = ranked.into_iter().map(|(f, _)| f).collect();
            paths.sort();
            out.push(InFlight {
                summary,
                repo,
                paths,
                topics: branch,
                observed: true,
                ..Default::default()
            });
        }
        if out.is_empty() {
            return None;
        }
        if out == self.last && now_ms.saturating_sub(self.last_at_ms) < REPEAT_AFTER_MS {
            return None;
        }
        self.last = out.clone();
        self.last_at_ms = now_ms;
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn kv(k: &str, v: &str) -> Value {
        json!({"key": k, "value": {"stringValue": v}})
    }

    #[test]
    fn claude_code_tool_results_give_repo_and_folders() {
        // A claude_code.tool_result log event with OTEL_LOG_TOOL_DETAILS=1
        // and OTEL_METRICS_INCLUDE_REPOSITORY=true.
        let body = json!({"resourceLogs": [{
            "resource": {"attributes": [kv("service.name", "claude-code")]},
            "scopeLogs": [{"logRecords": [
                {"attributes": [
                    kv("event.name", "claude_code.tool_result"),
                    kv("tool_name", "Edit"),
                    kv("vcs.repository.url.full", "https://github.com/acme/payments"),
                    kv("tool_input", r#"{"file_path":"/work/payments/src/refunds/api.rs","old_string":"a","new_string":"b"}"#),
                ]},
                {"attributes": [
                    kv("tool_name", "Read"),
                    kv("tool_input", r#"{"file_path":"/work/payments/docs/refunds.md","offset":1"#),
                ]},
                {"attributes": [kv("tool_name", "Bash"), kv("prompt", "secret")]},
            ]}]
        }]});
        let seen = from_otlp(&body);
        assert_eq!(seen.len(), 2, "{seen:?}");
        assert!(seen[0].wrote);
        // The cut-short arguments still give their path.
        assert_eq!(
            seen[1].path.as_deref(),
            Some("/work/payments/docs/refunds.md")
        );
        let mut w = Window::default();
        w.add(seen, &["/work/payments".into()]);
        let obs = w.take(Some("github.com/acme/fallback"), 12, 0).unwrap();
        assert_eq!(obs.len(), 2);
        let main = obs
            .iter()
            .find(|o| o.repo.as_deref() == Some("https://github.com/acme/payments"))
            .unwrap();
        assert_eq!(main.paths, vec!["src/refunds"]);
        assert_eq!(main.summary, "Observed changing src/refunds");
        let other = obs
            .iter()
            .find(|o| o.repo.as_deref() == Some("github.com/acme/fallback"))
            .unwrap();
        assert_eq!(other.summary, "Observed reading docs");
        assert!(obs.iter().all(|o| o.observed));
        // Nothing seen since: nothing new.
        assert!(w.take(None, 12, 1).is_none());
    }

    #[test]
    fn protobuf_exports_read_the_same() {
        use opentelemetry_proto::tonic::collector::logs::v1::ExportLogsServiceRequest;
        use opentelemetry_proto::tonic::common::v1::{AnyValue, KeyValue, any_value};
        use opentelemetry_proto::tonic::logs::v1::{LogRecord, ResourceLogs, ScopeLogs};
        use prost::Message;
        let kv = |k: &str, v: &str| KeyValue {
            key: k.into(),
            value: Some(AnyValue {
                value: Some(any_value::Value::StringValue(v.into())),
            }),
            ..Default::default()
        };
        let req = ExportLogsServiceRequest {
            resource_logs: vec![ResourceLogs {
                scope_logs: vec![ScopeLogs {
                    log_records: vec![LogRecord {
                        attributes: vec![
                            kv("tool_name", "Write"),
                            kv("tool_input", r#"{"file_path":"src/ledger/post.rs"}"#),
                            kv("vcs.repository.url.full", "https://github.com/acme/ledger"),
                        ],
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        let seen = from_otlp_protobuf(Signal::Logs, &req.encode_to_vec()).unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].path.as_deref(), Some("src/ledger/post.rs"));
        assert!(seen[0].wrote);
        assert!(from_otlp_protobuf(Signal::Traces, b"\xff\xff").is_err());
    }

    #[test]
    fn genai_spans_count_too() {
        let body = json!({"resourceSpans": [{"resource": {"attributes": [kv("vcs.repository.name", "payments")]},
        "scopeSpans": [{"spans": [{"name": "execute_tool write_file", "attributes": [
            kv("gen_ai.tool.name", "write_file"),
            kv("gen_ai.tool.call.arguments", r#"{"path": "src/ledger/post.py"}"#),
            kv("vcs.ref.head.name", "refund-reasons"),
        ]}]}]}]});
        let seen = from_otlp(&body);
        assert_eq!(
            seen,
            vec![Seen {
                repo: Some("payments".into()),
                path: Some("src/ledger/post.py".into()),
                wrote: true,
                branch: Some("refund-reasons".into()),
            }]
        );
    }

    #[test]
    fn cloudevents_pushes_and_cdevents() {
        let push = json!({"specversion": "1.0", "type": "com.github.push", "source": "x", "id": "1",
            "data": {"ref": "refs/heads/refunds", "repository": {"html_url": "https://github.com/acme/payments"},
                     "commits": [{"added": ["src/refunds/new.rs"], "modified": ["Cargo.toml"], "removed": []}]}});
        let cd = json!({"specversion": "1.0", "type": "dev.cdevents.branch.created.0.2.0", "source": "ci", "id": "2",
            "data": {"subject": {"id": "b", "content": {"repository": {"id": "acme/billing", "url": ""}}}}});
        let seen = from_cloudevents(&json!([push, cd]));
        assert_eq!(seen.len(), 3, "{seen:?}");
        assert!(
            seen.iter()
                .take(2)
                .all(|s| s.wrote && s.branch.as_deref() == Some("refunds"))
        );
        assert_eq!(seen[2].repo.as_deref(), Some("acme/billing"));
    }

    #[test]
    fn folders_stay_inside_the_roots() {
        let roots = vec!["/work/payments/".to_owned()];
        assert_eq!(
            folder("/work/payments/src/a.rs", &roots).as_deref(),
            Some("src")
        );
        assert_eq!(
            folder("./src/refunds/b.rs", &roots).as_deref(),
            Some("src/refunds")
        );
        assert_eq!(
            folder("src/refunds", &roots).as_deref(),
            Some("src/refunds")
        );
        assert_eq!(folder("Cargo.toml", &roots).as_deref(), Some("Cargo.toml"));
        assert_eq!(folder("/home/sam/.ssh/id_rsa", &roots), None);
        assert_eq!(folder("../other/x.rs", &roots), None);
        assert_eq!(folder("/work/payments", &roots), None);
    }

    #[test]
    fn the_busiest_folders_win_and_repeats_wait() {
        let mut w = Window::default();
        let s = |p: &str, wrote| Seen {
            path: Some(p.into()),
            wrote,
            ..Default::default()
        };
        w.add(
            [
                s("a/x.rs", false),
                s("b/x.rs", true),
                s("c/x.rs", false),
                s("c/y.rs", false),
            ],
            &[],
        );
        let obs = w.take(None, 2, 0).unwrap();
        assert_eq!(obs[0].paths, vec!["b", "c"]);
        w.add(
            [s("b/x.rs", true), s("c/x.rs", false), s("c/z.rs", false)],
            &[],
        );
        assert!(w.take(None, 2, 1_000).is_none(), "same as last time");
        w.add(
            [s("b/x.rs", true), s("c/x.rs", false), s("c/z.rs", false)],
            &[],
        );
        assert!(
            w.take(None, 2, REPEAT_AFTER_MS + 1).is_some(),
            "repeated after a while"
        );
    }
}
