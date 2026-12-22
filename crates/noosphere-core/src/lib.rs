//! Noosphere core: the envelope, category definitions, participant identity
//! and layered configuration. Pure data and rules; this crate performs no I/O
//! and reads no clock, so that every other crate, in any environment, can
//! depend on it.

pub mod body;
pub mod card;
pub mod category;
pub mod config;
pub mod envelope;
pub mod harness;
pub mod id;
pub mod work;

pub use body::{
    Ask, Body, Decision, Finding, FindingKind, InFlight, Intent, Presence, Receipt, ReceiptStatus,
    Urgency,
};
pub use category::{CategoryDef, CategoryRegistry};
pub use config::{
    Config, Layer, Layers, PartialConfig, PurposeFrom, Resolved, SessionSends, SharePlans,
    WokenTurn,
};
pub use envelope::{Envelope, Header, Recipient};
pub use harness::Harness;
pub use id::{CategoryId, IdError, MessageId, ParticipantId};
pub use work::{NativeRef, Progress, Scope, Verdict, WorkEvent};
