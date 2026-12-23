//! The node: holds presence, routes envelopes and keeps a queue of held
//! messages per participant. Storage and the relevance check sit behind
//! traits so that each environment can supply its own.

pub mod audit;
pub mod cert;
pub mod identity;
pub mod journal;
mod link;
pub mod relevance;
pub mod report;
pub mod store;

pub use identity::{IdentitySource, NodeIdentity, NodeKey, TrustFile, TrustList, card_signers};
pub use journal::{DEFAULT_JOURNAL_DAYS, Journal};
pub use link::{
    DEFAULT_LOG_MAX, LinkLimits, MAX_UNLINKED, dial_encrypted, serve_links, serve_links_with,
};
pub use report::{DEFAULT_REPORT_EVERY, ReportLevel};

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use noosphere_core::category::defaults;
use noosphere_core::config::{Layer, Layers, MAX_WAIT_WINDOW_SECS, PartialConfig};
use noosphere_core::{
    Ask, CategoryRegistry, Config, Decision, Envelope, Finding, InFlight, Intent, MessageId,
    ParticipantId, Presence, Receipt, Recipient,
};
use noosphere_transport::protocol::{
    Collected, Delivered, Draft, ErrorCode, Logged, ParticipantInfo, Seat,
};
use noosphere_transport::{Acceptor, Request, Response, ServerConn, TransportError};
use serde_json::json;
use tokio::sync::{Mutex, Notify};

use relevance::{Profile, Relevance, Staged};
use store::{MemoryStore, Store};

/// Most messages held for one participant; the oldest are dropped beyond it.
pub const MAX_HELD: usize = 1_000;
/// How many of a participant's own recent envelopes make up its profile.
const PROFILE_DEPTH: usize = 50;
/// How long an observation of a participant's work counts in its profile.
const OBSERVED_FOR_MS: u64 = 24 * 3_600_000;
const HOUR_MS: u64 = 3_600_000;
/// How long an ambassador counts as present after it last stopped
/// collecting: long enough to cover one slow answer between collections.
pub const AMBASSADOR_GRACE_MS: u64 = 120_000;

/// Supplies the time. Replaceable so tests and other environments can
/// control it.
pub trait Clock: Send + Sync {
    fn now_ms(&self) -> u64;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}

struct Member {
    presence: Presence,
    config: Config,
    /// The layers it joined with, other than the org layer, so a restarted
    /// node can join it again with the org layer it has then.
    layers: Layers,
    joined_at_ms: u64,
    /// What asks for an answer: collected by the ambassador if one is
    /// present, else by the session.
    front: VecDeque<Delivered>,
    /// What is for the human: collected by the session.
    home: VecDeque<Delivered>,
    /// Until when a headless ambassador counts as present.
    ambassador_until_ms: u64,
    /// Times of relevance-checked deliveries in the last hour, for the budget.
    recent_checked: VecDeque<u64>,
}

impl Member {
    fn ambassador_present(&self, now_ms: u64) -> bool {
        now_ms < self.ambassador_until_ms
    }

    fn held(&self) -> usize {
        self.front.len() + self.home.len()
    }
}

/// The intent an envelope withdraws: one marked withdrawn that names, as a
/// `noosphere/intent` ref, an intent its own sender published.
fn withdraws(st: &State, envelope: &Envelope) -> Option<MessageId> {
    if envelope.body.get("progress").and_then(|v| v.as_str()) != Some("withdrawn") {
        return None;
    }
    let refs = envelope.body.get("refs")?.as_array()?;
    refs.iter()
        .filter(|r| r.get("kind").and_then(|k| k.as_str()) == Some("noosphere/intent"))
        .filter_map(|r| MessageId::new(r.get("id")?.as_str()?).ok())
        .find(|id| st.store.get(id).is_some_and(|e| e.from == envelope.from))
}

fn push_capped(q: &mut VecDeque<Delivered>, d: Delivered) {
    if q.len() >= MAX_HELD {
        q.pop_front();
    }
    q.push_back(d);
}

/// Takes the items `reply_to` selects (all of them when it is `None`).
fn take(q: &mut VecDeque<Delivered>, reply_to: Option<&MessageId>) -> Vec<Delivered> {
    match reply_to {
        None => q.drain(..).collect(),
        Some(id) => {
            let (hit, keep): (VecDeque<_>, VecDeque<_>) = q
                .drain(..)
                .partition(|d| d.envelope.in_reply_to.as_ref() == Some(id));
            *q = keep;
            hit.into()
        }
    }
}

/// What the members file keeps of each participant.
#[derive(serde::Serialize, serde::Deserialize)]
struct SavedMember {
    presence: Presence,
    layers: Layers,
}

pub(crate) struct State {
    members: BTreeMap<ParticipantId, Member>,
    /// What passed through, and who collected it.
    store: Box<dyn Store>,
    /// Envelopes from other machines addressed to participants of this
    /// node that have not joined yet, with when they came: delivered when
    /// they join, while the node still holds them.
    unclaimed: VecDeque<(u64, Envelope)>,
    /// Everyone who has joined since the node started.
    ever_joined: BTreeSet<ParticipantId>,
}

/// How a node is put together.
pub struct NodeBuilder {
    org: PartialConfig,
    registry: CategoryRegistry,
    relevance: Arc<dyn Relevance>,
    store: Box<dyn Store>,
    clock: Arc<dyn Clock>,
    name: String,
    person: String,
    key: Option<NodeKey>,
    trust: Option<Arc<dyn IdentitySource>>,
    own_changes: Vec<identity::KeyChange>,
    take_key_changes: bool,
    own_cert: Option<cert::NodeCert>,
    enroller: Option<Arc<dyn cert::Enroller>>,
    hub: bool,
    advertise: Option<String>,
    poll_every: Duration,
    caught_up_every: Duration,
    relay_timeout: Duration,
    hold: Duration,
    cursor_file: Option<std::path::PathBuf>,
    log_file: Option<std::path::PathBuf>,
    members_file: Option<std::path::PathBuf>,
    log_max: usize,
    journal: Journal,
    audit: audit::Audit,
}

/// This build's release, such as `0.3.0`.
pub const RELEASE: &str = env!("CARGO_PKG_VERSION");

/// How long a node keeps what it passes on, for linked nodes that were
/// away, unless told otherwise.
pub const DEFAULT_HOLD: Duration = Duration::from_secs(24 * 3600);

/// The person running this process, for a node that is not told.
pub fn user_name() -> String {
    user_name_guess().0
}

/// [`user_name`], and the `$USER` it came from when that had to be changed
/// to make a name trust lists take, so the person can be told.
pub fn user_name_guess() -> (String, Option<String>) {
    let raw = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_default();
    let name = person_from_user(&raw);
    let changed = (!raw.is_empty() && name != raw).then_some(raw);
    (name, changed)
}

/// A person name from a login name: the part before any `@`, without the
/// characters trust lists refuse, at most 48 long. `ann.lee@acme.com`
/// gives `ann.lee`.
pub fn person_from_user(user: &str) -> String {
    let local = user.split('@').next().unwrap_or_default();
    let mut name: String = local
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c))
        .collect();
    name.truncate(48);
    if name.is_empty() {
        "someone".into()
    } else {
        name
    }
}

/// Whether a person or node name is one trust lists and certificates take.
pub fn valid_name(name: &str) -> bool {
    identity::valid_name(name)
}

/// What [`valid_name`] allows, for messages that refuse a name.
pub const NAME_RULE: &str =
    "person and node names may use ASCII letters, digits, '-', '_' and '.', up to 48 characters";

/// The name of the machine, for a node that is not given one.
pub fn host_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .or_else(|| std::env::var("HOSTNAME").ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "node".into())
}

impl Default for NodeBuilder {
    fn default() -> Self {
        Self {
            org: PartialConfig::default(),
            registry: CategoryRegistry::with_defaults(),
            relevance: Arc::new(Staged::default()),
            store: Box::new(MemoryStore::default()),
            clock: Arc::new(SystemClock),
            name: host_name(),
            person: user_name(),
            key: None,
            trust: None,
            own_changes: Vec::new(),
            take_key_changes: true,
            own_cert: None,
            enroller: None,
            hub: false,
            advertise: None,
            poll_every: Duration::from_secs(5),
            caught_up_every: link::DEFAULT_CAUGHT_UP_EVERY,
            relay_timeout: Duration::from_secs(3),
            hold: DEFAULT_HOLD,
            cursor_file: None,
            log_file: None,
            members_file: None,
            log_max: link::DEFAULT_LOG_MAX,
            journal: Journal::default(),
            audit: audit::Audit::off(),
        }
    }
}

impl NodeBuilder {
    /// The organisation layer, applied to every participant that joins.
    pub fn org_layer(mut self, org: PartialConfig) -> Self {
        self.org = org;
        self
    }
    pub fn registry(mut self, registry: CategoryRegistry) -> Self {
        self.registry = registry;
        self
    }
    pub fn relevance(mut self, relevance: Arc<dyn Relevance>) -> Self {
        self.relevance = relevance;
        self
    }
    pub fn store(mut self, store: Box<dyn Store>) -> Self {
        self.store = store;
        self
    }
    pub fn clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }
    /// The node's name, unique among linked nodes. Defaults to the host name.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }
    /// The person this node belongs to. Its participants are known on
    /// other machines as `person/node/id`. Defaults to the user name.
    pub fn person(mut self, person: impl Into<String>) -> Self {
        self.person = person.into();
        self
    }
    /// This node's key pair. Without one, and an identity source, the node
    /// takes no links.
    pub fn key(mut self, key: NodeKey) -> Self {
        self.key = Some(key);
        self
    }
    /// Which other nodes this node trusts, and whose they are.
    pub fn trust(mut self, source: Arc<dyn IdentitySource>) -> Self {
        self.trust = Some(source);
        self
    }
    /// The changes of this node's own key, oldest first, as
    /// `noosphere identity --rotate` records them. Shown to each node it
    /// links with, so nodes that trust an earlier key take the current one.
    pub fn own_key_changes(mut self, changes: Vec<identity::KeyChange>) -> Self {
        self.own_changes = changes;
        self
    }
    /// Whether to take other nodes' key changes, signed by a key this node
    /// trusts for them. On by default; off, a changed key must be put in
    /// the trust list by hand.
    pub fn take_key_changes(mut self, take: bool) -> Self {
        self.take_key_changes = take;
        self
    }
    /// Appends enrollments and revocations to an audit journal; none by
    /// default.
    pub fn audit(mut self, audit: audit::Audit) -> Self {
        self.audit = audit;
        self
    }
    /// This node's certificate from its organisation (`noosphere enroll`),
    /// shown to each node it links with, so nodes that trust the
    /// organisation's key trust this one.
    pub fn own_cert(mut self, cert: Option<cert::NodeCert>) -> Self {
        self.own_cert = cert;
        self
    }
    /// Enrolls nodes: answers `enroll` on the link listener with a
    /// certificate when the sign-in token checks out.
    pub fn enroller(mut self, enroller: Arc<dyn cert::Enroller>) -> Self {
        self.enroller = Some(enroller);
        self
    }
    /// Makes this an org node: it also passes on what linked nodes send it
    /// to its other links, so people's nodes need only link to it.
    pub fn hub(mut self, hub: bool) -> Self {
        self.hub = hub;
        self
    }
    /// How long publishing waits for each linked node to answer.
    pub fn relay_timeout(mut self, within: Duration) -> Self {
        self.relay_timeout = within;
        self
    }
    /// Where peers can reach this node's link listener, sent when linking
    /// so their logs and journals can show it. Nothing dials it.
    pub fn advertise(mut self, addr: impl Into<String>) -> Self {
        self.advertise = Some(addr.into());
        self
    }
    /// How long to keep what this node passes on, so linked nodes that were
    /// away get it when they link again. Also the most a node that links
    /// for the first time gets.
    pub fn hold(mut self, hold: Duration) -> Self {
        self.hold = hold;
        self
    }
    /// Where to remember how far this node got in each linked node's log,
    /// so a restart does not deliver the same envelopes again.
    pub fn cursor_file(mut self, path: impl Into<std::path::PathBuf>) -> Self {
        self.cursor_file = Some(path.into());
        self
    }
    /// Where to keep what this node passes on, so a restart does not lose
    /// it. Without one the log is in memory only.
    pub fn log_file(mut self, path: impl Into<std::path::PathBuf>) -> Self {
        self.log_file = Some(path.into());
        self
    }
    /// Where to remember who has joined, so a restarted node takes them
    /// back without each joining again ([`Node::rejoin_saved`]). Without
    /// one, a restart forgets them.
    pub fn members_file(mut self, path: impl Into<std::path::PathBuf>) -> Self {
        self.members_file = Some(path.into());
        self
    }
    /// The most entries the relay log keeps, however recent.
    pub fn log_max(mut self, max: usize) -> Self {
        self.log_max = max;
        self
    }
    /// Where the node writes what happens around its messages. Defaults to
    /// a journal in memory for seven days; [`Journal::off`] keeps none.
    pub fn journal(mut self, journal: Journal) -> Self {
        self.journal = journal;
        self
    }
    /// How often to refresh each peer's participants.
    pub fn poll_every(mut self, every: Duration) -> Self {
        self.poll_every = every;
        self
    }
    /// How often a `caught-up` journal entry is written for a linked node
    /// while what it offers stays the same. A change is written at once.
    pub fn caught_up_every(mut self, every: Duration) -> Self {
        self.caught_up_every = every;
        self
    }
    pub fn build(self) -> Arc<Node> {
        let id_tag: String = self
            .name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .take(24)
            .collect::<String>()
            .trim_matches('-')
            .to_owned();
        Arc::new(Node {
            name: self.name,
            id_tag: if id_tag.is_empty() {
                "node".into()
            } else {
                id_tag
            },
            person: self.person,
            key: self.key,
            trust: self.trust,
            own_changes: self.own_changes,
            take_key_changes: self.take_key_changes,
            own_cert: std::sync::RwLock::new(self.own_cert),
            enroller: self.enroller,
            trust_epoch: tokio::sync::watch::Sender::new(0),
            parked: std::sync::atomic::AtomicUsize::new(0),
            hub: self.hub,
            advertise: self.advertise,
            poll_every: self.poll_every,
            caught_up_every: self.caught_up_every,
            caught_up_last: std::sync::Mutex::new(BTreeMap::new()),
            waiting: std::sync::Mutex::new(BTreeMap::new()),
            trust_problem: std::sync::Mutex::new(None),
            relay_timeout: self.relay_timeout,
            hold: self.hold,
            relay_log: std::sync::Mutex::new(match &self.log_file {
                Some(path) => link::RelayLog::open(
                    path,
                    self.clock.now_ms(),
                    self.hold.as_millis() as u64,
                    self.log_max,
                ),
                None => link::RelayLog::new(self.log_max),
            }),
            cursors: std::sync::Mutex::new(
                self.cursor_file
                    .as_deref()
                    .map(link::load_cursors)
                    .unwrap_or_default(),
            ),
            cursor_file: self.cursor_file,
            catch_up_held: std::sync::Mutex::new(BTreeMap::new()),
            members_file: self
                .members_file
                .inspect(|p| noosphere_transport::private::make_private(p)),
            members_saved: std::sync::Mutex::new(String::new()),
            peers: std::sync::Mutex::new(Vec::new()),
            links_stopped: std::sync::atomic::AtomicBool::new(false),
            older_seen: std::sync::Mutex::new(BTreeSet::new()),
            restart: Notify::new(),
            org: self.org,
            registry: self.registry,
            relevance: self.relevance,
            clock: self.clock,
            state: Mutex::new(State {
                members: BTreeMap::new(),
                store: self.store,
                unclaimed: VecDeque::new(),
                ever_joined: BTreeSet::new(),
            }),
            arrived: Notify::new(),
            seq: AtomicU64::new(0),
            journal: self.journal,
            audit: self.audit,
        })
    }
}

pub struct Node {
    name: String,
    /// The name as it can appear in a message id.
    id_tag: String,
    person: String,
    key: Option<NodeKey>,
    trust: Option<Arc<dyn IdentitySource>>,
    own_changes: Vec<identity::KeyChange>,
    take_key_changes: bool,
    own_cert: std::sync::RwLock<Option<cert::NodeCert>>,
    enroller: Option<Arc<dyn cert::Enroller>>,
    /// Counts changes to who is trusted, so refused links waiting on it
    /// can be told.
    trust_epoch: tokio::sync::watch::Sender<u64>,
    /// Refused link connections held open to tell their node when the
    /// trust list changes.
    parked: std::sync::atomic::AtomicUsize,
    hub: bool,
    advertise: Option<String>,
    poll_every: Duration,
    caught_up_every: Duration,
    relay_timeout: Duration,
    hold: Duration,
    /// What this node passes on to other nodes, for those that were away.
    relay_log: std::sync::Mutex<link::RelayLog>,
    /// How far this node got in each linked node's log, by node name.
    cursors: std::sync::Mutex<BTreeMap<String, noosphere_transport::protocol::Cursor>>,
    cursor_file: Option<std::path::PathBuf>,
    /// For each linked node whose catch-up is held back by an envelope
    /// this node cannot take yet: the cursor it is held at, and since when.
    catch_up_held:
        std::sync::Mutex<BTreeMap<String, (Option<noosphere_transport::protocol::Cursor>, u64)>>,
    /// The last `caught-up` entry written for each linked node: offered,
    /// taken, waiting, and when.
    caught_up_last: std::sync::Mutex<BTreeMap<String, ([usize; 3], u64)>>,
    /// What each linked node offered that this node has not taken yet.
    waiting: std::sync::Mutex<BTreeMap<String, Vec<noosphere_transport::protocol::WaitingItem>>>,
    /// Why the trust list's file last failed to read again, while it still
    /// does.
    trust_problem: std::sync::Mutex<Option<noosphere_transport::protocol::TrustProblem>>,
    members_file: Option<std::path::PathBuf>,
    /// What was last written to the members file, so an unchanged join
    /// does not write it again.
    members_saved: std::sync::Mutex<String>,
    peers: std::sync::Mutex<Vec<Arc<link::Peer>>>,
    /// Set by `stop_links`: no more dialling.
    links_stopped: std::sync::atomic::AtomicBool,
    /// Older nodes that tried to link, each warned about once.
    older_seen: std::sync::Mutex<BTreeSet<String>>,
    /// Woken by a `restart` request.
    restart: Notify,
    org: PartialConfig,
    registry: CategoryRegistry,
    relevance: Arc<dyn Relevance>,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
    /// Woken whenever something is held for anyone.
    arrived: Notify,
    seq: AtomicU64,
    journal: Journal,
    audit: audit::Audit,
}

/// How one participant fared in the relevance check, for the journal.
#[derive(Debug, Clone)]
pub(crate) struct Check {
    to: ParticipantId,
    score: Option<f32>,
    threshold: f32,
    reasons: Vec<String>,
    /// `delivered`, `below`, `excluded` (a rule of theirs left it out) or
    /// `over-budget`.
    outcome: &'static str,
}

impl Check {
    fn json(&self) -> serde_json::Value {
        let mut v = json!({
            "to": self.to,
            "threshold": self.threshold,
            "outcome": self.outcome,
        });
        if let Some(s) = self.score {
            v["score"] = json!((s * 100.0).round() / 100.0);
        }
        if !self.reasons.is_empty() {
            v["reasons"] = json!(self.reasons);
        }
        v
    }
}

/// The message an envelope follows on from: the one it replies to, or the
/// intent it withdraws or updates.
pub(crate) fn parent(e: &Envelope) -> Option<MessageId> {
    e.in_reply_to.clone().or_else(|| {
        e.body
            .get("refs")?
            .as_array()?
            .iter()
            .filter(|r| r.get("kind").and_then(|k| k.as_str()) == Some("noosphere/intent"))
            .find_map(|r| MessageId::new(r.get("id")?.as_str()?).ok())
    })
}

/// The conversation an envelope belongs to: the id of the message it
/// started with, found by following replies back as far as the store goes.
pub(crate) fn conversation_of(st: &State, e: &Envelope) -> MessageId {
    let mut id = e.id.clone();
    let mut up = parent(e);
    for _ in 0..32 {
        let Some(p) = up else { break };
        up = st.store.get(&p).and_then(|e| parent(&e));
        id = p;
    }
    id
}

/// Checks that a body of a default category has the expected shape.
pub(crate) fn check_body(
    category: &noosphere_core::CategoryId,
    body: &serde_json::Value,
) -> Result<(), String> {
    fn parse<T: serde::de::DeserializeOwned>(v: &serde_json::Value) -> Result<(), String> {
        serde_json::from_value::<T>(v.clone())
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    match category.as_str() {
        defaults::INTENT => parse::<Intent>(body),
        defaults::IN_FLIGHT => parse::<InFlight>(body),
        defaults::DECISION => parse::<Decision>(body),
        defaults::ASK => parse::<Ask>(body),
        defaults::FINDING => parse::<Finding>(body),
        defaults::PRESENCE => parse::<Presence>(body),
        defaults::RECEIPT => parse::<Receipt>(body),
        defaults::REPORT => report::check_report(body).map(|_| ()),
        _ => Ok(()),
    }
}

impl Node {
    pub fn builder() -> NodeBuilder {
        NodeBuilder::default()
    }

    /// Resolves when a client asks the node to restart. The program that
    /// runs the node stops it and starts it again; the node itself does
    /// nothing more.
    pub async fn restart_requested(&self) {
        self.restart.notified().await
    }

    /// The node's name among linked nodes.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Who this node is on other machines.
    pub fn identity(&self) -> NodeIdentity {
        NodeIdentity {
            person: self.person.clone(),
            node: self.name.clone(),
            org: self.hub,
        }
    }

    /// Writes a journal entry.
    pub(crate) fn note(&self, kind: &str, conversation: &MessageId, data: serde_json::Value) {
        self.journal
            .record(self.clock.now_ms(), kind, Some(conversation), data);
    }

    /// Writes an entry to the journal and to the audit journal.
    pub fn audit(&self, kind: &str, data: serde_json::Value) {
        self.audit
            .write(self.clock.now_ms(), &self.name, kind, data.clone());
        self.note_node(kind, data);
    }

    /// Writes a journal entry that belongs to no conversation, such as a
    /// link coming up.
    pub(crate) fn note_node(&self, kind: &str, data: serde_json::Value) {
        self.journal.record(self.clock.now_ms(), kind, None, data);
    }

    /// Writes the `checked` entry for an envelope: how each participant
    /// considered here scored, and whether it was delivered. `delivered`
    /// is who actually got it, so one over its hourly budget shows.
    pub(crate) fn note_checks(
        &self,
        conversation: &MessageId,
        envelope: &Envelope,
        mut checks: Vec<Check>,
        delivered: &[ParticipantId],
    ) {
        if !self.journal.is_on() {
            return;
        }
        for c in &mut checks {
            if c.outcome == "delivered" && !delivered.contains(&c.to) {
                c.outcome = "over-budget";
            }
        }
        self.note(
            "checked",
            conversation,
            json!({
                "id": envelope.id,
                "from": envelope.from,
                "category": envelope.category,
                "checks": checks.iter().map(Check::json).collect::<Vec<_>>(),
            }),
        );
    }

    /// Writes what a client reports. The participant must have joined; the
    /// entry says who reported it, and lands in the conversation of the
    /// message it is about.
    async fn client_note(
        &self,
        participant: ParticipantId,
        kind: String,
        about: Option<MessageId>,
        data: serde_json::Value,
    ) -> Response {
        use noosphere_transport::protocol::{NODE_KINDS, NOTE_MAX};
        let named = !kind.is_empty()
            && kind.len() <= 40
            && kind
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !named || NODE_KINDS.contains(&kind.as_str()) {
            return Response::error(
                ErrorCode::BadRequest,
                format!("`{kind}` is not a kind a client may report"),
            );
        }
        let mut data = match data {
            serde_json::Value::Object(m) => m,
            serde_json::Value::Null => serde_json::Map::new(),
            _ => return Response::error(ErrorCode::BadRequest, "a note's data is an object"),
        };
        if serde_json::to_string(&data).map_or(usize::MAX, |s| s.len()) > NOTE_MAX {
            return Response::error(
                ErrorCode::BadRequest,
                format!("a note's data is at most {NOTE_MAX} bytes"),
            );
        }
        let conversation = {
            let st = self.state.lock().await;
            if !st.members.contains_key(&participant) {
                return not_joined(&participant);
            }
            about.as_ref().map(|id| match st.store.get(id) {
                Some(e) => conversation_of(&st, &e),
                None => id.clone(),
            })
        };
        data.insert("by".into(), json!(participant));
        if let Some(a) = &about {
            data.insert("id".into(), json!(a));
        }
        let seq = self.journal.record(
            self.clock.now_ms(),
            &kind,
            conversation.as_ref(),
            serde_json::Value::Object(data),
        );
        Response::Noted { seq }
    }

    /// Answers `journal`: waits up to `wait_ms` for an entry after `after`.
    async fn read_journal(
        &self,
        after: Option<u64>,
        wait_ms: u64,
        conversation: Option<MessageId>,
        limit: Option<usize>,
    ) -> Response {
        let wait_ms = wait_ms.min(u64::from(MAX_WAIT_WINDOW_SECS) * 1_000);
        let deadline = tokio::time::Instant::now() + Duration::from_millis(wait_ms);
        let limit = limit
            .unwrap_or(journal::JOURNAL_PAGE)
            .min(journal::JOURNAL_PAGE);
        loop {
            let written = self.journal.written.notified();
            let (items, first, next) = self.journal.read(after, conversation.as_ref(), limit);
            if !items.is_empty() || !self.journal.is_on() || tokio::time::Instant::now() >= deadline
            {
                return Response::Journal {
                    node: self.name.clone(),
                    person: self.person.clone(),
                    org: self.hub,
                    on: self.journal.is_on(),
                    first,
                    next,
                    items,
                };
            }
            // Woken or out of time: either way, look again.
            let _ = tokio::time::timeout_at(deadline, written).await;
        }
    }

    /// Keeps an observation of a participant's work for the relevance
    /// check, without delivering it.
    async fn observe(&self, participant: ParticipantId, mut body: serde_json::Value) -> Response {
        let category =
            noosphere_core::CategoryId::new(defaults::IN_FLIGHT).expect("a valid category");
        let Some(obj) = body.as_object_mut() else {
            return Response::error(
                ErrorCode::BadRequest,
                "an observation must be a JSON object",
            );
        };
        obj.insert("observed".into(), true.into());
        if let Err(e) = check_body(&category, &body) {
            return Response::error(
                ErrorCode::BadRequest,
                format!("an observation is in-flight work: {e}"),
            );
        }
        let now = self.clock.now_ms();
        let mut st = self.state.lock().await;
        match st.members.get(&participant) {
            None => return not_joined(&participant),
            Some(m) if !m.config.participate => {
                return Response::error(
                    ErrorCode::NotParticipating,
                    format!("{participant} has joined but not opted in"),
                );
            }
            Some(_) => {}
        }
        let envelope = Envelope {
            id: self.next_id(now),
            from: participant.clone(),
            to: Recipient::Participant(participant),
            category,
            concerns: vec![],
            in_reply_to: None,
            sent_at_ms: now,
            body,
        };
        let id = envelope.id.clone();
        st.store.append(envelope);
        tracing::info!(%id, "observed");
        Response::Published {
            id,
            delivered_to: 0,
        }
    }

    /// Signs a participant's A2A card after writing in who it is and
    /// which key signs for it.
    async fn sign_card(
        &self,
        participant: ParticipantId,
        mut card: serde_json::Value,
        jku: Option<String>,
    ) -> Response {
        if !self.state.lock().await.members.contains_key(&participant) {
            return not_joined(&participant);
        }
        if !card.is_object() {
            return Response::error(ErrorCode::BadRequest, "a card is a JSON object");
        }
        if let Some(map) = card.as_object_mut() {
            map.remove("signatures");
        }
        let mut params = serde_json::json!({
            "participant": format!("{}{participant}", self.identity().prefix()),
        });
        if let Some(key) = &self.key {
            params["key"] = key.public().into();
        }
        let caps = &mut card["capabilities"];
        if !caps.is_object() {
            *caps = serde_json::json!({});
        }
        let exts = &mut caps["extensions"];
        if !exts.is_array() {
            *exts = serde_json::json!([]);
        }
        let list = exts.as_array_mut().expect("just made an array");
        list.retain(|e| e["uri"] != noosphere_core::card::A2A_EXTENSION);
        list.push(serde_json::json!({
            "uri": noosphere_core::card::A2A_EXTENSION,
            "description": "A Noosphere participant: tell it what you are about to build, and other factories say whether it overlaps, breaks or could reuse their work.",
            "params": params,
        }));
        let Some(key) = &self.key else {
            return Response::Card { card, jwks: None };
        };
        let signature = key.sign_card(&card, jku.as_deref());
        card["signatures"] = serde_json::json!([signature]);
        Response::Card {
            card,
            jwks: Some(key.jwks()),
        }
    }

    /// Ids start with the time, so they sort by it, and end with the node's
    /// name, so linked nodes never hand out the same one.
    fn next_id(&self, now_ms: u64) -> MessageId {
        let n = self.seq.fetch_add(1, Ordering::Relaxed);
        MessageId::new(format!("{now_ms:x}-{n}-{}", self.id_tag)).expect("generated ids are valid")
    }

    /// Handles one request from a participant or tool on this machine.
    /// Never fails: problems become error responses.
    pub async fn handle(self: &Arc<Self>, request: Request) -> Response {
        match request {
            Request::Ping => Response::Pong {
                version: noosphere_transport::PROTOCOL_VERSION,
                release: Some(crate::RELEASE.into()),
            },
            Request::Restart => {
                tracing::info!("asked to restart");
                self.restart.notify_one();
                Response::Restarting {
                    release: RELEASE.into(),
                }
            }
            Request::Join {
                participant,
                presence,
                layers,
            } => self.join(participant, presence, layers).await,
            Request::Leave { participant } => {
                let mut st = self.state.lock().await;
                match st.members.remove(&participant) {
                    Some(_) => {
                        self.save_members(&st);
                        tracing::info!(%participant, "left");
                        Response::Left
                    }
                    None => not_joined(&participant),
                }
            }
            Request::Publish { draft } => self.publish(draft).await,
            Request::Inbox {
                participant,
                wait_ms,
                reply_to,
                seat,
                peek,
            } => self.inbox(participant, wait_ms, reply_to, seat, peek).await,
            Request::Waiting => Response::Waiting {
                items: self
                    .waiting
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .values()
                    .flatten()
                    .cloned()
                    .collect(),
                trust: self
                    .trust_problem
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone(),
            },
            Request::Participants => {
                let now = self.clock.now_ms();
                let st = self.state.lock().await;
                let mut items: Vec<ParticipantInfo> = st
                    .members
                    .iter()
                    .map(|(id, m)| ParticipantInfo {
                        id: id.clone(),
                        presence: m.presence.clone(),
                        joined_at_ms: m.joined_at_ms,
                        held: m.held(),
                        ambassador: m.ambassador_present(now),
                        node: None,
                    })
                    .collect();
                let local: BTreeSet<ParticipantId> = st.members.keys().cloned().collect();
                drop(st);
                items.extend(self.remote_participants(&local));
                Response::Participants { items }
            }
            Request::Hello { .. }
            | Request::KeyChanges { .. }
            | Request::Certificates { .. }
            | Request::Revocations { .. }
            | Request::EnrollInfo
            | Request::Enroll { .. }
            | Request::Link { .. }
            | Request::Relay { .. }
            | Request::Fetch { .. }
            | Request::CatchUp { .. } => Response::error(
                ErrorCode::Unauthorized,
                "links between nodes use the link listener, not the local socket",
            ),
            Request::SignCard {
                participant,
                card,
                jku,
            } => self.sign_card(participant, card, jku).await,
            Request::Observe { participant, body } => self.observe(participant, body).await,
            Request::Note {
                participant,
                kind,
                about,
                data,
            } => self.client_note(participant, kind, about, data).await,
            Request::Journal {
                after,
                wait_ms,
                conversation,
                limit,
            } => self.read_journal(after, wait_ms, conversation, limit).await,
            Request::Messages { category, limit } => {
                let st = self.state.lock().await;
                Response::Messages {
                    items: st
                        .store
                        .recent(category.as_ref(), limit.unwrap_or(50).min(1_000))
                        .into_iter()
                        .map(|envelope| Logged {
                            collected: st.store.collected(&envelope.id),
                            envelope,
                        })
                        .collect(),
                }
            }
            Request::MessagesFor {
                participant,
                category,
                limit,
            } => {
                let st = self.state.lock().await;
                let theirs = |e: &Envelope| {
                    e.from == participant
                        || matches!(&e.to, Recipient::Participant(p) if *p == participant)
                };
                Response::Messages {
                    items: st
                        .store
                        .recent(category.as_ref(), usize::MAX)
                        .into_iter()
                        .filter(theirs)
                        .take(limit.unwrap_or(50).min(1_000))
                        .map(|envelope| Logged {
                            collected: st.store.collected(&envelope.id),
                            envelope,
                        })
                        .collect(),
                }
            }
        }
    }

    async fn join(
        self: &Arc<Self>,
        participant: ParticipantId,
        presence: Presence,
        mut layers: Layers,
    ) -> Response {
        // Other machines know a participant by this node's prefix and its
        // id: refuse an id too long for that, rather than let it go out
        // without the prefix, which every other node would refuse.
        if self.qualify(&participant).is_none() {
            return Response::error(
                ErrorCode::BadRequest,
                format!(
                    "{participant} is too long: other machines name it {}{participant}, over 128 characters; use a shorter id",
                    self.prefix(),
                ),
            );
        }
        let saved = layers.clone();
        layers.set(Layer::Org, self.org.clone());
        let resolved = match layers.resolve() {
            Ok(r) => r,
            Err(e) => return Response::error(ErrorCode::BadRequest, e.to_string()),
        };
        let now = self.clock.now_ms();
        let mut st = self.state.lock().await;
        let config = resolved.config.clone();
        match st.members.get_mut(&participant) {
            Some(m) => {
                // A join from a process that does not know the harness (the
                // CLI, the ambassador) keeps the one the session declared.
                let harness = presence.harness.clone().or(m.presence.harness.take());
                m.presence = Presence {
                    harness,
                    ..presence
                };
                m.config = config;
                m.layers = saved;
            }
            None => {
                st.members.insert(
                    participant.clone(),
                    Member {
                        presence,
                        config,
                        layers: saved,
                        joined_at_ms: now,
                        front: VecDeque::new(),
                        home: VecDeque::new(),
                        ambassador_until_ms: 0,
                        recent_checked: VecDeque::new(),
                    },
                );
            }
        }
        self.save_members(&st);
        let mut claimed = self.claim(&mut st, &participant, now);
        // The first time someone joins since the node started, they are
        // checked against what other machines published before and what
        // they had not collected: a machine that has just started catches
        // up before its sessions join, and a restarted node keeps its store.
        let mut fetching = 0;
        if st.ever_joined.insert(participant.clone()) {
            let (ready, withheld) = self.backlog(&st, &participant, now);
            for (e, d) in ready {
                claimed += self
                    .push_deliveries(&mut st, &e, vec![(participant.clone(), d)], now)
                    .len();
            }
            fetching = withheld.len();
            if fetching > 0 {
                tokio::spawn(
                    self.clone()
                        .deliver_with_plans(participant.clone(), withheld),
                );
            }
        }
        if claimed > 0 {
            self.arrived.notify_waiters();
        }
        tracing::info!(%participant, participate = resolved.config.participate, claimed, fetching, "joined");
        Response::Joined {
            resolved: Box::new(resolved),
        }
    }

    /// Writes who has joined to the members file, if there is one and it
    /// changed. A failure is logged, never fatal.
    fn save_members(&self, st: &State) {
        let Some(path) = &self.members_file else {
            return;
        };
        let saved: BTreeMap<&ParticipantId, SavedMember> = st
            .members
            .iter()
            .map(|(id, m)| {
                (
                    id,
                    SavedMember {
                        presence: m.presence.clone(),
                        layers: m.layers.clone(),
                    },
                )
            })
            .collect();
        let Ok(text) = serde_json::to_string_pretty(&saved) else {
            return;
        };
        let mut last = self.members_saved.lock().unwrap_or_else(|e| e.into_inner());
        if *last == text {
            return;
        }
        let tmp = path.with_extension("tmp");
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|_| noosphere_transport::private::write_private(&tmp, &text))
            .and_then(|_| std::fs::rename(&tmp, path));
        match written {
            Ok(()) => *last = text,
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "could not save who has joined")
            }
        }
    }

    /// Joins again everyone the members file lists, as they last joined,
    /// with the org layer this node has now. How many joined. Call it once,
    /// after building the node; a participant that joins later replaces
    /// what was saved.
    pub async fn rejoin_saved(self: &Arc<Self>) -> usize {
        let Some(path) = &self.members_file else {
            return 0;
        };
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return 0,
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "could not read who had joined");
                return 0;
            }
        };
        let saved: BTreeMap<ParticipantId, SavedMember> = match serde_json::from_str(&text) {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "ignoring an unreadable members file");
                return 0;
            }
        };
        let mut joined = 0;
        for (id, m) in saved {
            if matches!(
                self.join(id.clone(), m.presence, m.layers).await,
                Response::Joined { .. }
            ) {
                joined += 1;
            } else {
                tracing::warn!(participant = %id, "could not join again after the restart");
            }
        }
        if joined > 0 {
            tracing::info!(
                participants = joined,
                "joined again those who had joined before the restart"
            );
        }
        joined
    }

    /// Keeps an envelope from another machine for a participant of this
    /// node that has not joined yet.
    pub(crate) fn park(&self, st: &mut State, envelope: Envelope, now: u64) {
        if st.unclaimed.len() >= MAX_HELD {
            st.unclaimed.pop_front();
        }
        st.unclaimed.push_back((now, envelope));
    }

    /// Delivers what was kept for `who` before they joined, if they take
    /// part. How many were delivered.
    fn claim(&self, st: &mut State, who: &ParticipantId, now: u64) -> usize {
        let hold = self.hold.as_millis() as u64;
        st.unclaimed.retain(|(at, _)| at + hold >= now);
        if !st.members.get(who).is_some_and(|m| m.config.participate) {
            return 0;
        }
        let (mine, rest): (VecDeque<_>, VecDeque<_>) = std::mem::take(&mut st.unclaimed)
            .into_iter()
            .partition(|(_, e)| matches!(&e.to, Recipient::Participant(p) if p == who));
        st.unclaimed = rest;
        let mut n = 0;
        for (_, e) in mine {
            if let Ok(d) = self.plan_deliveries(st, &e, now) {
                n += self.push_deliveries(st, &e, d, now).len();
            }
        }
        n
    }

    /// Envelopes from other machines, still held, that would be delivered
    /// to `who` and that they have not collected or been given already:
    /// those ready to deliver, and intents whose plan must be fetched first.
    #[allow(clippy::type_complexity)]
    fn backlog(
        &self,
        st: &State,
        who: &ParticipantId,
        now: u64,
    ) -> (Vec<(Envelope, Delivered)>, Vec<(Envelope, Delivered)>) {
        let hold = self.hold.as_millis() as u64;
        let queued: BTreeSet<MessageId> = st
            .members
            .get(who)
            .map(|m| {
                m.front
                    .iter()
                    .chain(&m.home)
                    .map(|d| d.envelope.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        let (mut ready, mut withheld) = (Vec::new(), Vec::new());
        for e in st.store.recent(None, 10_000).into_iter().rev() {
            let for_them = match &e.to {
                Recipient::Mesh => true,
                Recipient::Participant(p) => p == who,
            };
            if !for_them
                || self.published_here(&e)
                || e.sent_at_ms + hold < now
                || queued.contains(&e.id)
                || st.store.collected(&e.id).iter().any(|c| &c.by == who)
            {
                continue;
            }
            let Ok(deliveries) = self.plan_deliveries(st, &e, now) else {
                continue;
            };
            let Some((_, d)) = deliveries.into_iter().find(|(p, _)| p == who) else {
                continue;
            };
            if e.body.get("plan_withheld") == Some(&serde_json::Value::Bool(true)) {
                withheld.push((e, d));
            } else {
                ready.push((e, d));
            }
        }
        (ready, withheld)
    }

    /// Fetches each intent's plan from its node, then delivers it to `who`;
    /// without the plan if it cannot be fetched.
    async fn deliver_with_plans(
        self: Arc<Self>,
        who: ParticipantId,
        items: Vec<(Envelope, Delivered)>,
    ) {
        for (e, mut d) in items {
            let origin = e
                .from
                .as_str()
                .split('/')
                .nth(1)
                .unwrap_or_default()
                .to_owned();
            if let Some(full) = self.fetch_plan(&e.id, &origin, "").await {
                d.envelope.body = full.body;
            }
            let now = self.clock.now_ms();
            let mut st = self.state.lock().await;
            let envelope = d.envelope.clone();
            if !self
                .push_deliveries(&mut st, &envelope, vec![(who.clone(), d)], now)
                .is_empty()
            {
                self.arrived.notify_waiters();
            }
        }
    }

    async fn publish(self: &Arc<Self>, draft: Draft) -> Response {
        if draft.category.as_str() == defaults::REPORT {
            return Response::error(
                ErrorCode::BadRequest,
                "reports are sent by the node itself, to its org node",
            );
        }
        if let Err(e) = check_body(&draft.category, &draft.body) {
            return Response::error(
                ErrorCode::BadRequest,
                format!("body does not match category {}: {e}", draft.category),
            );
        }
        let now = self.clock.now_ms();
        let mut st = self.state.lock().await;
        let share = match st.members.get(&draft.from) {
            None => return not_joined(&draft.from),
            Some(m) if !m.config.participate => {
                return Response::error(
                    ErrorCode::NotParticipating,
                    format!(
                        "{} has joined but not opted in; set participate = true",
                        draft.from
                    ),
                );
            }
            Some(m) => m.config.share_plans,
        };

        // Who beyond this node gets it: the peer an addressed participant
        // is reached through, or every linked peer for the mesh. A short id
        // for someone on another machine becomes their full id.
        // Someone on a trusted node that is away (named by full id) is
        // still reachable: every linked node is offered it, an org node
        // holds it, and the node itself gets it when it links again.
        let (to, peers, remote_bound) = match draft.to {
            Recipient::Participant(to) if !st.members.contains_key(&to) => {
                match self.resolve_remote(&to) {
                    Ok((full, p)) => (Recipient::Participant(full), vec![p], true),
                    Err(_) if self.on_trusted_node(&to, None) => {
                        let peers = self.linked_peers();
                        (Recipient::Participant(to), peers, true)
                    }
                    Err(r) => return r,
                }
            }
            to @ Recipient::Participant(_) => (to, vec![], false),
            Recipient::Mesh => (Recipient::Mesh, self.linked_peers(), true),
        };
        let envelope = Envelope {
            id: self.next_id(now),
            from: draft.from,
            to,
            category: draft.category,
            concerns: draft.concerns,
            in_reply_to: draft.in_reply_to,
            sent_at_ms: now,
            body: draft.body,
        };
        let mut checks = Vec::new();
        let delivered = match self
            .plan_deliveries_checked(&st, &envelope, now, &mut checks)
            .map(|d| self.push_deliveries(&mut st, &envelope, d, now))
        {
            Ok(d) => d,
            Err(r) => return r,
        };
        let local = delivered.len();
        let id = envelope.id.clone();
        let conversation = conversation_of(&st, &envelope);
        st.store.append(envelope.clone());
        drop(st);
        let mut entry = json!({
            "id": id,
            "from": envelope.from,
            "category": envelope.category,
            "to": match &envelope.to {
                Recipient::Mesh => "mesh".to_owned(),
                Recipient::Participant(p) => p.to_string(),
            },
            "delivered": delivered,
        });
        if remote_bound && envelope.category.as_str() == defaults::INTENT {
            // What left this machine with it.
            let has_plan = envelope.body.get("plan").is_some_and(|p| !p.is_null());
            entry["plan"] = json!(match (has_plan, share) {
                (false, _) => "none",
                (true, noosphere_core::SharePlans::Full) => "sent",
                (true, noosphere_core::SharePlans::OnMatch) => "on-match",
                (true, noosphere_core::SharePlans::Never) => "kept",
            });
        }
        if let Some(p) = parent(&envelope) {
            entry["in_reply_to"] = json!(p);
        }
        self.note("published", &conversation, entry);
        if matches!(envelope.to, Recipient::Mesh)
            && self
                .registry
                .get(&envelope.category)
                .is_none_or(|d| d.relevance_checked)
        {
            self.note_checks(&conversation, &envelope, checks, &delivered);
        }
        if local > 0 {
            self.arrived.notify_waiters();
        }
        let remote = if remote_bound {
            let to: Vec<String> = peers.iter().filter_map(|p| p.name()).collect();
            let reached = match self.outgoing(&envelope, share) {
                Some(out) => self.relay(peers, &out).await,
                // A join refuses an id this long: not reached.
                None => vec![],
            };
            if !to.is_empty() {
                self.note(
                    "passed-on",
                    &conversation,
                    json!({"id": id, "direction": "out", "to": to, "reached": reached}),
                );
            }
            reached.len()
        } else {
            0
        };
        tracing::info!(id = %envelope.id, from = %envelope.from, category = %envelope.category, delivered_to = local + remote, remote, "published");
        Response::Published {
            id,
            delivered_to: local + remote,
        }
    }

    /// Who an envelope is for on this node, and what each gets, without
    /// delivering it yet.
    pub(crate) fn plan_deliveries(
        &self,
        st: &State,
        envelope: &Envelope,
        now: u64,
    ) -> Result<Vec<(ParticipantId, Delivered)>, Response> {
        self.plan_deliveries_checked(st, envelope, now, &mut Vec::new())
    }

    /// As [`Self::plan_deliveries`], adding to `checks` how each
    /// participant considered by the relevance check fared.
    pub(crate) fn plan_deliveries_checked(
        &self,
        st: &State,
        envelope: &Envelope,
        now: u64,
        checks: &mut Vec<Check>,
    ) -> Result<Vec<(ParticipantId, Delivered)>, Response> {
        let def = self.registry.get(&envelope.category);
        let checked = def.is_none_or(|d| d.relevance_checked);
        let mut deliveries: Vec<(ParticipantId, Delivered)> = Vec::new();
        match &envelope.to {
            Recipient::Participant(to) => match st.members.get(to) {
                Some(m) if m.config.participate => deliveries.push((
                    to.clone(),
                    Delivered {
                        envelope: envelope.clone(),
                        score: None,
                        reasons: vec!["addressed to you".into()],
                    },
                )),
                Some(_) => {
                    return Err(Response::error(
                        ErrorCode::NotParticipating,
                        format!("{to} has not opted in"),
                    ));
                }
                None => {}
            },
            Recipient::Mesh if checked => {
                // A withdrawal goes to those its intent reached, and to
                // nobody else, however well it would match them now.
                if let Some(original) = withdraws(st, envelope) {
                    for (id, m) in &st.members {
                        if id == &envelope.from || !m.config.participate {
                            continue;
                        }
                        let reached = st.store.collected(&original).iter().any(|c| &c.by == id)
                            || m.front
                                .iter()
                                .chain(&m.home)
                                .any(|d| d.envelope.id == original);
                        if reached {
                            deliveries.push((
                                id.clone(),
                                Delivered {
                                    envelope: envelope.clone(),
                                    score: None,
                                    reasons: vec![format!(
                                        "withdraws intent {original}, which reached you"
                                    )],
                                },
                            ));
                        }
                    }
                    return Ok(deliveries);
                }
                for (id, m) in &st.members {
                    if id == &envelope.from || !m.config.participate {
                        continue;
                    }
                    let published = st.store.published_by(id, PROFILE_DEPTH);
                    // Observations say what a factory was doing, so they
                    // stop counting once they are a day old.
                    let refs: Vec<&Envelope> = published
                        .iter()
                        .filter(|e| {
                            e.body.get("observed") != Some(&serde_json::Value::Bool(true))
                                || now.saturating_sub(e.sent_at_ms) <= OBSERVED_FOR_MS
                        })
                        .collect();
                    let profile = Profile {
                        presence: &m.presence,
                        published: &refs,
                    };
                    let threshold = m.config.relevance_threshold;
                    let Some(scored) = self.relevance.score(envelope, &profile, &m.config) else {
                        checks.push(Check {
                            to: id.clone(),
                            score: None,
                            threshold,
                            reasons: vec![],
                            outcome: "excluded",
                        });
                        continue;
                    };
                    tracing::debug!(to = %id, score = scored.score, reasons = ?scored.reasons, id = %envelope.id, "scored");
                    let hit = scored.score >= threshold;
                    checks.push(Check {
                        to: id.clone(),
                        score: Some(scored.score),
                        threshold,
                        reasons: scored.reasons.clone(),
                        outcome: if hit { "delivered" } else { "below" },
                    });
                    if hit {
                        deliveries.push((
                            id.clone(),
                            Delivered {
                                envelope: envelope.clone(),
                                score: Some(scored.score),
                                reasons: scored.reasons,
                            },
                        ));
                    }
                }
            }
            // Mesh-wide envelopes of unchecked categories are recorded but
            // not pushed to anyone; participants who want them ask.
            Recipient::Mesh => {}
        }
        Ok(deliveries)
    }

    /// Puts planned deliveries in their queues, within each participant's
    /// hourly budget. Returns who got it.
    pub(crate) fn push_deliveries(
        &self,
        st: &mut State,
        envelope: &Envelope,
        deliveries: Vec<(ParticipantId, Delivered)>,
        now: u64,
    ) -> Vec<ParticipantId> {
        let def = self.registry.get(&envelope.category);
        let front_door = def.is_some_and(|d| d.front_door);
        // Who sent the message this one answers: a reply to your own
        // message is for your session, never your front door.
        let replied_to_sender = envelope
            .in_reply_to
            .as_ref()
            .and_then(|id| st.store.get(id))
            .map(|e| e.from);
        let mut delivered = Vec::new();
        for (id, d) in deliveries {
            let Some(m) = st.members.get_mut(&id) else {
                continue;
            };
            if d.score.is_some() {
                while m
                    .recent_checked
                    .front()
                    .is_some_and(|t| now.saturating_sub(*t) > HOUR_MS)
                {
                    m.recent_checked.pop_front();
                }
                if let Some(budget) = m.config.relevance_hourly_budget
                    && m.recent_checked.len() >= budget as usize
                {
                    tracing::info!(to = %id, id = %envelope.id, "over hourly budget; not delivered");
                    continue;
                }
                m.recent_checked.push_back(now);
            }
            let to_front =
                front_door && id != envelope.from && replied_to_sender.as_ref() != Some(&id);
            push_capped(if to_front { &mut m.front } else { &mut m.home }, d);
            delivered.push(id);
        }
        delivered
    }

    async fn inbox(
        &self,
        participant: ParticipantId,
        wait_ms: u64,
        reply_to: Option<MessageId>,
        seat: Seat,
        peek: bool,
    ) -> Response {
        let wait_ms = wait_ms.min(u64::from(MAX_WAIT_WINDOW_SECS) * 1_000);
        let deadline = tokio::time::Instant::now() + Duration::from_millis(wait_ms);
        if seat == Seat::Ambassador {
            // Present for the whole wait, and for a grace period after it.
            let until = self.clock.now_ms() + wait_ms + AMBASSADOR_GRACE_MS;
            let mut st = self.state.lock().await;
            if let Some(m) = st.members.get_mut(&participant)
                && m.ambassador_until_ms < until
            {
                m.ambassador_until_ms = until;
            }
        }
        loop {
            // Register interest before checking, so nothing arriving in
            // between is missed.
            let notified = self.arrived.notified();
            {
                let now = self.clock.now_ms();
                let mut st = self.state.lock().await;
                let Some(m) = st.members.get_mut(&participant) else {
                    return not_joined(&participant);
                };
                let front_too = seat == Seat::Ambassador || !m.ambassador_present(now);
                if peek {
                    let wanted = |d: &&Delivered| {
                        reply_to
                            .as_ref()
                            .is_none_or(|id| d.envelope.in_reply_to.as_ref() == Some(id))
                    };
                    let mut items: Vec<Delivered> = Vec::new();
                    if seat == Seat::Session {
                        items.extend(m.home.iter().filter(wanted).cloned());
                    }
                    if front_too {
                        items.extend(m.front.iter().filter(wanted).cloned());
                    }
                    if !items.is_empty() || tokio::time::Instant::now() >= deadline {
                        items.sort_by_key(|d| d.envelope.sent_at_ms);
                        return Response::Inbox { items };
                    }
                    drop(st);
                    let _ = tokio::time::timeout_at(deadline, notified).await;
                    continue;
                }
                let mut items = match seat {
                    Seat::Ambassador => take(&mut m.front, reply_to.as_ref()),
                    Seat::Session => {
                        let mut items = take(&mut m.home, reply_to.as_ref());
                        if front_too {
                            items.extend(take(&mut m.front, reply_to.as_ref()));
                        }
                        items
                    }
                };
                items.sort_by_key(|d| d.envelope.sent_at_ms);
                let done = !items.is_empty() || tokio::time::Instant::now() >= deadline;
                if done {
                    for d in &items {
                        st.store.mark_collected(
                            &d.envelope.id,
                            Collected {
                                by: participant.clone(),
                                seat,
                                at_ms: now,
                            },
                        );
                        if self.journal.is_on() {
                            let conversation = conversation_of(&st, &d.envelope);
                            self.note(
                                "collected",
                                &conversation,
                                json!({"id": d.envelope.id, "by": participant, "seat": seat}),
                            );
                        }
                    }
                    let Some(m) = st.members.get_mut(&participant) else {
                        return not_joined(&participant);
                    };
                    if seat == Seat::Ambassador {
                        m.ambassador_until_ms = now + AMBASSADOR_GRACE_MS;
                    }
                    return Response::Inbox { items };
                }
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                // One last look after the deadline happens on the next pass.
                continue;
            }
        }
    }
}

/// After a failed `accept`: waits a moment and returns `Ok` if the
/// listener can go on, or gives the error back if it is gone.
pub(crate) async fn accept_failed(e: std::io::Error, listener: &str) -> std::io::Result<()> {
    match noosphere_transport::accept_retry(&e) {
        Some(wait) => {
            if wait.is_zero() {
                tracing::debug!(%listener, error = %e, "a connection failed before it was accepted");
            } else {
                tracing::warn!(%listener, error = %e, "could not accept a connection; trying again shortly");
                tokio::time::sleep(wait).await;
            }
            Ok(())
        }
        None => Err(e),
    }
}

pub(crate) fn not_joined(p: &ParticipantId) -> Response {
    Response::error(ErrorCode::NotJoined, format!("{p} has not joined"))
}

/// Accepts connections and answers their requests until the acceptor
/// fails for good: an error that concerns one connection, or a passing
/// shortage of file descriptors, is logged and the next one accepted.
pub async fn serve<A: Acceptor>(node: Arc<Node>, mut acceptor: A) -> std::io::Result<()> {
    loop {
        let stream = match acceptor.accept().await {
            Ok(s) => s,
            Err(e) => {
                accept_failed(e, "local").await?;
                continue;
            }
        };
        let node = node.clone();
        tokio::spawn(async move {
            let mut conn = ServerConn::new(stream);
            let mut next: Option<Request> = None;
            loop {
                let received = match next.take() {
                    Some(r) => Ok(Some(r)),
                    None => conn.recv().await,
                };
                let response = match received {
                    Ok(Some(request)) => {
                        // A wait can be long. If the client goes away during
                        // it, stop waiting, so the wait does not collect
                        // messages for a connection that can no longer take
                        // them. Clients send one request at a time, so a
                        // request arriving early is kept for the next turn.
                        let work = node.handle(request);
                        tokio::pin!(work);
                        tokio::select! {
                            response = &mut work => response,
                            early = conn.recv() => match early {
                                Ok(Some(r)) => {
                                    next = Some(r);
                                    work.await
                                }
                                _ => return,
                            },
                        }
                    }
                    Ok(None) => return,
                    Err(TransportError::Decode(e)) => {
                        Response::error(ErrorCode::BadRequest, e.to_string())
                    }
                    Err(TransportError::Version { got }) => Response::error(
                        ErrorCode::UnsupportedVersion,
                        format!(
                            "this node speaks protocol {}, not {got}",
                            noosphere_transport::PROTOCOL_VERSION
                        ),
                    ),
                    Err(e) => {
                        tracing::debug!(error = %e, "connection dropped");
                        return;
                    }
                };
                if conn.send(response).await.is_err() {
                    return;
                }
            }
        });
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;

    #[test]
    fn a_login_name_becomes_a_person_trust_lists_take() {
        assert_eq!(person_from_user("ann"), "ann");
        assert_eq!(person_from_user("ann.lee@acme.io"), "ann.lee");
        assert_eq!(person_from_user("ann lee"), "annlee");
        assert_eq!(person_from_user("@acme.io"), "someone");
        assert_eq!(person_from_user(&"a".repeat(60)).len(), 48);
        for user in ["ann.lee@acme.io", "a b", "é", ""] {
            assert!(valid_name(&person_from_user(user)), "{user:?}");
        }
        assert!(!valid_name("a@b.io"));
        assert!(!valid_name("a b"));
    }
}
