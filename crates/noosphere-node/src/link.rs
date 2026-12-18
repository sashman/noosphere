//! Links between nodes on different machines.
//!
//! Each node keeps its own participants: their sessions, hooks and
//! ambassadors talk only to the node on their machine. Linked nodes pass
//! on what their participants publish, and each delivers it to its own
//! participants by its own relevance check, so a receiver's settings still
//! decide what reaches it. Every node links to every other one; a relayed
//! envelope is never passed on again.
//!
//! A node dials each peer it is told about, shows the shared link key, and
//! then asks for the peer's participants every few seconds, so that it can
//! address them and list them. A node that receives a link with an address
//! it does not know links back, so only one side needs to be told.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use noosphere_core::{Envelope, ParticipantId};
use noosphere_transport::protocol::{ErrorCode, ParticipantInfo};
use noosphere_transport::tcp::TcpDialer;
use noosphere_transport::{
    Acceptor, BoxStream, Client, Dialer, Request, Response, ServerConn, TransportError,
};
use tokio::sync::Mutex;

use crate::Node;

/// How long to wait before dialing a peer again after a failure, at most.
const MAX_BACKOFF: Duration = Duration::from_secs(30);

/// One linked node, as this node sees it.
pub(crate) struct Peer {
    pub(crate) addr: String,
    state: std::sync::Mutex<PeerState>,
    conn: Mutex<Option<Client<BoxStream>>>,
}

#[derive(Default)]
struct PeerState {
    /// The peer's name, once a link has succeeded.
    name: Option<String>,
    linked: bool,
    /// The peer's own participants, as of its last answer.
    participants: Vec<ParticipantInfo>,
    /// Set when another link to the same node already exists.
    retired: bool,
}

impl Peer {
    fn new(addr: String) -> Self {
        Self {
            addr,
            state: std::sync::Mutex::new(PeerState::default()),
            conn: Mutex::new(None),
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

    pub(crate) fn has(&self, who: &ParticipantId) -> bool {
        self.is_linked() && self.st().participants.iter().any(|p| &p.id == who)
    }

    /// The peer's participants, marked with the peer's name.
    pub(crate) fn participants(&self) -> Vec<ParticipantInfo> {
        let st = self.st();
        if !st.linked || st.retired {
            return vec![];
        }
        st.participants
            .iter()
            .cloned()
            .map(|mut p| {
                p.node = st.name.clone();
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

/// Compares two keys in time that does not depend on where they differ.
fn same_key(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

impl Node {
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

    /// The linked peer that `who` is on, if any.
    pub(crate) fn peer_with(&self, who: &ParticipantId) -> Option<Arc<Peer>> {
        self.peers().into_iter().find(|p| p.has(who))
    }

    pub(crate) fn linked_peers(&self) -> Vec<Arc<Peer>> {
        self.peers().into_iter().filter(|p| p.is_linked()).collect()
    }

    /// Participants on linked nodes, without any that are also local and
    /// without repeats.
    pub(crate) fn remote_participants(
        &self,
        local: &BTreeSet<ParticipantId>,
    ) -> Vec<ParticipantInfo> {
        let mut seen = local.clone();
        let mut out = Vec::new();
        for p in self.peers() {
            for info in p.participants() {
                if seen.insert(info.id.clone()) {
                    out.push(info);
                }
            }
        }
        out
    }

    async fn keep_link(self: Arc<Self>, peer: Arc<Peer>) {
        let mut backoff = Duration::from_secs(1);
        loop {
            if peer.st().retired {
                return;
            }
            match self.open_link(&peer).await {
                Ok(()) => {
                    backoff = Duration::from_secs(1);
                    // Ask for its participants until the link fails.
                    while self.poll(&peer).await {
                        tokio::time::sleep(self.poll_every).await;
                    }
                    peer.down();
                    tracing::warn!(peer = %peer.addr, "link lost");
                }
                Err(e) => {
                    tracing::debug!(peer = %peer.addr, error = %e, "link failed");
                }
            }
            if peer.st().retired {
                return;
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(MAX_BACKOFF);
        }
    }

    async fn open_link(&self, peer: &Peer) -> Result<(), String> {
        let key = self.link_key.clone().ok_or("this node has no link key")?;
        let stream = TcpDialer::new(&peer.addr)
            .dial()
            .await
            .map_err(|e| e.to_string())?;
        let mut client = Client::new(Box::new(stream) as BoxStream);
        let reply = client
            .request(Request::Link {
                node: self.name.clone(),
                addr: self.advertise.clone(),
                key,
            })
            .await
            .map_err(|e| e.to_string())?;
        let name = match reply {
            Response::Linked { node } => node,
            Response::Error { message, .. } => return Err(message),
            other => return Err(format!("unexpected answer {other:?}")),
        };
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
        *peer.conn.lock().await = Some(client);
        {
            let mut st = peer.st();
            st.name = Some(name.clone());
            st.linked = true;
        }
        tracing::info!(peer = %peer.addr, node = %name, "linked");
        Ok(())
    }

    /// Refreshes the peer's participants. False when the link has failed.
    async fn poll(&self, peer: &Peer) -> bool {
        match self.ask(peer, Request::Participants).await {
            Some(Response::Participants { items }) => {
                peer.st().participants = items.into_iter().filter(|p| p.node.is_none()).collect();
                true
            }
            _ => false,
        }
    }

    /// Sends one request over a peer's link. `None`, and the link dropped,
    /// if it fails or takes longer than the relay timeout.
    async fn ask(&self, peer: &Peer, request: Request) -> Option<Response> {
        let mut conn = peer.conn.lock().await;
        let client = conn.as_mut()?;
        match tokio::time::timeout(self.relay_timeout, client.request(request)).await {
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

    /// Passes an envelope to each peer at once. Returns how many
    /// participants it reached there.
    pub(crate) async fn relay(
        self: &Arc<Self>,
        peers: Vec<Arc<Peer>>,
        envelope: &Envelope,
    ) -> usize {
        let mut tasks = tokio::task::JoinSet::new();
        for peer in peers {
            let node = self.clone();
            let envelope = envelope.clone();
            tasks.spawn(async move {
                match node.ask(&peer, Request::Relay { envelope }).await {
                    Some(Response::Relayed { delivered }) => delivered.len(),
                    Some(Response::Error { message, .. }) => {
                        tracing::warn!(peer = %peer.addr, %message, "relay refused");
                        0
                    }
                    _ => 0,
                }
            });
        }
        let mut n = 0;
        while let Some(r) = tasks.join_next().await {
            n += r.unwrap_or(0);
        }
        n
    }

    /// Answers one request on a link connection.
    async fn handle_link(
        self: &Arc<Self>,
        request: Request,
        linked: &mut Option<String>,
    ) -> Response {
        match (request, linked.as_ref()) {
            (Request::Link { node, addr, key }, None) => {
                let Some(ours) = &self.link_key else {
                    return Response::error(ErrorCode::Unauthorized, "this node takes no links");
                };
                if !same_key(&key, ours) {
                    tracing::warn!(%node, "link refused: wrong key");
                    return Response::error(ErrorCode::Unauthorized, "wrong link key");
                }
                if node == self.name {
                    return Response::error(
                        ErrorCode::BadRequest,
                        format!("this node is also called {node}"),
                    );
                }
                tracing::info!(%node, addr = addr.as_deref().unwrap_or("-"), "link accepted");
                if let Some(addr) = addr {
                    let known = self
                        .peers()
                        .iter()
                        .any(|p| p.addr == addr || p.name().as_deref() == Some(&node));
                    if !known {
                        self.link(&addr);
                    }
                }
                *linked = Some(node);
                Response::Linked {
                    node: self.name.clone(),
                }
            }
            (_, None) => Response::error(ErrorCode::Unauthorized, "send link with the key first"),
            (Request::Ping, Some(_)) => Response::Pong {
                version: noosphere_transport::PROTOCOL_VERSION,
            },
            (r @ Request::Participants, Some(_)) => self.handle(r).await,
            (Request::Relay { envelope }, Some(from)) => {
                tracing::debug!(node = %from, id = %envelope.id, "relay");
                self.accept_relay(envelope).await
            }
            (_, Some(_)) => Response::error(
                ErrorCode::Unauthorized,
                "a link may only relay and list participants",
            ),
        }
    }
}

/// Accepts links from other nodes until the acceptor fails. Only link
/// requests are answered here; participants use the local socket.
pub async fn serve_links<A: Acceptor>(node: Arc<Node>, mut acceptor: A) -> std::io::Result<()> {
    loop {
        let stream = acceptor.accept().await?;
        let node = node.clone();
        tokio::spawn(async move {
            let mut conn = ServerConn::new(stream);
            let mut linked: Option<String> = None;
            loop {
                let response = match conn.recv().await {
                    Ok(Some(request)) => node.handle_link(request, &mut linked).await,
                    Ok(None) => return,
                    Err(TransportError::Decode(e)) => {
                        Response::error(ErrorCode::BadRequest, e.to_string())
                    }
                    Err(e) => {
                        tracing::debug!(error = %e, "link connection dropped");
                        return;
                    }
                };
                let refused = linked.is_none();
                if conn.send(response).await.is_err() || refused {
                    // A connection that has not shown the key gets one answer.
                    return;
                }
            }
        });
    }
}
