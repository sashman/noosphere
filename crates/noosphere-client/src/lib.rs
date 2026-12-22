//! The client side shared by the `noosphere` CLI, its hooks and the MCP
//! server: finding a participant's config, talking to the node, and turning
//! delivered messages into text for an agent session.

pub mod a2a;
pub mod beads;
pub mod claude_tasks;
pub mod devin;
pub mod format;
pub mod gate;
pub mod github;
pub mod hosted;
pub mod linear;
pub mod observe;
pub mod openrig;
pub mod project;
pub mod purpose;
pub mod queue;
pub mod readable;
pub mod topics;

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use noosphere_core::config::{Layer, Layers};
use noosphere_core::{Body, CategoryId, MessageId, ParticipantId, Presence, Recipient, Resolved};
use noosphere_transport::protocol::{Delivered, Draft, ErrorCode, Seat};
use noosphere_transport::unix::{UnixDialer, default_socket_path};
use noosphere_transport::{Client, Request, Response, TransportError};
use tokio::net::UnixStream;

pub use project::{AmbassadorConfig, Engine, JudgeConfig, JudgeNotes, ProjectConfig};

use noosphere_core::{Finding, FindingKind, Urgency};

/// Whether a finding's kind says the receiver's plan should change: an
/// overlap, an incompatibility, or something to reuse instead.
pub fn changes_plans(kind: &FindingKind) -> bool {
    matches!(
        kind,
        FindingKind::Overlap | FindingKind::Incompatibility | FindingKind::Reuse
    )
}

/// Whether a reply to an intent should stop the plan before it runs: an
/// urgent finding of a kind that changes plans. Anything else reaches the
/// session at its next pause instead.
pub fn stops_plan(d: &Delivered) -> bool {
    d.envelope.category.as_str() == noosphere_core::category::defaults::FINDING
        && d.envelope
            .body_as::<Finding>()
            .is_ok_and(|f| changes_plans(&f.kind) && f.urgency == Urgency::Interrupt)
}

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("cannot reach the Noosphere node at {path}: {source}. Start it with `noosphere node`.")]
    Unreachable {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(transparent)]
    Transport(#[from] TransportError),
    #[error("node refused the request ({code:?}): {message}")]
    Refused { code: ErrorCode, message: String },
    #[error("node sent an unexpected response: {0:?}")]
    Unexpected(Box<Response>),
}

impl ClientError {
    pub fn code(&self) -> Option<ErrorCode> {
        match self {
            Self::Refused { code, .. } => Some(*code),
            _ => None,
        }
    }
}

/// A connection to the node, acting as one participant.
pub struct Connection {
    client: Client<UnixStream>,
    pub me: ParticipantId,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The socket to use: the project's setting, else the default.
pub fn socket_for(project: Option<&ProjectConfig>) -> PathBuf {
    project
        .and_then(|p| p.socket.clone())
        .unwrap_or_else(default_socket_path)
}

/// Connects without acting as anyone, for inspection.
pub async fn connect_anon(socket: PathBuf) -> Result<Client<UnixStream>, ClientError> {
    let dialer = UnixDialer::new(&socket);
    Client::connect(&dialer).await.map_err(|e| match e {
        TransportError::Io(source) => ClientError::Unreachable {
            path: socket,
            source,
        },
        other => other.into(),
    })
}

/// Sends a request and turns error responses into errors.
pub async fn call(client: &mut Client<UnixStream>, req: Request) -> Result<Response, ClientError> {
    match client.request(req).await? {
        Response::Error { code, message } => Err(ClientError::Refused { code, message }),
        other => Ok(other),
    }
}

static HARNESS: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Set on the headless agent runs Noosphere starts itself (topic
/// extraction, the ambassador's), so Noosphere's hooks, if the run loads
/// them, do nothing.
pub const HEADLESS: &str = "NOOSPHERE_HEADLESS";

/// Names the harness this process runs for, so joins declare it. The hooks
/// set it from `--agent`; the MCP server from `NOOSPHERE_HARNESS`. A process
/// that never sets it (the CLI, the ambassador) declares none, and the node
/// keeps what the session declared.
pub fn set_harness(name: &str) {
    let _ = HARNESS.set(name.to_owned());
}

fn harness_for(project: &ProjectConfig) -> Option<noosphere_core::Harness> {
    let name = HARNESS.get()?;
    match &project.harness {
        Some(h) if h.name == *name || h.name.is_empty() => Some(noosphere_core::Harness {
            name: name.clone(),
            ..h.clone()
        }),
        _ => noosphere_core::Harness::builtin(name).or_else(|| {
            Some(noosphere_core::Harness {
                name: name.clone(),
                ..Default::default()
            })
        }),
    }
}

/// The longest a report to the journal may take. A journal that cannot be
/// written never delays a session (DESIGN.md, Observability).
pub const REPORT_WITHIN: std::time::Duration = std::time::Duration::from_millis(800);

/// Reports something `project`'s participant did to the node's journal, on
/// a connection of its own. Best effort: it never fails and never waits
/// longer than [`REPORT_WITHIN`].
pub async fn report(
    project: &ProjectConfig,
    kind: &str,
    about: Option<&MessageId>,
    data: serde_json::Value,
) {
    let send = async {
        if let Ok(mut c) = Connection::open(project).await {
            c.note(kind, about, data).await;
        }
    };
    let _ = tokio::time::timeout(REPORT_WITHIN, send).await;
}

impl Connection {
    pub async fn open(project: &ProjectConfig) -> Result<Self, ClientError> {
        Ok(Self {
            client: connect_anon(socket_for(Some(project))).await?,
            me: project.participant.clone(),
        })
    }

    async fn call(&mut self, req: Request) -> Result<Response, ClientError> {
        call(&mut self.client, req).await
    }

    /// Reports something this participant did to the node's journal: a
    /// hold, a judgement, a finding shown, an approval. Best effort: see
    /// [`report`].
    pub async fn note(&mut self, kind: &str, about: Option<&MessageId>, data: serde_json::Value) {
        let req = Request::Note {
            participant: self.me.clone(),
            kind: kind.to_owned(),
            about: about.cloned(),
            data,
        };
        // A note the node refuses, or one that takes too long, is dropped.
        let _ = tokio::time::timeout(REPORT_WITHIN, self.call(req)).await;
    }

    /// Joins, or refreshes presence and settings if already joined. With
    /// `purpose-from: agent` in force (the org layer can set it, so only the
    /// node knows), it joins again with the purpose an agent worked out, if
    /// there is one yet.
    pub async fn join(&mut self, project: &ProjectConfig) -> Result<Resolved, ClientError> {
        let resolved = self.join_with(project, project.purpose.clone()).await?;
        if resolved.config.purpose_from == noosphere_core::PurposeFrom::Agent
            && let Some(kept) = project.dir.as_deref().and_then(purpose::Kept::load)
            && Some(&kept.purpose) != project.purpose.as_ref()
        {
            return self.join_with(project, Some(kept.purpose)).await;
        }
        Ok(resolved)
    }

    async fn join_with(
        &mut self,
        project: &ProjectConfig,
        purpose: Option<String>,
    ) -> Result<Resolved, ClientError> {
        let mut layers = Layers::new();
        if let Some(user) = project::user_layer() {
            layers.set(Layer::User, user);
        }
        layers.set(Layer::Instance, project.settings.clone());
        match self
            .call(Request::Join {
                participant: self.me.clone(),
                presence: Presence {
                    name: project.display_name(),
                    purpose,
                    repos: project.repo.iter().cloned().collect(),
                    uses: project.uses.clone(),
                    owner: project.owner.clone(),
                    harness: harness_for(project),
                },
                layers,
            })
            .await?
        {
            Response::Joined { resolved } => Ok(*resolved),
            other => Err(ClientError::Unexpected(Box::new(other))),
        }
    }

    pub async fn publish_raw(
        &mut self,
        to: Recipient,
        category: CategoryId,
        concerns: Vec<String>,
        in_reply_to: Option<MessageId>,
        body: serde_json::Value,
    ) -> Result<(MessageId, usize), ClientError> {
        let draft = Draft {
            from: self.me.clone(),
            to,
            category,
            concerns,
            in_reply_to,
            body,
        };
        match self.call(Request::Publish { draft }).await? {
            Response::Published { id, delivered_to } => Ok((id, delivered_to)),
            other => Err(ClientError::Unexpected(Box::new(other))),
        }
    }

    pub async fn publish<B: Body>(
        &mut self,
        to: Recipient,
        body: &B,
        concerns: Vec<String>,
        in_reply_to: Option<MessageId>,
    ) -> Result<(MessageId, usize), ClientError> {
        let category = CategoryId::new(B::CATEGORY).expect("body categories are valid");
        let body = serde_json::to_value(body).expect("bodies serialize");
        self.publish_raw(to, category, concerns, in_reply_to, body)
            .await
    }

    /// Collects for the human's session.
    pub async fn inbox(
        &mut self,
        wait_ms: u64,
        reply_to: Option<MessageId>,
    ) -> Result<Vec<Delivered>, ClientError> {
        self.inbox_at(Seat::Session, wait_ms, reply_to).await
    }

    pub async fn inbox_at(
        &mut self,
        seat: Seat,
        wait_ms: u64,
        reply_to: Option<MessageId>,
    ) -> Result<Vec<Delivered>, ClientError> {
        self.inbox_request(seat, wait_ms, reply_to, false).await
    }

    /// Hands the node what the participant was seen working on (DESIGN.md,
    /// Pattern 7), for its relevance check; delivered to nobody.
    pub async fn observe(
        &mut self,
        seen: &noosphere_core::InFlight,
    ) -> Result<MessageId, ClientError> {
        match self
            .call(Request::Observe {
                participant: self.me.clone(),
                body: serde_json::to_value(seen).expect("bodies serialize"),
            })
            .await?
        {
            Response::Published { id, .. } => Ok(id),
            other => Err(ClientError::Unexpected(Box::new(other))),
        }
    }

    /// Waits up to `wait_ms` for something the session would collect, and
    /// returns it without collecting it.
    pub async fn peek(&mut self, wait_ms: u64) -> Result<Vec<Delivered>, ClientError> {
        self.inbox_request(Seat::Session, wait_ms, None, true).await
    }

    async fn inbox_request(
        &mut self,
        seat: Seat,
        wait_ms: u64,
        reply_to: Option<MessageId>,
        peek: bool,
    ) -> Result<Vec<Delivered>, ClientError> {
        match self
            .call(Request::Inbox {
                participant: self.me.clone(),
                wait_ms,
                reply_to,
                seat,
                peek,
            })
            .await?
        {
            Response::Inbox { items } => Ok(items),
            other => Err(ClientError::Unexpected(Box::new(other))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noosphere_core::{Envelope, Header, ParticipantId};

    fn finding(kind: FindingKind, urgency: Urgency) -> Delivered {
        Delivered {
            envelope: Envelope::new(
                Header {
                    id: MessageId::new("m").unwrap(),
                    from: ParticipantId::new("alice").unwrap(),
                    to: Recipient::Participant(ParticipantId::new("bob").unwrap()),
                    concerns: vec![],
                    in_reply_to: None,
                    sent_at_ms: 0,
                },
                &Finding {
                    kind,
                    summary: "s".into(),
                    recommendation: None,
                    about: vec![],
                    urgency,
                    refs: vec![],
                },
            ),
            score: None,
            reasons: vec![],
        }
    }

    #[test]
    fn only_urgent_plan_changing_findings_stop_a_plan() {
        assert!(stops_plan(&finding(FindingKind::Reuse, Urgency::Interrupt)));
        assert!(stops_plan(&finding(
            FindingKind::Overlap,
            Urgency::Interrupt
        )));
        assert!(!stops_plan(&finding(FindingKind::Reuse, Urgency::Digest)));
        assert!(!stops_plan(&finding(
            FindingKind::Other("idea".into()),
            Urgency::Interrupt
        )));
    }
}
