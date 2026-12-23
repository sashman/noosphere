//! Hook handlers for Claude Code, Codex and opencode.
//!
//! Claude Code and Codex run these as hooks. opencode has no command hooks:
//! its adapter, a plugin (`integrations/opencode/`), calls them with the
//! same JSON when its own events fire, and acts on what they print.
//!
//! Each handler reads the hook's JSON input from stdin and prints the hook's
//! JSON output, if any, to stdout. A hook must never break a session: when
//! the project has no Noosphere config, the participant has not opted in,
//! the node is not running, or the input is not JSON, the handler prints
//! nothing and exits 0. Inside a headless run Noosphere started itself
//! (topic extraction, the ambassador's judgement), which sets
//! `NOOSPHERE_HEADLESS`, every hook does nothing.

use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use noosphere_client::{Connection, ProjectConfig, format};
use noosphere_core::{Intent, Recipient, SharePlans, WokenTurn};
use noosphere_transport::protocol::Delivered;
use serde_json::{Value, json};

/// The coding agent a hook runs in. They share the hook format; they differ
/// in how an idle session is woken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Agent {
    /// Claude Code: the `watch` hook runs in the background with
    /// `asyncRewake` and wakes the session by exiting with code 2.
    Claude,
    /// Codex: it has no such hook, so session start starts a watcher
    /// process that wakes the session with `codex queue`.
    Codex,
    /// opencode: its plugin runs `watch` as Claude Code does and wakes the
    /// session itself. Its plan is held when the session switches from the
    /// plan agent to another, and sends are approved by its own permission
    /// prompt, so a woken turn may not send.
    Opencode,
}

impl Agent {
    /// The harness name declared in presence.
    pub fn harness(self) -> &'static str {
        match self {
            Agent::Claude => "claude-code",
            Agent::Codex => "codex",
            Agent::Opencode => "opencode",
        }
    }
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub enum Event {
    /// Joins the mesh and tells the session it is on it.
    SessionStart,
    /// Hands held messages to the session as context for the prompt.
    UserPromptSubmit,
    /// Hands held messages to the session at the end of a turn.
    Stop,
    /// On ExitPlanMode: publishes the plan as an intent and holds for replies.
    PrePlan,
    /// On TaskCreated (Claude Code): refuses the first task of work the mesh
    /// has not heard of, asking the session to announce it first.
    TaskCreated,
    /// After a turn, in the background (`asyncRewake`): waits while the
    /// session is idle and wakes it when a message from the mesh arrives.
    Watch,
    /// Before every tool call: in a turn that mesh messages started while
    /// the session was idle, refuses tools that change files or run commands.
    Guard,
    /// At the end of a session: stops its watcher.
    SessionEnd,
    /// The Codex watcher itself, started by `session-start`. Reads the
    /// session start's hook input on stdin like any hook.
    CodexWatch,
}

fn read_input() -> Result<Value> {
    let mut s = String::new();
    std::io::stdin().read_to_string(&mut s)?;
    if s.trim().is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str(&s).context("hook input is not JSON")
}

fn project_dir(input: &Value) -> PathBuf {
    std::env::var_os("CLAUDE_PROJECT_DIR")
        .map(PathBuf::from)
        .or_else(|| input["cwd"].as_str().map(PathBuf::from))
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// A note for the person, not the agent, waiting to go out with this
/// hook's output as `systemMessage`.
static PERSON_NOTE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

fn emit(mut v: Value) {
    let note = PERSON_NOTE.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let (Some(note), Some(o)) = (note, v.as_object_mut()) {
        o.entry("systemMessage").or_insert(Value::String(note));
    }
    println!("{v}");
}

/// What the node is holding back that only the person can clear: messages
/// waiting on the trust list, and a trust list edit it refused. Shown to the
/// person (`systemMessage`), never to the agent, once per session for each
/// message and each problem; one that clears and comes back is shown again.
async fn person_note(project: &ProjectConfig, session: Option<&str>) -> Option<String> {
    let mut c = noosphere_client::connect_anon(noosphere_client::socket_for(Some(project)))
        .await
        .ok()?;
    let Ok(noosphere_transport::Response::Waiting { items, trust }) =
        noosphere_client::call(&mut c, noosphere_transport::Request::Waiting).await
    else {
        return None;
    };
    let mut keys: Vec<String> = items.iter().map(|w| w.id.to_string()).collect();
    if let Some(t) = &trust {
        keys.push(format!("trust: {}", t.error));
    }
    let file = session.and_then(|s| state_file(s).map(|p| p.with_extension("noted")));
    let seen: Vec<String> = read_state(&file)
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if keys.is_empty() || keys.iter().all(|k| seen.contains(k)) {
        if keys.is_empty() {
            remove_state(&file);
        }
        return None;
    }
    write_state(&file, &serde_json::to_string(&keys).unwrap_or_default());
    let now = noosphere_client::now_ms();
    let mut text = String::from("Noosphere, for you (the agent does not see this):\n");
    if let Some(t) = &trust {
        text.push_str(&crate::format_trust_problem(t, now));
    }
    text.push_str(&crate::format_waiting(&items, now).unwrap_or_default());
    Some(text.trim_end().to_owned())
}

fn context(event: &str, text: String) -> Value {
    json!({"hookSpecificOutput": {"hookEventName": event, "additionalContext": text}})
}

pub async fn run(event: Event, agent: Agent) -> Result<()> {
    if std::env::var_os(noosphere_client::HEADLESS).is_some() {
        return Ok(());
    }
    noosphere_client::set_harness(agent.harness());
    let input = match read_input() {
        Ok(input) => input,
        Err(e) => {
            eprintln!("noosphere: {e:#}");
            return Ok(());
        }
    };
    let dir = project_dir(&input);
    let project = match ProjectConfig::find(&dir) {
        Ok((_, p)) => p,
        Err(noosphere_client::project::ProjectError::NotFound(_)) => return Ok(()),
        Err(e) => {
            eprintln!("noosphere: {e}");
            return Ok(());
        }
    };
    if matches!(
        event,
        Event::SessionStart | Event::UserPromptSubmit | Event::Stop
    ) && input["stop_hook_active"].as_bool() != Some(true)
    {
        *PERSON_NOTE.lock().unwrap_or_else(|e| e.into_inner()) =
            person_note(&project, input["session_id"].as_str()).await;
    }
    let result = match event {
        Event::SessionStart => {
            if agent == Agent::Codex {
                start_codex_watcher(&input);
            }
            session_start(&project, agent).await
        }
        Event::SessionEnd => {
            if let Some(session) = input["session_id"].as_str() {
                write_state(&end_file(session), &noosphere_client::now_ms().to_string());
            }
            Ok(())
        }
        Event::CodexWatch => codex_watch(&project, &input).await,
        Event::UserPromptSubmit => {
            if let Some(session) = input["session_id"].as_str() {
                // A wake-up that arrives as a prompt is not the human's turn.
                let woken = input["prompt"]
                    .as_str()
                    .is_some_and(|p| p.contains(WAKE_NOTE));
                if !woken {
                    mark_turn(session);
                }
            }
            deliver(&project, &input, "UserPromptSubmit")
                .await
                .map(|_| ())
        }
        Event::Watch => watch(&project, &input).await,
        Event::Guard => {
            guard(&input, agent);
            Ok(())
        }
        Event::Stop => {
            if input["stop_hook_active"].as_bool() == Some(true) {
                return Ok(());
            }
            let session = input["session_id"].as_str().map(str::to_owned);
            let delivered = deliver(&project, &input, "Stop").await;
            // Nothing handed over means the turn really ends here.
            if let (Ok(false), Some(session)) = (&delivered, session) {
                write_state(
                    &idle_file(&session),
                    &noosphere_client::now_ms().to_string(),
                );
            }
            delivered.map(|_| ())
        }
        Event::PrePlan => pre_plan(&project, &input, &dir, agent).await,
        Event::TaskCreated => task_created(&project, &input).await,
    };
    if let Err(e) = result {
        eprintln!("noosphere: {e:#}");
    }
    // Nothing else went out: the note goes on its own.
    if PERSON_NOTE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some()
    {
        emit(json!({}));
    }
    Ok(())
}

async fn session_start(project: &ProjectConfig, agent: Agent) -> Result<()> {
    let mut conn = match Connection::open(project).await {
        Ok(c) => c,
        Err(e) => {
            emit(context(
                "SessionStart",
                format!(
                    "Noosphere: this project is configured as `{}`, but the node is not reachable, so the mesh is off for now. ({e})",
                    project.participant
                ),
            ));
            return Ok(());
        }
    };
    let resolved = conn.join(project).await?;
    if !resolved.config.participate {
        return Ok(());
    }
    let announce = match agent {
        Agent::Claude => format!(
            "When you finish a plan, it is published to the mesh as an intent and held up to {} s for replies.",
            resolved.config.wait_window_secs
        ),
        Agent::Codex => format!(
            "Before starting work others may build too or depend on, announce it with the `noosphere_publish_intent` tool; it waits up to {} s for replies and returns them.",
            resolved.config.wait_window_secs
        ),
        Agent::Opencode => format!(
            "When the session switches from the plan agent to build, the plan is published to the mesh as an intent and held up to {} s for replies. Work started without a plan that others may build too or depend on: announce it first with the `noosphere_publish_intent` tool.",
            resolved.config.wait_window_secs
        ),
    };
    let mut text = format!(
        "Noosphere: this session is on the mesh as `{}`. {announce} Messages from other factories arrive at pause points; handle them with the noosphere-ambassador rules. Use the `noosphere` MCP tools (status, inbox, recent, ask, finding, acknowledge) to reach the mesh, not the `noosphere` command, which cannot reach the node from a sandbox.",
        project.participant
    );
    if ambassador_present(project).await {
        text.push_str(" A headless ambassador is answering the mesh for this project: intents and asks from others go to it, and you get its notes. Do not answer those peers again yourself.");
    }
    let items = format::worth_showing(&conn.inbox(0, None).await?);
    if !items.is_empty() {
        text.push_str("\n\n");
        text.push_str(&format::for_session(&items));
    }
    emit(context("SessionStart", text));
    Ok(())
}

/// Whether a headless ambassador is collecting for this participant.
async fn ambassador_present(project: &ProjectConfig) -> bool {
    let Ok(mut c) =
        noosphere_client::connect_anon(noosphere_client::socket_for(Some(project))).await
    else {
        return false;
    };
    match noosphere_client::call(&mut c, noosphere_transport::Request::Participants).await {
        Ok(noosphere_transport::Response::Participants { items }) => items
            .iter()
            .any(|p| p.id == project.participant && p.ambassador),
        _ => false,
    }
}

/// Hands held messages to the session. Returns whether there were any.
async fn deliver(project: &ProjectConfig, input: &Value, event: &str) -> Result<bool> {
    // Replies kept back during a plan hold come first.
    let mut items = input["session_id"]
        .as_str()
        .map(take_kept)
        .unwrap_or_default();
    let Ok(mut conn) = Connection::open(project).await else {
        if !items.is_empty() {
            emit_items(event, &items);
        }
        return Ok(!items.is_empty());
    };
    let fresh = match conn.inbox(0, None).await {
        Ok(items) => items,
        // Not joined yet (the node restarted, say): join quietly and look again.
        Err(e) if e.code() == Some(noosphere_transport::protocol::ErrorCode::NotJoined) => {
            if !conn.join(project).await?.config.participate {
                return Ok(false);
            }
            conn.inbox(0, None).await?
        }
        Err(e) => return Err(e.into()),
    };
    items.extend(fresh);
    let items = format::worth_showing(&items);
    if !items.is_empty() {
        emit_items(event, &items);
        shown(&mut conn, &items, event).await;
    }
    Ok(!items.is_empty())
}

/// Tells the journal what the person was just shown, and where.
async fn shown(conn: &mut Connection, items: &[Delivered], how: &str) {
    for d in items {
        conn.note(
            "shown",
            Some(&d.envelope.id),
            json!({"where": "session", "how": how, "category": d.envelope.category}),
        )
        .await;
    }
}

fn emit_items(event: &str, items: &[Delivered]) {
    let text = format::for_session(items);
    if event == "Stop" {
        emit(json!({"decision": "block", "reason": text}));
    } else {
        emit(context(event, text));
    }
}

fn turn_file(session: &str) -> Option<PathBuf> {
    state_file(session).map(|p| p.with_extension("turn"))
}

fn wake_file(session: &str) -> Option<PathBuf> {
    state_file(session).map(|p| p.with_extension("wake"))
}

fn idle_file(session: &str) -> Option<PathBuf> {
    state_file(session).map(|p| p.with_extension("idle"))
}

fn end_file(session: &str) -> Option<PathBuf> {
    state_file(session).map(|p| p.with_extension("end"))
}

fn watch_file(session: &str) -> Option<PathBuf> {
    state_file(session).map(|p| p.with_extension("watch"))
}

/// Writes a state file; nothing is kept when there is no private folder
/// for it.
fn write_state(path: &Option<PathBuf>, text: &str) {
    let Some(path) = path else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, text);
}

fn read_state(path: &Option<PathBuf>) -> Option<String> {
    std::fs::read_to_string(path.as_ref()?).ok()
}

fn remove_state(path: &Option<PathBuf>) {
    if let Some(path) = path {
        let _ = std::fs::remove_file(path);
    }
}

fn read_ms(path: &Option<PathBuf>) -> u64 {
    read_state(path)
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

/// Records that a turn started in this session.
fn mark_turn(session: &str) {
    write_state(&turn_file(session), &noosphere_client::now_ms().to_string());
}

/// How long one watcher waits before giving up; the hook's timeout in the
/// settings must be longer.
const WATCH_SECS: u64 = 3_500;
/// How long each look at the node waits. Short, so a watcher that is
/// superseded or stopped notices soon.
const WATCH_POLL_MS: u64 = 20_000;

/// Waits while the session is idle and wakes it, by exiting with code 2 and
/// the messages on stderr, when something arrives. Waiting only peeks, so
/// nothing is lost if the watcher is stopped. It stands down when a turn
/// starts (the ordinary hooks deliver then) or a newer watcher takes over.
async fn watch(project: &ProjectConfig, input: &Value) -> Result<()> {
    let Some(session) = input["session_id"].as_str() else {
        return Ok(());
    };
    let started = noosphere_client::now_ms();
    let me = format!("{}-{started}", std::process::id());
    write_state(&watch_file(session), &me);
    let still_mine = || {
        read_state(&watch_file(session)).is_some_and(|s| s == me)
            && read_ms(&turn_file(session)) < started
    };
    let Ok(mut conn) = Connection::open(project).await else {
        return Ok(());
    };
    let resolved = conn.join(project).await?;
    if !resolved.config.participate || !resolved.config.wake_idle_session {
        return Ok(());
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(WATCH_SECS);
    while std::time::Instant::now() < deadline {
        if !still_mine() {
            return Ok(());
        }
        let seen = conn.peek(WATCH_POLL_MS).await?;
        if seen.is_empty() || !still_mine() {
            continue;
        }
        let items = format::worth_showing(&conn.inbox(0, None).await?);
        if items.is_empty() {
            // Only "nothing from me" receipts: collected, and not worth waking for.
            continue;
        }
        let report_only = resolved.config.woken_turn == WokenTurn::ReportOnly;
        if report_only {
            write_state(&wake_file(session), &noosphere_client::now_ms().to_string());
        }
        eprintln!(
            "{}\n{WAKE_NOTE}, so they started this turn. Handle them with the noosphere-ambassador skill and tell your human briefly; do not start other work.{}",
            format::for_session(&items),
            if report_only {
                " Until your human's next prompt you may read and use the noosphere tools, but tools that change files or run commands are refused."
            } else {
                ""
            }
        );
        std::process::exit(2);
    }
    Ok(())
}

/// Opens the text a wake-up puts in front of the session.
const WAKE_NOTE: &str = "These arrived from the mesh while the session was idle";

/// Tools a turn the mesh started may still use: they read, load skills or
/// answer through the mesh, where the approval dialog guards each send.
/// opencode's tools are named in lower case, and its MCP tools
/// `<server>_<tool>`. Its sends are approved only by its permission prompt,
/// which a person can turn off, so a woken opencode turn may read the mesh
/// but not send to it.
fn allowed_when_woken(tool: &str, agent: Agent) -> bool {
    match agent {
        Agent::Opencode => {
            matches!(
                tool,
                "read" | "grep" | "glob" | "list" | "todoread" | "todowrite" | "skill"
            ) || tool.strip_prefix("noosphere_").is_some_and(|t| {
                !["publish_intent", "ask", "finding", "acknowledge"]
                    .iter()
                    .any(|s| t.ends_with(s))
            })
        }
        _ => {
            matches!(
                tool,
                "Read" | "Grep" | "Glob" | "LS" | "TodoWrite" | "ToolSearch" | "Skill"
            ) || tool.starts_with("mcp__noosphere__")
        }
    }
}

/// Whether the session's current turn was started by the mesh: a wake-up
/// came after the human's last prompt.
fn woken_turn(session: &str) -> bool {
    let woke = read_ms(&wake_file(session));
    woke > 0 && woke >= read_ms(&turn_file(session))
}

/// Refuses a tool call in a turn the mesh started, unless the tool is one
/// that only reads or answers. Reads two small files and nothing else, so it
/// is cheap enough to run before every tool call.
fn guard(input: &Value, agent: Agent) {
    let (Some(session), Some(tool)) = (input["session_id"].as_str(), input["tool_name"].as_str())
    else {
        return;
    };
    if allowed_when_woken(tool, agent) || !woken_turn(session) {
        return;
    }
    emit(json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": format!(
                "Noosphere: this turn was not started by your human (messages from the mesh started it, or replies stopped the plan), so `{tool}` is refused. Tell your human what arrived and what you would do, then stop; they can ask you to go ahead."
            ),
        }
    }));
}

/// How long a Codex watcher keeps watching a session that never ends.
const CODEX_WATCH_SECS: u64 = 12 * 3_600;

/// Starts `noosphere hook codex-watch` for this session as its own process,
/// detached from the hook, with the hook's input on its stdin.
fn start_codex_watcher(input: &Value) {
    use std::io::Write;
    use std::os::unix::process::CommandExt;
    let Some(session) = input["session_id"].as_str() else {
        return;
    };
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(log) = state_file(session).map(|p| p.with_extension("watch.log")) else {
        return;
    };
    let _ = std::fs::write(&log, "");
    let Ok(out) = std::fs::OpenOptions::new().append(true).open(&log) else {
        return;
    };
    let err = out.try_clone();
    let mut cmd = std::process::Command::new(exe);
    if let Some(pid) = codex_ancestor() {
        cmd.env("NOOSPHERE_CODEX_PID", pid.to_string());
    }
    cmd.args(["hook", "codex-watch", "--agent", "codex"])
        .stdin(std::process::Stdio::piped())
        .stdout(out)
        .process_group(0);
    if let Ok(err) = err {
        cmd.stderr(err);
    }
    if let Ok(mut child) = cmd.spawn()
        && let Some(mut stdin) = child.stdin.take()
    {
        let _ = stdin.write_all(input.to_string().as_bytes());
    }
}

/// The nearest ancestor process that is Codex, if it can be found: the
/// session the hook runs for. A watcher stops once it is gone, since a
/// session that is killed never runs its SessionEnd hook.
fn codex_ancestor() -> Option<u32> {
    ancestor_named(std::os::unix::process::parent_id(), "codex")
}

/// `pid` or its nearest ancestor whose program name starts with `prefix`,
/// looked up with `ps`, which Linux and macOS both have.
fn ancestor_named(mut pid: u32, prefix: &str) -> Option<u32> {
    for _ in 0..8 {
        let (parent, name) = process_info(pid)?;
        if name.starts_with(prefix) {
            return Some(pid);
        }
        pid = parent;
        if pid <= 1 {
            return None;
        }
    }
    None
}

/// A process's parent and program name.
fn process_info(pid: u32) -> Option<(u32, String)> {
    let out = std::process::Command::new("ps")
        .args(["-o", "ppid=,comm=", "-p", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    parse_ps(&String::from_utf8_lossy(&out.stdout))
}

/// Reads `ps -o ppid=,comm=`: macOS gives the program's path, Linux its
/// name.
fn parse_ps(line: &str) -> Option<(u32, String)> {
    let (ppid, comm) = line.trim().split_once(char::is_whitespace)?;
    let name = comm.trim().rsplit('/').next()?.to_owned();
    Some((ppid.parse().ok()?, name))
}

/// Whether process `pid` still runs (one of another user's counts).
fn alive(pid: u32) -> bool {
    let Some(p) = i32::try_from(pid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    else {
        return false;
    };
    match rustix::process::test_kill_process(p) {
        Ok(()) => true,
        Err(e) => e == rustix::io::Errno::PERM,
    }
}

/// Watches a Codex session for as long as it runs. While the session is
/// idle, it collects what arrives and wakes the session with `codex queue`;
/// while a turn runs, it leaves messages to the ordinary hooks.
async fn codex_watch(project: &ProjectConfig, input: &Value) -> Result<()> {
    let Some(session) = input["session_id"].as_str() else {
        return Ok(());
    };
    let started = noosphere_client::now_ms();
    let me = format!("{}-{started}", std::process::id());
    write_state(&watch_file(session), &me);
    remove_state(&end_file(session));
    // A session that has not had a turn yet is idle.
    if read_ms(&idle_file(session)) == 0 {
        write_state(&idle_file(session), &started.to_string());
    }
    let codex: Option<u32> = std::env::var("NOOSPHERE_CODEX_PID")
        .ok()
        .and_then(|p| p.parse().ok());
    let still_mine = || {
        read_state(&watch_file(session)).is_some_and(|s| s == me)
            && !end_file(session).is_some_and(|p| p.exists())
            && codex.is_none_or(alive)
    };
    let idle = || read_ms(&idle_file(session)) >= read_ms(&turn_file(session));
    let mut conn = loop {
        match Connection::open(project).await {
            Ok(c) => break c,
            Err(_) if still_mine() => tokio::time::sleep(std::time::Duration::from_secs(5)).await,
            Err(_) => return Ok(()),
        }
    };
    let resolved = conn.join(project).await?;
    if !resolved.config.participate || !resolved.config.wake_idle_session {
        return Ok(());
    }
    let report_only = resolved.config.woken_turn == WokenTurn::ReportOnly;
    eprintln!("noosphere: watching Codex session {session}");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(CODEX_WATCH_SECS);
    while std::time::Instant::now() < deadline && still_mine() {
        let seen = match conn.peek(WATCH_POLL_MS).await {
            Ok(seen) => seen,
            Err(e) => {
                eprintln!("noosphere: lost the node ({e}); watching again shortly");
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                if let Ok(mut c) = Connection::open(project).await
                    && c.join(project).await.is_ok()
                {
                    conn = c;
                }
                continue;
            }
        };
        if seen.is_empty() || !still_mine() {
            continue;
        }
        if !idle() {
            // A turn is running: its hooks hand the messages over. Look
            // again after a pause rather than spinning on the same peek.
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            continue;
        }
        let items = format::worth_showing(&conn.inbox(0, None).await?);
        if items.is_empty() {
            continue;
        }
        let now = noosphere_client::now_ms();
        if report_only {
            write_state(&wake_file(session), &now.to_string());
        }
        // Busy until the woken turn ends.
        write_state(&turn_file(session), &now.to_string());
        let text = format!(
            "{}\n{WAKE_NOTE}, so they started this turn. Handle them with the noosphere-ambassador instructions and tell your human briefly; do not start other work.{}",
            format::for_session(&items),
            if report_only {
                " Until your human's next prompt you may use the noosphere tools, but tools that change files or run commands are refused."
            } else {
                ""
            }
        );
        let status = tokio::process::Command::new("codex")
            .args(["queue", "--thread", session, "--message", &text])
            .stdin(std::process::Stdio::null())
            .status()
            .await;
        eprintln!(
            "noosphere: woke the session with {} message(s): {status:?}",
            items.len()
        );
    }
    Ok(())
}

fn kept_file(session: &str) -> Option<PathBuf> {
    state_file(session).map(|p| p.with_extension("kept.json"))
}

/// Keeps replies that arrived during a plan hold but do not stop the plan,
/// for the session's next pause.
fn keep(session: &str, items: &[Delivered]) {
    let path = kept_file(session);
    let mut all: Vec<Delivered> = read_state(&path)
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    all.extend_from_slice(items);
    write_state(&path, &serde_json::to_string(&all).unwrap_or_default());
}

fn take_kept(session: &str) -> Vec<Delivered> {
    let path = kept_file(session);
    let items = read_state(&path)
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    remove_state(&path);
    items
}

/// The first non-empty line of the plan, without heading marks.
fn summary_of(plan: &str) -> String {
    let line = plan
        .lines()
        .map(|l| {
            l.trim()
                .trim_start_matches('#')
                .trim()
                .trim_matches(|c| c == '*' || c == '_')
                .trim()
        })
        .find(|l| !l.is_empty())
        .unwrap_or("Untitled plan");
    line.chars().take(200).collect()
}

/// Path-like words in the plan: they contain a '/' or end in a file
/// extension. Kept if they exist in the project, or if they name a file
/// or folder to be made: a '/' and an extension, or a trailing '/'.
/// Words like `4xx/5xx` or `GET/PUT` are not paths.
fn paths_in(plan: &str, root: &Path) -> Vec<String> {
    let mut out = BTreeSet::new();
    for raw in plan.split(|c: char| c.is_whitespace() || "`'\"()[]<>,;".contains(c)) {
        let t = raw
            .trim_end_matches([':', '.', '!', '?'])
            .trim_start_matches("./");
        if t.len() < 3 || t.len() > 200 || t.contains("://") || t.starts_with('-') {
            continue;
        }
        let has_ext = t.rsplit_once('.').is_some_and(|(stem, ext)| {
            !stem.is_empty()
                && (1..=5).contains(&ext.len())
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
        });
        let has_slash = t.contains('/') && t.chars().any(|c| c.is_ascii_alphabetic());
        if !(has_ext || has_slash) {
            continue;
        }
        let new_path = has_slash && (has_ext || t.ends_with('/'));
        if new_path || root.join(t).exists() {
            out.insert(t.to_owned());
        }
        if out.len() >= 20 {
            break;
        }
    }
    out.into_iter().collect()
}

/// Where hooks keep what they remember between runs: the node socket's
/// folder, made private and checked. Its files are injected into sessions
/// (kept replies) and steer watchers, so when the folder is not the
/// user's own, as another user can plant one in a shared temp directory,
/// nothing is kept or read.
fn runtime_dir() -> Option<PathBuf> {
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| runtime_dir_in(noosphere_transport::unix::runtime_dir()))
        .clone()
}

fn runtime_dir_in(dir: PathBuf) -> Option<PathBuf> {
    for d in [dir.clone(), dir.join("sessions"), dir.join("task-lists")] {
        if let Err(e) = noosphere_transport::private::private_dir(&d) {
            eprintln!("noosphere: {e}; session state is not kept");
            return None;
        }
    }
    Some(dir)
}

fn state_file(session: &str) -> Option<PathBuf> {
    let safe: String = session
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    Some(runtime_dir()?.join("sessions").join(format!("{safe}.json")))
}

/// Whether the session already published a plan through `pre-plan`.
fn plan_published(session: &str) -> bool {
    read_state(&state_file(session))
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .is_some_and(|v| !v.is_empty())
}

/// Pieces of work a task list has already raised, with their handles.
fn task_list_file(list: &str) -> Option<PathBuf> {
    let safe: String = list
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    Some(
        runtime_dir()?
            .join("task-lists")
            .join(format!("{safe}.json")),
    )
}

/// On TaskCreated: the task list is the session's (or its team's) queue of
/// work, behind the work-queue interface (`noosphere_client::claude_tasks`).
async fn task_created(project: &ProjectConfig, input: &Value) -> Result<()> {
    use noosphere_client::claude_tasks::{self, ClaudeTasks};
    use noosphere_client::queue::{self, OnNewWork, Outcome, Seen, WorkQueue};

    let Ok(mut conn) = Connection::open(project).await else {
        return Ok(());
    };
    if !conn.join(project).await?.config.participate {
        return Ok(());
    }
    let env = std::env::var("CLAUDE_CODE_TASK_LIST_ID").ok();
    let Some(list) = claude_tasks::list_of(input, env.as_deref()) else {
        return Ok(());
    };
    let session = input["session_id"].as_str().unwrap_or("unknown");
    let q = ClaudeTasks {
        list: list.clone(),
        plan_shared: plan_published(session),
    };
    let on_new = project
        .claude_tasks
        .as_ref()
        .map(|c| c.on_new_work)
        .unwrap_or_default();
    let file = task_list_file(&list);
    let mut known: std::collections::BTreeMap<String, String> = read_state(&file)
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let Seen::Work(work) = q.read(input).await.map_err(anyhow::Error::msg)? else {
        return Ok(());
    };
    let Outcome::Raised { key, handle, .. } = queue::process(&q, on_new, &known, input)
        .await
        .map_err(anyhow::Error::msg)?
    else {
        return Ok(());
    };
    known.insert(key, handle);
    write_state(&file, &serde_json::to_string(&known).unwrap_or_default());
    match on_new {
        OnNewWork::Hold => emit(json!({
            "decision": "block",
            "reason": claude_tasks::refusal(&work),
        })),
        OnNewWork::Annotate => emit(json!({"systemMessage": claude_tasks::note(&work)})),
    }
    Ok(())
}

fn plan_hash(plan: &str) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    plan.trim().hash(&mut h);
    format!("{:016x}", h.finish())
}

/// Whether this exact plan was already published and held in this session.
fn already_held(session: &str, hash: &str) -> bool {
    read_state(&state_file(session))
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .is_some_and(|v| v.iter().any(|h| h == hash))
}

fn remember_held(session: &str, hash: &str) {
    let path = state_file(session);
    let mut v: Vec<String> = read_state(&path)
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    v.push(hash.to_owned());
    write_state(&path, &serde_json::to_string(&v).unwrap_or_default());
}

async fn pre_plan(project: &ProjectConfig, input: &Value, root: &Path, agent: Agent) -> Result<()> {
    let plan = input["plan"]
        .as_str()
        .or_else(|| input["tool_input"]["plan"].as_str())
        .map(str::to_owned)
        .or_else(|| {
            input["planFilePath"]
                .as_str()
                .and_then(|p| std::fs::read_to_string(p).ok())
        });
    let Some(plan) = plan.filter(|p| !p.trim().is_empty()) else {
        return Ok(());
    };
    let session = input["session_id"].as_str().unwrap_or("unknown");
    let hash = plan_hash(&plan);
    if already_held(session, &hash) {
        return Ok(());
    }

    let Ok(mut conn) = Connection::open(project).await else {
        return Ok(());
    };
    let resolved = conn.join(project).await?;
    if !resolved.config.participate {
        return Ok(());
    }
    let summary = summary_of(&plan);
    // Other machines match on the topics while the plan stays here.
    let topics = if resolved.config.share_plans != SharePlans::Full {
        noosphere_client::topics::topics_for(project.topics, &summary, &plan).await
    } else {
        vec![]
    };
    let intent = Intent {
        summary,
        repo: project.repo.clone(),
        paths: paths_in(&plan, root),
        plan: Some(plan.clone()),
        topics,
        ..Default::default()
    };
    let (id, delivered_to) = conn.publish(Recipient::Mesh, &intent, vec![], None).await?;
    remember_held(session, &hash);
    eprintln!("noosphere: published intent {id}, delivered to {delivered_to}");
    let window = resolved.config.wait_window_secs;
    if delivered_to == 0 || window == 0 {
        conn.note(
            "held",
            Some(&id),
            json!({"holder": "plan hook", "window_s": window, "ended": if delivered_to == 0 { "nobody-heard" } else { "no-window" }, "after_ms": 0}),
        )
        .await;
        return Ok(());
    }
    let held_from = std::time::Instant::now();

    // Hold until every recipient has replied or the wait window closes.
    // A reply that stops the plan does not end the hold early: the plan is
    // stopped either way, and the human decides better with every reply.
    let deadline = std::time::Instant::now()
        + std::time::Duration::from_secs(u64::from(resolved.config.wait_window_secs));
    let mut replies: Vec<Delivered> = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            break;
        }
        replies.extend(
            conn.inbox(left.as_millis() as u64, Some(id.clone()))
                .await?,
        );
        let senders: BTreeSet<_> = replies.iter().map(|d| &d.envelope.from).collect();
        if senders.len() >= delivered_to {
            break;
        }
    }
    let answered = replies
        .iter()
        .map(|d| &d.envelope.from)
        .collect::<BTreeSet<_>>()
        .len();
    let stops = replies.iter().any(noosphere_client::stops_plan);
    conn.note(
        "held",
        Some(&id),
        json!({
            "holder": "plan hook",
            "window_s": window,
            "ended": if answered >= delivered_to { "all-answered" } else { "timed-out" },
            "after_ms": held_from.elapsed().as_millis() as u64,
            "waited_for": delivered_to,
            "answered": answered,
            "stopped": stops,
        }),
    )
    .await;
    // Receipts saying "nothing from me" end the wait; nobody needs to see them.
    let replies = format::worth_showing(&replies);
    if replies.is_empty() {
        return Ok(());
    }
    if !stops {
        // Nothing that should change the plan: let it run, and hand the
        // replies over at the next pause.
        keep(session, &replies);
        eprintln!(
            "noosphere: {} repl{} to {id} kept for later; none stops the plan",
            replies.len(),
            if replies.len() == 1 { "y" } else { "ies" }
        );
        return Ok(());
    }
    let reason = if agent == Agent::Opencode {
        // opencode cannot refuse the switch to build, so the turn goes on
        // under the guard: it may read, but edits and commands are refused
        // until the human's next prompt.
        write_state(&wake_file(session), &noosphere_client::now_ms().to_string());
        format!(
            "{}\nThese replies to your intent `{id}` arrived before the plan ran, and at least one says the plan should change, so do not start building. Tell the user what the mesh said and what you recommend, then stop. Edits and commands are refused until their next message; if the plan still stands, they can say so and it will not be held again.",
            format::for_session(&replies)
        )
    } else {
        format!(
            "{}\nThese replies to your intent `{id}` arrived before the plan ran, and at least one says the plan should change, so it has not run yet. Tell the user what the mesh said and what you recommend. If the plan still stands, call ExitPlanMode again with the same plan; it will not be held a second time.",
            format::for_session(&replies)
        )
    };
    emit(json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": reason,
        }
    }));
    shown(&mut conn, &replies, "before the plan ran").await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_and_paths_from_a_plan() {
        let dir = tempfile_dir();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "").unwrap();
        let plan = "# Add a retry wrapper to the HTTP client\n\n\
            1. Create `src/http/retry.rs` (new).\n\
            2. Update Cargo.toml and README.\n\
            3. See https://example.com/docs, version 1.2 and e.g. this.\n\
            4. Retry 4xx/5xx on GET/HEAD/PUT and/or in src/ and new `src/net/`.\n";
        assert_eq!(summary_of(plan), "Add a retry wrapper to the HTTP client");
        assert_eq!(summary_of("\n**Rename a header**\n1. x"), "Rename a header");
        assert_eq!(
            paths_in(plan, &dir),
            ["Cargo.toml", "src/", "src/http/retry.rs", "src/net/"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_woken_turn_lasts_until_the_next_prompt() {
        let session = format!("guard-test-{}", std::process::id());
        remove_state(&wake_file(&session));
        mark_turn(&session);
        assert!(!woken_turn(&session));
        std::thread::sleep(std::time::Duration::from_millis(2));
        write_state(
            &wake_file(&session),
            &noosphere_client::now_ms().to_string(),
        );
        assert!(woken_turn(&session));
        let claude = Agent::Claude;
        assert!(
            allowed_when_woken("Read", claude) && allowed_when_woken("mcp__noosphere__ask", claude)
        );
        assert!(!allowed_when_woken("Edit", claude) && !allowed_when_woken("Bash", claude));
        let oc = Agent::Opencode;
        assert!(
            allowed_when_woken("read", oc) && allowed_when_woken("noosphere_noosphere_inbox", oc)
        );
        assert!(!allowed_when_woken("noosphere_noosphere_finding", oc));
        assert!(!allowed_when_woken("bash", oc) && !allowed_when_woken("edit", oc));
        assert!(!allowed_when_woken("Read", oc));
        std::thread::sleep(std::time::Duration::from_millis(2));
        mark_turn(&session);
        assert!(!woken_turn(&session));
        remove_state(&wake_file(&session));
        remove_state(&turn_file(&session));
    }

    #[test]
    fn state_is_kept_only_in_a_folder_of_the_users_own() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile_dir().join("runtime");
        // One the user owns that others could write is tightened and used.
        std::fs::create_dir_all(tmp.join("own")).unwrap();
        std::fs::set_permissions(tmp.join("own"), std::fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(runtime_dir_in(tmp.join("own")), Some(tmp.join("own")));
        let mode = std::fs::metadata(tmp.join("own/sessions"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
        // A symlink planted in its place is not, nor are the files behind it.
        std::os::unix::fs::symlink(tmp.join("own"), tmp.join("planted")).unwrap();
        assert_eq!(runtime_dir_in(tmp.join("planted")), None);
        // Nor is a folder another user owns (`/` is root's).
        use std::os::unix::fs::MetadataExt;
        let uid = |p: &str| std::fs::metadata(p).unwrap().uid();
        if uid("/") != std::fs::metadata(&tmp).unwrap().uid() {
            assert_eq!(runtime_dir_in(PathBuf::from("/")), None);
        }
        // A planted `sessions` symlink inside an own folder is refused too.
        std::fs::create_dir_all(tmp.join("inner")).unwrap();
        std::os::unix::fs::symlink(tmp.join("own/sessions"), tmp.join("inner/sessions")).unwrap();
        assert_eq!(runtime_dir_in(tmp.join("inner")), None);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn ps_output_is_read_on_linux_and_macos() {
        assert_eq!(parse_ps("  412 codex\n"), Some((412, "codex".into())));
        assert_eq!(
            parse_ps(" 412 /opt/homebrew/bin/codex\n"),
            Some((412, "codex".into()))
        );
        assert_eq!(parse_ps(""), None);
    }

    #[test]
    fn a_child_finds_its_ancestor_and_is_gone_once_killed() {
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let me = std::process::id();
        let (parent, name) = process_info(child.id()).unwrap();
        assert_eq!((parent, name.as_str()), (me, "sleep"));
        // This test binary is `noosphere-<hash>`.
        assert_eq!(ancestor_named(child.id(), "noosphere"), Some(me));
        assert_eq!(ancestor_named(child.id(), "no-such-program"), None);
        assert!(alive(child.id()));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!alive(child.id()));
    }

    fn tempfile_dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("noosphere-hook-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}
