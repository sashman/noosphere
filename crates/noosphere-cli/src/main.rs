//! The `noosphere` command: runs the node, inspects the mesh, and acts as
//! the Claude Code hooks.

mod ambassador;
mod beads;
mod browser;
mod cert;
mod console;
#[cfg(test)]
mod docs;
mod enroll;
mod factory;
mod health;
mod hook;
mod hosted;
mod observe;
mod rig;
mod scim;
mod signin;
mod trace;
mod upgrade;

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use noosphere_client::{Connection, ProjectConfig, call, connect_anon, format, socket_for};
use noosphere_core::{CategoryId, Intent, MessageId, PartialConfig, Recipient};
use noosphere_node::{IdentitySource, Node, NodeKey, TrustFile, TrustList, serve, serve_links};
use noosphere_transport::tcp::TcpAcceptor;
use noosphere_transport::unix::UnixAcceptor;
use noosphere_transport::{Request, Response};

#[derive(Parser)]
#[command(
    name = "noosphere",
    version,
    about = "A mesh where software factories talk before they build."
)]
struct Cli {
    /// The node's socket. Defaults to the project's setting, then
    /// $NOOSPHERE_SOCKET, then $XDG_RUNTIME_DIR/noosphere/node.sock.
    #[arg(long, global = true)]
    socket: Option<PathBuf>,
    /// Folder to look for .noosphere.json in (and above). Defaults to the
    /// current folder.
    #[arg(long, global = true)]
    project: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

/// Linking this node to nodes on other machines.
#[derive(clap::Args, Clone, Debug)]
struct LinkArgs {
    /// This node's name among linked nodes. Defaults to the host name.
    #[arg(long, env = "NOOSPHERE_NAME")]
    name: Option<String>,
    /// Where to listen for links from other nodes, as host:port. Use an
    /// address only trusted machines reach, such as a Tailscale address.
    #[arg(long, env = "NOOSPHERE_LISTEN")]
    listen: Option<String>,
    /// Where other nodes can reach the link listener, if not --listen.
    /// Shown in their logs and journals; they do not dial it.
    #[arg(long, env = "NOOSPHERE_ADVERTISE")]
    advertise: Option<String>,
    /// A node to link to, as host:port. Repeat for more. Links are
    /// encrypted and carry requests both ways, so a node that cannot be
    /// reached (no --listen) is still a full member through its --peer.
    #[arg(long = "peer", env = "NOOSPHERE_PEERS", value_delimiter = ',')]
    peers: Vec<String>,
    /// The person this node belongs to. Its participants are known on
    /// other machines as person/node/participant. Defaults to $USER.
    #[arg(long, env = "NOOSPHERE_PERSON")]
    person: Option<String>,
    /// This node's key pair, made on first use. Defaults to
    /// ~/.config/noosphere/node-key.
    #[arg(long, env = "NOOSPHERE_KEY_FILE")]
    key_file: Option<PathBuf>,
    /// Where the node keeps what it writes: the message store, journal,
    /// relay log, cursors, certificates, key changes, remembered
    /// participants, and on an org node the audit journal and SCIM state.
    /// Defaults to next to the key, so the key can be read-only (a
    /// Kubernetes Secret) and this a volume.
    #[arg(long, env = "NOOSPHERE_STATE_DIR")]
    state_dir: Option<PathBuf>,
    /// The trusted nodes: one `<public key> <person> <node name>` per line,
    /// as `noosphere identity` prints them. Required with --listen or
    /// --peer. Defaults to ~/.config/noosphere/trusted-nodes.
    #[arg(long, env = "NOOSPHERE_TRUST")]
    trust: Option<PathBuf>,
    /// How often to read the trust list again, in seconds, so adding,
    /// replacing or removing a node's line takes effect without a restart:
    /// links whose key is no longer listed close at once. 0 reads it only
    /// at start.
    #[arg(long, default_value_t = 5, env = "NOOSPHERE_RELOAD_TRUST_EVERY")]
    reload_trust_every: u64,
    /// Take another node's new key when it is signed by the key trusted for
    /// it now (`noosphere identity --rotate` on that node). Kept next to the
    /// trust list, in `<trust list>.changes`. Off, a new key must be put in
    /// the trust list by hand.
    #[arg(
        long,
        value_enum,
        default_value = "on",
        env = "NOOSPHERE_TAKE_KEY_CHANGES"
    )]
    take_key_changes: Switch,
    /// Where trust comes from. `file`: the trust list names every trusted
    /// key. `idp`: a node is trusted while it holds a certificate signed by
    /// the organisation's key (`--org-ca`), issued at sign-in
    /// (`noosphere enroll`) or by `noosphere cert issue`; a trust list,
    /// if present, still counts and comes first.
    #[arg(
        long,
        value_enum,
        default_value = "file",
        env = "NOOSPHERE_TRUST_SOURCE"
    )]
    trust_source: TrustSource,
    /// The organisation's signing keys, one public key per line, for
    /// `--trust-source idp`. Defaults to ~/.config/noosphere/org-ca.
    #[arg(long, env = "NOOSPHERE_ORG_CA")]
    org_ca: Option<PathBuf>,
    /// This node's certificate, for `--trust-source idp`. Defaults to next
    /// to the key, as node-key.cert.
    #[arg(long, env = "NOOSPHERE_CERT")]
    cert: Option<PathBuf>,
    /// Revocations to take and pass on, as `noosphere cert revoke` writes
    /// them, read again at each trust reload. For the org node.
    #[arg(long, env = "NOOSPHERE_REVOCATIONS")]
    revocations: Option<PathBuf>,
    /// Enroll nodes whose person signs in with the organisation's identity
    /// provider: a JSON file naming the provider, the client, the group
    /// that may enroll and the signing key (docs/guides/org/sign-in.md). Org nodes
    /// only.
    #[arg(long, env = "NOOSPHERE_ENROLL")]
    enroll: Option<PathBuf>,
    /// Run as an org node: pass on what linked nodes send to the other
    /// linked nodes, so each person's node need only link here.
    #[arg(long, env = "NOOSPHERE_HUB")]
    hub: bool,
    /// How long to keep what this node passes on, in hours, so linked
    /// nodes that were away get it when they link again.
    #[arg(long, default_value_t = 24, env = "NOOSPHERE_HOLD_HOURS")]
    hold_hours: u64,
    /// How often, in seconds, to write a `caught-up` journal entry for a
    /// linked node while what it offers stays the same. A change is
    /// written at once.
    #[arg(long, default_value_t = 60, env = "NOOSPHERE_CAUGHT_UP_EVERY")]
    caught_up_every: u64,
    /// The most entries to keep of what this node passes on, however
    /// recent. Kept on disk next to the node key.
    #[arg(long, default_value_t = noosphere_node::DEFAULT_LOG_MAX, env = "NOOSPHERE_LOG_MAX")]
    log_max: usize,
}

/// The node's journal (DESIGN.md, Observability).
#[derive(clap::Args, Clone, Debug)]
struct JournalArgs {
    /// Keep a journal of what happens around each message: who was checked
    /// and how they scored, what was passed on, fetched and collected. No
    /// message text goes in it. Kept next to the node key.
    #[arg(long, value_enum, default_value = "on", env = "NOOSPHERE_JOURNAL")]
    journal: Switch,
    /// How many days the journal keeps.
    #[arg(long, default_value_t = noosphere_node::DEFAULT_JOURNAL_DAYS, env = "NOOSPHERE_JOURNAL_DAYS")]
    journal_days: u64,
    /// What this node tells an org node it is linked to, from its journal:
    /// `counts` (no message ids, no text), `conversations` (and a line per
    /// plan with its id and how it ended) or `off`.
    #[arg(long, value_enum, default_value = "counts", env = "NOOSPHERE_REPORT")]
    report: Report,
    /// Seconds between reports.
    #[arg(long, default_value_t = noosphere_node::DEFAULT_REPORT_EVERY.as_secs(), env = "NOOSPHERE_REPORT_EVERY")]
    report_every: u64,
    /// Remember who has joined, next to the node key, so after a restart
    /// they are on the mesh again without each running `noosphere join`.
    /// `noosphere leave` takes a project off.
    #[arg(
        long,
        value_enum,
        default_value = "on",
        env = "NOOSPHERE_REMEMBER_PARTICIPANTS"
    )]
    remember_participants: Switch,
}

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum Report {
    Off,
    Counts,
    Conversations,
}

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum LogFormat {
    Text,
    Json,
}

/// How `noosphere node` runs, apart from its links and journal.
struct NodeRun<'a> {
    org: Option<&'a std::path::Path>,
    health: Option<&'a str>,
    log_format: LogFormat,
    wait_for_lock: bool,
}

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum TrustSource {
    File,
    Idp,
}

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum Switch {
    On,
    Off,
}

fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("noosphere")
}

impl LinkArgs {
    fn node_name(&self) -> String {
        self.name.clone().unwrap_or_else(noosphere_node::host_name)
    }
    fn person(&self) -> String {
        self.person
            .clone()
            .unwrap_or_else(noosphere_node::user_name)
    }
    /// Refuses a person or node name that trust lists would refuse, so
    /// `identity` never prints a line that breaks the list it is pasted
    /// into.
    fn check_names(&self) -> Result<()> {
        let names = [
            ("person", self.person(), "--person"),
            ("node name", self.node_name(), "--name"),
        ];
        for (what, name, flag) in names {
            if !noosphere_node::valid_name(&name) {
                bail!(
                    "{what} {name:?} cannot be used: {}; pass {flag} to choose another",
                    noosphere_node::NAME_RULE
                );
            }
        }
        Ok(())
    }
    /// When the person was made from a `$USER` that had to change, says so.
    fn person_note(&self) -> Option<String> {
        if self.person.is_some() {
            return None;
        }
        let (person, user) = noosphere_node::user_name_guess();
        user.map(|user| {
            format!("person {person:?} (from $USER {user:?}); pass --person to choose another")
        })
    }
    fn key_path(&self) -> PathBuf {
        self.key_file
            .clone()
            .unwrap_or_else(|| config_dir().join("node-key"))
    }
    fn org_ca_path(&self) -> PathBuf {
        self.org_ca
            .clone()
            .unwrap_or_else(|| config_dir().join("org-ca"))
    }
    fn cert_path(&self) -> PathBuf {
        self.cert.clone().unwrap_or_else(|| self.state_path("cert"))
    }
    /// A file the node writes, named after its key: next to the key, or in
    /// --state-dir.
    fn state_path(&self, extension: &str) -> PathBuf {
        let key = self.key_path();
        match &self.state_dir {
            Some(dir) => dir
                .join(key.file_name().unwrap_or("node-key".as_ref()))
                .with_extension(extension),
            None => key.with_extension(extension),
        }
    }
    /// Where key changes taken from other nodes are kept: next to the
    /// trust list, or in --state-dir.
    fn trust_changes_path(&self) -> PathBuf {
        let trust = self.trust_path();
        let mut name = trust
            .file_name()
            .unwrap_or("trusted-nodes".as_ref())
            .to_owned();
        name.push(".changes");
        match &self.state_dir {
            Some(dir) => dir.join(name),
            None => trust.with_file_name(name),
        }
    }
    fn trust_path(&self) -> PathBuf {
        self.trust
            .clone()
            .unwrap_or_else(|| config_dir().join("trusted-nodes"))
    }
    /// Where `noosphere identity --rotate` records this node's key changes.
    fn key_changes_path(&self) -> PathBuf {
        self.state_path("key-changes.jsonl")
    }
}

#[derive(Subcommand)]
enum TrustCommand {
    /// Reads a trust list as a node does, and exits non-zero if a node would
    /// refuse it: a line that is not `<public key> <person> <node name>
    /// [org]`, a name the rules refuse, or a node name listed twice. Node
    /// names must be unique across the whole list, even for different
    /// people. A running node keeps its old list while the file is refused.
    Check {
        /// The list. Defaults to ~/.config/noosphere/trusted-nodes.
        file: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum Command {
    /// Runs the node in the foreground.
    Node {
        /// JSON file with the organisation layer of settings.
        #[arg(long, env = "NOOSPHERE_ORG")]
        org: Option<PathBuf>,
        /// Serve health checks over HTTP on this address, as host:port:
        /// `/livez` answers while the process runs, `/readyz` once the
        /// node listens. For Kubernetes probes. Off unless given.
        #[arg(long, env = "NOOSPHERE_HEALTH")]
        health: Option<String>,
        /// How the node logs, to stderr: `text`, or `json` (one object a
        /// line) for a log collector.
        #[arg(long, value_enum, default_value = "text", env = "NOOSPHERE_LOG_FORMAT")]
        log_format: LogFormat,
        /// When another node already runs on this key's state, wait for it
        /// to stop instead of refusing to start. For a container platform
        /// that may start the new copy before the old one has stopped.
        #[arg(long, env = "NOOSPHERE_WAIT_FOR_LOCK")]
        wait_for_lock: bool,
        #[command(flatten)]
        links: LinkArgs,
        #[command(flatten)]
        journal: JournalArgs,
    },
    /// Prints this node's line for other nodes' trust lists, making its
    /// key pair if it has none yet.
    Identity {
        #[command(flatten)]
        links: LinkArgs,
        /// Replace this node's key pair with a new one, and sign a record
        /// with the old key saying so. Nodes that trust the old key take the
        /// new one when this node next links to them, or to an org node that
        /// took it. Restart the node afterwards.
        #[arg(long)]
        rotate: bool,
    },
    /// Gets this node a certificate from its org node, by its person
    /// signing in with the organisation's identity provider. Saved where
    /// --cert points; restart the node afterwards.
    Enroll {
        #[command(flatten)]
        links: LinkArgs,
        #[command(flatten)]
        args: enroll::Args,
    },
    /// Node certificates: the organisation's word that a key is a node of
    /// one of its people or teams (`--trust-source idp`).
    Cert {
        #[command(subcommand)]
        command: cert::Command,
    },
    /// Trust lists. `check` reads one as a node would, so a list can be
    /// checked before it is deployed.
    Trust {
        #[command(subcommand)]
        command: TrustCommand,
    },
    /// Checks an A2A Agent Card: whether it is signed, by which node, and
    /// whether that node is in the trust list. Takes the card's URL, a
    /// site (its /.well-known/agent-card.json is read), or a file.
    Card {
        source: String,
        /// The trusted nodes. Defaults to ~/.config/noosphere/trusted-nodes.
        #[arg(long)]
        trust: Option<PathBuf>,
    },
    /// Checks the node is running.
    Ping,
    /// Installs the latest release (or --version) over this program, after
    /// checking it as install.sh does, then restarts the running node on
    /// it and names other Noosphere processes still on the old one.
    Upgrade(upgrade::Args),
    /// Takes this project's participant off the mesh until it joins again
    /// (any hook, tool or command in the project joins it). The node also
    /// forgets it, so a restart does not bring it back.
    Leave,
    /// Lists participants on the mesh.
    Participants {
        #[arg(long)]
        json: bool,
    },
    /// Shows what happened to one conversation, as this node's journal
    /// recorded it: who was checked and how they scored, where it was
    /// passed on, who fetched the plan, who collected it and who answered.
    /// Takes the id of any message in the conversation.
    Trace {
        id: String,
        #[arg(long)]
        json: bool,
    },
    /// Serves the console: a page on this machine showing what the node
    /// recorded, live. Read-only. Prints the page's address, with a token
    /// that changes each run; requests without it are refused.
    Console {
        /// Port to listen on, on 127.0.0.1. 0 picks a free one. Not with
        /// --sign-in, whose settings file says where to listen.
        #[arg(long, default_value_t = 0, conflicts_with = "sign_in")]
        port: u16,
        /// Open the page in the browser. Not with --sign-in.
        #[arg(long, conflicts_with = "sign_in")]
        open: bool,
        /// On an org node: serve the console to the people the
        /// organisation's sign-in admits, per this settings file
        /// (docs/guides/org/console.md), instead of on this
        /// machine with a token.
        #[arg(long, value_name = "FILE")]
        sign_in: Option<PathBuf>,
    },
    /// Lists recent messages, newest first.
    Messages {
        #[arg(long)]
        category: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Joins the mesh as this project's participant and shows the settings
    /// in force, with the layer each came from.
    Join,
    /// Publishes an intent as this project's participant.
    Intent {
        summary: String,
        #[arg(long = "path")]
        paths: Vec<String>,
        /// File holding the plan text.
        #[arg(long)]
        plan_file: Option<PathBuf>,
        /// A term naming what the plan builds, calls or changes; repeat for
        /// more. Made from the plan when none are given.
        #[arg(long = "topic")]
        topics: Vec<String>,
    },
    /// Collects messages held for this project's participant.
    Inbox {
        /// Seconds to wait for something to arrive.
        #[arg(long, default_value_t = 0)]
        wait: u64,
        /// Only replies to this message.
        #[arg(long)]
        reply_to: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Shows this project's purpose and where it comes from. With
    /// `purpose-from: agent`, `--refresh` works it out again now with a
    /// headless run (the ambassador's engine, reading what the read rules
    /// show), keeps it, and joins with it; the ambassador does this by
    /// itself as the project changes.
    Purpose {
        /// Work it out again now, even if it is fresh.
        #[arg(long)]
        refresh: bool,
    },
    /// Answers the mesh for this project in the background: judges each
    /// intent and ask with a headless Claude Code run, replies, and leaves
    /// notes for the human's session. Runs until stopped.
    Ambassador,
    /// Speaks for an OpenRig rig: raises new work and mesh messages with
    /// the rig's ambassador seat as work items, and holds new work while
    /// the seat asks the mesh. Needs an "openrig" section in
    /// .noosphere.json. Runs until stopped.
    Rig,
    /// Speaks for a project whose work is kept in Beads: polls `bd` for new
    /// issues, raises each new piece of work with the ambassador as an issue
    /// assigned to it, and holds the work on it. Needs a "beads" section in
    /// .noosphere.json. Runs until stopped.
    Beads,
    /// Speaks for repositories as a GitHub App: receives its webhooks,
    /// tells the mesh when an agent is given an issue or opens a pull
    /// request, and posts what comes back on the issue. Holds only if asked,
    /// with a check run. Needs a "github" section in .noosphere.json and the
    /// webhook secret in $NOOSPHERE_GITHUB_WEBHOOK_SECRET. Runs until
    /// stopped.
    Github,
    /// Speaks for a Linear workspace as an agent: receives its webhooks,
    /// tells the mesh when an issue is delegated to an agent, and posts what
    /// comes back on the issue or in Noosphere's own agent session. Holds
    /// only if asked, by moving the issue to a state. Needs a "linear"
    /// section in .noosphere.json, the token in $NOOSPHERE_LINEAR_TOKEN and
    /// the webhook secret in $NOOSPHERE_LINEAR_WEBHOOK_SECRET. Runs until
    /// stopped.
    Linear,
    /// Speaks for an organization's Devin sessions: polls Devin's API, tells
    /// the mesh about each new session, and sends what comes back into the
    /// session as a message while it is working. Never holds. Needs a
    /// "devin" section in .noosphere.json, a service user's key in
    /// $NOOSPHERE_DEVIN_TOKEN and the organization in devin.org or
    /// $NOOSPHERE_DEVIN_ORG. Runs until stopped.
    Devin,
    /// Receives this factory's telemetry (OpenTelemetry over OTLP/HTTP as
    /// JSON, and CloudEvents) and tells the node every few minutes which
    /// repository and folders the factory was seen working in, so other
    /// factories' intents that touch them reach it. Settings in an
    /// "observe" section of .noosphere.json. Runs until stopped.
    Observe,
    /// Answers a framework's check before a tool call: reads one JSON
    /// request on stdin (`{"tool", "args"}`, or `{"op": "answer",
    /// "findings", "approved"}`) and prints the answer. What the shims in
    /// integrations/ call. See docs/guides/connect/gate.md.
    Gate,
    /// Runs as a Claude Code or Codex hook. Reads the hook input on stdin.
    Hook {
        #[arg(value_enum)]
        event: hook::Event,
        /// The coding agent running the hook.
        #[arg(long, value_enum, default_value = "claude")]
        agent: hook::Agent,
    },
}

impl Cli {
    fn project(&self) -> Result<ProjectConfig> {
        self.project_found().map(|(_, cfg)| cfg)
    }

    /// The project's config and the file it came from.
    fn project_found(&self) -> Result<(PathBuf, ProjectConfig)> {
        let dir = match &self.project {
            Some(p) => p.clone(),
            None => std::env::current_dir()?,
        };
        let (file, mut cfg) = ProjectConfig::find(&dir)?;
        if let Some(s) = &self.socket {
            cfg.socket = Some(s.clone());
        }
        Ok((file, cfg))
    }

    fn socket(&self) -> PathBuf {
        self.socket
            .clone()
            .unwrap_or_else(|| socket_for(self.project().ok().as_ref()))
    }
}

/// What linked nodes offered this node that it has not taken yet, for a
/// person to act on before it is dropped, and a trust list that no longer
/// reads. None when neither, or the node is older than `waiting`.
async fn waiting_note(
    c: &mut noosphere_transport::Client<tokio::net::UnixStream>,
) -> Option<String> {
    let Ok(Response::Waiting { items, trust }) = call(c, Request::Waiting).await else {
        return None;
    };
    let now = noosphere_client::now_ms();
    let mut out = trust
        .map(|t| format_trust_problem(&t, now))
        .unwrap_or_default();
    out.push_str(&format_waiting(&items, now).unwrap_or_default());
    (!out.is_empty()).then_some(out)
}

fn format_trust_problem(t: &noosphere_transport::protocol::TrustProblem, now: u64) -> String {
    let mins = now.saturating_sub(t.since_ms) / 60_000;
    let since = if mins == 0 {
        "just now".to_owned()
    } else {
        format!("for {mins} min")
    };
    format!(
        "Trust list not read ({since}): {}.\n\
         The node keeps the list it had, so no line added since is taken until the file reads.\n\
         `noosphere trust check <file>` checks it.\n",
        t.error
    )
}

fn format_waiting(
    items: &[noosphere_transport::protocol::WaitingItem],
    now: u64,
) -> Option<String> {
    if items.is_empty() {
        return None;
    }
    let mut out = String::new();
    for w in items {
        let mins = w.drop_at_ms.saturating_sub(now).div_ceil(60_000);
        out.push_str(&format!(
            "Waiting: {} from {} (node {}, via {}): {}; dropped in {mins} min.\n",
            w.id, w.from, w.origin, w.via, w.reason
        ));
    }
    let mut untrusted: Vec<&str> = items
        .iter()
        .filter(|w| w.untrusted)
        .map(|w| w.origin.as_str())
        .collect();
    untrusted.dedup();
    if !untrusted.is_empty() {
        out.push_str(&format!(
            "To take {}, add {}'s line (`noosphere identity` on it prints it) to this node's trust list.\n",
            if items.len() == 1 { "it" } else { "them" },
            untrusted.join("'s and ")
        ));
    }
    Some(out)
}

fn ago(ms: u64) -> String {
    let s = noosphere_client::now_ms().saturating_sub(ms) / 1_000;
    match s {
        0..60 => format!("{s}s ago"),
        60..3_600 => format!("{}m ago", s / 60),
        _ => format!("{}h ago", s / 3_600),
    }
}

/// Exits quietly when stdout is closed early, as in `noosphere join | head`,
/// instead of panicking with "failed printing to stdout: Broken pipe".
fn quiet_on_broken_pipe() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload();
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or("");
        if message.starts_with("failed printing to stdout") && message.contains("Broken pipe") {
            std::process::exit(0);
        }
        default(info);
    }));
}

#[tokio::main]
async fn main() -> Result<()> {
    quiet_on_broken_pipe();
    let cli = Cli::parse();
    // What Noosphere writes (messages, journals, keys, tokens) is its owner's
    // alone. `upgrade` installs programs for others to run, so it is left be.
    if !matches!(cli.command, Command::Upgrade(_)) {
        noosphere_transport::private::keep_new_files_private();
    }
    match &cli.command {
        Command::Hook { event, agent } => return hook::run(*event, *agent).await,
        Command::Node {
            org,
            health,
            log_format,
            wait_for_lock,
            links,
            journal,
        } => {
            return run_node(
                cli.socket(),
                NodeRun {
                    org: org.as_deref(),
                    health: health.as_deref(),
                    log_format: *log_format,
                    wait_for_lock: *wait_for_lock,
                },
                links.clone(),
                journal.clone(),
            )
            .await;
        }
        Command::Trace { id, json } => return trace::run(cli.socket(), id, *json).await,
        Command::Console {
            port,
            open,
            sign_in,
        } => {
            return console::run(cli.socket(), *port, *open, sign_in.clone()).await;
        }
        Command::Ambassador => return run_ambassador(&cli).await,
        Command::Purpose { refresh } => return run_purpose(&cli, *refresh).await,
        Command::Rig => {
            let (file, project) = cli.project_found()?;
            return rig::run(file, project).await;
        }
        Command::Beads => {
            let (file, project) = cli.project_found()?;
            return beads::run(file, project).await;
        }
        Command::Gate => {
            let (_, project) = cli.project_found()?;
            let mut s = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut s)?;
            let ask: noosphere_client::gate::Ask =
                serde_json::from_str(&s).context("the request is not a gate request")?;
            println!("{}", noosphere_client::gate::handle(&project, &ask).await);
            return Ok(());
        }
        Command::Enroll { links, args } => {
            links.check_names()?;
            let key_path = links.key_path();
            let key = NodeKey::load_or_create(&key_path)
                .with_context(|| format!("reading {}", key_path.display()))?;
            let cert_path = links.cert_path();
            let cert = enroll::run(
                args,
                enroll::Enrollee {
                    key: &key,
                    node: links.node_name(),
                    org_ca: links.org_ca_path(),
                    cert_path: cert_path.clone(),
                    refresh_path: links.state_path("refresh-token"),
                    record_path: links.state_path("enroll.json"),
                },
            )
            .await?;
            eprintln!("Saved the certificate in {}.", cert_path.display());
            println!("{}", cert::describe(&cert, &links.org_ca_path()));
            if args.renew {
                eprintln!(
                    "Renewed. The org node passes it on to every node; this node sends it from its next restart."
                );
            } else {
                eprintln!(
                    "Run the node with --trust-source idp (restart it if it runs) to link with it."
                );
            }
            return Ok(());
        }
        Command::Cert { command } => {
            return cert::run(command, config_dir().join("org-ca"));
        }
        Command::Trust {
            command: TrustCommand::Check { file },
        } => {
            let path = file
                .clone()
                .unwrap_or_else(|| config_dir().join("trusted-nodes"));
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            let list = noosphere_node::TrustList::parse(&text, path.display().to_string())
                .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
            println!("{}: {} nodes; a node takes it.", path.display(), list.len());
            return Ok(());
        }
        Command::Card { source, trust } => {
            let card = read_card(source).await?;
            let trust_path = trust
                .clone()
                .unwrap_or_else(|| config_dir().join("trusted-nodes"));
            let list = match TrustList::load(&trust_path) {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("{e}; checking the signature only");
                    TrustList::default()
                }
            };
            let (trusted, report) = card_report(&card, &list);
            println!("{report}");
            if !trusted {
                std::process::exit(1);
            }
            return Ok(());
        }
        Command::Github => {
            let (file, project) = cli.project_found()?;
            return hosted::github(file, project).await;
        }
        Command::Observe => {
            let (file, project) = cli.project_found()?;
            return observe::run(file, project).await;
        }
        Command::Linear => {
            let (file, project) = cli.project_found()?;
            return hosted::linear(file, project).await;
        }
        Command::Devin => {
            let (file, project) = cli.project_found()?;
            return hosted::devin(file, project).await;
        }
        Command::Upgrade(args) => {
            return upgrade::run(args, cli.socket()).await;
        }
        Command::Identity { links, rotate } => {
            links.check_names()?;
            if let Some(note) = links.person_note() {
                eprintln!("{note}");
            }
            let path = links.key_path();
            if *rotate && !path.exists() {
                bail!("{} holds no key to replace", path.display());
            }
            let mut key = NodeKey::load_or_create(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            if *rotate {
                let at = noosphere_client::now_ms() / 1000;
                let (next, change) = key.rotate(&links.node_name(), at);
                // The new key first, then the record, then the swap: a
                // record never names a key that was not kept.
                let mut pending = path.as_os_str().to_owned();
                pending.push(".new");
                let pending = PathBuf::from(pending);
                next.save(&pending)
                    .with_context(|| format!("writing {}", pending.display()))?;
                let changes = links.key_changes_path();
                noosphere_node::identity::append_key_change(&changes, &change)
                    .with_context(|| format!("writing {}", changes.display()))?;
                std::fs::rename(&pending, &path)
                    .with_context(|| format!("replacing {}", path.display()))?;
                eprintln!(
                    "Replaced the key in {}; the change is recorded in {}.\n\
                     Restart the node. Nodes that trust the old key take the new one when it links;\n\
                     the new line for trust lists is:",
                    path.display(),
                    changes.display()
                );
                key = next;
            }
            let org = if links.hub { " org" } else { "" };
            let line = format!(
                "{} {} {}{org}",
                key.public(),
                links.person(),
                links.node_name()
            );
            noosphere_node::TrustList::parse(&line, "this line").map_err(anyhow::Error::msg)?;
            println!("{line}");
            return Ok(());
        }
        _ => {}
    }

    match &cli.command {
        Command::Ping => {
            let mut c = connect_anon(cli.socket()).await?;
            if let Response::Pong { version, release } = call(&mut c, Request::Ping).await? {
                let release = release
                    .map(|r| format!("noosphere {r}, "))
                    .unwrap_or_default();
                println!(
                    "node is running at {} ({release}protocol {version})",
                    cli.socket().display()
                );
            }
        }
        Command::Participants { json } => {
            let mut c = connect_anon(cli.socket()).await?;
            if let Response::Participants { items } = call(&mut c, Request::Participants).await? {
                if !*json && let Some(note) = waiting_note(&mut c).await {
                    eprint!("{note}");
                }
                if *json {
                    println!("{}", serde_json::to_string_pretty(&items)?);
                } else if items.is_empty() {
                    println!("No participants.");
                } else {
                    let id_w = items.iter().map(|p| p.id.as_str().len()).max().unwrap_or(0);
                    let name_w = items
                        .iter()
                        .map(|p| p.presence.name.chars().count())
                        .max()
                        .unwrap_or(0);
                    let node_w = items
                        .iter()
                        .map(|p| p.node.as_deref().unwrap_or("here").len())
                        .max()
                        .unwrap_or(0);
                    for p in items {
                        println!(
                            "{:<id_w$}  {:<name_w$}  {:<node_w$}  joined {:<9} {} held",
                            p.id.as_str(),
                            p.presence.name,
                            p.node.as_deref().unwrap_or("here"),
                            ago(p.joined_at_ms),
                            p.held
                        );
                        if let Some(h) = &p.presence.harness {
                            println!("{:<id_w$}  {}", "", h.describe());
                        }
                    }
                }
            }
        }
        Command::Messages {
            category,
            limit,
            json,
        } => {
            let category = category.as_deref().map(CategoryId::new).transpose()?;
            let mut c = connect_anon(cli.socket()).await?;
            if let Response::Messages { items } = call(
                &mut c,
                Request::Messages {
                    category,
                    limit: Some(*limit),
                },
            )
            .await?
            {
                if *json {
                    println!("{}", serde_json::to_string_pretty(&items)?);
                } else if items.is_empty() {
                    println!("No messages.");
                } else {
                    for l in items {
                        let e = &l.envelope;
                        let to = match &e.to {
                            Recipient::Mesh => "mesh".to_owned(),
                            Recipient::Participant(p) => p.to_string(),
                        };
                        let seen = format::seen(&l);
                        println!(
                            "{:<16} {:<9} {:<10} {} -> {}{}: {}",
                            e.id,
                            ago(e.sent_at_ms),
                            e.category,
                            e.from,
                            to,
                            if seen.is_empty() {
                                String::new()
                            } else {
                                format!(" ({seen})")
                            },
                            format::gist(e)
                        );
                    }
                }
            }
        }
        Command::Join => {
            let project = cli.project()?;
            let mut conn = Connection::open(&project).await?;
            let resolved = conn.join(&project).await?;
            println!("Joined as {}.", project.participant);
            let settings = serde_json::to_value(&resolved.config)?;
            for (key, layer) in &resolved.origins {
                let value = match &settings[key] {
                    serde_json::Value::Number(n) if n.is_f64() => {
                        format!("{:.2}", n.as_f64().unwrap_or_default())
                    }
                    v => v.to_string(),
                };
                println!(
                    "  {key:<36} {value:<32} from {}",
                    serde_json::to_value(layer)?.as_str().unwrap_or("?")
                );
            }
            if !resolved.config.participate {
                println!(
                    "Not opted in: set \"settings\": {{\"participate\": true}} in .noosphere.json to send and receive."
                );
            }
        }
        Command::Leave => {
            let project = cli.project()?;
            let mut c = connect_anon(cli.socket()).await?;
            match call(
                &mut c,
                Request::Leave {
                    participant: project.participant.clone(),
                },
            )
            .await
            {
                Ok(Response::Left) => println!("{} left the mesh.", project.participant),
                Err(e) if e.code() == Some(noosphere_transport::protocol::ErrorCode::NotJoined) => {
                    println!("{} was not on the mesh.", project.participant)
                }
                Ok(other) => bail!("unexpected answer {other:?}"),
                Err(e) => return Err(e.into()),
            }
        }
        Command::Intent {
            summary,
            paths,
            plan_file,
            topics,
        } => {
            let project = cli.project()?;
            let plan = plan_file
                .as_ref()
                .map(std::fs::read_to_string)
                .transpose()
                .context("reading the plan file")?;
            let mut conn = Connection::open(&project).await?;
            conn.join(&project).await?;
            let topics = match (&plan, topics.is_empty()) {
                (Some(p), true) => {
                    noosphere_client::topics::topics_for(project.topics, summary, p).await
                }
                _ => topics.clone(),
            };
            let intent = Intent {
                summary: summary.clone(),
                repo: project.repo.clone(),
                paths: paths.clone(),
                plan,
                topics,
                ..Default::default()
            };
            let (id, n) = conn.publish(Recipient::Mesh, &intent, vec![], None).await?;
            println!("Published intent {id}; delivered to {n} participant(s).");
        }
        Command::Inbox {
            wait,
            reply_to,
            json,
        } => {
            let project = cli.project()?;
            let reply_to = reply_to.as_deref().map(MessageId::new).transpose()?;
            let mut conn = Connection::open(&project).await?;
            let items = conn.inbox(wait.saturating_mul(1_000), reply_to).await?;
            if !*json
                && let Ok(mut c) = connect_anon(noosphere_client::socket_for(Some(&project))).await
                && let Some(note) = waiting_note(&mut c).await
            {
                eprint!("{note}");
            }
            if *json {
                println!("{}", serde_json::to_string_pretty(&items)?);
            } else if items.is_empty() {
                println!("Nothing held.");
            } else {
                print!("{}", format::for_session(&items));
            }
        }
        Command::Node { .. }
        | Command::Trace { .. }
        | Command::Console { .. }
        | Command::Card { .. }
        | Command::Identity { .. }
        | Command::Cert { .. }
        | Command::Trust { .. }
        | Command::Enroll { .. }
        | Command::Upgrade(_)
        | Command::Hook { .. }
        | Command::Ambassador
        | Command::Purpose { .. }
        | Command::Rig
        | Command::Beads
        | Command::Github
        | Command::Linear
        | Command::Devin
        | Command::Observe
        | Command::Gate => unreachable!(),
    }
    Ok(())
}

/// This node's certificate, checked: it must be for this node's key and
/// name, and signed by the organisation. Without one the node runs, but
/// only nodes that list it in a trust list link to it.
fn own_certificate(
    links: &LinkArgs,
    key: &NodeKey,
    source: &noosphere_node::cert::CertTrust,
) -> Result<Option<noosphere_node::cert::NodeCert>> {
    let path = links.cert_path();
    if !path.exists() {
        tracing::warn!(
            cert = %path.display(),
            "this node has no certificate: `noosphere enroll` gets one; until then only nodes that list it in a trust list link to it"
        );
        return Ok(None);
    }
    let cert = noosphere_node::cert::read_cert(&path).map_err(anyhow::Error::msg)?;
    if cert.key != key.public() {
        bail!(
            "{} is for another key; this node's key is {}",
            path.display(),
            key.public()
        );
    }
    if cert.node != links.node_name() {
        bail!(
            "{} is for node {}, but this node is called {}",
            path.display(),
            cert.node,
            links.node_name()
        );
    }
    match source.take_certificate(&cert) {
        noosphere_node::cert::CertOutcome::Refused(e) => {
            tracing::warn!(cert = %path.display(), error = %e, "this node's certificate is not valid: `noosphere enroll` gets a new one");
            Ok(None)
        }
        _ => Ok(Some(cert)),
    }
}

/// Reads an A2A card from a URL, a site, or a file.
async fn read_card(source: &str) -> Result<serde_json::Value> {
    let text = if source.starts_with("http://") || source.starts_with("https://") {
        let url = if source.trim_end_matches('/').ends_with(".json") {
            source.to_owned()
        } else {
            format!(
                "{}/.well-known/agent-card.json",
                source.trim_end_matches('/')
            )
        };
        reqwest::get(&url)
            .await
            .and_then(reqwest::Response::error_for_status)
            .with_context(|| format!("fetching {url}"))?
            .text()
            .await?
    } else {
        std::fs::read_to_string(source).with_context(|| format!("reading {source}"))?
    };
    serde_json::from_str(&text).context("the card is not JSON")
}

/// What a card's signatures say, and whether a trusted node signed it for
/// the participant its Noosphere extension names.
fn card_report(card: &serde_json::Value, trust: &TrustList) -> (bool, String) {
    let name = card["name"].as_str().unwrap_or("(no name)");
    let signers = noosphere_node::card_signers(card);
    let params = noosphere_core::card::extension_params(card);
    let says = |f: &str| params.and_then(|p| p[f].as_str()).map(str::to_owned);
    let mut out = format!("Card: {name}");
    if let Some(p) = says("participant") {
        out.push_str(&format!("\nNoosphere participant: {p}"));
    } else {
        out.push_str("\nNo Noosphere extension: not a Noosphere participant's card.");
    }
    if card["signatures"].as_array().is_none_or(Vec::is_empty) {
        out.push_str("\nNot signed.");
        return (false, out);
    }
    if signers.is_empty() {
        out.push_str("\nSigned, but no signature holds for this card as it reads now (or none is a node's EdDSA signature).");
        return (false, out);
    }
    let mut trusted = false;
    for key in &signers {
        match trust.by_key(key) {
            Some(id) => {
                out.push_str(&format!(
                    "\nSigned by node {} ({}), which the trust list has.",
                    id.node, id.person
                ));
                let named = id.prefix();
                match says("participant") {
                    Some(p) if p.starts_with(&named) && says("key").as_deref() == Some(key) => {
                        trusted = true;
                    }
                    Some(p) => out.push_str(&format!(
                        "\nBut the card names {p}, not a participant of {}: do not trust it.",
                        named.trim_end_matches('/')
                    )),
                    None => {}
                }
            }
            None => out.push_str(&format!(
                "\nSigned by key {key}, which is not in the trust list."
            )),
        }
    }
    if trusted {
        out.push_str("\nTrusted.");
    }
    (trusted, out)
}

/// Resolves when the process is asked to stop: Ctrl-C, SIGTERM, or SIGHUP
/// (sent when its terminal or pane closes).
fn stopped() -> Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate())?;
    let mut hup = signal(SignalKind::hangup())?;
    Ok(async move {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
            _ = hup.recv() => {}
        }
    })
}

async fn run_purpose(cli: &Cli, refresh: bool) -> Result<()> {
    let dir = match &cli.project {
        Some(p) => p.clone(),
        None => std::env::current_dir()?,
    };
    let (path, mut project) = ProjectConfig::find(&dir)?;
    if let Some(s) = &cli.socket {
        project.socket = Some(s.clone());
    }
    let root = ambassador::project_root(&path);
    let mut conn = Connection::open(&project).await?;
    let resolved = conn.join(&project).await?;
    let config = &resolved.config;
    let kept = noosphere_client::purpose::Kept::load(&root);
    let agent = config.purpose_from == noosphere_core::PurposeFrom::Agent;
    if refresh {
        if !agent {
            bail!(
                "purpose-from is `file`: the purpose is the one in {}. Set \"purpose-from\": \"agent\" in its settings to have an agent keep it",
                path.display()
            );
        }
        let judge = ambassador::AgentJudge::new(project.ambassador.clone(), root.clone());
        ambassador::Judge::take_settings(&judge, config);
        eprintln!(
            "working out the purpose with `{}`…",
            project.ambassador.command()
        );
        if let Some(k) = judge
            .refresh_purpose(&project, config.purpose_refresh_hours, true)
            .await?
        {
            conn.join(&project).await?;
            println!(
                "{}\n(worked out now; kept in {})",
                k.purpose,
                noosphere_client::purpose::path(&root).display()
            );
        }
        return Ok(());
    }
    match (agent, kept) {
        (true, Some(k)) => println!(
            "{}\n(from an agent, {}; refreshed when older than {} h and the project has changed)",
            k.purpose,
            ago(k.at_ms),
            config.purpose_refresh_hours
        ),
        (true, None) => println!(
            "{}\n(purpose-from is `agent`, but no agent has worked it out yet: run `noosphere purpose --refresh`, or start `noosphere ambassador`)",
            project.purpose.as_deref().unwrap_or("(none)")
        ),
        (false, _) => println!(
            "{}\n(from {})",
            project.purpose.as_deref().unwrap_or("(none)"),
            path.display()
        ),
    }
    Ok(())
}

async fn run_ambassador(cli: &Cli) -> Result<()> {
    let dir = match &cli.project {
        Some(p) => p.clone(),
        None => std::env::current_dir()?,
    };
    let (path, mut project) = ProjectConfig::find(&dir)?;
    if let Some(s) = &cli.socket {
        project.socket = Some(s.clone());
    }
    let root = ambassador::project_root(&path);
    let a = &project.ambassador;
    println!(
        "Noosphere ambassador for `{}` in {}\n  judges with `{}`{}, at most {} at a time, {} s each; replies are {}",
        project.participant,
        root.display(),
        a.command(),
        a.model().map(|m| format!(" ({m})")).unwrap_or_default(),
        a.max_concurrent.max(1),
        a.timeout_secs,
        if a.send_replies {
            "sent"
        } else {
            "drafted for the human"
        }
    );
    let judge = std::sync::Arc::new(ambassador::AgentJudge::new(
        project.ambassador.clone(),
        root,
    ));
    tokio::select! {
        r = ambassador::run(project, judge) => r,
        _ = stopped()? => Ok(()),
    }
}

/// Takes the state folder's lock, so two nodes never write the same files;
/// waits for it, logging now and then, if asked to.
async fn lock_state(
    path: &std::path::Path,
    wait: bool,
) -> Result<noosphere_transport::lock::StateLock> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("making {}", dir.display()))?;
    }
    let mut waited = 0u64;
    loop {
        if let Some(lock) = noosphere_transport::lock::try_lock(path)
            .with_context(|| format!("locking {}", path.display()))?
        {
            if waited > 0 {
                tracing::info!(waited_secs = waited, "the other node stopped; starting");
            }
            return Ok(lock);
        }
        if !wait {
            bail!(
                "another node is running on this key's state ({} is locked); stop it first, or pass --wait-for-lock",
                path.display()
            );
        }
        if waited.is_multiple_of(10) {
            tracing::info!(lock = %path.display(), "another node is running on this key's state; waiting for it to stop");
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        waited += 1;
    }
}

async fn run_node(
    socket: PathBuf,
    run: NodeRun<'_>,
    links: LinkArgs,
    journal: JournalArgs,
) -> Result<()> {
    let org = run.org;
    let logs = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "noosphere=info,noosphere_node=info".into()),
        );
    match run.log_format {
        LogFormat::Text => logs.init(),
        LogFormat::Json => logs.json().flatten_event(true).init(),
    }
    if let Some(note) = links.person_note() {
        tracing::warn!("{note}");
    }
    if let Err(e) = links.check_names() {
        // Linked nodes find each other by these names in trust lists and
        // certificates, which refuse them; a node on its own only shows them.
        if links.listen.is_some() || !links.peers.is_empty() {
            return Err(e);
        }
        tracing::warn!("{e:#}");
    }
    let health = match run.health {
        Some(addr) => Some(health::Health::serve(addr).await?),
        None => None,
    };
    if let Some(dir) = &links.state_dir {
        std::fs::create_dir_all(dir).with_context(|| format!("making {}", dir.display()))?;
    }
    let _lock = lock_state(&links.state_path("lock"), run.wait_for_lock).await?;
    // Read now: once `noosphere upgrade` replaces the file, this process's
    // own path names the old one, which is gone.
    let program = std::env::current_exe().context("finding this program's path")?;
    let org_layer: PartialConfig = match org {
        Some(p) => serde_json::from_str(
            &std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?,
        )
        .with_context(|| format!("{} is not a valid settings layer", p.display()))?,
        None => PartialConfig::default(),
    };
    let linking = links.listen.is_some() || !links.peers.is_empty();
    let mut enroller_here: Option<(std::sync::Arc<enroll::OidcEnroller>, PathBuf)> = None;
    let mut builder = Node::builder()
        .org_layer(org_layer)
        .name(links.node_name())
        .person(links.person())
        .hub(links.hub)
        .hold(std::time::Duration::from_secs(links.hold_hours * 3600))
        .caught_up_every(std::time::Duration::from_secs(links.caught_up_every))
        .log_max(links.log_max);
    if linking {
        let key_path = links.key_path();
        let key = NodeKey::load_or_create(&key_path)
            .with_context(|| format!("reading {}", key_path.display()))?;
        let trust_path = links.trust_path();
        let mut own_cert = None;
        let trust: std::sync::Arc<dyn IdentitySource> = match links.trust_source {
            TrustSource::File => {
                let trust = TrustFile::open_with_changes(&trust_path, links.trust_changes_path())
                    .map_err(anyhow::Error::msg)?;
                if trust.is_empty() {
                    bail!("{} lists no trusted nodes", trust_path.display());
                }
                std::sync::Arc::new(trust)
            }
            TrustSource::Idp => {
                let overrides = if trust_path.exists() {
                    Some(
                        TrustFile::open_with_changes(&trust_path, links.trust_changes_path())
                            .map_err(anyhow::Error::msg)?,
                    )
                } else {
                    None
                };
                let mut source = noosphere_node::cert::CertTrust::open(
                    &links.org_ca_path(),
                    Some(links.state_path("certs.jsonl")),
                    overrides,
                )
                .map_err(anyhow::Error::msg)?;
                if let Some(path) = &links.revocations {
                    source = source.with_revocations_file(path.clone());
                }
                own_cert = own_certificate(&links, &key, &source)?;
                std::sync::Arc::new(source)
            }
        };
        tracing::info!(key = %key.public(), trust = %trust.describe(), "identity");
        let marked = trust
            .by_name(&links.node_name())
            .is_some_and(|(_, id)| id.org);
        if links.hub && !marked {
            tracing::warn!(
                "{} is not marked `org` in its trust list or certificate; other nodes will not give it what is addressed to others' participants",
                links.node_name(),
            );
        }
        if let Some(cert) = &own_cert {
            // Other nodes name this node's participants after its
            // certificate, so it does too.
            let person = noosphere_node::cert::identity_of(cert).person;
            if links.person.as_ref().is_some_and(|p| p != &person) {
                tracing::warn!(%person, "--person differs from the certificate; using the certificate's");
            }
            builder = builder.person(person);
        }
        // Next to the key, or in --state-dir: how far this node got in each linked node's log.
        let cursors = links.state_path("cursors.json");
        if let Some(path) = &links.enroll {
            let dir = path.parent().unwrap_or(std::path::Path::new("."));
            let written = links.state_dir.as_deref().unwrap_or(dir);
            let people = enroll::People::open(written.join("people.json"))?;
            let enroller = std::sync::Arc::new(
                enroll::OidcEnroller::from_file(path)?.with_people(std::sync::Arc::new(people)),
            );
            if !links.hub {
                tracing::warn!("--enroll without --hub: people usually enroll with their org node");
            }
            builder = builder.enroller(enroller.clone());
            if let Some(audit) = enroller.config().audit_path(written) {
                builder = builder.audit(
                    noosphere_node::audit::Audit::open_split(&audit, enroller.config().audit_split)
                        .with_context(|| format!("opening {}", audit.display()))?,
                );
                tracing::info!(path = %audit.display(), "audit journal");
            }
            enroller_here = Some((enroller, path.clone()));
        }
        builder = builder
            .key(key)
            .trust(trust)
            .own_cert(own_cert)
            .own_key_changes(noosphere_node::identity::read_key_changes(
                &links.key_changes_path(),
            ))
            .take_key_changes(links.take_key_changes == Switch::On)
            .cursor_file(cursors)
            .log_file(links.state_path("relay-log.jsonl"))
            // What passed through and who collected it, so a restart
            // neither takes a message in again nor delivers it twice.
            .store(Box::new(noosphere_node::store::FileStore::open(
                links.state_path("messages.jsonl"),
                noosphere_node::store::DEFAULT_STORE_MAX,
            )));
    } else if links.key_path().exists() {
        // Not linking, but the node has a key (`noosphere identity` made
        // one): it signs its participants' A2A cards with it.
        let key_path = links.key_path();
        let key = NodeKey::load_or_create(&key_path)
            .with_context(|| format!("reading {}", key_path.display()))?;
        builder = builder.key(key);
    }
    if let Some(addr) = links.advertise.as_ref().or(links.listen.as_ref()) {
        builder = builder.advertise(addr.clone());
    }
    builder = builder.journal(match journal.journal {
        Switch::Off => noosphere_node::Journal::off(),
        Switch::On => noosphere_node::Journal::open(
            &links.state_path("journal.jsonl"),
            journal.journal_days.max(1),
            noosphere_client::now_ms(),
        ),
    });
    if journal.remember_participants == Switch::On {
        builder = builder.members_file(links.state_path("members.json"));
    }
    let node = builder.build();
    node.rejoin_saved().await;
    // The provider tells the org node who left, if it is set up to.
    if let Some((enroller, path)) = &enroller_here {
        let dir = path
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default();
        let written = links.state_dir.clone().unwrap_or_else(|| dir.clone());
        scim::serve(
            node.clone(),
            enroller.signer(),
            enroller.people(),
            enroller.config(),
            &dir,
            &written,
        )
        .await?;
    }
    // A node that enrolled renews its certificate before it runs out.
    if linking && links.trust_source == TrustSource::Idp && node.own_cert().is_some() {
        let key_path = links.key_path();
        let record_path = links.state_path("enroll.json");
        match std::fs::read_to_string(&record_path)
            .ok()
            .and_then(|t| serde_json::from_str::<enroll::Record>(&t).ok())
        {
            Some(record) => enroll::keep_renewed(
                node.clone(),
                record,
                enroll::Paths {
                    node: links.node_name(),
                    org_ca: links.org_ca_path(),
                    cert_path: links.cert_path(),
                    refresh_path: links.state_path("refresh-token"),
                    record_path,
                    key_path,
                },
            ),
            None => tracing::info!(
                "this node's certificate was not issued by `noosphere enroll`, so it is not renewed"
            ),
        }
    }
    if linking && links.reload_trust_every > 0 {
        node.watch_trust(std::time::Duration::from_secs(links.reload_trust_every));
    }

    let acceptor = UnixAcceptor::bind(&socket)
        .await
        .with_context(|| format!("binding {}", socket.display()))?;
    tracing::info!(socket = %socket.display(), node = node.name(), person = %node.identity().person, hub = links.hub, "node listening");
    let link_listener = match &links.listen {
        Some(addr) => {
            let a = TcpAcceptor::bind(addr)
                .await
                .with_context(|| format!("listening for links on {addr}"))?;
            tracing::info!(addr = %a.local_addr()?, "listening for links");
            Some(a)
        }
        None => None,
    };
    for peer in &links.peers {
        node.link(peer);
    }
    if let Some(h) = &health {
        h.ready();
    }
    node.start_reports(
        match journal.report {
            Report::Off => noosphere_node::ReportLevel::Off,
            Report::Counts => noosphere_node::ReportLevel::Counts,
            Report::Conversations => noosphere_node::ReportLevel::Conversations,
        },
        std::time::Duration::from_secs(journal.report_every.max(10)),
    );
    let links_served = async {
        match link_listener {
            Some(a) => serve_links(node.clone(), a).await,
            None => std::future::pending().await,
        }
    };
    let restart = tokio::select! {
        r = serve(node.clone(), acceptor) => { r?; bail!("node stopped accepting connections") }
        r = links_served => { r?; bail!("node stopped accepting links") }
        _ = stopped()? => false,
        _ = node.restart_requested() => true,
    };
    // The acceptors are dropped with the select: the socket file is
    // removed and the link port is free.
    node.stop_links().await;
    if restart {
        use std::os::unix::process::CommandExt;
        tracing::info!(program = %program.display(), "restarting");
        let e = std::process::Command::new(&program)
            .args(std::env::args_os().skip(1))
            .exec();
        bail!("could not restart from {}: {e}", program.display());
    }
    tracing::info!("stopping");
    Ok(())
}

#[cfg(test)]
mod tests {

    #[test]
    fn what_waits_says_when_it_is_dropped_and_what_to_do() {
        let item = |id: &str, untrusted| noosphere_transport::protocol::WaitingItem {
            id: noosphere_core::MessageId::new(id).unwrap(),
            conversation: noosphere_core::MessageId::new("c1").unwrap(),
            from: noosphere_core::ParticipantId::new("bea/bravo/bob").unwrap(),
            origin: "bravo".into(),
            via: "org".into(),
            reason: "bravo is not a trusted node yet".into(),
            untrusted,
            since_ms: 0,
            drop_at_ms: 600_000,
        };
        assert_eq!(format_waiting(&[], 0), None);
        let note = format_waiting(&[item("m1", true)], 120_000).unwrap();
        assert!(
            note.contains("m1 from bea/bravo/bob (node bravo, via org)"),
            "{note}"
        );
        assert!(note.contains("dropped in 8 min"), "{note}");
        assert!(note.contains("add bravo's line"), "{note}");
        let note = format_waiting(&[item("m1", false)], 0).unwrap();
        assert!(!note.contains("trust list"), "{note}");
    }
    #[test]
    fn cli_reference_is_current() {
        use clap::CommandFactory;
        crate::docs::check_page(
            env!("CARGO_MANIFEST_DIR"),
            "noosphere",
            super::Cli::command(),
        );
    }
    use super::*;

    #[test]
    fn console_sign_in_takes_neither_port_nor_open() {
        for flag in [&["--port", "1"][..], &["--open"][..]] {
            let mut args = vec!["noosphere", "console", "--sign-in", "x"];
            args.extend_from_slice(flag);
            assert!(Cli::try_parse_from(args).is_err(), "{flag:?}");
        }
        assert!(Cli::try_parse_from(["noosphere", "console", "--sign-in", "x"]).is_ok());
        assert!(Cli::try_parse_from(["noosphere", "console", "--port", "1", "--open"]).is_ok());
    }

    fn link_args(args: &[&str]) -> LinkArgs {
        let mut all = vec!["noosphere", "node"];
        all.extend_from_slice(args);
        match Cli::try_parse_from(all).unwrap().command {
            Command::Node { links, .. } => links,
            _ => unreachable!(),
        }
    }

    #[test]
    fn written_files_go_in_the_state_folder_and_the_key_stays_put() {
        let next_to_key = link_args(&["--key-file", "/keys/node-key", "--trust", "/etc/n/trusted"]);
        assert_eq!(
            next_to_key.state_path("journal.jsonl"),
            PathBuf::from("/keys/node-key.journal.jsonl")
        );
        assert_eq!(
            next_to_key.trust_changes_path(),
            PathBuf::from("/etc/n/trusted.changes")
        );
        assert_eq!(
            next_to_key.cert_path(),
            PathBuf::from("/keys/node-key.cert")
        );

        let split = link_args(&[
            "--key-file",
            "/keys/node-key",
            "--trust",
            "/etc/n/trusted",
            "--state-dir",
            "/var/lib/n",
        ]);
        assert_eq!(split.key_path(), PathBuf::from("/keys/node-key"));
        for (ext, want) in [
            ("messages.jsonl", "/var/lib/n/node-key.messages.jsonl"),
            ("journal.jsonl", "/var/lib/n/node-key.journal.jsonl"),
            ("relay-log.jsonl", "/var/lib/n/node-key.relay-log.jsonl"),
            ("enroll.json", "/var/lib/n/node-key.enroll.json"),
        ] {
            assert_eq!(split.state_path(ext), PathBuf::from(want));
        }
        assert_eq!(split.cert_path(), PathBuf::from("/var/lib/n/node-key.cert"));
        assert_eq!(
            split.key_changes_path(),
            PathBuf::from("/var/lib/n/node-key.key-changes.jsonl")
        );
        assert_eq!(
            split.trust_changes_path(),
            PathBuf::from("/var/lib/n/trusted.changes")
        );
    }

    #[test]
    fn node_flags_have_environment_variables() {
        use clap::CommandFactory;
        let cmd = Cli::command();
        let node = cmd.find_subcommand("node").unwrap();
        for arg in node
            .get_arguments()
            .filter(|a| a.get_long().is_some_and(|l| l != "help"))
        {
            if arg.is_global_set() {
                continue;
            }
            let want = format!("NOOSPHERE_{}", arg.get_id().as_str().to_uppercase());
            assert_eq!(
                arg.get_env().map(|e| e.to_string_lossy().into_owned()),
                Some(want),
                "--{} has no environment variable",
                arg.get_long().unwrap()
            );
        }
    }

    #[tokio::test]
    async fn a_second_node_on_one_state_refuses_or_waits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("node-key.lock");
        let first = lock_state(&path, false).await.unwrap();
        let err = lock_state(&path, false).await.unwrap_err().to_string();
        assert!(err.contains("another node is running"), "{err}");
        let waiting = tokio::spawn({
            let path = path.clone();
            async move { lock_state(&path, true).await }
        });
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        assert!(!waiting.is_finished(), "it waits while the first runs");
        drop(first);
        tokio::time::timeout(std::time::Duration::from_secs(5), waiting)
            .await
            .expect("it starts once the first stops")
            .unwrap()
            .unwrap();
    }

    #[test]
    fn a_card_is_trusted_only_when_a_listed_node_signed_it_for_its_own_participant() {
        let key = NodeKey::generate();
        let list = TrustList::parse(&format!("{} sash bravo\n", key.public()), "test").unwrap();
        let mut card = serde_json::json!({"name": "dan", "capabilities": {"extensions": [{
            "uri": noosphere_core::card::A2A_EXTENSION,
            "params": {"participant": "sash/bravo/dan", "key": key.public()}}]}});
        let (ok, report) = card_report(&card, &list);
        assert!(!ok && report.contains("Not signed"), "{report}");
        card["signatures"] = serde_json::json!([key.sign_card(&card, None)]);
        let (ok, report) = card_report(&card, &list);
        assert!(ok, "{report}");
        // Signed for someone else's participant: not trusted.
        let mut other = card.clone();
        other["capabilities"]["extensions"][0]["params"]["participant"] = "eve/laptop/dan".into();
        other["signatures"] = serde_json::json!([key.sign_card(&other, None)]);
        assert!(!card_report(&other, &list).0);
        // Changed after signing.
        card["name"] = "mallory".into();
        assert!(!card_report(&card, &list).0);
        // A node not in the list.
        let (ok, report) = card_report(&other, &TrustList::default());
        assert!(!ok && report.contains("not in the trust list"), "{report}");
    }
}
