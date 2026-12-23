//! The requests a client sends to a node and the responses it gets back.
//!
//! Every request names the participant it acts for, so connections hold no
//! state: a hook can connect, ask one thing and disconnect.

use noosphere_core::config::{Layers, Resolved};
use noosphere_core::{CategoryId, Envelope, MessageId, ParticipantId, Presence, Recipient};
use serde::{Deserialize, Serialize};

/// Bumped on any change a node or client of the previous version would
/// misread. Version 1 (noosphere 0.2) encrypts links and carries requests
/// both ways on one link; version 0 was noosphere 0.1.
pub const PROTOCOL_VERSION: u32 = 1;

/// Where a node got to in a linked node's log of what it passes on. `log`
/// names that log, which starts afresh when the node restarts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub log: String,
    pub seq: u64,
}

/// An envelope as it passes between nodes: with the node it was published
/// on and that node's signature.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Signed {
    pub envelope: Envelope,
    pub origin: String,
    pub signature: String,
}

/// A node's planned change of key: "node `node`'s key is now `new`",
/// signed with the old key (`proof`) and the new one (`new_proof`), so the
/// change holds without either key's owner being online. A node that
/// trusts `old` for `node` takes `new` in its place. `at` is when the change
/// was made, in seconds since 1970.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct KeyChange {
    pub node: String,
    pub old: String,
    pub new: String,
    pub at: u64,
    pub proof: String,
    pub new_proof: String,
}

fn no_changes(changes: &[KeyChange]) -> bool {
    changes.is_empty()
}

/// Whose node a certificate is for: a person's, or a service's (a CI
/// runner, a cloud agent) that a team owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CertKind {
    Person,
    Service,
}

/// An organisation's word that `key` is node `node`, belonging to
/// `subject` (a person, or for a service node the team that owns it),
/// until `not_after`, in seconds since 1970. `issuer` is the organisation's
/// signing key and `sig` its signature over the rest
/// (`noosphere-node-cert-v1`, then the other fields as canonical JSON).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NodeCert {
    pub node: String,
    pub key: String,
    pub kind: CertKind,
    pub subject: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<String>,
    /// An org node: it may hold and pass on what is addressed to other
    /// people's participants.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub org: bool,
    pub issued: u64,
    pub not_after: u64,
    pub issuer: String,
    pub sig: String,
}

/// The organisation's word that certificates issued before `before` (in
/// seconds since 1970) no longer count, for every certificate that matches
/// all of `subject` (as a node's owner reads: `ann`, `team:payments`),
/// `node` and `key` it names. A newer certificate is not affected, so
/// enrolling again undoes it. Signed by the organisation's key like a
/// certificate (`noosphere-revocation-v1`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Revocation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub before: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    pub issuer: String,
    pub sig: String,
}

fn no_certs(certs: &[NodeCert]) -> bool {
    certs.is_empty()
}

/// What an org node that enrolls nodes tells one about to: where to sign
/// in, and its own certificate, so the new node can check it is talking
/// to its organisation's node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnrollInfo {
    /// The identity provider's issuer URL, as in its ID tokens.
    pub issuer: String,
    pub client_id: String,
    /// The scopes to ask for at sign-in.
    #[serde(default)]
    pub scopes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cert: Option<NodeCert>,
}

/// An envelope before the node gives it an id and a time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub from: ParticipantId,
    pub to: Recipient,
    pub category: CategoryId,
    #[serde(default)]
    pub concerns: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<MessageId>,
    pub body: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum Request {
    /// Checks the node is there and which protocol version it speaks.
    Ping,
    /// Asks the node to stop and start again from its program file, with
    /// the same arguments: how `noosphere upgrade` moves a running node to
    /// the release it installed. Only on the local socket.
    Restart,
    /// Puts a participant on the mesh, or updates its presence and settings.
    /// `layers` holds the participant's own layers (user, instance); the
    /// node adds its organisation layer before resolving.
    Join {
        participant: ParticipantId,
        presence: Presence,
        #[serde(default)]
        layers: Layers,
    },
    /// Takes a participant off the mesh. Messages already held for it are
    /// dropped.
    Leave { participant: ParticipantId },
    /// Sends an envelope. The sender must have joined.
    Publish { draft: Draft },
    /// Collects messages held for a participant and marks them delivered.
    /// With `wait_ms`, waits up to that long for at least one to arrive.
    /// With `reply_to`, collects only replies to that message and leaves
    /// the rest held. `seat` says who is collecting: see [`Seat`]. With
    /// `peek`, returns what would be collected but leaves it held, so a
    /// watcher that is stopped while waiting loses nothing.
    Inbox {
        participant: ParticipantId,
        #[serde(default)]
        wait_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply_to: Option<MessageId>,
        #[serde(default, skip_serializing_if = "Seat::is_session")]
        seat: Seat,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        peek: bool,
    },
    /// Lists the participants on the mesh.
    Participants,
    /// Lists what linked nodes offered this node that it has not taken
    /// yet, such as messages from a node its trust list does not name, and
    /// when each will be dropped; and a trust list file that no longer
    /// reads.
    Waiting,
    /// Starts a link from another node: the first request on a link
    /// connection. The answer is a [`Response::Challenge`], which proves who
    /// this node is and gives the nonce the caller must sign.
    Hello { node: String, nonce: String },
    /// Passes on key changes over a link, as soon as a node takes them.
    /// Answered with [`Response::Noted`].
    KeyChanges { changes: Vec<KeyChange> },
    /// Asks an org node, before any link, where to sign in to enroll.
    /// Answered with [`Response::EnrollInfo`].
    EnrollInfo,
    /// Asks an org node, before any link, for a certificate for `key` as
    /// node `node`: `token` is an ID token from the organisation's identity
    /// provider (or, for a service node, its platform's workload token).
    /// The connection must be encrypted to `key`. Answered with
    /// [`Response::Enrolled`].
    Enroll {
        node: String,
        key: String,
        token: String,
    },
    /// Passes on revocations over a link, as soon as a node takes them.
    /// Answered with [`Response::Noted`].
    Revocations { revoked: Vec<Revocation> },
    /// Passes on node certificates over a link, as soon as a node takes
    /// them. Answered with [`Response::Noted`].
    Certificates { certs: Vec<NodeCert> },
    /// Completes a link from another node, after `hello`. `key` is the
    /// calling node's public key and `proof` its signature over this node's
    /// nonce; `addr` is where the calling node says it listens, for logs and
    /// journals. Nothing dials it: links are two-way, so no node dials back.
    Link {
        node: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        addr: Option<String>,
        key: String,
        proof: String,
        /// The key changes the calling node knows of, its own among them,
        /// so a node that trusts an earlier key can take the new one.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        changes: Vec<KeyChange>,
        /// The node certificates the calling node knows of, its own first,
        /// so a node that trusts the organisation's signing key trusts it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        certs: Vec<NodeCert>,
    },
    /// Passes on an envelope. `origin` is the node it was published on and
    /// `signature` that node's signature over it, so a node in between can
    /// pass it on but not change it. The receiving node delivers it to its
    /// own participants; an org node also passes it on to its other links.
    Relay {
        envelope: Envelope,
        origin: String,
        signature: String,
    },
    /// Asks for an intent's plan, after the copy that arrived withheld it
    /// and a participant here matched. Answered by the node it was
    /// published on, or passed on to it by an org node.
    Fetch { id: MessageId },
    /// Asks a linked node for what it has to pass on to the asking node
    /// since `after`: what its participants published and, on an org node,
    /// what it passed on or holds for others. Without `after`, everything
    /// it still holds. Answered with [`Response::CaughtUp`].
    CatchUp {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<Cursor>,
    },
    /// Records what a participant was seen working on, inferred from its
    /// factory's telemetry (DESIGN.md, Pattern 7). The node keeps it as
    /// in-flight work published by the participant, for the relevance check
    /// to match others' intents against, and delivers it to nobody.
    /// Answered with [`Response::Published`], reaching 0.
    Observe {
        participant: ParticipantId,
        body: serde_json::Value,
    },
    /// Signs an A2A Agent Card for a participant joined here, with this
    /// node's key (DESIGN.md, Pattern 6). The node writes the card's
    /// Noosphere extension itself: the participant as other machines know
    /// it (`person/node/id`) and this node's key. `jku` goes in the
    /// signature's header. Answered with [`Response::Card`].
    SignCard {
        participant: ParticipantId,
        card: serde_json::Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        jku: Option<String>,
    },
    /// Reads the node's journal: the entries after sequence number
    /// `after` (all it keeps without one), oldest first, waiting up to
    /// `wait_ms` for one to arrive. With `conversation`, only that
    /// conversation's entries. Answered with [`Response::Journal`].
    Journal {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<u64>,
        #[serde(default)]
        wait_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conversation: Option<MessageId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<usize>,
    },
    /// Reports something a client did to the node's journal: a hold and
    /// how it ended, a judgement and what it cost, a finding shown to a
    /// person, a send approved or refused. `kind` names it (`held`,
    /// `judged`, `shown`, `approval`, `door`, or any other kind the node
    /// does not write itself); `about` is the message it concerns, which
    /// places it in that message's conversation. `data` holds ids, timings
    /// and kinds, never text: at most [`NOTE_MAX`] bytes. Answered with
    /// [`Response::Noted`]; a client need not wait for it.
    Note {
        participant: ParticipantId,
        kind: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        about: Option<MessageId>,
        #[serde(default)]
        data: serde_json::Value,
    },
    /// Lists recent envelopes for inspection, newest first.
    Messages {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<CategoryId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<usize>,
    },
    /// Like `messages`, but only envelopes from `participant` or addressed
    /// to it, chosen before `limit` is taken, so a busy node's other
    /// traffic cannot push them out. Answered with [`Response::Messages`].
    MessagesFor {
        participant: ParticipantId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<CategoryId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<usize>,
    },
}

/// Who is collecting a participant's messages.
///
/// A participant has two queues. The front door holds what asks for an
/// answer: intents and asks from others (categories marked `front_door`).
/// Home holds everything else: findings, replies to the participant's own
/// messages, and notes its ambassador leaves for its human.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Seat {
    /// The session the human uses. Collects from home, and from the front
    /// door too while no ambassador is collecting.
    #[default]
    Session,
    /// A headless ambassador. Collects from the front door only. While it
    /// keeps collecting, the session no longer sees front-door messages.
    Ambassador,
}

impl Seat {
    pub fn is_session(&self) -> bool {
        *self == Seat::Session
    }
}

/// An envelope delivered to a participant, with why it was delivered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Delivered {
    pub envelope: Envelope,
    /// The relevance score, when the relevance check ran on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f32>,
    /// Plain reasons for the match, such as "same repo".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasons: Vec<String>,
}

/// An envelope as the node logged it, with who has collected it so far.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Logged {
    #[serde(flatten)]
    pub envelope: Envelope,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collected: Vec<Collected>,
}

/// One participant collecting a message: a read receipt the node keeps
/// without anyone sending one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Collected {
    pub by: ParticipantId,
    pub seat: Seat,
    pub at_ms: u64,
}

/// A message a linked node offered that this node cannot take yet, and
/// asks for again until `drop_at_ms`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WaitingItem {
    pub id: MessageId,
    /// The conversation it belongs to, as far as this node knows.
    pub conversation: MessageId,
    pub from: ParticipantId,
    /// The node it was published on, and the linked node that offered it.
    pub origin: String,
    pub via: String,
    /// Why it was not taken.
    pub reason: String,
    /// Whether that is because this node does not trust `origin`.
    pub untrusted: bool,
    pub since_ms: u64,
    pub drop_at_ms: u64,
}

/// A trust list file the node could not read again: why, and since when.
/// The node goes on with the list it had, so lines added since are not
/// taken until the file reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrustProblem {
    pub error: String,
    pub since_ms: u64,
}

/// What the node knows about one participant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParticipantInfo {
    pub id: ParticipantId,
    pub presence: Presence,
    pub joined_at_ms: u64,
    /// Messages waiting for it to collect, at both seats.
    pub held: usize,
    /// Whether a headless ambassador is collecting for it.
    #[serde(default)]
    pub ambassador: bool,
    /// The linked node it is on; `None` when it is on the node answering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
}

/// Most bytes of `data` one `note` may carry.
pub const NOTE_MAX: usize = 4_096;

/// The journal entries only the node writes; a `note` may not claim them.
pub const NODE_KINDS: &[&str] = &[
    "reported",
    "published",
    "checked",
    "passed-on",
    "plan-fetched",
    "collected",
    "link",
    "caught-up",
    "trust",
    // Written with the audit journal (enrollments, revocations taken), so a
    // participant's note can never pass for one.
    "enroll",
    "revoke",
];

/// One line of a node's journal: something that happened, with ids,
/// scores, reasons and timings but no content. `kind` is an open set,
/// named like categories (`published`, `checked`, `passed-on`, ...).
/// `conversation` is the id of the message the conversation started with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JournalEntry {
    pub seq: u64,
    pub at_ms: u64,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<MessageId>,
    #[serde(flatten)]
    pub data: serde_json::Map<String, serde_json::Value>,
}

/// Why a request failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    /// The request could not be read or is not valid.
    BadRequest,
    /// The participant named has not joined.
    NotJoined,
    /// The participant has joined but has not opted in.
    NotParticipating,
    /// The client speaks a protocol version the node does not.
    UnsupportedVersion,
    /// A link from an untrusted node, or a request a link may not make.
    Unauthorized,
    /// What was asked for is not known here.
    NotFound,
    /// The two nodes already share a link, which both keep.
    AlreadyLinked,
    /// Something went wrong in the node.
    Internal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "kebab-case")]
pub enum Response {
    Pong {
        version: u32,
        /// The node's release, such as `0.3.0`. Older nodes leave it out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        release: Option<String>,
    },
    /// Answers `enroll-info`.
    EnrollInfo {
        info: Box<EnrollInfo>,
    },
    /// Answers `enroll`: the new certificate.
    Enrolled {
        cert: Box<NodeCert>,
    },
    /// Answers `restart`: the release the node runs now, before it starts
    /// again.
    Restarting {
        release: String,
    },
    Joined {
        resolved: Box<Resolved>,
    },
    Left,
    Published {
        id: MessageId,
        /// How many participants it was delivered to.
        delivered_to: usize,
    },
    Inbox {
        items: Vec<Delivered>,
    },
    Participants {
        items: Vec<ParticipantInfo>,
    },
    /// Answers `waiting`.
    Waiting {
        items: Vec<WaitingItem>,
        /// The trust list's file was changed so that it no longer reads;
        /// the node keeps the list it had until it is fixed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trust: Option<TrustProblem>,
    },
    Messages {
        items: Vec<Logged>,
    },
    /// Answers `note`: the entry's sequence number, or 0 when the node
    /// keeps no journal.
    Noted {
        seq: u64,
    },
    /// Answers `journal`. `first` is the oldest sequence number the node
    /// still keeps, so a reader whose `after` is older knows it missed
    /// entries; `next` is the `after` to ask with next time. `on` is false
    /// when the node keeps no journal. `node` and `person` say whose
    /// journal it is.
    Journal {
        node: String,
        person: String,
        /// Whether this is an org node, which passes plans on between
        /// people's nodes and takes their reports.
        #[serde(default)]
        org: bool,
        on: bool,
        first: u64,
        next: u64,
        items: Vec<JournalEntry>,
    },
    /// Answers `sign-card`: the card as signed, and the key as a JWK set
    /// for serving at the signature's `jku`. A node with no key returns the
    /// card unsigned, with no key set.
    Card {
        card: serde_json::Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        jwks: Option<serde_json::Value>,
    },
    /// Answers `hello`: this node's name and public key, its signature
    /// over the caller's nonce, and a nonce for the caller to sign.
    Challenge {
        node: String,
        key: String,
        proof: String,
        nonce: String,
        /// The key changes this node knows of, as in `link`. Boxed to keep
        /// responses small.
        #[serde(default, skip_serializing_if = "no_changes")]
        changes: Box<Vec<KeyChange>>,
        /// The node certificates this node knows of, as in `link`.
        #[serde(default, skip_serializing_if = "no_certs")]
        certs: Box<Vec<NodeCert>>,
    },
    Linked {
        node: String,
    },
    /// Answers `fetch`: the whole envelope, signed by the node it was
    /// published on.
    Fetched {
        envelope: Box<Envelope>,
        origin: String,
        signature: String,
    },
    /// Answers `catch-up`: what was missed, oldest first, and where to ask
    /// from next. `more` when there is more than one answer holds.
    CaughtUp {
        items: Vec<Signed>,
        cursor: Cursor,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        more: bool,
    },
    Relayed {
        /// The participants of this node it was delivered to.
        delivered: Vec<ParticipantId>,
    },
    Error {
        code: ErrorCode,
        message: String,
    },
}

impl Response {
    pub fn error(code: ErrorCode, message: impl Into<String>) -> Self {
        Self::Error {
            code,
            message: message.into(),
        }
    }
}

/// A request on the wire, with the protocol version it was written for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RequestFrame {
    pub v: u32,
    #[serde(flatten)]
    pub request: Request,
}

/// A response on the wire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResponseFrame {
    pub v: u32,
    #[serde(flatten)]
    pub response: Response,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_flat_json() {
        let f = RequestFrame {
            v: PROTOCOL_VERSION,
            request: Request::Inbox {
                participant: ParticipantId::new("alice").unwrap(),
                wait_ms: 20_000,
                reply_to: None,
                seat: Seat::Session,
                peek: false,
            },
        };
        let s = serde_json::to_string(&f).unwrap();
        assert_eq!(
            s,
            r#"{"v":1,"op":"inbox","participant":"alice","wait_ms":20000}"#
        );
        assert_eq!(serde_json::from_str::<RequestFrame>(&s).unwrap(), f);

        let r: ResponseFrame = serde_json::from_str(
            r#"{"v":0,"result":"error","code":"not-joined","message":"join first"}"#,
        )
        .unwrap();
        assert_eq!(
            r.response,
            Response::error(ErrorCode::NotJoined, "join first")
        );
    }

    #[test]
    fn unit_requests_parse() {
        let f: RequestFrame = serde_json::from_str(r#"{"v":0,"op":"participants"}"#).unwrap();
        assert_eq!(f.request, Request::Participants);
        let f: RequestFrame =
            serde_json::from_str(r#"{"v":0,"op":"inbox","participant":"a","seat":"ambassador"}"#)
                .unwrap();
        assert!(matches!(
            f.request,
            Request::Inbox {
                seat: Seat::Ambassador,
                ..
            }
        ));
    }
}
