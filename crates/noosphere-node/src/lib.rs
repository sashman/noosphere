//! The node: holds presence, routes envelopes and keeps a queue of held
//! messages per participant. Storage and the relevance check sit behind
//! traits so that each environment can supply its own.

pub mod relevance;
pub mod store;

use std::collections::{BTreeMap, VecDeque};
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
use tokio::sync::{Mutex, Notify};

use relevance::{Profile, Relevance, Staged};
use store::{MemoryStore, Store};

/// Most messages held for one participant; the oldest are dropped beyond it.
pub const MAX_HELD: usize = 1_000;
/// How many of a participant's own recent envelopes make up its profile.
const PROFILE_DEPTH: usize = 50;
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

struct State {
    members: BTreeMap<ParticipantId, Member>,
    store: Box<dyn Store>,
    /// Who has collected each message. Ids sort by time, so the oldest
    /// entries are dropped first.
    collected: BTreeMap<MessageId, Vec<Collected>>,
}

/// Most messages whose collection the node remembers.
const MAX_COLLECTED: usize = 10_000;

/// How a node is put together.
pub struct NodeBuilder {
    org: PartialConfig,
    registry: CategoryRegistry,
    relevance: Arc<dyn Relevance>,
    store: Box<dyn Store>,
    clock: Arc<dyn Clock>,
}

impl Default for NodeBuilder {
    fn default() -> Self {
        Self {
            org: PartialConfig::default(),
            registry: CategoryRegistry::with_defaults(),
            relevance: Arc::new(Staged::default()),
            store: Box::new(MemoryStore::default()),
            clock: Arc::new(SystemClock),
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
    pub fn build(self) -> Arc<Node> {
        Arc::new(Node {
            org: self.org,
            registry: self.registry,
            relevance: self.relevance,
            clock: self.clock,
            state: Mutex::new(State {
                members: BTreeMap::new(),
                store: self.store,
                collected: BTreeMap::new(),
            }),
            arrived: Notify::new(),
            seq: AtomicU64::new(0),
        })
    }
}

pub struct Node {
    org: PartialConfig,
    registry: CategoryRegistry,
    relevance: Arc<dyn Relevance>,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
    /// Woken whenever something is held for anyone.
    arrived: Notify,
    seq: AtomicU64,
}

/// Checks that a body of a default category has the expected shape.
fn check_body(draft: &Draft) -> Result<(), String> {
    fn parse<T: serde::de::DeserializeOwned>(v: &serde_json::Value) -> Result<(), String> {
        serde_json::from_value::<T>(v.clone())
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    match draft.category.as_str() {
        defaults::INTENT => parse::<Intent>(&draft.body),
        defaults::IN_FLIGHT => parse::<InFlight>(&draft.body),
        defaults::DECISION => parse::<Decision>(&draft.body),
        defaults::ASK => parse::<Ask>(&draft.body),
        defaults::FINDING => parse::<Finding>(&draft.body),
        defaults::PRESENCE => parse::<Presence>(&draft.body),
        defaults::RECEIPT => parse::<Receipt>(&draft.body),
        _ => Ok(()),
    }
}

impl Node {
    pub fn builder() -> NodeBuilder {
        NodeBuilder::default()
    }

    fn next_id(&self, now_ms: u64) -> MessageId {
        let n = self.seq.fetch_add(1, Ordering::Relaxed);
        MessageId::new(format!("{now_ms:x}-{n}")).expect("generated ids are valid")
    }

    /// Handles one request. Never fails: problems become error responses.
    pub async fn handle(&self, request: Request) -> Response {
        match request {
            Request::Ping => Response::Pong {
                version: noosphere_transport::PROTOCOL_VERSION,
            },
            Request::Join {
                participant,
                presence,
                layers,
            } => self.join(participant, presence, layers).await,
            Request::Leave { participant } => {
                let mut st = self.state.lock().await;
                match st.members.remove(&participant) {
                    Some(_) => {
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
            Request::Participants => {
                let now = self.clock.now_ms();
                let st = self.state.lock().await;
                Response::Participants {
                    items: st
                        .members
                        .iter()
                        .map(|(id, m)| ParticipantInfo {
                            id: id.clone(),
                            presence: m.presence.clone(),
                            joined_at_ms: m.joined_at_ms,
                            held: m.held(),
                            ambassador: m.ambassador_present(now),
                        })
                        .collect(),
                }
            }
            Request::Messages { category, limit } => {
                let st = self.state.lock().await;
                Response::Messages {
                    items: st
                        .store
                        .recent(category.as_ref(), limit.unwrap_or(50).min(1_000))
                        .into_iter()
                        .map(|envelope| Logged {
                            collected: st.collected.get(&envelope.id).cloned().unwrap_or_default(),
                            envelope,
                        })
                        .collect(),
                }
            }
        }
    }

    async fn join(
        &self,
        participant: ParticipantId,
        presence: Presence,
        mut layers: Layers,
    ) -> Response {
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
                m.presence = presence;
                m.config = config;
            }
            None => {
                st.members.insert(
                    participant.clone(),
                    Member {
                        presence,
                        config,
                        joined_at_ms: now,
                        front: VecDeque::new(),
                        home: VecDeque::new(),
                        ambassador_until_ms: 0,
                        recent_checked: VecDeque::new(),
                    },
                );
            }
        }
        tracing::info!(%participant, participate = resolved.config.participate, "joined");
        Response::Joined { resolved }
    }

    async fn publish(&self, draft: Draft) -> Response {
        if let Err(e) = check_body(&draft) {
            return Response::error(
                ErrorCode::BadRequest,
                format!("body does not match category {}: {e}", draft.category),
            );
        }
        let now = self.clock.now_ms();
        let mut st = self.state.lock().await;
        match st.members.get(&draft.from) {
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
            Some(_) => {}
        }

        let envelope = Envelope {
            id: self.next_id(now),
            from: draft.from,
            to: draft.to,
            category: draft.category,
            concerns: draft.concerns,
            in_reply_to: draft.in_reply_to,
            sent_at_ms: now,
            body: draft.body,
        };
        let def = self.registry.get(&envelope.category);
        let checked = def.is_none_or(|d| d.relevance_checked);
        let front_door = def.is_some_and(|d| d.front_door);
        // Who sent the message this one answers: a reply to your own
        // message is for your session, never your front door.
        let replied_to_sender = envelope
            .in_reply_to
            .as_ref()
            .and_then(|id| st.store.get(id))
            .map(|e| e.from);

        // Work out deliveries before taking mutable borrows.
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
                    return Response::error(
                        ErrorCode::NotParticipating,
                        format!("{to} has not opted in"),
                    );
                }
                None => return not_joined(to),
            },
            Recipient::Mesh if checked => {
                for (id, m) in &st.members {
                    if id == &envelope.from || !m.config.participate {
                        continue;
                    }
                    let published = st.store.published_by(id, PROFILE_DEPTH);
                    let refs: Vec<&Envelope> = published.iter().collect();
                    let profile = Profile {
                        presence: &m.presence,
                        published: &refs,
                    };
                    let Some(scored) = self.relevance.score(&envelope, &profile, &m.config) else {
                        continue;
                    };
                    tracing::debug!(to = %id, score = scored.score, reasons = ?scored.reasons, id = %envelope.id, "scored");
                    if scored.score >= m.config.relevance_threshold {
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

        let mut delivered_to = 0;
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
            delivered_to += 1;
        }

        tracing::info!(id = %envelope.id, from = %envelope.from, category = %envelope.category, delivered_to, "published");
        let id = envelope.id.clone();
        st.store.append(envelope);
        drop(st);
        if delivered_to > 0 {
            self.arrived.notify_waiters();
        }
        Response::Published { id, delivered_to }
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
                        st.collected
                            .entry(d.envelope.id.clone())
                            .or_default()
                            .push(Collected {
                                by: participant.clone(),
                                seat,
                                at_ms: now,
                            });
                    }
                    while st.collected.len() > MAX_COLLECTED {
                        st.collected.pop_first();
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

fn not_joined(p: &ParticipantId) -> Response {
    Response::error(ErrorCode::NotJoined, format!("{p} has not joined"))
}

/// Accepts connections and answers their requests until the acceptor fails.
pub async fn serve<A: Acceptor>(node: Arc<Node>, mut acceptor: A) -> std::io::Result<()> {
    loop {
        let stream = acceptor.accept().await?;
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
