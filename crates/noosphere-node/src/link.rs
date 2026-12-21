//! Links between nodes on different machines.
//!
//! Each node keeps its own participants: their sessions, hooks and
//! ambassadors talk only to the node on their machine. Linked nodes pass
//! on what their participants publish, and each delivers it to its own
//! participants by its own relevance check, so a receiver's settings still
//! decide what reaches it.
//!
//! Nodes prove who they are when they link: each signs the other's nonce
//! with its own key, and each key must be trusted by the other's identity
//! source. The node an envelope is published on signs it, and every node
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
use noosphere_transport::protocol::{Cursor, ErrorCode, ParticipantInfo, Signed};
use noosphere_transport::tcp::TcpDialer;
use noosphere_transport::{
    Acceptor, BoxStream, Client, Dialer, Request, Response, ServerConn, TransportError,
};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::identity::{self, NodeIdentity};
use crate::{Node, not_joined};

/// How long to wait before dialing a peer again after a failure, at most.
const MAX_BACKOFF: Duration = Duration::from_secs(30);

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
            let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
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
        std::fs::OpenOptions::new().append(true).open(path)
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
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// One linked node, as this node sees it.
pub(crate) struct Peer {
    pub(crate) addr: String,
    state: std::sync::Mutex<PeerState>,
    conn: Mutex<Option<Client<BoxStream>>>,
    /// Cuts a wait before dialing again short.
    wake: tokio::sync::Notify,
}

#[derive(Default)]
struct PeerState {
    /// The peer's name, once a link has succeeded.
    name: Option<String>,
    linked: bool,
    /// The participants the peer lists: its own, and for an org node those
    /// of the nodes linked to it. Ids are full (`person/node/id`).
    participants: Vec<ParticipantInfo>,
    /// Set when another link to the same node already exists.
    retired: bool,
    /// Why the peer last refused this node's link, so each refusal is
    /// journalled once rather than at every retry.
    refused: Option<String>,
}

impl Peer {
    fn new(addr: String) -> Self {
        Self {
            addr,
            state: std::sync::Mutex::new(PeerState::default()),
            conn: Mutex::new(None),
            wake: tokio::sync::Notify::new(),
        }
    }

    fn st(&self) -> std::sync::MutexGuard<'_, PeerState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn name(&self) -> Option<String> {
        self.st().name.clone()
    }

    pub(crate) fn is_linked(&self) -> bool {
        let st = self.st();
        st.linked && !st.retired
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
        let st = self.st();
        if !st.linked || st.retired {
            return vec![];
        }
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

    /// A local participant's id as other machines see it.
    pub(crate) fn qualify(&self, id: &ParticipantId) -> ParticipantId {
        ParticipantId::new(format!("{}{id}", self.prefix())).unwrap_or_else(|_| id.clone())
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
            if peers.iter().any(|p| p.addr == addr) {
                return;
            }
            let peer = Arc::new(Peer::new(addr.to_owned()));
            peers.push(peer.clone());
            peer
        };
        tracing::info!(peer = %addr, "linking");
        tokio::spawn(self.clone().keep_link(peer));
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
            if peer.st().retired {
                return;
            }
            match self.open_link(&peer).await {
                Ok(()) => {
                    backoff = Duration::from_secs(1);
                    last_error = None;
                    // Ask for its participants, and for what this node
                    // missed, until the link fails.
                    while self.poll(&peer).await && self.catch_up(&peer).await {
                        tokio::time::sleep(self.poll_every).await;
                    }
                    let name = peer.name();
                    peer.down();
                    tracing::warn!(peer = %peer.addr, "link lost");
                    self.note_node(
                        "link",
                        serde_json::json!({"node": name, "addr": peer.addr, "state": "lost"}),
                    );
                }
                Err(e) => {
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
            if peer.st().retired {
                return;
            }
            tokio::select! {
                _ = tokio::time::sleep(backoff) => {}
                // The peer linked here: it is back, so dial it now.
                _ = peer.wake.notified() => backoff = Duration::from_secs(1),
            }
            backoff = (backoff * 2).min(MAX_BACKOFF);
        }
    }

    async fn open_link(&self, peer: &Peer) -> Result<(), String> {
        let key = self.key.as_ref().ok_or("this node has no key")?;
        let trust = self.trust.as_ref().ok_or("this node trusts no one")?;
        let stream = TcpDialer::new(&peer.addr)
            .dial()
            .await
            .map_err(|e| e.to_string())?;
        let mut client = Client::new(Box::new(stream) as BoxStream);
        let ours = identity::nonce();
        let reply = client
            .request(Request::Hello {
                node: self.name.clone(),
                nonce: ours.clone(),
            })
            .await
            .map_err(|e| e.to_string())?;
        let (name, their_key, proof, theirs) = match reply {
            Response::Challenge {
                node,
                key,
                proof,
                nonce,
            } => (node, key, proof, nonce),
            Response::Error { message, .. } => return Err(message),
            other => return Err(format!("unexpected answer {other:?}")),
        };
        match trust.by_key(&their_key) {
            Some(id) if id.node == name => {}
            Some(id) => {
                tracing::warn!(peer = %peer.addr, claimed = %name, key_of = %id.node, "link refused: key belongs to another node");
                self.note_node(
                    "link",
                    serde_json::json!({"node": name, "addr": peer.addr, "state": "refused", "reason": "key belongs to another node"}),
                );
                return Err(format!("{name}'s key belongs to {}", id.node));
            }
            None => {
                tracing::warn!(peer = %peer.addr, node = %name, "link refused: untrusted key");
                self.note_node(
                    "link",
                    serde_json::json!({"node": name, "addr": peer.addr, "state": "refused", "reason": "untrusted key"}),
                );
                return Err(format!("{name}'s key is not trusted"));
            }
        }
        if !identity::verify(
            &their_key,
            &identity::accept_message(&ours, &name, &self.name),
            &proof,
        ) {
            return Err(format!("{name} did not prove it holds its key"));
        }
        if name == self.name {
            peer.st().retired = true;
            return Err(format!("{} is this node", peer.addr));
        }
        let duplicate = self.peers().iter().any(|p| {
            !std::ptr::eq(p.as_ref(), peer) && p.is_linked() && p.name().as_deref() == Some(&name)
        });
        if duplicate {
            tracing::info!(peer = %peer.addr, node = %name, "already linked to this node");
            peer.st().retired = true;
            return Err("already linked".into());
        }
        let reply = client
            .request(Request::Link {
                node: self.name.clone(),
                addr: self.advertise.clone(),
                key: key.public(),
                proof: key.sign(&identity::dial_message(&theirs, &self.name, &name)),
            })
            .await
            .map_err(|e| e.to_string())?;
        match reply {
            Response::Linked { .. } => {}
            Response::Error { message, .. } => {
                // The other node refused: say so here too, so this node's
                // console shows why it is not linked.
                if peer.st().refused.as_deref() != Some(message.as_str()) {
                    self.note_node(
                        "link",
                        serde_json::json!({"node": name, "addr": peer.addr, "state": "refused", "reason": message}),
                    );
                    peer.st().refused = Some(message.clone());
                }
                return Err(message);
            }
            other => return Err(format!("unexpected answer {other:?}")),
        }
        peer.st().refused = None;
        *peer.conn.lock().await = Some(client);
        {
            let mut st = peer.st();
            st.name = Some(name.clone());
            st.linked = true;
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
                .ask(peer, Request::CatchUp { after }, self.relay_timeout)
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
            for s in items {
                match self
                    .accept_relay(s.envelope, s.origin, s.signature, &name)
                    .await
                {
                    Response::Relayed { .. } => taken += 1,
                    Response::Error { message, .. } => {
                        tracing::debug!(peer = %name, %message, "missed envelope not taken")
                    }
                    _ => {}
                }
            }
            if n > 0 {
                tracing::debug!(peer = %name, offered = n, taken, "caught up");
                self.note_node(
                    "caught-up",
                    serde_json::json!({"node": name, "offered": n, "taken": taken}),
                );
            }
            self.set_cursor(&name, cursor);
            if !more {
                return true;
            }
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
            if let Err(e) = std::fs::write(&tmp, json).and_then(|_| std::fs::rename(&tmp, path)) {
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

    /// Sends one request over a peer's link. `None`, and the link dropped,
    /// if it fails or takes longer than `within`.
    async fn ask(&self, peer: &Peer, request: Request, within: Duration) -> Option<Response> {
        let mut conn = peer.conn.lock().await;
        let client = conn.as_mut()?;
        match tokio::time::timeout(within, client.request(request)).await {
            Ok(Ok(r)) => Some(r),
            Ok(Err(e)) => {
                tracing::debug!(peer = %peer.addr, error = %e, "link request failed");
                *conn = None;
                None
            }
            Err(_) => {
                tracing::warn!(peer = %peer.addr, "link request timed out");
                *conn = None;
                None
            }
        }
    }

    /// The copy of a local participant's envelope that leaves this machine:
    /// ids carry this node's prefix, and an intent loses its plan unless
    /// the sender shares plans in full: kept back until a match, or for good.
    pub(crate) fn outgoing(&self, envelope: &Envelope, share: SharePlans) -> Envelope {
        let mut out = envelope.clone();
        out.from = self.qualify(&envelope.from);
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
        out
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
                self.note_node(
                    "passed-on",
                    serde_json::json!({"id": envelope.id, "direction": "in", "via": hop, "origin": origin, "refused": message}),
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
        let mut all: Vec<ParticipantId> = delivered.iter().map(|p| self.qualify(p)).collect();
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
        let mut entry = match &envelope.body {
            serde_json::Value::Object(m) => serde_json::Value::Object(m.clone()),
            _ => serde_json::json!({}),
        };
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
        if id.as_str().ends_with(&format!("-{}", self.id_tag)) {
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
            let full = self.outgoing(&e, SharePlans::Full);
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
            .map(|(id, m)| ParticipantInfo {
                id: self.qualify(id),
                presence: m.presence.clone(),
                joined_at_ms: m.joined_at_ms,
                held: m.held(),
                ambassador: m.ambassador_present(now),
                node: Some(self.name.clone()),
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
    /// when this node has no link of its own to it: otherwise its own link
    /// says when the node is gone.
    fn link_closed(&self, name: &str) {
        tracing::info!(node = %name, "link closed");
        let dialled = self
            .peers()
            .iter()
            .any(|p| p.is_linked() && p.name().as_deref() == Some(name));
        if !dialled {
            self.note_node(
                "link",
                serde_json::json!({"node": name, "state": "lost", "dialled": false}),
            );
        }
    }

    /// Answers one request on a link connection.
    async fn handle_link(self: &Arc<Self>, request: Request, link: &mut LinkState) -> Response {
        match (request, &*link) {
            (Request::Hello { node, nonce }, LinkState::New) => {
                let (Some(key), Some(_)) = (&self.key, &self.trust) else {
                    return Response::error(ErrorCode::Unauthorized, "this node takes no links");
                };
                let ours = identity::nonce();
                let proof = key.sign(&identity::accept_message(&nonce, &self.name, &node));
                *link = LinkState::Challenged {
                    node,
                    nonce: ours.clone(),
                };
                Response::Challenge {
                    node: self.name.clone(),
                    key: key.public(),
                    proof,
                    nonce: ours,
                }
            }
            (
                Request::Link {
                    node,
                    addr,
                    key,
                    proof,
                },
                LinkState::Challenged {
                    node: said,
                    nonce: ours,
                },
            ) => {
                let trust = self.trust.as_ref().expect("checked at hello");
                let who = match trust.by_key(&key) {
                    Some(id) if id.node == node && &node == said => id,
                    _ => {
                        tracing::warn!(%node, "link refused: untrusted key");
                        self.note_node(
                            "link",
                            serde_json::json!({"node": node, "state": "refused", "reason": "untrusted key"}),
                        );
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
                    self.note_node(
                        "link",
                        serde_json::json!({"node": node, "state": "refused", "reason": "bad proof"}),
                    );
                    return Response::error(ErrorCode::Unauthorized, "proof does not match");
                }
                if node == self.name {
                    return Response::error(
                        ErrorCode::BadRequest,
                        format!("this node is also called {node}"),
                    );
                }
                tracing::info!(%node, person = %who.person, addr = addr.as_deref().unwrap_or("-"), "link accepted");
                self.note_node(
                    "link",
                    serde_json::json!({"node": node, "person": who.person, "state": "linked", "dialled": false, "org": who.org}),
                );
                if let Some(addr) = addr {
                    let known: Vec<Arc<Peer>> = self
                        .peers()
                        .into_iter()
                        .filter(|p| p.addr == addr || p.name().as_deref() == Some(&node))
                        .collect();
                    if known.is_empty() {
                        self.link(&addr);
                    }
                    // A link back that is waiting to dial again need not
                    // wait: the node has just shown it is up.
                    for p in known.iter().filter(|p| !p.is_linked()) {
                        p.wake.notify_one();
                    }
                }
                *link = LinkState::Linked(node);
                Response::Linked {
                    node: self.name.clone(),
                }
            }
            (_, LinkState::New | LinkState::Challenged { .. }) => Response::error(
                ErrorCode::Unauthorized,
                "send hello, then link, before anything else",
            ),
            (Request::Ping, LinkState::Linked(_)) => Response::Pong {
                version: noosphere_transport::PROTOCOL_VERSION,
            },
            (Request::Participants, LinkState::Linked(from)) => {
                let from = from.clone();
                self.link_participants(&from).await
            }
            (
                Request::Relay {
                    envelope,
                    origin,
                    signature,
                },
                LinkState::Linked(from),
            ) => {
                let from = from.clone();
                tracing::debug!(node = %from, id = %envelope.id, "relay");
                self.accept_relay(envelope, origin, signature, &from).await
            }
            (Request::Fetch { id }, LinkState::Linked(from)) => {
                let from = from.clone();
                self.answer_fetch(id, &from).await
            }
            (Request::CatchUp { after }, LinkState::Linked(from)) => {
                self.answer_catch_up(after, from)
            }
            (_, LinkState::Linked(_)) => Response::error(
                ErrorCode::Unauthorized,
                "a link may only relay, fetch, catch up and list participants",
            ),
        }
    }
}

/// Where a link connection is in its handshake.
enum LinkState {
    New,
    Challenged { node: String, nonce: String },
    Linked(String),
}

/// Accepts links from other nodes until the acceptor fails. Only link
/// requests are answered here; participants use the local socket.
pub async fn serve_links<A: Acceptor>(node: Arc<Node>, mut acceptor: A) -> std::io::Result<()> {
    loop {
        let stream = acceptor.accept().await?;
        let node = node.clone();
        tokio::spawn(async move {
            let mut conn = ServerConn::new(stream);
            let mut link = LinkState::New;
            loop {
                let response = match conn.recv().await {
                    Ok(Some(request)) => node.handle_link(request, &mut link).await,
                    Ok(None) => break,
                    Err(TransportError::Decode(e)) => {
                        Response::error(ErrorCode::BadRequest, e.to_string())
                    }
                    Err(e) => {
                        tracing::debug!(error = %e, "link connection dropped");
                        break;
                    }
                };
                // Until linked, one wrong step closes the connection.
                let refused = matches!(response, Response::Error { .. })
                    && !matches!(link, LinkState::Linked(_));
                if conn.send(response).await.is_err() || refused {
                    break;
                }
            }
            if let LinkState::Linked(name) = link {
                node.link_closed(&name);
            }
        });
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
}
