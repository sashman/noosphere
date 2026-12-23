//! Links between nodes on different machines.
//!
//! Each node keeps its own participants: their sessions, hooks and
//! ambassadors talk only to the node on their machine. Linked nodes pass
//! on what their participants publish, and each delivers it to its own
//! participants by its own relevance check, so a receiver's settings still
//! decide what reaches it.
//!
//! A link is one encrypted connection between two nodes, whichever opened
//! it, and either node sends requests over it (see
//! `noosphere_transport::two_way`). So a node that cannot be reached is a
//! full member through the links it opens, and no node dials back. If two
//! nodes end up with two links, both keep the one the node whose name sorts
//! first dialled.
//!
//! Links are encrypted with Noise, each node's static key being its node
//! key in X25519 form. Inside, nodes prove who they are: each signs the
//! other's nonce with its own key, each key must be trusted by the other's
//! identity source, and the connection must be encrypted to that key. The node an envelope is published on signs it, and every node
//! that receives it checks that signature and that the sender's id carries
//! that node's `person/node/` prefix, so no node can speak for another
//! person's participants.
//!
//! An ordinary node passes on only what its own participants publish. An
//! org node (a hub) also passes on what it receives to its other links,
//! once, so people's nodes need only link to it. Envelopes are recognised by
//! id, so one that arrives twice is delivered once.
//!
//! Org nodes can link to each other, each to every other, so people's nodes
//! can link to any of them. Between org nodes only what came from people's
//! nodes is passed on, listed or caught up: what an org node got from
//! another org node goes only to people's nodes, since every other org node
//! got it from the same place. So nothing goes round in a loop, and a
//! participant who leaves is not kept listed by org nodes listing each other.
//!
//! When a participant's plans are shared on a match, other nodes receive an
//! intent without its plan. A node where a participant matches fetches the
//! plan from the node it was published on (through the org node, when there
//! is no direct link) before delivering it.
//!
//! Each node keeps a log of what it passes on, for as long as it holds
//! (a day by default). A node asks each linked node for what it missed,
//! from where it got to, when the link opens and at every poll, so a node
//! that was away gets what was published meanwhile. An org node also holds
//! what is addressed to someone on a trusted node that is away. A plan
//! kept back can only be fetched while its node is up.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use noosphere_core::category::defaults;
use noosphere_core::{Envelope, Intent, MessageId, ParticipantId, Recipient, SharePlans};
use noosphere_transport::protocol::{Cursor, ErrorCode, ParticipantInfo, Signed, WaitingItem};
use noosphere_transport::tcp::TcpDialer;
use noosphere_transport::two_way::{Handler, TwoWay};
use noosphere_transport::{
    Acceptor, BoxStream, Client, Dialer, Request, Response, ServerConn, TransportError, noise,
};
use serde::{Deserialize, Serialize};

use crate::NodeKey;
use crate::cert::{CertOutcome, NodeCert, Revocation, RevocationOutcome};
use crate::identity::{self, KeyChange, KeyChangeOutcome, NodeIdentity};
use crate::{Node, not_joined};

/// How long to wait before dialing a peer again after a failure, at most.
const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// How long a link's encryption handshake may take.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a link connection may take from being accepted, or dialled,
/// until it is linked: encryption, hello and the proof of each key.
const LINK_DEADLINE: Duration = Duration::from_secs(30);
/// How long the listener waits for each request on a connection that is
/// not linked yet.
const LINK_IDLE: Duration = Duration::from_secs(10);
/// The most link connections not linked yet at once; one more is closed.
pub const MAX_UNLINKED: usize = 256;
/// How long a connection that asked how to enroll may wait for the
/// enrollment itself: the person signs in, in a browser, meanwhile.
const ENROLL_WAIT: Duration = Duration::from_secs(30 * 60);
/// The most connections waiting to enroll at once.
const MAX_ENROLLING: usize = 64;
/// The most key changes taken from one handshake or message.
const MAX_KEY_CHANGES: usize = 256;
/// The most certificates taken from one handshake or message.
const MAX_CERTS: usize = 4096;
/// Of what a node shows in its handshake, the most of its own key changes
/// and of its own certificates taken before it has proved its key.
const PRE_PROOF_CHANGES: usize = 16;
const PRE_PROOF_CERTS: usize = 4;
/// How long a catch-up waits on an envelope this node cannot take yet
/// (its origin's certificate has not arrived, its recipient has not
/// joined) before it moves on without it.
const CATCH_UP_RETRY_FOR: Duration = Duration::from_secs(10 * 60);
/// How often a `caught-up` journal entry is written for a linked node while
/// what it offers stays the same, unless told otherwise.
pub const DEFAULT_CAUGHT_UP_EVERY: Duration = Duration::from_secs(60);
/// The most refused link connections held open at once, to tell their
/// nodes when the trust list changes.
const MAX_PARKED: usize = 64;
/// How long a refused link connection is held open at most.
const PARK_FOR: Duration = Duration::from_secs(600);

/// Most entries a relay log keeps, however recent, unless the node is told
/// otherwise.
pub const DEFAULT_LOG_MAX: usize = 100_000;
/// Most envelopes in one catch-up answer.
const CATCH_UP_BATCH: usize = 100;
/// Fewest dropped lines that make a relay log file worth rewriting.
const COMPACT_AFTER: usize = 1_000;

/// What a node passes on to other nodes, kept for those that were away.
/// With a file, it outlives a restart: the log keeps its name, so the
/// cursors linked nodes hold stay good.
pub(crate) struct RelayLog {
    /// Names this log: a node that loses its log file starts a new one.
    id: String,
    next: u64,
    items: VecDeque<LogLine>,
    max: usize,
    file: Option<LogFile>,
    /// Entries dropped for room before their hold was up.
    early: u64,
}

struct LogFile {
    path: PathBuf,
    out: std::fs::File,
    /// Lines in the file that are no longer in the log.
    stale: usize,
}

/// The first line of a relay log file.
#[derive(Serialize, Deserialize)]
struct LogHeader {
    log: String,
}

/// Every other line, and an entry of the log.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct LogLine {
    seq: u64,
    /// When it was logged.
    at: u64,
    signed: Signed,
    /// The linked node it came from; none when published here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    via: Option<String>,
}

impl RelayLog {
    pub(crate) fn new(max: usize) -> Self {
        Self {
            id: identity::nonce(),
            next: 1,
            items: VecDeque::new(),
            max: max.max(1),
            file: None,
            early: 0,
        }
    }

    /// The log kept in `path`, what of it is still within the hold. A
    /// missing or unreadable file starts a new log there; one that cannot
    /// be written leaves the log in memory only.
    pub(crate) fn open(path: &Path, now_ms: u64, hold_ms: u64, max: usize) -> Self {
        let mut log = Self::new(max);
        let mut bad = 0usize;
        if let Ok(text) = std::fs::read_to_string(path) {
            let mut lines = text.lines();
            if let Some(header) = lines
                .next()
                .and_then(|l| serde_json::from_str::<LogHeader>(l).ok())
            {
                log.id = header.log;
                for line in lines {
                    match serde_json::from_str::<LogLine>(line) {
                        Ok(l) if l.seq >= log.next => {
                            log.next = l.seq + 1;
                            log.items.push_back(l);
                        }
                        // A torn last line, or one out of order.
                        _ => bad += 1,
                    }
                }
            }
        }
        if bad > 0 {
            tracing::warn!(path = %path.display(), lines = bad, "skipped unreadable relay log lines");
        }
        log.prune(now_ms, hold_ms);
        let kept = log.items.len();
        match log.rewrite(path) {
            Ok(out) => {
                log.file = Some(LogFile {
                    path: path.to_owned(),
                    out,
                    stale: 0,
                });
                tracing::info!(path = %path.display(), entries = kept, "relay log");
            }
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "relay log kept in memory only")
            }
        }
        log
    }

    /// Writes the log afresh to `path` and opens it to append to.
    fn rewrite(&self, path: &Path) -> std::io::Result<std::fs::File> {
        use std::io::Write;
        let tmp = path.with_extension("tmp");
        {
            let mut w =
                std::io::BufWriter::new(noosphere_transport::private::create_private(&tmp)?);
            serde_json::to_writer(
                &mut w,
                &LogHeader {
                    log: self.id.clone(),
                },
            )?;
            w.write_all(b"\n")?;
            for line in &self.items {
                serde_json::to_writer(&mut w, line)?;
                w.write_all(b"\n")?;
            }
            w.flush()?;
        }
        std::fs::rename(&tmp, path)?;
        noosphere_transport::private::append_private(path)
    }

    fn prune(&mut self, now_ms: u64, hold_ms: u64) {
        let mut dropped = 0;
        while let Some(LogLine { at, .. }) = self.items.front() {
            let expired = at + hold_ms < now_ms;
            if !expired && self.items.len() <= self.max {
                break;
            }
            if !expired {
                self.early += 1;
                if self.early == 1 || self.early.is_multiple_of(1_000) {
                    tracing::warn!(
                        max = self.max,
                        dropped = self.early,
                        "relay log is full: dropping entries before their hold is up; nodes away that long will miss them"
                    );
                }
            }
            self.items.pop_front();
            dropped += 1;
        }
        let Some(file) = &mut self.file else { return };
        file.stale += dropped;
        if file.stale >= COMPACT_AFTER && file.stale > self.items.len() {
            let path = file.path.clone();
            match self.rewrite(&path) {
                Ok(out) => {
                    self.file = Some(LogFile {
                        path,
                        out,
                        stale: 0,
                    })
                }
                Err(e) => {
                    tracing::warn!(path = %path.display(), error = %e, "could not compact the relay log")
                }
            }
        }
    }

    fn push(&mut self, signed: Signed, via: Option<&str>, now_ms: u64, hold_ms: u64) {
        let line = LogLine {
            seq: self.next,
            at: now_ms,
            signed,
            via: via.map(str::to_owned),
        };
        if let Some(file) = &mut self.file {
            use std::io::Write;
            let mut bytes = serde_json::to_vec(&line).expect("a relay log line serialises");
            bytes.push(b'\n');
            if let Err(e) = file.out.write_all(&bytes) {
                tracing::warn!(path = %file.path.display(), error = %e, "relay log kept in memory only from now");
                self.file = None;
            }
        }
        self.items.push_back(line);
        self.next += 1;
        self.prune(now_ms, hold_ms);
    }

    /// What `wanted` selects after `after`, at most `limit`, with the cursor
    /// to ask from next and whether there is more.
    fn since(
        &mut self,
        after: Option<&Cursor>,
        now_ms: u64,
        hold_ms: u64,
        limit: usize,
        wanted: impl Fn(&LogLine) -> bool,
    ) -> (Vec<Signed>, Cursor, bool) {
        self.prune(now_ms, hold_ms);
        // A cursor past the end is from a log that lost its tail: start over.
        let start = after
            .filter(|c| c.log == self.id && c.seq < self.next)
            .map_or(0, |c| c.seq);
        let mut out = Vec::new();
        let mut last = self.next - 1;
        for line in self.items.iter().filter(|l| l.seq > start) {
            if out.len() == limit {
                last = line.seq - 1;
                break;
            }
            if wanted(line) {
                out.push(line.signed.clone());
            }
        }
        let more = last < self.next - 1;
        let cursor = Cursor {
            log: self.id.clone(),
            seq: last,
        };
        (out, cursor, more)
    }
}

/// Reads the cursors a node saved; none if the file is missing or unreadable.
pub(crate) fn load_cursors(path: &Path) -> BTreeMap<String, Cursor> {
    noosphere_transport::private::make_private(path);
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// One linked node, as this node sees it: a link this node dialled, or one
/// the other node opened. Either way requests go both ways over it.
pub(crate) struct Peer {
    /// The address dialled, or for a link the other node opened, the
    /// address it advertised.
    pub(crate) addr: String,
    /// Whether this node opened the link.
    pub(crate) dialled: bool,
    state: std::sync::Mutex<PeerState>,
    conn: std::sync::Mutex<Option<Arc<TwoWay>>>,
    /// Cuts a wait before dialling again short, when the trust list changes.
    retry: tokio::sync::Notify,
}

#[derive(Default)]
struct PeerState {
    /// The peer's name, once a handshake has named it.
    name: Option<String>,
    linked: bool,
    /// The participants the peer lists: its own, and for an org node those
    /// of the nodes linked to it. Ids are full (`person/node/id`).
    participants: Vec<ParticipantInfo>,
    /// Set when the address turned out to be this node: never dialled again.
    retired: bool,
    /// Set when this link closed because the other link between the same
    /// two nodes is the one both keep.
    superseded: bool,
    /// Why the peer last refused this node's link, so each refusal is
    /// journalled once rather than at every retry.
    refused: Option<String>,
    /// When the link came up, in the order links do: the newest of two
    /// equal links is kept.
    linked_at: u64,
    /// The key the peer linked with, so a link whose key is taken off the
    /// trust list can be closed.
    key: Option<String>,
    /// The peer showed certificates in its handshake, so it takes them in
    /// a `certificates` request too (an older node would refuse one).
    certs: bool,
}

/// Orders links by when they came up.
static LINK_ORDER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn next_link_order() -> u64 {
    LINK_ORDER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Peer {
    fn new(addr: String, dialled: bool) -> Self {
        Self {
            addr,
            dialled,
            state: std::sync::Mutex::new(PeerState::default()),
            conn: std::sync::Mutex::new(None),
            retry: tokio::sync::Notify::new(),
        }
    }

    fn st(&self) -> std::sync::MutexGuard<'_, PeerState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn conn(&self) -> Option<Arc<TwoWay>> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set_conn(&self, conn: Option<Arc<TwoWay>>) -> Option<Arc<TwoWay>> {
        std::mem::replace(
            &mut *self.conn.lock().unwrap_or_else(|e| e.into_inner()),
            conn,
        )
    }

    /// Closes the connection, if there is one.
    async fn close(&self) {
        if let Some(c) = self.set_conn(None) {
            c.close().await;
        }
    }

    pub(crate) fn name(&self) -> Option<String> {
        self.st().name.clone()
    }

    pub(crate) fn is_linked(&self) -> bool {
        let st = self.st();
        st.linked && !st.retired && !st.superseded
    }

    /// The node `who` is on, if this peer lists them.
    fn node_of(&self, who: &ParticipantId) -> Option<String> {
        if !self.is_linked() {
            return None;
        }
        let st = self.st();
        st.participants.iter().find(|p| &p.id == who).map(|p| {
            p.node
                .clone()
                .or_else(|| st.name.clone())
                .unwrap_or_default()
        })
    }

    /// The participants the peer lists, each marked with its node.
    pub(crate) fn participants(&self) -> Vec<ParticipantInfo> {
        if !self.is_linked() {
            return vec![];
        }
        let st = self.st();
        st.participants
            .iter()
            .cloned()
            .map(|mut p| {
                if p.node.is_none() {
                    p.node = st.name.clone();
                }
                p
            })
            .collect()
    }

    fn down(&self) {
        let mut st = self.st();
        st.linked = false;
        st.participants.clear();
    }
}

impl Node {
    /// How this node's participants are named on other machines.
    pub(crate) fn prefix(&self) -> String {
        format!("{}/{}/", self.person, self.name)
    }

    /// A local participant's id as other machines see it; none if it would
    /// be too long. A join is refused for such an id, so every participant
    /// here has one; an id without the prefix never goes out in its place.
    pub(crate) fn qualify(&self, id: &ParticipantId) -> Option<ParticipantId> {
        ParticipantId::new(format!("{}{id}", self.prefix())).ok()
    }

    /// Whether this node published `e`: one of its own participants sent
    /// it. What came from another node names that node in its sender's id
    /// (`check_origin` saw to it), and that decides it. The id's last part
    /// only narrows it down: two node names can give the same tag, and a
    /// sender can pick any id.
    pub(crate) fn published_here(&self, e: &Envelope) -> bool {
        e.id.as_str().ends_with(&format!("-{}", self.id_tag))
            && !self.on_trusted_node(&e.from, None)
    }

    /// An id from another machine as this node uses it: its own
    /// participants lose the prefix, everyone else keeps it.
    pub(crate) fn localize(&self, id: &ParticipantId) -> ParticipantId {
        id.as_str()
            .strip_prefix(&self.prefix())
            .and_then(|s| ParticipantId::new(s).ok())
            .unwrap_or_else(|| id.clone())
    }

    /// Starts linking to the node at `addr` (`host:port`), unless a link to
    /// that address is already kept. Keeps retrying while the peer is down.
    pub fn link(self: &Arc<Self>, addr: &str) {
        let peer = {
            let mut peers = self.peers.lock().unwrap_or_else(|e| e.into_inner());
            if peers.iter().any(|p| p.dialled && p.addr == addr) {
                return;
            }
            let peer = Arc::new(Peer::new(addr.to_owned(), true));
            peers.push(peer.clone());
            peer
        };
        tracing::info!(peer = %addr, "linking");
        tokio::spawn(self.clone().keep_link(peer));
    }

    /// The nodes this node is linked to, and whether it dialled each link.
    pub fn links(&self) -> Vec<(String, bool)> {
        self.linked_peers()
            .into_iter()
            .filter_map(|p| Some((p.name()?, p.dialled)))
            .collect()
    }

    pub(crate) fn peers(&self) -> Vec<Arc<Peer>> {
        self.peers.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn peer_named(&self, name: &str) -> Option<Arc<Peer>> {
        self.linked_peers()
            .into_iter()
            .find(|p| p.name().as_deref() == Some(name))
    }

    /// The linked peer to send something for `who` through: the node they
    /// are on, if linked directly, else any peer (an org node) listing them.
    pub(crate) fn peer_with(&self, who: &ParticipantId) -> Option<Arc<Peer>> {
        let mut via = None;
        for p in self.linked_peers() {
            match p.node_of(who) {
                Some(node) if p.name().as_deref() == Some(node.as_str()) => return Some(p),
                Some(_) if via.is_none() => via = Some(p),
                _ => {}
            }
        }
        via
    }

    /// Finds the participant on another machine that `to` names: a full id,
    /// or a short one (`alice`) that only one remote participant ends with.
    pub(crate) fn resolve_remote(
        &self,
        to: &ParticipantId,
    ) -> Result<(ParticipantId, Arc<Peer>), Response> {
        if let Some(p) = self.peer_with(to) {
            return Ok((to.clone(), p));
        }
        let suffix = format!("/{to}");
        let matches: Vec<ParticipantId> = self
            .remote_participants(&BTreeSet::new())
            .into_iter()
            .map(|p| p.id)
            .filter(|id| id.as_str().ends_with(&suffix))
            .collect();
        match &matches[..] {
            [one] => match self.peer_with(one) {
                Some(p) => Ok((one.clone(), p)),
                None => Err(not_joined(to)),
            },
            [] => Err(not_joined(to)),
            many => Err(Response::error(
                ErrorCode::BadRequest,
                format!(
                    "{to} could be any of {}; use the full id",
                    many.iter()
                        .map(|m| m.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            )),
        }
    }

    /// Whether `who` is a full id (`person/node/id`) of a participant on
    /// another trusted node, other than `except`.
    pub(crate) fn on_trusted_node(&self, who: &ParticipantId, except: Option<&str>) -> bool {
        let mut parts = who.as_str().splitn(3, '/');
        let (Some(person), Some(node), Some(rest)) = (parts.next(), parts.next(), parts.next())
        else {
            return false;
        };
        if rest.is_empty() || node == self.name || except == Some(node) {
            return false;
        }
        self.trust
            .as_ref()
            .and_then(|t| t.by_name(node))
            .is_some_and(|(_, id)| id.person == person)
    }

    /// Whether the trust list marks `node` as an org node.
    pub(crate) fn is_org(&self, node: &str) -> bool {
        self.trust
            .as_ref()
            .and_then(|t| t.by_name(node))
            .is_some_and(|(_, id)| id.org)
    }

    fn log_relay(&self, signed: Signed, via: Option<&str>) {
        let now = self.clock.now_ms();
        let hold = self.hold.as_millis() as u64;
        self.relay_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(signed, via, now, hold);
    }

    /// Whether this node has a link of its own to `node`.
    fn linked_directly(&self, node: &str) -> bool {
        self.peer_named(node).is_some()
    }

    pub(crate) fn linked_peers(&self) -> Vec<Arc<Peer>> {
        self.peers().into_iter().filter(|p| p.is_linked()).collect()
    }

    /// Participants on other machines, without this node's own and without
    /// repeats. One listed by its own node comes before the same one listed
    /// by an org node.
    pub(crate) fn remote_participants(
        &self,
        local: &BTreeSet<ParticipantId>,
    ) -> Vec<ParticipantInfo> {
        let ours = self.prefix();
        let mut all: Vec<(bool, ParticipantInfo)> = Vec::new();
        for p in self.peers() {
            let name = p.name();
            for info in p.participants() {
                let direct = info.node == name;
                all.push((direct, info));
            }
        }
        all.sort_by_key(|(direct, _)| !direct);
        let mut seen = local.clone();
        let mut out = Vec::new();
        for (_, info) in all {
            if info.id.as_str().starts_with(&ours) {
                continue;
            }
            if seen.insert(info.id.clone()) {
                out.push(info);
            }
        }
        out
    }

    async fn keep_link(self: Arc<Self>, peer: Arc<Peer>) {
        let mut backoff = Duration::from_secs(1);
        // Why the last attempt failed: each new reason is logged once, so
        // the person running this node can see why it is not linked
        // without a line every retry.
        let mut last_error: Option<String> = None;
        loop {
            if peer.st().retired || self.links_stopped() {
                return;
            }
            // While the other link between the two nodes is the one kept,
            // wait; dial again only once it is lost.
            if let Some(name) = peer.name()
                && self.kept_link_to(&name, &peer).is_some()
            {
                tracing::debug!(peer = %peer.addr, node = %name, "linked the other way; waiting");
                while self.kept_link_to(&name, &peer).is_some() {
                    if self.links_stopped() {
                        return;
                    }
                    tokio::time::sleep(self.poll_every).await;
                }
                peer.st().superseded = false;
                backoff = Duration::from_secs(1);
                continue;
            }
            // A refused connection, held open by the other node to say when
            // its trust list changes.
            let mut held = None;
            match self.open_link(&peer).await {
                Ok(()) => {
                    backoff = Duration::from_secs(1);
                    last_error = None;
                    self.run_link(&peer).await;
                    let name = peer.name();
                    let superseded = peer.st().superseded;
                    peer.down();
                    if superseded {
                        tracing::debug!(peer = %peer.addr, "closed: the other link is kept");
                        continue;
                    }
                    if self.links_stopped() {
                        return;
                    }
                    tracing::warn!(peer = %peer.addr, "link lost");
                    self.note_node(
                        "link",
                        serde_json::json!({"node": name, "addr": peer.addr, "state": "lost"}),
                    );
                }
                Err(LinkError::Standby) => {
                    // Waiting on a link of this node's own: see above.
                    if peer
                        .name()
                        .is_some_and(|n| self.kept_link_to(&n, &peer).is_some())
                    {
                        continue;
                    }
                    // The other node keeps a link it dialled here that this
                    // node does not have: it will find that link dead and
                    // dial again, or take this one at the next try.
                    tracing::debug!(peer = %peer.addr, "the other node keeps its own link; retrying");
                }
                Err(LinkError::Failed(e, conn)) => {
                    held = conn;
                    if peer.st().retired {
                        tracing::debug!(peer = %peer.addr, error = %e, "not linking");
                    } else if last_error.as_deref() != Some(e.as_str()) {
                        tracing::warn!(peer = %peer.addr, error = %e, "could not link; retrying");
                    } else {
                        tracing::debug!(peer = %peer.addr, error = %e, "could not link");
                    }
                    last_error = Some(e);
                }
            }
            if peer.st().retired || self.links_stopped() {
                return;
            }
            let told = async {
                match held.as_mut() {
                    Some(c) => matches!(c.unasked().await, Ok(Some(_))),
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                _ = tokio::time::sleep(backoff) => {}
                // The trust list changed: what failed may work now.
                _ = peer.retry.notified() => backoff = Duration::from_secs(1),
                // The other node's trust list changed.
                true = told => {
                    tracing::debug!(peer = %peer.addr, "the other node's trust list changed; linking again");
                    backoff = Duration::from_secs(1);
                }
            }
            backoff = (backoff * 2).min(MAX_BACKOFF);
        }
    }

    /// Asks a linked peer for its participants and what this node missed,
    /// every poll, until the link closes.
    async fn run_link(self: &Arc<Self>, peer: &Peer) {
        let Some(conn) = peer.conn() else {
            return;
        };
        // What this node took while the handshake was under way was passed
        // on before this link was up: send everything once more.
        let (certs, revoked) = match (&self.trust, peer.st().certs) {
            (Some(trust), true) => (self.known_certificates(), trust.revocations()),
            _ => (Vec::new(), Vec::new()),
        };
        let changes = self.known_key_changes();
        let first = conn.clone();
        tokio::spawn(async move {
            // Revocations first, so the other node never takes a
            // certificate this node knows is void.
            if !revoked.is_empty() {
                let _ = first.request(Request::Revocations { revoked }).await;
            }
            if !certs.is_empty() {
                let _ = first.request(Request::Certificates { certs }).await;
            }
            if !changes.is_empty() {
                let _ = first.request(Request::KeyChanges { changes }).await;
            }
        });
        while !self.links_stopped() && self.poll(peer).await && self.catch_up(peer).await {
            tokio::select! {
                _ = tokio::time::sleep(self.poll_every) => {}
                _ = conn.closed() => break,
            }
        }
        peer.close().await;
    }

    /// Which of two links between this node and `other` both keep: the one
    /// dialled by the node whose name sorts first. True if that is the one
    /// `dialled` (by this node, or else by `other`) describes.
    fn keeps(&self, other: &str, dialled: bool) -> bool {
        let dialler = if dialled { self.name.as_str() } else { other };
        dialler == self.name.as_str().min(other)
    }

    /// Another linked peer named `name` that both nodes keep over `peer`.
    fn kept_link_to(&self, name: &str, peer: &Peer) -> Option<Arc<Peer>> {
        self.linked_peers().into_iter().find(|p| {
            !std::ptr::eq(p.as_ref(), peer)
                && p.name().as_deref() == Some(name)
                && self.keeps(name, p.dialled)
        })
    }

    /// Of the links to `name`, keeps one and closes the rest: the one
    /// dialled by the node whose name sorts first, so both nodes keep the
    /// same one, and of those the newest (a node that dials again has
    /// restarted, or lost the old link without noticing).
    async fn settle(&self, name: &str) {
        let same: Vec<Arc<Peer>> = self
            .linked_peers()
            .into_iter()
            .filter(|p| p.name().as_deref() == Some(name))
            .collect();
        if same.len() < 2 {
            return;
        }
        let Some(keep) = same
            .iter()
            .max_by_key(|p| (self.keeps(name, p.dialled), p.st().linked_at))
            .cloned()
        else {
            return;
        };
        for p in same {
            if Arc::ptr_eq(&p, &keep) {
                continue;
            }
            tracing::debug!(node = %name, addr = %p.addr, dialled = p.dialled, "closing the second link");
            p.st().superseded = true;
            p.close().await;
        }
    }

    /// Whether [`Node::stop_links`] was called.
    fn links_stopped(&self) -> bool {
        self.links_stopped.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Closes every link and stops dialling, as when the node's process
    /// stops. The node takes no more links if its listener is stopped too.
    pub async fn stop_links(&self) {
        self.links_stopped
            .store(true, std::sync::atomic::Ordering::SeqCst);
        // Let go of refused connections held open.
        self.trust_epoch.send_modify(|e| *e += 1);
        for p in self.peers() {
            p.close().await;
        }
    }

    /// Reads the trust list again. If who is trusted changed, closes every
    /// link whose key is no longer trusted for its node, and has every peer
    /// that is not linked try again at once. True if it changed.
    pub async fn reload_trust(&self) -> bool {
        let Some(trust) = &self.trust else {
            return false;
        };
        let known: std::collections::HashSet<String> =
            trust.revocations().into_iter().map(|r| r.sig).collect();
        let reloaded = trust.reload();
        self.note_trust_problem(reloaded.as_ref().err());
        match reloaded {
            Ok(false) => return false,
            Ok(true) => {}
            Err(_) => return false,
        }
        tracing::info!(trust = %trust.describe(), "trust list changed");
        // Revocations an admin added here go out to the organisation.
        let revoked = trust.revocations();
        for r in revoked.iter().filter(|r| !known.contains(&r.sig)) {
            self.audit_revocation(r, "file");
        }
        if !revoked.is_empty() {
            self.send_to_cert_peers(None, Request::Revocations { revoked });
        }
        self.trust_changed().await;
        true
    }

    /// Journals a revocation this node took, and audits it.
    fn audit_revocation(&self, r: &Revocation, from: &str) {
        self.audit(
            "revoke",
            serde_json::json!({"revoked": {"subject": r.subject, "node": r.node, "key": r.key, "before": r.before}, "reason": r.reason, "issuer": r.issuer, "from": from}),
        );
    }

    /// Sends `request` to every linked node that takes certificates, but
    /// `except`.
    fn send_to_cert_peers(&self, except: Option<&str>, request: Request) {
        for p in self.linked_peers() {
            if except.is_some() && p.name().as_deref() == except {
                continue;
            }
            if !p.st().certs {
                continue;
            }
            if let Some(conn) = p.conn() {
                let request = request.clone();
                tokio::spawn(async move {
                    let _ = conn.request(request).await;
                });
            }
        }
    }

    /// Takes the revocations `from` sent (or this node made: an org node
    /// revoking for its enroller) that the organisation signed, and passes
    /// the new ones on.
    pub async fn take_revocations(&self, mut revoked: Vec<Revocation>, from: &str) {
        let Some(trust) = &self.trust else {
            return;
        };
        revoked.truncate(MAX_CERTS);
        let mut taken = Vec::new();
        for r in revoked {
            if trust.take_revocation(&r) == RevocationOutcome::Taken {
                tracing::warn!(subject = ?r.subject, node = ?r.node, key = ?r.key, reason = %r.reason, %from, "took a revocation");
                self.audit_revocation(&r, from);
                taken.push(r);
            }
        }
        if taken.is_empty() {
            return;
        }
        self.send_to_cert_peers(Some(from), Request::Revocations { revoked: taken });
        self.trust_changed().await;
    }

    /// Closes every link whose key is no longer trusted for its node, has
    /// every peer that is not linked try again at once, and tells nodes
    /// this node refused.
    async fn trust_changed(&self) {
        let Some(trust) = &self.trust else {
            return;
        };
        let mut closed = Vec::new();
        for p in self.peers() {
            let (name, key) = {
                let st = p.st();
                (st.name.clone(), st.key.clone())
            };
            let trusted = match (&name, &key) {
                (Some(n), Some(k)) => trust.by_name(n).is_some_and(|(tk, _)| &tk == k),
                _ => true,
            };
            if p.is_linked() && !trusted {
                let name = name.unwrap_or_default();
                tracing::warn!(node = %name, "closing the link: its key is no longer trusted");
                self.note_node(
                    "link",
                    serde_json::json!({"node": name, "addr": p.addr, "state": "refused", "reason": "no longer trusted"}),
                );
                p.close().await;
                closed.push(name);
            } else if p.dialled && !p.is_linked() {
                p.retry.notify_one();
            }
        }
        self.note_node(
            "trust",
            serde_json::json!({"trust": trust.describe(), "closed": closed}),
        );
        self.trust_epoch.send_modify(|e| *e += 1);
    }

    /// Keeps why the trust list's file does not read, for `waiting` to
    /// report, and journals and logs it once per different reason. Clears it
    /// when the file reads again.
    fn note_trust_problem(&self, error: Option<&String>) {
        let mut problem = self.trust_problem.lock().unwrap_or_else(|e| e.into_inner());
        match error {
            None => {
                if problem.take().is_some() {
                    tracing::info!("trust list reads again");
                }
            }
            Some(e) if problem.as_ref().is_some_and(|p| &p.error == e) => {}
            Some(e) => {
                tracing::warn!(error = %e, "trust list not reloaded");
                *problem = Some(noosphere_transport::protocol::TrustProblem {
                    error: e.clone(),
                    since_ms: self.clock.now_ms(),
                });
                drop(problem);
                self.note_node("trust", serde_json::json!({ "not-reloaded": e }));
            }
        }
    }

    /// The key changes this node knows of: its own, and those it took.
    pub(crate) fn known_key_changes(&self) -> Vec<KeyChange> {
        let mut all = self.own_changes.clone();
        if let Some(trust) = &self.trust {
            all.extend(trust.key_changes());
        }
        all.sort();
        all.dedup();
        all
    }

    /// Takes the key changes `from` showed this node, where the old key is
    /// one it trusts, and passes the ones it took on to its other links.
    async fn take_key_changes(&self, mut changes: Vec<KeyChange>, from: &str) {
        let Some(trust) = &self.trust else {
            return;
        };
        if !self.take_key_changes || changes.is_empty() {
            return;
        }
        changes.truncate(MAX_KEY_CHANGES);
        changes.sort_by_key(|c| c.at);
        let mut taken = Vec::new();
        // A change may rest on one later in the list: go round until no
        // more are taken.
        loop {
            let before = taken.len();
            changes.retain(|c| match trust.take_key_change(c) {
                KeyChangeOutcome::Taken => {
                    tracing::info!(node = %c.node, new = %c.new, %from, "took a new key");
                    self.note_node(
                        "trust",
                        serde_json::json!({"key-change": c.node, "new": c.new, "from": from}),
                    );
                    taken.push(c.clone());
                    false
                }
                KeyChangeOutcome::Conflict => {
                    tracing::warn!(node = %c.node, %from, "two different changes of one key: refusing the node until a person decides");
                    self.note_node(
                        "trust",
                        serde_json::json!({"key-conflict": c.node, "from": from}),
                    );
                    taken.push(c.clone());
                    false
                }
                KeyChangeOutcome::NotTrusted => true,
                KeyChangeOutcome::Invalid => {
                    tracing::debug!(node = %c.node, %from, "a key change that does not check out");
                    false
                }
                KeyChangeOutcome::Known | KeyChangeOutcome::Unsupported => false,
            });
            if taken.len() == before || changes.is_empty() {
                break;
            }
        }
        if taken.is_empty() {
            return;
        }
        for p in self.linked_peers() {
            if p.name().as_deref() == Some(from) {
                continue;
            }
            if let Some(conn) = p.conn() {
                let changes = taken.clone();
                tokio::spawn(async move {
                    let _ = conn.request(Request::KeyChanges { changes }).await;
                });
            }
        }
        self.trust_changed().await;
    }

    /// Where this node's trust comes from, if it links.
    pub fn identity_source(&self) -> Option<&Arc<dyn crate::IdentitySource>> {
        self.trust.as_ref()
    }

    /// This node's certificate from its organisation, if it has one.
    pub fn own_cert(&self) -> Option<NodeCert> {
        self.own_cert
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Puts a renewed certificate in place of this node's own, and passes
    /// it on, so linked nodes and those they link to take it before the
    /// old one expires.
    pub async fn set_own_cert(&self, cert: NodeCert) {
        *self.own_cert.write().unwrap_or_else(|e| e.into_inner()) = Some(cert.clone());
        if let Some(trust) = &self.trust {
            let _ = trust.take_certificate(&cert);
        }
        tracing::info!(until = cert.not_after, "certificate renewed");
        self.note_node(
            "trust",
            serde_json::json!({"renewed": cert.node, "until": cert.not_after}),
        );
        self.send_to_cert_peers(None, Request::Certificates { certs: vec![cert] });
    }

    /// The node certificates this node knows of: its own first, then those
    /// it took.
    pub(crate) fn known_certificates(&self) -> Vec<NodeCert> {
        let own = self.own_cert();
        let mut all: Vec<NodeCert> = own.iter().cloned().collect();
        if let Some(trust) = &self.trust {
            all.extend(
                trust
                    .certificates()
                    .into_iter()
                    .filter(|c| Some(c) != own.as_ref()),
            );
        }
        all
    }

    /// Takes the certificates `from` showed this node that the
    /// organisation's key signed, and passes the new ones on to its other
    /// links.
    async fn take_certificates(&self, mut certs: Vec<NodeCert>, from: &str) {
        let Some(trust) = &self.trust else {
            return;
        };
        certs.truncate(MAX_CERTS);
        let mut taken = Vec::new();
        for cert in certs {
            match trust.take_certificate(&cert) {
                CertOutcome::Taken => {
                    tracing::info!(node = %cert.node, subject = %cert.subject, %from, "took a node certificate");
                    self.note_node(
                        "trust",
                        serde_json::json!({"certificate": cert.node, "subject": cert.subject, "node_kind": cert.kind, "until": cert.not_after, "from": from}),
                    );
                    taken.push(cert);
                }
                CertOutcome::Refused(e) => {
                    tracing::debug!(node = %cert.node, %from, error = %e, "a certificate that does not check out");
                }
                CertOutcome::Known | CertOutcome::Unsupported => {}
            }
        }
        if taken.is_empty() {
            return;
        }
        self.send_to_cert_peers(Some(from), Request::Certificates { certs: taken });
        self.trust_changed().await;
    }

    /// Holds a refused link connection open until this node's trust list
    /// changes, then says so, so the other node links again at once
    /// instead of at its next retry.
    async fn hold_refused(&self, mut conn: ServerConn<BoxStream>) {
        use std::sync::atomic::Ordering::SeqCst;
        if self.parked.fetch_add(1, SeqCst) >= MAX_PARKED {
            self.parked.fetch_sub(1, SeqCst);
            return;
        }
        let mut epoch = self.trust_epoch.subscribe();
        tokio::select! {
            Ok(()) = epoch.changed() => {
                if !self.links_stopped() {
                    let _ = conn
                        .send(Response::error(
                            ErrorCode::Unauthorized,
                            "this node's trust list changed: link again",
                        ))
                        .await;
                }
            }
            // The other node gave up, or sent something it should not.
            _ = conn.recv() => {}
            _ = tokio::time::sleep(PARK_FOR) => {}
        }
        self.parked.fetch_sub(1, SeqCst);
    }

    /// Reloads the trust list every `every`, so a change to it takes effect
    /// without a restart.
    pub fn watch_trust(self: &Arc<Self>, every: Duration) {
        let node = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(every).await;
                let Some(node) = node.upgrade() else { return };
                if node.links_stopped() {
                    return;
                }
                node.reload_trust().await;
            }
        });
    }

    /// Answers requests from the linked node `from`.
    fn link_handler(self: &Arc<Self>, from: String) -> Handler {
        let node = Arc::downgrade(self);
        Arc::new(move |request| {
            let node = node.clone();
            let from = from.clone();
            Box::pin(async move {
                match node.upgrade() {
                    Some(n) => n.handle_linked(request, &from).await,
                    None => Response::error(ErrorCode::Internal, "this node is stopping"),
                }
            })
        })
    }

    async fn open_link(self: &Arc<Self>, peer: &Peer) -> Result<(), LinkError> {
        let failed = |e: String| LinkError::Failed(e, None);
        let key = self
            .key
            .as_ref()
            .ok_or(failed("this node has no key".into()))?;
        let trust = self
            .trust
            .as_ref()
            .ok_or(failed("this node trusts no one".into()))?;
        let deadline = tokio::time::Instant::now() + LINK_DEADLINE;
        let mut client = tokio::time::timeout(HANDSHAKE_TIMEOUT, dial_encrypted(&peer.addr, key))
            .await
            .map_err(|_| failed("no answer to the handshake".into()))?
            .map_err(failed)?;
        let remote_static = client.1;
        let ours = identity::nonce();
        let reply = tokio::time::timeout_at(
            deadline,
            client.0.request(Request::Hello {
                node: self.name.clone(),
                nonce: ours.clone(),
            }),
        )
        .await
        .map_err(|_| failed("no answer to hello".into()))?
        .map_err(|e| failed(e.to_string()))?;
        let (name, their_key, proof, theirs, changes, certs) = match reply {
            Response::Challenge {
                node,
                key,
                proof,
                nonce,
                changes,
                certs,
            } => (node, key, proof, nonce, *changes, *certs),
            Response::Error { message, .. } => return Err(failed(message)),
            other => return Err(failed(format!("unexpected answer {other:?}"))),
        };
        let refuse = |reason: &str| {
            self.note_node(
                "link",
                serde_json::json!({"node": name, "addr": peer.addr, "state": "refused", "reason": reason}),
            );
        };
        // Only what concerns the node it says it is, before it has proved
        // its key; the rest once it has.
        let shows_certs = !certs.is_empty();
        let (before, after) = split_handshake(&name, &their_key, changes, certs);
        self.take_key_changes(before.0, &name).await;
        self.take_certificates(before.1, &name).await;
        match trust.by_key(&their_key) {
            Some(id) if id.node == name => {}
            Some(id) => {
                tracing::warn!(peer = %peer.addr, claimed = %name, key_of = %id.node, "link refused: key belongs to another node");
                refuse("key belongs to another node");
                return Err(failed(format!("{name}'s key belongs to {}", id.node)));
            }
            None => {
                tracing::warn!(peer = %peer.addr, node = %name, "link refused: untrusted key");
                refuse("untrusted key");
                return Err(failed(format!("{name}'s key is not trusted")));
            }
        }
        if !identity::verify(
            &their_key,
            &identity::accept_message(&ours, &name, &self.name),
            &proof,
        ) {
            return Err(failed(format!("{name} did not prove it holds its key")));
        }
        // The connection is encrypted to the key the trust list names, so
        // no node can relay another's handshake.
        if identity::link_public(&their_key) != Some(remote_static) {
            tracing::warn!(peer = %peer.addr, node = %name, "link refused: encryption key does not match");
            refuse("encryption key does not match");
            return Err(failed(format!(
                "{name}'s link is not encrypted to its trusted key"
            )));
        }
        if name == self.name {
            peer.st().retired = true;
            return Err(failed(format!("{} is this node", peer.addr)));
        }
        self.take_key_changes(after.0, &name).await;
        self.take_certificates(after.1, &name).await;
        if self.kept_link_to(&name, peer).is_some() {
            peer.st().name = Some(name);
            return Err(LinkError::Standby);
        }
        // The other node has proved its key: it may see every certificate
        // and key change this node knows of.
        let reply = tokio::time::timeout_at(
            deadline,
            client.0.request(Request::Link {
                node: self.name.clone(),
                addr: self.advertise.clone(),
                key: key.public(),
                proof: key.sign(&identity::dial_message(&theirs, &self.name, &name)),
                changes: self.known_key_changes(),
                certs: self.known_certificates(),
            }),
        )
        .await
        .map_err(|_| failed("no answer to link".into()))?
        .map_err(|e| failed(e.to_string()))?;
        match reply {
            Response::Linked { .. } => {}
            Response::Error {
                code: ErrorCode::AlreadyLinked,
                ..
            } => {
                // The other node keeps the link it has to this one.
                peer.st().name = Some(name);
                return Err(LinkError::Standby);
            }
            Response::Error { message, .. } => {
                // The other node refused: say so here too, so this node's
                // console shows why it is not linked.
                if peer.st().refused.as_deref() != Some(message.as_str()) {
                    refuse(&message);
                    peer.st().refused = Some(message.clone());
                }
                // A node that refused keeps the connection open to say
                // when its trust list changes.
                return Err(LinkError::Failed(message, Some(client.0)));
            }
            other => return Err(failed(format!("unexpected answer {other:?}"))),
        }
        let (reader, writer) = client.0.into_parts();
        let conn = TwoWay::start(reader, writer, self.link_handler(name.clone()));
        {
            let mut st = peer.st();
            st.refused = None;
            st.superseded = false;
            st.name = Some(name.clone());
            st.linked = true;
            st.certs = shows_certs;
            st.linked_at = next_link_order();
            st.key = Some(their_key.clone());
        }
        peer.set_conn(Some(conn));
        self.settle(&name).await;
        if peer.st().superseded {
            // Both nodes keep the link the other way.
            return Ok(());
        }
        tracing::info!(peer = %peer.addr, node = %name, "linked");
        self.note_node(
            "link",
            serde_json::json!({"node": name, "addr": peer.addr, "state": "linked", "dialled": true, "org": self.is_org(&name)}),
        );
        Ok(())
    }

    /// Refreshes the peer's participants. False when the link has failed.
    async fn poll(&self, peer: &Peer) -> bool {
        match self
            .ask(peer, Request::Participants, self.relay_timeout)
            .await
        {
            Some(Response::Participants { items }) => {
                peer.st().participants = items;
                true
            }
            _ => false,
        }
    }

    /// Asks the peer for what this node missed since it last asked, and
    /// takes it in as if it had been relayed. False when the link has failed.
    ///
    /// The cursor moves past what was taken and what can never be (a bad
    /// signature, a body that does not match its category), not past what
    /// this node cannot take yet: an origin whose certificate or key has
    /// not arrived, a recipient who has not joined. Then the same batch is
    /// asked for again at the next poll (what was taken already is
    /// recognised by id), for up to [`CATCH_UP_RETRY_FOR`], after which
    /// the cursor moves on without it, with a warning.
    async fn catch_up(self: &Arc<Self>, peer: &Peer) -> bool {
        let Some(name) = peer.name() else {
            return true;
        };
        loop {
            let after = self
                .cursors
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&name)
                .cloned();
            let (items, cursor, more) = match self
                .ask(
                    peer,
                    Request::CatchUp {
                        after: after.clone(),
                    },
                    self.relay_timeout,
                )
                .await
            {
                Some(Response::CaughtUp {
                    items,
                    cursor,
                    more,
                }) => (items, cursor, more),
                // A node that does not catch up yet: nothing to take in.
                Some(Response::Error { .. }) => return true,
                _ => return false,
            };
            let n = items.len();
            let mut taken = 0;
            let mut refused = Vec::new();
            let mut not_yet = Vec::new();
            for s in items {
                let id = s.envelope.id.clone();
                let origin = s.origin.clone();
                let from = s.envelope.from.clone();
                let conversation = crate::conversation_of(&*self.state.lock().await, &s.envelope);
                match self.take_missed(s, &name).await {
                    Missed::Taken => taken += 1,
                    Missed::Refused(why) => refused.push((id, origin, why)),
                    Missed::NotYet(why, untrusted) => {
                        not_yet.push((id, origin, why, from, conversation, untrusted))
                    }
                }
            }
            if n > 0 {
                tracing::debug!(peer = %name, offered = n, taken, "caught up");
                self.note_caught_up(&name, [n, taken, not_yet.len()]);
            }
            if !not_yet.is_empty() {
                let now = self.clock.now_ms();
                let since = {
                    let mut held = self.catch_up_held.lock().unwrap_or_else(|e| e.into_inner());
                    let entry = held.entry(name.clone()).or_insert((after.clone(), now));
                    if entry.0 != after {
                        *entry = (after.clone(), now);
                    }
                    entry.1
                };
                let retry = CATCH_UP_RETRY_FOR.as_millis() as u64;
                let items: Vec<WaitingItem> = not_yet
                    .into_iter()
                    .map(
                        |(id, origin, reason, from, conversation, untrusted)| WaitingItem {
                            id,
                            conversation,
                            from,
                            origin,
                            via: name.clone(),
                            reason,
                            untrusted,
                            since_ms: since,
                            drop_at_ms: since + retry,
                        },
                    )
                    .collect();
                if now.saturating_sub(since) < retry {
                    self.note_waiting(&name, items);
                    return true;
                }
                for w in items {
                    tracing::warn!(peer = %name, id = %w.id, origin = %w.origin, why = %w.reason, "gave up on a missed envelope");
                    self.note(
                        "gave-up",
                        &w.conversation,
                        serde_json::json!({"id": w.id, "from": w.from, "origin": w.origin, "via": w.via, "reason": w.reason, "untrusted": w.untrusted, "waited_ms": now.saturating_sub(w.since_ms)}),
                    );
                }
            }
            self.catch_up_held
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&name);
            self.waiting
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&name);
            for (id, origin, why) in refused {
                tracing::warn!(peer = %name, %id, %origin, %why, "missed envelope refused");
            }
            self.set_cursor(&name, cursor);
            if !more {
                return true;
            }
        }
    }

    /// Writes a `caught-up` entry when what `node` offered changed, or at
    /// most once per `caught_up_every` while it does not.
    fn note_caught_up(&self, node: &str, counts: [usize; 3]) {
        let now = self.clock.now_ms();
        {
            let mut last = self
                .caught_up_last
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some((was, at)) = last.get(node)
                && *was == counts
                && now.saturating_sub(*at) < self.caught_up_every.as_millis() as u64
            {
                return;
            }
            last.insert(node.to_owned(), (counts, now));
        }
        let [offered, taken, waiting] = counts;
        self.note_node(
            "caught-up",
            serde_json::json!({"node": node, "offered": offered, "taken": taken, "waiting": waiting}),
        );
    }

    /// Keeps what `node` offered and this node could not take yet, for
    /// `noosphere waiting`, and journals each one the first time, in its
    /// conversation, so `trace` and the console show it.
    fn note_waiting(&self, node: &str, items: Vec<WaitingItem>) {
        let mut waiting = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        let before = waiting.get(node).cloned().unwrap_or_default();
        for w in &items {
            if !before.iter().any(|b| b.id == w.id) {
                tracing::warn!(peer = %node, id = %w.id, origin = %w.origin, why = %w.reason, "a missed envelope is waiting");
                self.note(
                    "waiting",
                    &w.conversation,
                    serde_json::json!({"id": w.id, "from": w.from, "origin": w.origin, "via": w.via, "reason": w.reason, "untrusted": w.untrusted, "drop_at_ms": w.drop_at_ms}),
                );
            }
        }
        waiting.insert(node.to_owned(), items);
    }

    /// Takes one envelope a catch-up offered, and says whether it may be
    /// taken later if not now.
    async fn take_missed(self: &Arc<Self>, s: Signed, hop: &str) -> Missed {
        // Its origin's certificate, or a change of its key, may arrive
        // later, over this link or another: not refused for good, and not
        // journalled as refused at each try.
        if self
            .trust
            .as_ref()
            .is_none_or(|t| t.by_name(&s.origin).is_none())
        {
            return Missed::NotYet(format!("{} is not a trusted node yet", s.origin), true);
        }
        match self
            .accept_relay(s.envelope, s.origin, s.signature, hop)
            .await
        {
            Response::Error {
                code: ErrorCode::NotJoined | ErrorCode::NotParticipating,
                message,
            } => Missed::NotYet(message, false),
            Response::Error { message, .. } => Missed::Refused(message),
            _ => Missed::Taken,
        }
    }

    fn set_cursor(&self, peer: &str, cursor: Cursor) {
        let mut cursors = self.cursors.lock().unwrap_or_else(|e| e.into_inner());
        if cursors.get(peer) == Some(&cursor) {
            return;
        }
        cursors.insert(peer.to_owned(), cursor);
        if let Some(path) = &self.cursor_file {
            let json = serde_json::to_string_pretty(&*cursors).expect("cursors serialise");
            let tmp = path.with_extension("tmp");
            if let Err(e) = noosphere_transport::private::write_private(&tmp, json)
                .and_then(|_| std::fs::rename(&tmp, path))
            {
                tracing::warn!(path = %path.display(), error = %e, "could not save link cursors");
            }
        }
    }

    /// Answers a catch-up from `node`: what this node passed on since
    /// `after` that is for it, by mesh or addressed to its participants,
    /// and that did not come from it. An org node, as the trust list marks
    /// it, also gets what is addressed to others, to hold or pass on, but
    /// not what came here from another org node: it has its own link there.
    fn answer_catch_up(&self, after: Option<Cursor>, node: &str) -> Response {
        let Some((_, id)) = self.trust.as_ref().and_then(|t| t.by_name(node)) else {
            return Response::error(ErrorCode::Unauthorized, format!("{node} is not trusted"));
        };
        let theirs = id.prefix();
        let now = self.clock.now_ms();
        let hold = self.hold.as_millis() as u64;
        let (items, cursor, more) = self
            .relay_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .since(after.as_ref(), now, hold, CATCH_UP_BATCH, |l| {
                let s = &l.signed;
                let via = l.via.as_deref();
                s.origin != node
                    && via != Some(node)
                    && !(id.org && via.is_some_and(|v| self.is_org(v)))
                    // Reports are for org nodes only.
                    && (id.org || s.envelope.category.as_str() != defaults::REPORT)
                    && match &s.envelope.to {
                        Recipient::Mesh => true,
                        Recipient::Participant(p) => id.org || p.as_str().starts_with(&theirs),
                    }
            });
        Response::CaughtUp {
            items,
            cursor,
            more,
        }
    }

    /// Sends one request over a peer's link. `None`, and the link closed,
    /// if it fails or takes longer than `within`.
    async fn ask(&self, peer: &Peer, request: Request, within: Duration) -> Option<Response> {
        let conn = peer.conn()?;
        match tokio::time::timeout(within, conn.request(request)).await {
            Ok(Ok(r)) => Some(r),
            Ok(Err(e)) => {
                tracing::debug!(peer = %peer.addr, error = %e, "link request failed");
                conn.close().await;
                None
            }
            Err(_) => {
                tracing::warn!(peer = %peer.addr, "link request timed out");
                conn.close().await;
                None
            }
        }
    }

    /// The copy of a local participant's envelope that leaves this machine:
    /// ids carry this node's prefix, and an intent loses its plan unless
    /// the sender shares plans in full: kept back until a match, or for good.
    /// None if the sender's id is too long to carry the prefix, which a
    /// join refuses.
    pub(crate) fn outgoing(&self, envelope: &Envelope, share: SharePlans) -> Option<Envelope> {
        let mut out = envelope.clone();
        out.from = self.qualify(&envelope.from)?;
        if share != SharePlans::Full
            && out.category.as_str() == defaults::INTENT
            && let Ok(mut intent) = out.body_as::<Intent>()
            && intent.plan.is_some()
        {
            intent.plan = None;
            intent.plan_withheld = share == SharePlans::OnMatch;
            intent.plan_private = share == SharePlans::Never;
            out.body = serde_json::to_value(intent).expect("intents serialise");
        }
        Some(out)
    }

    /// Signs an outgoing envelope as its origin, logs it for nodes that are
    /// away, and passes it to each peer at once. Returns the participants
    /// it reached there.
    pub(crate) async fn relay(
        self: &Arc<Self>,
        peers: Vec<Arc<Peer>>,
        envelope: &Envelope,
    ) -> Vec<ParticipantId> {
        let Some(key) = &self.key else {
            return vec![];
        };
        let signature = key.sign_envelope(envelope);
        let reached = if peers.is_empty() {
            vec![]
        } else {
            self.pass_on(
                peers,
                envelope,
                &self.name.clone(),
                &signature,
                self.relay_timeout,
            )
            .await
        };
        // Logged after the push, so a peer's catch-up does not take it
        // while the push is on its way.
        self.log_relay(
            Signed {
                envelope: envelope.clone(),
                origin: self.name.clone(),
                signature,
            },
            None,
        );
        reached
    }

    async fn pass_on(
        self: &Arc<Self>,
        peers: Vec<Arc<Peer>>,
        envelope: &Envelope,
        origin: &str,
        signature: &str,
        within: Duration,
    ) -> Vec<ParticipantId> {
        let mut tasks = tokio::task::JoinSet::new();
        for peer in peers {
            let node = self.clone();
            let request = Request::Relay {
                envelope: envelope.clone(),
                origin: origin.to_owned(),
                signature: signature.to_owned(),
            };
            tasks.spawn(async move {
                match node.ask(&peer, request, within).await {
                    Some(Response::Relayed { delivered }) => delivered,
                    Some(Response::Error {
                        code: ErrorCode::NotJoined,
                        message,
                    }) => {
                        tracing::debug!(peer = %peer.addr, %message, "not for that node");
                        vec![]
                    }
                    Some(Response::Error { message, .. }) => {
                        tracing::warn!(peer = %peer.addr, %message, "relay refused");
                        vec![]
                    }
                    _ => vec![],
                }
            });
        }
        let mut all = Vec::new();
        while let Some(r) = tasks.join_next().await {
            all.extend(r.unwrap_or_default());
        }
        all
    }

    /// Checks that `envelope` was published on `origin`, by one of its
    /// participants, and signed by it. The trusted identity of `origin`.
    fn check_origin(
        &self,
        envelope: &Envelope,
        origin: &str,
        signature: &str,
    ) -> Result<NodeIdentity, Response> {
        let unauthorized = |m: String| Err(Response::error(ErrorCode::Unauthorized, m));
        let Some(trust) = &self.trust else {
            return unauthorized("this node trusts no one".into());
        };
        let Some((key, id)) = trust.by_name(origin) else {
            return unauthorized(format!("{origin} is not a trusted node"));
        };
        if origin == self.name {
            return unauthorized(format!("{origin} is this node"));
        }
        if !identity::verify_envelope(&key, envelope, signature) {
            return unauthorized(format!("{} is not signed by {origin}", envelope.id));
        }
        if !envelope.from.as_str().starts_with(&id.prefix()) {
            return unauthorized(format!(
                "{origin} cannot speak for {}; its participants are {}…",
                envelope.from,
                id.prefix()
            ));
        }
        Ok(id)
    }

    /// Accepts an envelope a linked node passed on: delivers it here, and
    /// on an org node passes it on to the other links.
    async fn accept_relay(
        self: &Arc<Self>,
        envelope: Envelope,
        origin: String,
        signature: String,
        hop: &str,
    ) -> Response {
        if let Err(e) = crate::check_body(&envelope.category, &envelope.body) {
            return Response::error(
                ErrorCode::BadRequest,
                format!("body does not match category {}: {e}", envelope.category),
            );
        }
        if let Err(r) = self.check_origin(&envelope, &origin, &signature) {
            tracing::warn!(node = %hop, %origin, id = %envelope.id, "relay refused");
            if let Response::Error { message, .. } = &r {
                // In the conversation it belongs to, so `trace` shows it there.
                let conversation = crate::conversation_of(&*self.state.lock().await, &envelope);
                self.note(
                    "passed-on",
                    &conversation,
                    serde_json::json!({"id": envelope.id, "direction": "in", "via": hop, "origin": origin, "from": envelope.from, "refused": message}),
                );
            }
            return r;
        }
        if envelope.category.as_str() == defaults::REPORT {
            return self.accept_report(envelope, origin, signature, hop).await;
        }
        // As this node keeps it: its own participants without the prefix.
        let mut here = envelope.clone();
        if let Recipient::Participant(to) = &envelope.to {
            here.to = Recipient::Participant(self.localize(to));
        }
        let now = self.clock.now_ms();
        // Addressed to someone of this node who has not joined: keep it for
        // when they do.
        let mut park = false;
        let (deliveries, onward, checks, conversation) = {
            let st = self.state.lock().await;
            if st.store.get(&envelope.id).is_some() {
                return Response::Relayed { delivered: vec![] };
            }
            let ours = matches!(&envelope.to, Recipient::Participant(p) if p.as_str().starts_with(&self.prefix()));
            // From another org node: pass on to people's nodes only.
            let from_org = self.hub && self.is_org(hop);
            let onward_ok = |p: &Arc<Peer>| {
                let n = p.name();
                n.as_deref() != Some(hop)
                    && n.as_deref() != Some(&origin)
                    && !(from_org && n.as_deref().is_some_and(|n| self.is_org(n)))
            };
            let onward = match &here.to {
                Recipient::Participant(to) if !st.members.contains_key(to) => {
                    match self.hub.then(|| self.peer_with(to)).flatten() {
                        Some(p) if onward_ok(&p) => vec![p],
                        // Its node is away: hold it, for when it links again.
                        _ if self.hub && self.on_trusted_node(to, Some(hop)) => vec![],
                        _ if ours => {
                            park = true;
                            vec![]
                        }
                        _ => return not_joined(to),
                    }
                }
                Recipient::Participant(_) => vec![],
                Recipient::Mesh if self.hub => {
                    self.linked_peers().into_iter().filter(onward_ok).collect()
                }
                Recipient::Mesh => vec![],
            };
            let mut checks = Vec::new();
            match self.plan_deliveries_checked(&st, &here, now, &mut checks) {
                Ok(d) => (d, onward, checks, crate::conversation_of(&st, &here)),
                Err(r) => return r,
            }
        };

        // A participant here matched an intent whose plan was kept back:
        // fetch it before delivering.
        let mut deliveries = deliveries;
        let withheld = here.category.as_str() == defaults::INTENT
            && here.body.get("plan_withheld") == Some(&serde_json::Value::Bool(true));
        if withheld && !deliveries.is_empty() {
            let fetched = self.fetch_plan(&envelope.id, &origin, hop).await;
            self.note(
                "plan-fetched",
                &conversation,
                serde_json::json!({"id": envelope.id, "direction": "in", "from": origin, "ok": fetched.is_some()}),
            );
            match fetched {
                Some(full) => {
                    here.body = full.body;
                    for (_, d) in &mut deliveries {
                        d.envelope.body = here.body.clone();
                    }
                }
                None => {
                    tracing::warn!(id = %envelope.id, %origin, "could not fetch the plan; delivering without it")
                }
            }
        }

        let delivered = {
            let mut st = self.state.lock().await;
            if st.store.get(&envelope.id).is_some() {
                return Response::Relayed { delivered: vec![] };
            }
            let delivered = self.push_deliveries(&mut st, &here, deliveries, now);
            st.store.append(here.clone());
            if park {
                self.park(&mut st, here.clone(), now);
            }
            delivered
        };
        tracing::info!(id = %envelope.id, from = %envelope.from, %origin, via = %hop, category = %envelope.category, delivered_to = delivered.len(), withheld, "relayed in");
        let mut entry = serde_json::json!({
            "id": envelope.id,
            "direction": "in",
            "from": envelope.from,
            "category": envelope.category,
            "origin": origin,
            "via": hop,
            "delivered": delivered,
        });
        if let Some(p) = crate::parent(&here) {
            entry["in_reply_to"] = serde_json::json!(p);
        }
        if let Recipient::Participant(to) = &here.to {
            entry["to"] = serde_json::json!(to);
        }
        self.note("passed-on", &conversation, entry);
        if matches!(here.to, Recipient::Mesh)
            && self
                .registry
                .get(&here.category)
                .is_none_or(|d| d.relevance_checked)
        {
            self.note_checks(&conversation, &here, checks, &delivered);
        }
        if !delivered.is_empty() {
            self.arrived.notify_waiters();
        }
        let mut all: Vec<ParticipantId> =
            delivered.iter().filter_map(|p| self.qualify(p)).collect();
        if !onward.is_empty() {
            let onward_names: Vec<String> = onward.iter().filter_map(|p| p.name()).collect();
            // Shorter than the sender's own wait, so its count includes
            // ours; shorter again a hop further on.
            let within = self
                .relay_timeout
                .mul_f32(if self.is_org(hop) { 0.4 } else { 0.66 });
            let further = self
                .pass_on(onward, &envelope, &origin, &signature, within)
                .await;
            tracing::info!(id = %envelope.id, passed_on_to = further.len(), "passed on");
            self.note(
                "passed-on",
                &conversation,
                serde_json::json!({"id": envelope.id, "direction": "out", "to": onward_names, "reached": further}),
            );
            all.extend(further);
        }
        if self.hub {
            self.log_relay(
                Signed {
                    envelope,
                    origin,
                    signature,
                },
                Some(hop),
            );
        }
        Response::Relayed { delivered: all }
    }

    /// Takes a report from a person's node: an org node keeps its counts in
    /// its journal and passes it on to the other org nodes; any other node
    /// has no use for it. It is delivered to no participant.
    async fn accept_report(
        self: &Arc<Self>,
        envelope: Envelope,
        origin: String,
        signature: String,
        hop: &str,
    ) -> Response {
        if !self.hub {
            return Response::Relayed { delivered: vec![] };
        }
        {
            let mut st = self.state.lock().await;
            if st.store.get(&envelope.id).is_some() {
                return Response::Relayed { delivered: vec![] };
            }
            st.store.append(envelope.clone());
        }
        // Checked with the category on the way in: the journal keeps the
        // fields a report has, and no others.
        let mut entry =
            crate::report::check_report(&envelope.body).unwrap_or_else(|_| serde_json::json!({}));
        entry["direction"] = serde_json::json!("in");
        entry["node"] = serde_json::json!(origin);
        entry["via"] = serde_json::json!(hop);
        self.note_node("reported", entry);
        // On to the other org nodes, only from a person's node.
        if !self.is_org(hop) {
            let orgs: Vec<_> = self
                .linked_peers()
                .into_iter()
                .filter(|p| p.name().is_some_and(|n| n != hop && self.is_org(&n)))
                .collect();
            if !orgs.is_empty() {
                let within = self.relay_timeout.mul_f32(0.4);
                self.pass_on(orgs, &envelope, &origin, &signature, within)
                    .await;
            }
        }
        self.log_relay(
            Signed {
                envelope,
                origin,
                signature,
            },
            Some(hop),
        );
        Response::Relayed { delivered: vec![] }
    }

    /// Gets an intent's plan from the node it was published on: directly if
    /// linked to it, else through the node it came from, else through any
    /// linked node that answers.
    pub(crate) async fn fetch_plan(
        &self,
        id: &MessageId,
        origin: &str,
        hop: &str,
    ) -> Option<Envelope> {
        let mut tried: Vec<Arc<Peer>> = Vec::new();
        let first = self.peer_named(origin).or_else(|| self.peer_named(hop));
        for peer in first.into_iter().chain(self.linked_peers()) {
            if tried.iter().any(|p| Arc::ptr_eq(p, &peer)) {
                continue;
            }
            tried.push(peer.clone());
            if let Some(e) = self.fetch_from(&peer, id, origin).await {
                return Some(e);
            }
        }
        None
    }

    async fn fetch_from(&self, peer: &Peer, id: &MessageId, origin: &str) -> Option<Envelope> {
        let reply = self
            .ask(
                peer,
                Request::Fetch { id: id.clone() },
                self.relay_timeout.mul_f32(0.5),
            )
            .await?;
        match reply {
            Response::Fetched {
                envelope,
                origin: o,
                signature,
            } if &envelope.id == id && o == origin => {
                match self.check_origin(&envelope, &o, &signature) {
                    Ok(_) => Some(*envelope),
                    Err(_) => None,
                }
            }
            Response::Error { message, .. } => {
                tracing::warn!(%id, %message, "fetch refused");
                None
            }
            _ => None,
        }
    }

    /// Answers a fetch: the whole intent if it was published here, else, on
    /// an org node, the answer of the node it was published on, directly or,
    /// asked by a person's node, through the other org nodes.
    async fn answer_fetch(self: &Arc<Self>, id: MessageId, hop: &str) -> Response {
        let stored = self.state.lock().await.store.get(&id);
        let Some(e) = stored else {
            return Response::error(ErrorCode::NotFound, format!("{id} is not known here"));
        };
        if e.category.as_str() != defaults::INTENT {
            return Response::error(ErrorCode::BadRequest, format!("{id} is not an intent"));
        }
        if self.published_here(&e) {
            let private = self
                .state
                .lock()
                .await
                .members
                .get(&e.from)
                .is_some_and(|m| m.config.share_plans == SharePlans::Never);
            if private {
                tracing::info!(%id, to = %hop, "plan fetch refused: the sender keeps plans on this machine");
                self.note(
                    "plan-fetched",
                    &id,
                    serde_json::json!({"id": id, "direction": "out", "by": hop, "ok": false, "reason": "kept on this machine"}),
                );
                return Response::error(
                    ErrorCode::NotFound,
                    format!("{id}'s sender keeps plans on its own machine"),
                );
            }
            let Some(key) = &self.key else {
                return Response::error(ErrorCode::Internal, "this node has no key");
            };
            let Some(full) = self.outgoing(&e, SharePlans::Full) else {
                return Response::error(ErrorCode::NotFound, format!("{id} cannot be named here"));
            };
            tracing::info!(%id, to = %hop, "plan fetched");
            self.note(
                "plan-fetched",
                &id,
                serde_json::json!({"id": id, "direction": "out", "by": hop, "ok": true}),
            );
            return Response::Fetched {
                signature: key.sign_envelope(&full),
                envelope: Box::new(full),
                origin: self.name.clone(),
            };
        }
        // Published elsewhere: pass the fetch on to its node.
        let origin = e.from.as_str().split('/').nth(1).unwrap_or_default();
        if !self.hub || origin == hop {
            return Response::error(ErrorCode::NotFound, format!("{id} was not published here"));
        }
        let from_org = self.is_org(hop);
        if let Some(peer) = self.peer_named(origin) {
            let within = self.relay_timeout.mul_f32(if from_org { 0.3 } else { 0.4 });
            let r = self
                .ask(&peer, Request::Fetch { id: id.clone() }, within)
                .await
                .unwrap_or_else(|| {
                    Response::error(ErrorCode::NotFound, format!("{origin} did not answer"))
                });
            // Passed through here: which node read the plan, from which.
            self.note(
                "plan-fetched",
                &id,
                serde_json::json!({"id": id, "direction": "via", "by": hop, "from": origin, "ok": matches!(r, Response::Fetched { .. })}),
            );
            return r;
        }
        if !from_org {
            for peer in self.linked_peers() {
                let Some(name) = peer.name() else { continue };
                if name == hop || !self.is_org(&name) {
                    continue;
                }
                let within = self.relay_timeout.mul_f32(0.4);
                if let Some(r @ Response::Fetched { .. }) = self
                    .ask(&peer, Request::Fetch { id: id.clone() }, within)
                    .await
                {
                    return r;
                }
            }
        }
        Response::error(ErrorCode::NotFound, format!("not linked to {origin}"))
    }

    /// The participants this node lists to linked node `to`: its own, with
    /// full ids, and on an org node everyone it knows, or, to another org
    /// node, those on people's nodes linked here.
    async fn link_participants(&self, to: &str) -> Response {
        let now = self.clock.now_ms();
        let st = self.state.lock().await;
        let mut items: Vec<ParticipantInfo> = st
            .members
            .iter()
            .filter(|(_, m)| m.config.participate)
            .filter_map(|(id, m)| {
                Some(ParticipantInfo {
                    id: self.qualify(id)?,
                    presence: m.presence.clone(),
                    joined_at_ms: m.joined_at_ms,
                    held: m.held(),
                    ambassador: m.ambassador_present(now),
                    node: Some(self.name.clone()),
                })
            })
            .collect();
        drop(st);
        if self.hub {
            let to_org = self.is_org(to);
            items.extend(
                self.remote_participants(&BTreeSet::new())
                    .into_iter()
                    // To an org node, only those on people's nodes linked
                    // here: it lists the rest itself.
                    .filter(|p| {
                        !to_org
                            || p.node
                                .as_deref()
                                .is_some_and(|n| !self.is_org(n) && self.linked_directly(n))
                    }),
            );
        }
        Response::Participants { items }
    }

    /// A node that linked here has closed its link. Journalled as lost only
    /// when this node has no other link to it.
    fn link_closed(&self, name: &str) {
        tracing::info!(node = %name, "link closed");
        let other = self
            .peers()
            .iter()
            .any(|p| p.is_linked() && p.name().as_deref() == Some(name));
        if !other && !self.links_stopped() {
            self.note_node(
                "link",
                serde_json::json!({"node": name, "state": "lost", "dialled": false}),
            );
        }
    }

    /// Carries a link another node opened, once its handshake is done:
    /// the same as a link this node dialled, until it closes.
    async fn run_accepted(
        self: &Arc<Self>,
        name: String,
        addr: Option<String>,
        key: String,
        certs: bool,
        conn: ServerConn<BoxStream>,
    ) {
        let peer = Arc::new(Peer::new(
            addr.unwrap_or_else(|| "(linked in)".into()),
            false,
        ));
        let (reader, writer) = conn.into_parts();
        let two_way = TwoWay::start(reader, writer, self.link_handler(name.clone()));
        {
            let mut st = peer.st();
            st.name = Some(name.clone());
            st.linked = true;
            st.linked_at = next_link_order();
            st.key = Some(key);
            st.certs = certs;
        }
        peer.set_conn(Some(two_way));
        self.peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(peer.clone());
        self.settle(&name).await;
        self.run_link(&peer).await;
        let superseded = peer.st().superseded;
        peer.down();
        self.peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|p| !Arc::ptr_eq(p, &peer));
        if !superseded {
            self.link_closed(&name);
        }
    }

    /// Answers one step of a link's handshake.
    async fn handle_link(self: &Arc<Self>, request: Request, link: &mut LinkState) -> Response {
        match (request, &*link) {
            (Request::EnrollInfo, LinkState::New { .. }) => match &self.enroller {
                Some(e) => {
                    let mut info = e.info();
                    info.cert = self.own_cert();
                    Response::EnrollInfo {
                        info: Box::new(info),
                    }
                }
                None => Response::error(ErrorCode::Unauthorized, "this node does not enroll nodes"),
            },
            (Request::Enroll { node, key, token }, LinkState::New { remote }) => {
                self.answer_enroll(&node, &key, &token, *remote).await
            }
            (Request::Hello { node, nonce }, LinkState::New { remote }) => {
                let (Some(key), Some(_)) = (&self.key, &self.trust) else {
                    return Response::error(ErrorCode::Unauthorized, "this node takes no links");
                };
                let ours = identity::nonce();
                let proof = key.sign(&identity::accept_message(&nonce, &self.name, &node));
                *link = LinkState::Challenged {
                    node,
                    nonce: ours.clone(),
                    remote: *remote,
                };
                // Whoever asks has not proved anything yet: only what
                // makes this node's own key trusted, its certificate and
                // the changes of its key. The rest follows once linked.
                Response::Challenge {
                    node: self.name.clone(),
                    key: key.public(),
                    proof,
                    nonce: ours,
                    changes: Box::new(
                        self.known_key_changes()
                            .into_iter()
                            .filter(|c| c.node == self.name)
                            .collect(),
                    ),
                    certs: Box::new(self.own_cert().into_iter().collect()),
                }
            }
            (
                Request::Link {
                    node,
                    addr,
                    key,
                    proof,
                    changes,
                    certs,
                },
                LinkState::Challenged {
                    node: said,
                    nonce: ours,
                    remote,
                },
            ) => {
                let refuse = |reason: &str| {
                    self.note_node(
                        "link",
                        serde_json::json!({"node": node, "state": "refused", "reason": reason}),
                    );
                };
                let trust = self.trust.as_ref().expect("checked at hello");
                // Only what concerns the node it says it is, before it has
                // proved its key; the rest once it has.
                let shows_certs = !certs.is_empty();
                let (before, after) = split_handshake(&node, &key, changes, certs);
                self.take_key_changes(before.0, &node).await;
                self.take_certificates(before.1, &node).await;
                let who = match trust.by_key(&key) {
                    Some(id) if id.node == node && &node == said => id,
                    _ => {
                        tracing::warn!(%node, "link refused: untrusted key");
                        refuse("untrusted key");
                        *link = LinkState::Refused;
                        return Response::error(
                            ErrorCode::Unauthorized,
                            format!("this node does not trust {node}'s key"),
                        );
                    }
                };
                if !identity::verify(
                    &key,
                    &identity::dial_message(ours, &node, &self.name),
                    &proof,
                ) {
                    tracing::warn!(%node, "link refused: bad proof");
                    refuse("bad proof");
                    return Response::error(ErrorCode::Unauthorized, "proof does not match");
                }
                if identity::link_public(&key) != Some(*remote) {
                    tracing::warn!(%node, "link refused: encryption key does not match");
                    refuse("encryption key does not match");
                    return Response::error(
                        ErrorCode::Unauthorized,
                        "the link is not encrypted to your trusted key",
                    );
                }
                if node == self.name {
                    return Response::error(
                        ErrorCode::BadRequest,
                        format!("this node is also called {node}"),
                    );
                }
                self.take_key_changes(after.0, &node).await;
                self.take_certificates(after.1, &node).await;
                // The two nodes already have the link both keep, and this
                // node dialled it. A second link dialled by the other node
                // replaces its first: that node restarted, or lost it.
                let kept = self.linked_peers().into_iter().any(|p| {
                    p.dialled && p.name().as_deref() == Some(&node) && self.keeps(&node, true)
                });
                if kept {
                    tracing::debug!(%node, "already linked the way both keep");
                    return Response::error(
                        ErrorCode::AlreadyLinked,
                        format!("already linked to {node}"),
                    );
                }
                tracing::info!(%node, person = %who.person, addr = addr.as_deref().unwrap_or("-"), "link accepted");
                self.note_node(
                    "link",
                    serde_json::json!({"node": node, "person": who.person, "state": "linked", "dialled": false, "org": who.org}),
                );
                *link = LinkState::Linked {
                    node,
                    addr,
                    key,
                    certs: shows_certs,
                };
                Response::Linked {
                    node: self.name.clone(),
                }
            }
            _ => Response::error(
                ErrorCode::Unauthorized,
                "send hello, then link, before anything else",
            ),
        }
    }

    /// Signs a certificate for `key` as `node` if the enroller takes
    /// `token`, takes it, and passes it on.
    async fn answer_enroll(
        &self,
        node: &str,
        key: &str,
        token: &str,
        remote: [u8; 32],
    ) -> Response {
        let Some(enroller) = &self.enroller else {
            return Response::error(ErrorCode::Unauthorized, "this node does not enroll nodes");
        };
        let refuse = |reason: String| {
            tracing::warn!(%node, %reason, "enrollment refused");
            self.audit(
                "enroll",
                serde_json::json!({"node": node, "state": "refused", "reason": reason}),
            );
            Response::error(ErrorCode::Unauthorized, reason)
        };
        // Whoever enrolls a key must hold it: the connection is encrypted
        // to it.
        if identity::link_public(key) != Some(remote) {
            return refuse("the connection is not encrypted to that key".into());
        }
        let cert = match enroller.enroll(token, node, key).await {
            Ok(cert) => cert,
            Err(e) => return refuse(e),
        };
        let who = crate::cert::identity_of(&cert);
        // A node name belongs to one person or team at a time.
        let held = self.trust.as_ref().and_then(|t| t.by_name(node));
        if let Some((_, held)) = &held
            && held.person != who.person
        {
            return refuse(format!("node name {node} belongs to {}", held.person));
        }
        // The same key enrolling again is a renewal.
        let renewal = held.is_some_and(|(k, _)| k == key);
        tracing::info!(%node, person = %who.person, until = cert.not_after, renewal, "enrolled");
        self.audit(
            "enroll",
            serde_json::json!({"node": node, "person": who.person, "node_kind": cert.kind, "subject": cert.subject, "groups": cert.groups, "state": if renewal { "renewed" } else { "enrolled" }, "until": cert.not_after}),
        );
        self.take_certificates(vec![cert.clone()], node).await;
        if self
            .trust
            .as_ref()
            .and_then(|t| t.by_key(key))
            .is_none_or(|id| id.node != node)
        {
            return refuse(format!("{node} or its key is revoked"));
        }
        Response::Enrolled {
            cert: Box::new(cert),
        }
    }

    /// Answers one request from a linked node, over a link either opened.
    async fn handle_linked(self: &Arc<Self>, request: Request, from: &str) -> Response {
        match request {
            Request::Ping => Response::Pong {
                version: noosphere_transport::PROTOCOL_VERSION,
                release: Some(crate::RELEASE.into()),
            },
            Request::Participants => self.link_participants(from).await,
            Request::Relay {
                envelope,
                origin,
                signature,
            } => {
                tracing::debug!(node = %from, id = %envelope.id, "relay");
                self.accept_relay(envelope, origin, signature, from).await
            }
            Request::Fetch { id } => self.answer_fetch(id, from).await,
            Request::CatchUp { after } => self.answer_catch_up(after, from),
            Request::KeyChanges { changes } => {
                self.take_key_changes(changes, from).await;
                Response::Noted { seq: 0 }
            }
            Request::Certificates { certs } => {
                self.take_certificates(certs, from).await;
                Response::Noted { seq: 0 }
            }
            Request::Revocations { revoked } => {
                self.take_revocations(revoked, from).await;
                Response::Noted { seq: 0 }
            }
            _ => Response::error(
                ErrorCode::Unauthorized,
                "a link may only relay, fetch, catch up and list participants",
            ),
        }
    }
}

/// What a node showed in its handshake, split into what it may show before
/// proving it holds `key` as `node` (its own key changes and its own
/// certificate for that key: under certificate trust that certificate is
/// what makes the key trusted) and the rest, taken once it has proved it.
#[allow(clippy::type_complexity)]
fn split_handshake(
    node: &str,
    key: &str,
    changes: Vec<KeyChange>,
    certs: Vec<NodeCert>,
) -> (
    (Vec<KeyChange>, Vec<NodeCert>),
    (Vec<KeyChange>, Vec<NodeCert>),
) {
    let (mut own_changes, other_changes): (Vec<_>, Vec<_>) =
        changes.into_iter().partition(|c| c.node == node);
    let (mut own_certs, other_certs): (Vec<_>, Vec<_>) = certs
        .into_iter()
        .partition(|c| c.node == node && c.key == key);
    own_changes.truncate(PRE_PROOF_CHANGES);
    own_certs.truncate(PRE_PROOF_CERTS);
    ((own_changes, own_certs), (other_changes, other_certs))
}

/// What became of one envelope a catch-up offered.
enum Missed {
    Taken,
    /// Never: a bad signature, a body that does not match its category.
    Refused(String),
    /// Not yet, and maybe later; true when its origin is not trusted.
    NotYet(String, bool),
}

/// Why a link could not be opened.
enum LinkError {
    /// The two nodes already have the link both keep: wait for it to close.
    Standby,
    /// Why, and the connection if the other node refused and holds it open
    /// to say when its trust list changes.
    Failed(String, Option<Client<BoxStream>>),
}

/// Where a link connection is in its handshake. `remote` is the key the
/// connection is encrypted to.
enum LinkState {
    New {
        remote: [u8; 32],
    },
    Challenged {
        node: String,
        nonce: String,
        remote: [u8; 32],
    },
    Linked {
        node: String,
        addr: Option<String>,
        key: String,
        certs: bool,
    },
    /// The other node's key is not trusted here.
    Refused,
}

/// Opens an encrypted connection to the node at `addr`, ready for its
/// handshake, and the key it is encrypted to. Nodes use it to link; tests
/// use it to speak the link protocol by hand.
pub async fn dial_encrypted(
    addr: &str,
    key: &NodeKey,
) -> Result<(Client<BoxStream>, [u8; 32]), String> {
    let stream = TcpDialer::new(addr)
        .dial()
        .await
        .map_err(|e| e.to_string())?;
    let enc = noise::dial(stream, &key.link_key())
        .await
        .map_err(|e| e.to_string())?;
    Ok((
        Client::new(Box::new(enc.stream) as BoxStream),
        enc.remote_static,
    ))
}

/// Limits on link connections that are not linked yet. The defaults are
/// what [`serve_links`] uses; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct LinkLimits {
    /// From accepting a connection until it is linked: encryption, hello,
    /// and the proof of each key.
    pub deadline: Duration,
    /// The longest wait for each request until then.
    pub idle: Duration,
    /// The most connections not linked yet at once: one more is closed at
    /// once, until one of them links or closes.
    pub unlinked: usize,
    /// How long a connection that asked how to enroll may wait to enroll,
    /// and how many may wait at once. They do not count as unlinked.
    pub enroll_wait: Duration,
    pub enrolling: usize,
}

impl Default for LinkLimits {
    fn default() -> Self {
        Self {
            deadline: LINK_DEADLINE,
            idle: LINK_IDLE,
            unlinked: MAX_UNLINKED,
            enroll_wait: ENROLL_WAIT,
            enrolling: MAX_ENROLLING,
        }
    }
}

/// Accepts links from other nodes until the acceptor fails for good. Only
/// link requests are answered here; participants use the local socket.
pub async fn serve_links<A: Acceptor>(node: Arc<Node>, acceptor: A) -> std::io::Result<()> {
    serve_links_with(node, acceptor, LinkLimits::default()).await
}

/// As [`serve_links`], with `limits` on connections not linked yet.
pub async fn serve_links_with<A: Acceptor>(
    node: Arc<Node>,
    mut acceptor: A,
    limits: LinkLimits,
) -> std::io::Result<()> {
    let unlinked = Arc::new(tokio::sync::Semaphore::new(limits.unlinked));
    let enrolling = Arc::new(tokio::sync::Semaphore::new(limits.enrolling));
    // Whether connections are being turned away, so that is logged once
    // each time it starts.
    let mut full = false;
    loop {
        let stream = match acceptor.accept().await {
            Ok(s) => s,
            Err(e) => {
                crate::accept_failed(e, "links").await?;
                continue;
            }
        };
        let Ok(permit) = unlinked.clone().try_acquire_owned() else {
            if !full {
                tracing::warn!(
                    max = limits.unlinked,
                    "too many link connections not linked yet: closing new ones"
                );
                full = true;
            }
            drop(stream);
            continue;
        };
        full = false;
        tokio::spawn(node.clone().take_link(
            Box::new(stream) as BoxStream,
            permit,
            enrolling.clone(),
            limits,
        ));
    }
}

impl Node {
    /// Carries one connection to the link listener through its handshake,
    /// within `limits`, and then the link. `permit` counts it as not linked
    /// yet until then.
    async fn take_link(
        self: Arc<Self>,
        stream: BoxStream,
        permit: tokio::sync::OwnedSemaphorePermit,
        enrolling: Arc<tokio::sync::Semaphore>,
        limits: LinkLimits,
    ) {
        let node = self;
        let mut permit = Some(permit);
        let mut enroll_permit = None;
        let mut deadline = tokio::time::Instant::now() + limits.deadline;
        let mut idle = limits.idle;
        let Some(key) = &node.key else {
            tracing::debug!("a node tried to link, but this node has no key");
            return;
        };
        let enc = match tokio::time::timeout(
            HANDSHAKE_TIMEOUT.min(limits.deadline),
            noise::accept(stream, &key.link_key()),
        )
        .await
        {
            Ok(Ok(enc)) => enc,
            Ok(Err(noise::NoiseError::PlainPeer { node: name })) => {
                let name = name.unwrap_or_else(|| "a node".into());
                // Once per node: an older node retries every few seconds.
                let first = node
                    .older_seen
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(name.clone());
                if first {
                    tracing::warn!(node = %name, "an older node tried to link; it needs noosphere 0.2 or newer");
                    node.note_node(
                        "link",
                        serde_json::json!({"node": name, "state": "refused", "reason": "older version without encrypted links"}),
                    );
                } else {
                    tracing::debug!(node = %name, "an older node tried to link again");
                }
                return;
            }
            Ok(Err(e)) => {
                tracing::debug!(error = %e, "link handshake failed");
                return;
            }
            Err(_) => {
                tracing::debug!("link handshake timed out");
                return;
            }
        };
        let mut conn = ServerConn::new(Box::new(enc.stream) as BoxStream);
        let mut link = LinkState::New {
            remote: enc.remote_static,
        };
        // The handshake: one request at a time, and one wrong step closes
        // the connection, as does saying nothing in time.
        loop {
            let wait = idle.min(deadline.saturating_duration_since(tokio::time::Instant::now()));
            let received = match tokio::time::timeout(wait, conn.recv()).await {
                Ok(r) => r,
                Err(_) => {
                    tracing::debug!("a link connection was not linked in time; closing it");
                    return;
                }
            };
            let response = match received {
                Ok(Some(request)) => node.handle_link(request, &mut link).await,
                Ok(None) => return,
                Err(TransportError::Decode(e)) => {
                    Response::error(ErrorCode::BadRequest, e.to_string())
                }
                Err(e) => {
                    tracing::debug!(error = %e, "link connection dropped");
                    return;
                }
            };
            let failed = matches!(response, Response::Error { .. });
            let enroll = matches!(response, Response::EnrollInfo { .. });
            if conn.send(response).await.is_err() {
                return;
            }
            if matches!(link, LinkState::Refused) {
                // Held apart, under its own cap.
                drop(permit.take());
                node.hold_refused(conn).await;
                return;
            }
            if failed {
                return;
            }
            // A node from before 0.6.3 about to enroll holds its connection
            // while its person signs in: it gets longer, and stops counting
            // as a link not linked yet. Newer nodes dial again to enroll,
            // so when every such place is taken (anyone can take one) the
            // connection keeps the short limits, and a node that has its
            // token at hand still enrolls.
            if enroll
                && enroll_permit.is_none()
                && let Ok(p) = enrolling.clone().try_acquire_owned()
            {
                enroll_permit = Some(p);
                drop(permit.take());
                deadline = tokio::time::Instant::now() + limits.enroll_wait;
                idle = limits.enroll_wait;
            } else if enroll && enroll_permit.is_none() {
                tracing::debug!(
                    "every place for a node waiting to enroll is taken; this one gets the usual limits"
                );
            }
            if matches!(link, LinkState::Linked { .. }) {
                break;
            }
        }
        drop(permit);
        drop(enroll_permit);
        if let LinkState::Linked {
            node: name,
            addr,
            key,
            certs,
        } = link
        {
            node.run_accepted(name, addr, key, certs, conn).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noosphere_core::Recipient;

    fn signed(n: u64, origin: &str) -> Signed {
        let envelope: Envelope = serde_json::from_value(serde_json::json!({
            "id": format!("{n:011x}-0-{origin}"),
            "from": format!("p/{origin}/x"),
            "to": {"kind": "mesh"},
            "category": "intent",
            "sent_at_ms": n,
            "body": {"summary": "s"}
        }))
        .unwrap();
        assert_eq!(envelope.to, Recipient::Mesh);
        Signed {
            envelope,
            origin: origin.into(),
            signature: String::new(),
        }
    }

    fn mode(p: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn the_relay_log_and_cursors_are_private_whatever_the_umask() {
        use std::os::unix::fs::PermissionsExt;
        // The test process keeps the shell's umask, usually 022.
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("relay-log.jsonl");
        let mut relay = RelayLog::open(&log, 1_000, 10_000, 100);
        relay.push(signed(1, "a"), None, 1_000, 10_000);
        assert_eq!(mode(&log), 0o600);

        let cursors = dir.path().join("cursors.json");
        std::fs::write(&cursors, "{}").unwrap();
        std::fs::set_permissions(&cursors, std::fs::Permissions::from_mode(0o644)).unwrap();
        load_cursors(&cursors);
        assert_eq!(mode(&cursors), 0o600);
    }

    #[test]
    fn a_relay_log_file_outlives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("relay-log.jsonl");
        let all = |_: &LogLine| true;

        let mut log = RelayLog::open(&path, 1_000, 10_000, 100);
        for n in 1..=3 {
            log.push(signed(n, "a"), None, 1_000 * n, 10_000);
        }
        let (_, cursor, _) = log.since(None, 3_000, 10_000, 2, all);
        assert_eq!(cursor.seq, 2);
        drop(log);

        // A torn last line, as from a crash mid-write, is skipped.
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("{\"seq\":4,\"at\"");
        std::fs::write(&path, text).unwrap();

        // Reopened before the first entry's hold is up: same log, so the
        // cursor a linked node holds still picks up where it left off.
        let mut log = RelayLog::open(&path, 9_000, 10_000, 100);
        let (got, c, more) = log.since(Some(&cursor), 9_000, 10_000, 10, all);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].envelope.id, signed(3, "a").envelope.id);
        assert_eq!(
            (c.log.as_str(), c.seq, more),
            (cursor.log.as_str(), 3, false)
        );
        log.push(signed(4, "a"), Some("b"), 9_500, 10_000);
        drop(log);

        // Reopened later: only what is still within the hold.
        let mut log = RelayLog::open(&path, 12_500, 10_000, 100);
        let (got, c, _) = log.since(None, 12_500, 10_000, 10, all);
        assert_eq!(got.len(), 2, "3 and 4 are within the hold");
        assert_eq!(c.seq, 4);
        let lines = std::fs::read_to_string(&path).unwrap().lines().count();
        assert_eq!(lines, 3, "the file was rewritten with what is kept");

        // Without its file, a node starts a new log.
        std::fs::remove_file(&path).unwrap();
        let mut log = RelayLog::open(&path, 12_500, 10_000, 100);
        let (got, c, _) = log.since(Some(&cursor), 12_500, 10_000, 10, all);
        assert!(got.is_empty());
        assert_ne!(c.log, cursor.log);
    }

    #[test]
    fn a_full_relay_log_drops_the_oldest_and_compacts_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("relay-log.jsonl");
        let mut log = RelayLog::open(&path, 0, 1_000_000, 10);
        let n = (COMPACT_AFTER + 20) as u64;
        for i in 1..=n {
            log.push(signed(i, "a"), None, i, 1_000_000);
        }
        assert_eq!(log.items.len(), 10);
        assert_eq!(log.early, n - 10, "all dropped before their hold was up");
        let lines = std::fs::read_to_string(&path).unwrap().lines().count();
        assert!(lines < 40, "compacted: {lines} lines");
        let reopened = RelayLog::open(&path, n, 1_000_000, 10);
        let seqs: Vec<u64> = reopened.items.iter().map(|l| l.seq).collect();
        assert_eq!(seqs, ((n - 9)..=n).collect::<Vec<_>>());
    }

    #[test]
    fn a_relay_log_answers_from_a_cursor_in_batches() {
        let mut log = RelayLog::new(DEFAULT_LOG_MAX);
        for n in 1..=5 {
            log.push(
                signed(n, if n == 3 { "b" } else { "a" }),
                None,
                1_000,
                10_000,
            );
        }
        let not_b = |l: &LogLine| l.signed.origin != "b";

        // From the start, in batches of two, skipping what is not wanted.
        let (got, c, more) = log.since(None, 1_000, 10_000, 2, not_b);
        assert_eq!(got.len(), 2);
        assert!(more);
        assert_eq!(c.seq, 2);
        let (got, c, more) = log.since(Some(&c), 1_000, 10_000, 2, not_b);
        assert_eq!(got.len(), 2, "3 is skipped, 4 and 5 come");
        assert!(!more);
        assert_eq!(c.seq, 5);
        let (got, c2, _) = log.since(Some(&c), 1_000, 10_000, 2, not_b);
        assert!(got.is_empty());
        assert_eq!(c2, c);

        // A cursor from another log (a restarted node) starts over.
        let other = Cursor {
            log: "elsewhere".into(),
            seq: 5,
        };
        assert_eq!(log.since(Some(&other), 1_000, 10_000, 10, not_b).0.len(), 4);

        // What is older than the hold is gone.
        log.push(signed(6, "a"), None, 20_000, 10_000);
        let (got, c, _) = log.since(None, 20_000, 10_000, 10, not_b);
        assert_eq!(got.len(), 1);
        assert_eq!(c.seq, 6);
    }

    #[tokio::test]
    async fn a_node_whose_name_gives_the_same_id_tag_is_told_apart() {
        let (here, there) = (NodeKey::generate(), NodeKey::generate());
        let list = format!(
            "{} ann ann.laptop\n{} bea ann_laptop\n",
            here.public(),
            there.public()
        );
        let trust = Arc::new(crate::TrustList::parse(&list, "test").unwrap());
        let node = Node::builder()
            .name("ann.laptop")
            .person("ann")
            .key(here)
            .trust(trust)
            .build();
        let other = Node::builder().name("ann_laptop").person("bea").build();
        assert_eq!(node.id_tag, other.id_tag, "the tags collide");

        let intent = |id: &str, from: &str| -> Envelope {
            serde_json::from_value(serde_json::json!({
                "id": id,
                "from": from,
                "to": {"kind": "mesh"},
                "category": "intent",
                "sent_at_ms": 1,
                "body": {"summary": "s", "plan_withheld": true}
            }))
            .unwrap()
        };
        let tag = node.id_tag.clone();
        let ours = intent(&format!("1-0-{tag}"), "alice");
        let theirs = intent(&format!("1-1-{tag}"), "bea/ann_laptop/bob");
        assert!(node.published_here(&ours));
        assert!(!node.published_here(&theirs), "from the other node");
        assert!(!node.published_here(&intent("1-2-elsewhere", "alice")));

        {
            let mut st = node.state.lock().await;
            st.store.append(ours.clone());
            st.store.append(theirs.clone());
        }
        // Asked for the other node's plan, this node does not answer for
        // it: it was not published here.
        match node.answer_fetch(theirs.id.clone(), "charlie").await {
            Response::Error {
                code: ErrorCode::NotFound,
                message,
            } => assert!(message.contains("not published here"), "{message}"),
            other => panic!("{other:?}"),
        }
        // Its own, it answers, signed and named as itself.
        match node.answer_fetch(ours.id.clone(), "charlie").await {
            Response::Fetched {
                envelope, origin, ..
            } => {
                assert_eq!(origin, "ann.laptop");
                assert_eq!(envelope.from.as_str(), "ann/ann.laptop/alice");
            }
            other => panic!("{other:?}"),
        }
    }
}
