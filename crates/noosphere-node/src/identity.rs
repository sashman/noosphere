//! Who a node is, and which nodes it trusts.
//!
//! Each node has its own Ed25519 key pair. Nodes prove who they are to each
//! other when they link, and the node an envelope is published on signs it,
//! so a node in between can pass it on but cannot change it or speak for
//! someone else's participants.
//!
//! Which keys are trusted, and whose they are, comes from an
//! [`IdentitySource`]. The default is a [`TrustList`]: a file listing each
//! trusted node's public key, the person it belongs to, and its name. Other
//! sources (Tailscale identity, SSO, a code host's organisation) can take its
//! place; [`crate::cert::CertTrust`] trusts nodes the organisation signed
//! a certificate for.

use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD_NO_PAD as B64;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use noosphere_core::Envelope;
pub use noosphere_transport::protocol::KeyChange;

/// A node's own key pair.
pub struct NodeKey {
    signing: SigningKey,
}

impl std::fmt::Debug for NodeKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "NodeKey({})", self.public())
    }
}

impl NodeKey {
    /// A new random key pair.
    pub fn generate() -> Self {
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).expect("the system has a random source");
        Self {
            signing: SigningKey::from_bytes(&secret),
        }
    }

    /// Reads the key pair at `path`, or makes one and writes it there,
    /// readable only by its owner.
    pub fn load_or_create(path: &Path) -> std::io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let bytes = B64
                    .decode(text.trim())
                    .ok()
                    .and_then(|b| <[u8; 32]>::try_from(b).ok())
                    .ok_or_else(|| {
                        std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!("{} does not hold a node key", path.display()),
                        )
                    })?;
                Ok(Self {
                    signing: SigningKey::from_bytes(&bytes),
                })
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let key = Self::generate();
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                write_private(path, &B64.encode(key.signing.to_bytes()))?;
                Ok(key)
            }
            Err(e) => Err(e),
        }
    }

    /// Writes the key pair to `path`, readable only by its owner.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        write_private(path, &B64.encode(self.signing.to_bytes()))
    }

    /// A new key pair to replace this one, and the record that says so,
    /// signed with both keys. `at` is the time, in seconds since 1970.
    pub fn rotate(&self, node: &str, at: u64) -> (NodeKey, KeyChange) {
        let next = NodeKey::generate();
        let (old, new) = (self.public(), next.public());
        let message = key_change_message(node, &old, &new, at);
        let change = KeyChange {
            node: node.to_owned(),
            proof: self.sign(&message),
            new_proof: next.sign(&message),
            old,
            new,
            at,
        };
        (next, change)
    }

    /// The public key, as it appears in a trust list.
    pub fn public(&self) -> String {
        B64.encode(self.signing.verifying_key().to_bytes())
    }

    /// The key this node encrypts its links with: its Ed25519 key in
    /// X25519 form (as libsodium converts it), so the trust list needs no
    /// second key.
    pub fn link_key(&self) -> noosphere_transport::noise::StaticKey {
        noosphere_transport::noise::StaticKey {
            private: self.signing.to_scalar_bytes(),
        }
    }

    pub fn sign(&self, message: &[u8]) -> String {
        B64.encode(self.signing.sign(message).to_bytes())
    }

    /// Signs an envelope as the node it was published on.
    pub fn sign_envelope(&self, envelope: &Envelope) -> String {
        self.sign(&envelope_bytes(envelope))
    }

    /// The key's id in a JWS: the public key itself, base64url.
    pub fn kid(&self) -> String {
        B64URL.encode(self.signing.verifying_key().to_bytes())
    }

    /// Signs an A2A Agent Card: a detached JWS (EdDSA) over the card's
    /// canonical payload, as an `AgentCardSignature` with `protected` and
    /// `signature`. `jku` says where the key can be fetched as a JWK set.
    ///
    /// What is signed starts with base64url text, so it can never be taken
    /// for an envelope or a link handshake, which start with `noosphere-`.
    pub fn sign_card(&self, card: &serde_json::Value, jku: Option<&str>) -> serde_json::Value {
        let mut header = serde_json::json!({"alg": "EdDSA", "typ": "JOSE", "kid": self.kid()});
        if let Some(u) = jku {
            header["jku"] = u.into();
        }
        let protected = B64URL.encode(header.to_string());
        let input = format!(
            "{protected}.{}",
            B64URL.encode(noosphere_core::card::payload(card))
        );
        let signature = B64URL.encode(self.signing.sign(input.as_bytes()).to_bytes());
        serde_json::json!({"protected": protected, "signature": signature})
    }

    /// The key as a JWK set, for a card's `jku`.
    pub fn jwks(&self) -> serde_json::Value {
        serde_json::json!({"keys": [{
            "kty": "OKP", "crv": "Ed25519", "x": self.kid(),
            "kid": self.kid(), "use": "sig", "alg": "EdDSA"
        }]})
    }
}

/// Checks an A2A Agent Card's signatures. Returns the key, as a trust list
/// writes it, of each EdDSA signature that holds, whose key id is the key
/// itself (as a node signs). Whether that key is trusted, and whether it is
/// the key the card's Noosphere extension names, is for the caller to say.
pub fn card_signers(card: &serde_json::Value) -> Vec<String> {
    let payload = B64URL.encode(noosphere_core::card::payload(card));
    let mut keys = Vec::new();
    for sig in card["signatures"].as_array().into_iter().flatten() {
        let (Some(protected), Some(signature)) =
            (sig["protected"].as_str(), sig["signature"].as_str())
        else {
            continue;
        };
        let Some(header) = B64URL
            .decode(protected)
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        else {
            continue;
        };
        if header["alg"] != "EdDSA" {
            continue;
        }
        let Some(key) = header["kid"]
            .as_str()
            .and_then(|k| B64URL.decode(k).ok())
            .and_then(|b| <[u8; 32]>::try_from(b).ok())
            .and_then(|b| VerifyingKey::from_bytes(&b).ok())
        else {
            continue;
        };
        let Some(sig) = B64URL
            .decode(signature)
            .ok()
            .and_then(|b| <[u8; 64]>::try_from(b).ok())
        else {
            continue;
        };
        let input = format!("{protected}.{payload}");
        if key
            .verify(input.as_bytes(), &Signature::from_bytes(&sig))
            .is_ok()
        {
            keys.push(B64.encode(key.to_bytes()));
        }
    }
    keys
}

#[cfg(unix)]
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    writeln!(f, "{text}")
}

#[cfg(not(unix))]
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::write(path, format!("{text}\n"))
}

/// The X25519 form of a trust-list key: the static key that node encrypts
/// its links with.
pub fn link_public(key: &str) -> Option<[u8; 32]> {
    B64.decode(key)
        .ok()
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .and_then(|b| VerifyingKey::from_bytes(&b).ok())
        .map(|k| k.to_montgomery().to_bytes())
}

/// Whether `signature` is `key`'s signature over `message`.
pub fn verify(key: &str, message: &[u8], signature: &str) -> bool {
    let Some(key) = B64
        .decode(key)
        .ok()
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .and_then(|b| VerifyingKey::from_bytes(&b).ok())
    else {
        return false;
    };
    let Some(sig) = B64
        .decode(signature)
        .ok()
        .and_then(|b| <[u8; 64]>::try_from(b).ok())
    else {
        return false;
    };
    key.verify(message, &Signature::from_bytes(&sig)).is_ok()
}

/// Whether `signature` is `key`'s signature over `envelope`.
pub fn verify_envelope(key: &str, envelope: &Envelope, signature: &str) -> bool {
    verify(key, &envelope_bytes(envelope), signature)
}

/// The bytes a node signs for an envelope: its JSON with every object's
/// keys sorted, so any node that reads it back gets the same bytes.
pub fn envelope_bytes(envelope: &Envelope) -> Vec<u8> {
    let value = serde_json::to_value(envelope).expect("envelopes serialise");
    let mut out = String::from("noosphere-envelope-v1\n");
    canonical(&value, &mut out);
    out.into_bytes()
}

pub(crate) fn canonical(v: &serde_json::Value, out: &mut String) {
    use serde_json::Value;
    match v {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(k.clone()).to_string());
                out.push(':');
                canonical(&map[k], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// What a key change's two signatures cover.
pub fn key_change_message(node: &str, old: &str, new: &str, at: u64) -> Vec<u8> {
    format!("noosphere-key-change-v1 {node} {old} {new} {at}").into_bytes()
}

/// Whether `change` is well formed and signed by both its keys.
pub fn verify_key_change(change: &KeyChange) -> bool {
    let message = key_change_message(&change.node, &change.old, &change.new, change.at);
    valid_name(&change.node)
        && change.old != change.new
        && verify_key_shape(&change.new)
        && verify(&change.old, &message, &change.proof)
        && verify(&change.new, &message, &change.new_proof)
}

/// Reads key changes kept one JSON object a line, as [`append_key_change`]
/// writes them. Lines that do not parse or check out are left out.
pub fn read_key_changes(path: &Path) -> Vec<KeyChange> {
    noosphere_transport::private::make_private(path);
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<KeyChange>(l).ok())
        .filter(verify_key_change)
        .collect()
}

/// Adds `change` to the file at `path`.
pub fn append_key_change(path: &Path, change: &KeyChange) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut f = noosphere_transport::private::append_private(path)?;
    writeln!(
        f,
        "{}",
        serde_json::to_string(change).expect("a key change serializes")
    )
}

/// What an identity source did with a key change it was shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyChangeOutcome {
    /// The node's new key is trusted in place of the old one.
    Taken,
    /// The source already had it.
    Known,
    /// Another change from the same old key was taken before: someone else
    /// holds that key. The node is refused until a person decides.
    Conflict,
    /// The old key is not one this source trusts for the node.
    NotTrusted,
    /// It is not signed by both keys.
    Invalid,
    /// This source does not take key changes.
    Unsupported,
}

/// Who a trusted node is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeIdentity {
    /// The person the node belongs to, such as `sash`.
    pub person: String,
    /// The node's name, such as `bravo`. Unique among trusted nodes.
    pub node: String,
    /// An org node: it may hold and pass on what is addressed to other
    /// people's participants.
    pub org: bool,
}

impl NodeIdentity {
    /// How this node's participants are named on other machines:
    /// `person/node/`, followed by the participant's own id.
    pub fn prefix(&self) -> String {
        format!("{}/{}/", self.person, self.node)
    }
}

/// Decides which nodes are trusted and who they belong to.
pub trait IdentitySource: Send + Sync {
    /// Who holds `key`, if it is trusted.
    fn by_key(&self, key: &str) -> Option<NodeIdentity>;
    /// The trusted node called `node`, and its key.
    fn by_name(&self, node: &str) -> Option<(String, NodeIdentity)>;
    /// One line for logs, such as "trust list ~/.config/noosphere/trusted-nodes (3 nodes)".
    fn describe(&self) -> String;
    /// Reads the source again. `Ok(true)` if who is trusted changed. A
    /// source that cannot change keeps the default.
    fn reload(&self) -> Result<bool, String> {
        Ok(false)
    }
    /// The key changes this source has taken, to pass on to other nodes.
    fn key_changes(&self) -> Vec<KeyChange> {
        Vec::new()
    }
    /// Shown a node's change of key: takes the new key in place of the old
    /// one if the old one is trusted for that node.
    fn take_key_change(&self, _change: &KeyChange) -> KeyChangeOutcome {
        KeyChangeOutcome::Unsupported
    }
    /// The node certificates this source has taken, to pass on.
    fn certificates(&self) -> Vec<crate::cert::NodeCert> {
        Vec::new()
    }
    /// Shown a node's certificate: trusts the node with its key if the
    /// organisation's key signed it (the `idp` source, [`crate::cert`]).
    fn take_certificate(&self, _cert: &crate::cert::NodeCert) -> crate::cert::CertOutcome {
        crate::cert::CertOutcome::Unsupported
    }
    /// The revocations this source has taken, to pass on.
    fn revocations(&self) -> Vec<crate::cert::Revocation> {
        Vec::new()
    }
    /// Shown a revocation: takes it if the organisation's key signed it,
    /// and certificates it matches no longer count.
    fn take_revocation(&self, _r: &crate::cert::Revocation) -> crate::cert::RevocationOutcome {
        crate::cert::RevocationOutcome::Unsupported
    }
}

/// The default identity source: a list of trusted node keys.
///
/// One node per line: `<public key> <person> <node name>`, followed by
/// `org` for an org node. Blank lines and
/// lines starting with `#` are ignored. `noosphere identity` prints the
/// line for the node it runs on.
#[derive(Debug, Clone, Default)]
pub struct TrustList {
    entries: Vec<(String, NodeIdentity)>,
    from: String,
}

pub(crate) fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 48
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

impl TrustList {
    pub fn parse(text: &str, from: impl Into<String>) -> Result<Self, String> {
        let mut entries: Vec<(String, NodeIdentity)> = Vec::new();
        // Nodes are found by name alone, so a name is one node's across the
        // whole list, whoever's it is.
        let mut first_on: std::collections::BTreeMap<&str, usize> =
            std::collections::BTreeMap::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            let (key, person, node, org) = match parts[..] {
                [key, person, node] => (key, person, node, false),
                [key, person, node, "org"] => (key, person, node, true),
                _ => {
                    return Err(format!(
                        "line {}: expected `<public key> <person> <node name> [org]`",
                        n + 1
                    ));
                }
            };
            if !verify_key_shape(key) {
                return Err(format!("line {}: {key:?} is not a node public key", n + 1));
            }
            if !valid_name(person) || !valid_name(node) {
                return Err(format!("line {}: {}", n + 1, crate::NAME_RULE));
            }
            if let Some(first) = first_on.get(node) {
                return Err(format!(
                    "line {}: node name {node} is listed twice (first on line {first}); \
                     node names must be unique across the whole list, even for different people",
                    n + 1
                ));
            }
            first_on.insert(node, n + 1);
            entries.push((
                key.to_owned(),
                NodeIdentity {
                    person: person.to_owned(),
                    node: node.to_owned(),
                    org,
                },
            ));
        }
        Ok(Self {
            entries,
            from: from.into(),
        })
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        Self::parse(&text, path.display().to_string())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn verify_key_shape(key: &str) -> bool {
    B64.decode(key)
        .ok()
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .is_some_and(|b| VerifyingKey::from_bytes(&b).is_ok())
}

impl IdentitySource for TrustList {
    fn by_key(&self, key: &str) -> Option<NodeIdentity> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, id)| id.clone())
    }

    fn by_name(&self, node: &str) -> Option<(String, NodeIdentity)> {
        self.entries.iter().find(|(_, id)| id.node == node).cloned()
    }

    fn describe(&self) -> String {
        format!("trust list {} ({} nodes)", self.from, self.entries.len())
    }
}

/// A trust list kept in a file, read again by [`IdentitySource::reload`]
/// when the file changes. A file that no longer parses leaves the list as
/// it was.
///
/// Key changes it takes are kept next to it, in `<file>.changes`, and
/// applied over the file's lines: a node whose old key the file lists is
/// trusted with its new key instead, and no longer with the old one. Two
/// changes from the same old key leave that node out.
#[derive(Debug)]
pub struct TrustFile {
    path: std::path::PathBuf,
    changes_path: std::path::PathBuf,
    current: std::sync::RwLock<TrustState>,
}

#[derive(Debug, Default)]
struct TrustState {
    /// The file's text, to see whether it changed.
    text: String,
    /// The list as the file has it.
    listed: TrustList,
    changes: Vec<KeyChange>,
    /// The list with the changes applied: what is trusted.
    trusted: TrustList,
    /// Nodes left out because two changes disagree.
    conflicts: Vec<String>,
}

impl TrustState {
    fn apply(&mut self) {
        let (trusted, conflicts) = apply_key_changes(&self.listed, &self.changes);
        self.trusted = trusted;
        self.conflicts = conflicts;
    }
}

/// `listed` with `changes` applied, and the nodes left out because their
/// changes disagree (or go round in a circle).
fn apply_key_changes(listed: &TrustList, changes: &[KeyChange]) -> (TrustList, Vec<String>) {
    let mut entries = Vec::new();
    let mut conflicts = Vec::new();
    'entry: for (key, id) in &listed.entries {
        let mut current = key.clone();
        for _ in 0..=changes.len() {
            let mut next: Vec<&str> = changes
                .iter()
                .filter(|c| c.node == id.node && c.old == current)
                .map(|c| c.new.as_str())
                .collect();
            next.sort_unstable();
            next.dedup();
            match next[..] {
                [] => {
                    entries.push((current, id.clone()));
                    continue 'entry;
                }
                [one] => current = one.to_owned(),
                _ => break,
            }
        }
        conflicts.push(id.node.clone());
    }
    (
        TrustList {
            entries,
            from: listed.from.clone(),
        },
        conflicts,
    )
}

impl TrustFile {
    pub fn open(path: &Path) -> Result<Self, String> {
        let mut changes_path = path.as_os_str().to_owned();
        changes_path.push(".changes");
        Self::open_with_changes(path, std::path::PathBuf::from(changes_path))
    }

    /// The trust list at `path`, keeping the key changes it takes in
    /// `changes_path` rather than next to it, so the list can be read-only.
    pub fn open_with_changes(
        path: &Path,
        changes_path: std::path::PathBuf,
    ) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let listed = TrustList::parse(&text, path.display().to_string())?;
        let mut state = TrustState {
            text,
            listed,
            changes: read_key_changes(&changes_path),
            ..Default::default()
        };
        state.apply();
        Ok(Self {
            path: path.to_owned(),
            changes_path,
            current: std::sync::RwLock::new(state),
        })
    }

    fn state(&self) -> std::sync::RwLockReadGuard<'_, TrustState> {
        self.current.read().unwrap_or_else(|e| e.into_inner())
    }

    pub fn len(&self) -> usize {
        self.state().trusted.len()
    }

    pub fn is_empty(&self) -> bool {
        self.state().trusted.is_empty()
    }

    /// Where the key changes it took are kept.
    pub fn changes_path(&self) -> &Path {
        &self.changes_path
    }

    /// Nodes left out because two changes of their key disagree.
    pub fn conflicts(&self) -> Vec<String> {
        self.state().conflicts.clone()
    }
}

impl IdentitySource for TrustFile {
    fn by_key(&self, key: &str) -> Option<NodeIdentity> {
        self.state().trusted.by_key(key)
    }

    fn by_name(&self, node: &str) -> Option<(String, NodeIdentity)> {
        self.state().trusted.by_name(node)
    }

    fn describe(&self) -> String {
        let state = self.state();
        let changed = state.changes.len();
        if changed == 0 {
            state.trusted.describe()
        } else {
            format!("{} with {changed} key changes", state.trusted.describe())
        }
    }

    fn reload(&self) -> Result<bool, String> {
        let text = std::fs::read_to_string(&self.path)
            .map_err(|e| format!("cannot read {}: {e}", self.path.display()))?;
        if text == self.state().text {
            return Ok(false);
        }
        let listed = TrustList::parse(&text, self.path.display().to_string())
            .map_err(|e| format!("{}: {e}; keeping the list as it was", self.path.display()))?;
        let mut state = self.current.write().unwrap_or_else(|e| e.into_inner());
        let before = state.trusted.entries.clone();
        state.text = text;
        state.listed = listed;
        state.apply();
        Ok(state.trusted.entries != before)
    }

    fn key_changes(&self) -> Vec<KeyChange> {
        self.state().changes.clone()
    }

    fn take_key_change(&self, change: &KeyChange) -> KeyChangeOutcome {
        // Known, or of a key this list never trusted: no signature to
        // check. Signatures are checked without holding the lock.
        let ahead = |state: &TrustState| {
            if state
                .changes
                .iter()
                .any(|c| c.node == change.node && c.old == change.old && c.new == change.new)
            {
                return Some(KeyChangeOutcome::Known);
            }
            // The old key must be one this list trusted for the node at
            // some point: listed for it, or reached by a change taken before.
            let listed = state
                .listed
                .entries
                .iter()
                .any(|(k, id)| id.node == change.node && *k == change.old);
            let reached = state
                .changes
                .iter()
                .any(|c| c.node == change.node && c.new == change.old);
            (!listed && !reached).then_some(KeyChangeOutcome::NotTrusted)
        };
        if let Some(outcome) = ahead(&self.state()) {
            return outcome;
        }
        if !verify_key_change(change) {
            return KeyChangeOutcome::Invalid;
        }
        let mut state = self.current.write().unwrap_or_else(|e| e.into_inner());
        if let Some(outcome) = ahead(&state) {
            return outcome;
        }
        if let Err(e) = append_key_change(&self.changes_path, change) {
            tracing::warn!(error = %e, path = %self.changes_path.display(), "key change not saved");
        }
        state.changes.push(change.clone());
        state.apply();
        if state.conflicts.contains(&change.node) {
            KeyChangeOutcome::Conflict
        } else {
            KeyChangeOutcome::Taken
        }
    }
}

/// A random nonce for a link handshake.
pub fn nonce() -> String {
    let mut b = [0u8; 18];
    getrandom::fill(&mut b).expect("the system has a random source");
    B64.encode(b)
}

/// What the accepting node signs in a link handshake.
pub fn accept_message(caller_nonce: &str, accepting: &str, calling: &str) -> Vec<u8> {
    format!("noosphere-link-v1 accept {caller_nonce} {accepting} {calling}").into_bytes()
}

/// What the calling node signs in a link handshake.
pub fn dial_message(accepting_nonce: &str, calling: &str, accepting: &str) -> Vec<u8> {
    format!("noosphere-link-v1 dial {accepting_nonce} {calling} {accepting}").into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trust_file_reloads_when_it_changes_and_keeps_its_list_when_it_breaks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trusted-nodes");
        let (a, b) = (NodeKey::generate(), NodeKey::generate());
        std::fs::write(&path, format!("{} ann ann\n", a.public())).unwrap();
        let t = TrustFile::open(&path).unwrap();
        assert_eq!(t.reload(), Ok(false));
        // A comment changes the file but not who is trusted.
        std::fs::write(&path, format!("# team\n{} ann ann\n", a.public())).unwrap();
        assert_eq!(t.reload(), Ok(false));
        std::fs::write(
            &path,
            format!("{} ann ann\n{} ben ben\n", a.public(), b.public()),
        )
        .unwrap();
        assert_eq!(t.reload(), Ok(true));
        assert!(t.by_name("ben").is_some());
        std::fs::write(&path, "not a trust list\n").unwrap();
        assert!(t.reload().is_err());
        assert_eq!(t.len(), 2, "a broken file leaves the list as it was");
        std::fs::write(&path, format!("{} ben ben\n", b.public())).unwrap();
        assert_eq!(t.reload(), Ok(true));
        assert!(t.by_key(&a.public()).is_none());
    }

    #[test]
    fn a_trust_file_takes_a_key_change_signed_by_the_key_it_trusts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trusted-nodes");
        let (ann, ben, eve) = (
            NodeKey::generate(),
            NodeKey::generate(),
            NodeKey::generate(),
        );
        std::fs::write(
            &path,
            format!("{} ann ann\n{} ben ben\n", ann.public(), ben.public()),
        )
        .unwrap();
        let trust = TrustFile::open(&path).unwrap();

        let (ben2, to_ben2) = ben.rotate("ben", 10);
        let (ben3, to_ben3) = ben2.rotate("ben", 20);
        // A change that rests on one not yet taken waits for it.
        assert_eq!(
            trust.take_key_change(&to_ben3),
            KeyChangeOutcome::NotTrusted
        );
        assert_eq!(trust.take_key_change(&to_ben2), KeyChangeOutcome::Taken);
        assert_eq!(trust.take_key_change(&to_ben2), KeyChangeOutcome::Known);
        assert_eq!(trust.take_key_change(&to_ben3), KeyChangeOutcome::Taken);
        assert_eq!(trust.by_name("ben").unwrap().0, ben3.public());
        assert!(
            trust.by_key(&ben.public()).is_none(),
            "the old key is refused"
        );
        assert!(trust.by_key(&ben2.public()).is_none());

        // A key that is not trusted cannot vouch, nor can a change be
        // altered, nor can one node's key move another's.
        let (_, eves) = eve.rotate("ben", 30);
        assert_eq!(trust.take_key_change(&eves), KeyChangeOutcome::NotTrusted);
        let mut forged = to_ben2.clone();
        forged.new = eve.public();
        assert_eq!(trust.take_key_change(&forged), KeyChangeOutcome::Invalid);
        let (_, ann_as_ben) = ann.rotate("ben", 40);
        assert_eq!(
            trust.take_key_change(&ann_as_ben),
            KeyChangeOutcome::NotTrusted
        );

        // Kept next to the list, and over a reload.
        let again = TrustFile::open(&path).unwrap();
        assert_eq!(again.by_name("ben").unwrap().0, ben3.public());
        std::fs::write(
            &path,
            format!(
                "# edited\n{} ann ann\n{} ben ben\n",
                ann.public(),
                ben.public()
            ),
        )
        .unwrap();
        assert!(!again.reload().unwrap(), "same nodes, same keys");
        assert_eq!(again.by_name("ben").unwrap().0, ben3.public());

        // A second change from a key already changed means someone else
        // holds it: the node is left out until a person decides.
        let (_, elsewhere) = ben2.rotate("ben", 50);
        assert_eq!(
            trust.take_key_change(&elsewhere),
            KeyChangeOutcome::Conflict
        );
        assert!(trust.by_name("ben").is_none());
        assert_eq!(trust.conflicts(), vec!["ben".to_owned()]);
        assert!(TrustFile::open(&path).unwrap().by_name("ben").is_none());
        assert!(trust.by_name("ann").is_some());
    }

    #[tokio::test]
    async fn a_link_key_is_the_one_the_trust_list_key_names() {
        let (a, b) = (NodeKey::generate(), NodeKey::generate());
        let (x, y) = tokio::io::duplex(1 << 16);
        let kb = b.link_key();
        let acc = tokio::spawn(async move { noosphere_transport::noise::accept(y, &kb).await });
        let dialled = noosphere_transport::noise::dial(x, &a.link_key())
            .await
            .unwrap();
        let accepted = acc.await.unwrap().unwrap();
        assert_eq!(Some(dialled.remote_static), link_public(&b.public()));
        assert_eq!(Some(accepted.remote_static), link_public(&a.public()));
        assert_ne!(link_public(&a.public()), link_public(&b.public()));
    }

    #[test]
    fn a_signed_card_checks_out_and_a_changed_one_does_not() {
        let key = NodeKey::generate();
        let mut card = serde_json::json!({"name": "dan", "skills": [{"id": "announce"}]});
        let sig = key.sign_card(&card, Some("http://x/.well-known/jwks.json"));
        card["signatures"] = serde_json::json!([sig]);
        assert_eq!(card_signers(&card), vec![key.public()]);
        // Empty values and key order do not change what is signed.
        card["description"] = "".into();
        assert_eq!(card_signers(&card), vec![key.public()]);
        card["name"] = "eve".into();
        assert!(card_signers(&card).is_empty());
    }
    use noosphere_core::{Header, Intent, MessageId, ParticipantId, Recipient};

    fn envelope(plan: &str) -> Envelope {
        Envelope::new(
            Header {
                id: MessageId::new("1-0-a").unwrap(),
                from: ParticipantId::new("sash/a/bob").unwrap(),
                to: Recipient::Mesh,
                concerns: vec![],
                in_reply_to: None,
                sent_at_ms: 1,
            },
            &Intent {
                summary: "x".into(),
                plan: Some(plan.into()),
                ..Default::default()
            },
        )
    }

    #[test]
    fn signatures_survive_a_round_trip_and_catch_changes() {
        let key = NodeKey::generate();
        let e = envelope("step one");
        let sig = key.sign_envelope(&e);
        let back: Envelope = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert!(verify_envelope(&key.public(), &back, &sig));
        assert!(!verify_envelope(&key.public(), &envelope("step two"), &sig));
        assert!(!verify_envelope(&NodeKey::generate().public(), &e, &sig));
    }

    #[test]
    fn canonical_bytes_do_not_depend_on_key_order() {
        let mut a = envelope("p");
        a.body = serde_json::json!({"b": 1, "a": {"y": 2, "x": [3, {"d": 4, "c": 5}]}});
        let mut b = a.clone();
        b.body =
            serde_json::from_str(r#"{"a": {"x": [3, {"c": 5, "d": 4}], "y": 2}, "b": 1}"#).unwrap();
        assert_eq!(envelope_bytes(&a), envelope_bytes(&b));
    }

    #[test]
    fn trust_lists_are_checked() {
        let k = NodeKey::generate().public();
        let list = TrustList::parse(&format!("# org\n{k} sash bravo\n"), "t").unwrap();
        assert_eq!(list.by_key(&k).unwrap().prefix(), "sash/bravo/");
        assert_eq!(list.by_name("bravo").unwrap().0, k);
        assert!(TrustList::parse("nonsense", "t").is_err());
        assert!(TrustList::parse(&format!("{k} sash bravo\n{k} bea bravo"), "t").is_err());
        assert!(TrustList::parse(&format!("{k} sa/sh bravo"), "t").is_err());
        assert!(!list.by_name("bravo").unwrap().1.org);
        let hub = TrustList::parse(&format!("{k} platform org org"), "t").unwrap();
        assert!(hub.by_name("org").unwrap().1.org);
        assert!(TrustList::parse(&format!("{k} platform org hub"), "t").is_err());
    }

    #[test]
    fn keys_are_kept_private_and_reloaded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("node-key");
        let a = NodeKey::load_or_create(&path).unwrap();
        let b = NodeKey::load_or_create(&path).unwrap();
        assert_eq!(a.public(), b.public());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
