//! Node certificates: an organisation vouching for its nodes' keys.
//!
//! With a trust list, every machine names every trusted key. With
//! certificates, every machine is given the organisation's signing key once,
//! and a node is trusted for as long as it holds a certificate signed by
//! that key: issued when its person signs in with the organisation's
//! identity provider, or for a service node when its platform's workload
//! token checks out against an enrollment rule (DESIGN.md, Sign-in).
//!
//! Certificates travel in the link handshake and are passed on as soon as a
//! node takes one, the same way key changes are, so a node knows the
//! certificates of nodes it never linked to and can check what they sign.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

pub use noosphere_transport::protocol::{CertKind, EnrollInfo, NodeCert};

use crate::NodeKey;
use crate::identity::{self, IdentitySource, KeyChange, KeyChangeOutcome, NodeIdentity, TrustFile};

/// How far ahead of this machine's clock a certificate may say it was
/// issued, for machines whose clocks disagree a little.
pub const CLOCK_SKEW_SECS: u64 = 300;

/// The prefix that marks a service node's owner where a person's name
/// would go: `team:payments/ci/agent`. No person's name has a colon.
pub const TEAM_PREFIX: &str = "team:";

/// What an org node uses to enroll nodes: checks a sign-in token and signs
/// a certificate for the key that presented it. `noosphere node --enroll`
/// gives the org node one that checks OIDC ID tokens.
pub trait Enroller: Send + Sync {
    /// Where to sign in. The org node adds its own certificate.
    fn info(&self) -> EnrollInfo;
    /// A certificate for `key` as node `node`, if `token` checks out.
    fn enroll<'a>(
        &'a self,
        token: &'a str,
        node: &'a str,
        key: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<NodeCert, String>> + Send + 'a>>;
}

/// What signs certificates: the organisation's signing key. A key file is
/// one; a KMS or a hardware key is another (`Signer` keeps the private key
/// out of this process where it can).
pub trait Signer: Send + Sync {
    /// The public key nodes are given, as in a trust list.
    fn public(&self) -> String;
    fn sign(&self, message: &[u8]) -> Result<String, String>;
}

impl Signer for NodeKey {
    fn public(&self) -> String {
        NodeKey::public(self)
    }
    fn sign(&self, message: &[u8]) -> Result<String, String> {
        Ok(NodeKey::sign(self, message))
    }
}

/// What a certificate's signature covers: everything but the signature.
pub fn cert_message(cert: &NodeCert) -> Vec<u8> {
    let mut value = serde_json::to_value(cert).expect("certificates serialise");
    if let Some(map) = value.as_object_mut() {
        map.remove("sig");
    }
    let mut out = String::from("noosphere-node-cert-v1\n");
    identity::canonical(&value, &mut out);
    out.into_bytes()
}

/// What to put in a certificate; the signer adds the issuer and signature.
#[derive(Debug, Clone)]
pub struct CertRequest {
    pub node: String,
    pub key: String,
    pub kind: CertKind,
    pub subject: String,
    pub groups: Vec<String>,
    pub org: bool,
    pub issued: u64,
    pub not_after: u64,
}

/// Signs a certificate for `request`, after checking its names.
pub fn issue(signer: &dyn Signer, request: CertRequest) -> Result<NodeCert, String> {
    let mut cert = NodeCert {
        node: request.node,
        key: request.key,
        kind: request.kind,
        subject: request.subject,
        groups: request.groups,
        org: request.org,
        issued: request.issued,
        not_after: request.not_after,
        issuer: signer.public(),
        sig: String::new(),
    };
    check_shape(&cert)?;
    cert.sig = signer.sign(&cert_message(&cert))?;
    Ok(cert)
}

/// The names and times in `cert` make sense, whoever signed it.
fn check_shape(cert: &NodeCert) -> Result<(), String> {
    if !identity::valid_name(&cert.node) {
        return Err(format!("{:?} is not a node name", cert.node));
    }
    if !identity::valid_name(&cert.subject) {
        return Err(format!(
            "{:?} is not a person's or team's name",
            cert.subject
        ));
    }
    if identity::link_public(&cert.key).is_none() {
        return Err("the node key is not an Ed25519 public key".into());
    }
    if cert.not_after <= cert.issued {
        return Err("the certificate ends before it starts".into());
    }
    if cert.groups.len() > 64 || cert.groups.iter().any(|g| g.len() > 128) {
        return Err("too many groups, or a group name too long".into());
    }
    Ok(())
}

/// Why a certificate is not taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CertError {
    /// Not signed by a key this node was given as the organisation's.
    UnknownIssuer,
    BadSignature,
    BadShape(String),
    Expired,
    /// Issued later than this machine's clock allows.
    NotYetValid,
}

impl std::fmt::Display for CertError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownIssuer => f.write_str("not signed by the organisation's key"),
            Self::BadSignature => f.write_str("the signature does not match"),
            Self::BadShape(e) => f.write_str(e),
            Self::Expired => f.write_str("expired"),
            Self::NotYetValid => f.write_str("issued in the future"),
        }
    }
}

/// Checks `cert` against the organisation's keys `issuers` at time `now`.
pub fn verify_cert(cert: &NodeCert, issuers: &[String], now: u64) -> Result<(), CertError> {
    check_shape(cert).map_err(CertError::BadShape)?;
    if !issuers.contains(&cert.issuer) {
        return Err(CertError::UnknownIssuer);
    }
    if !identity::verify(&cert.issuer, &cert_message(cert), &cert.sig) {
        return Err(CertError::BadSignature);
    }
    if cert.issued > now + CLOCK_SKEW_SECS {
        return Err(CertError::NotYetValid);
    }
    if now >= cert.not_after {
        return Err(CertError::Expired);
    }
    Ok(())
}

/// Who a certificate says the node is. A service node's owner reads
/// `team:<team>`, so it can never pass for a person.
pub fn identity_of(cert: &NodeCert) -> NodeIdentity {
    NodeIdentity {
        person: match cert.kind {
            CertKind::Person => cert.subject.clone(),
            CertKind::Service => format!("{TEAM_PREFIX}{}", cert.subject),
        },
        node: cert.node.clone(),
        org: cert.org,
    }
}

/// What an identity source did with a certificate it was shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CertOutcome {
    /// Its node is trusted with its key until it expires.
    Taken,
    /// The source has it, or a newer one for the same node.
    Known,
    /// It does not check out.
    Refused(CertError),
    /// This source does not take certificates.
    Unsupported,
}

/// Reads the organisation's signing keys: one public key per line, with
/// anything after it a comment. Blank lines and `#` lines are skipped.
pub fn parse_issuers(text: &str) -> Result<Vec<String>, String> {
    let mut keys = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let key = line.split_whitespace().next().unwrap_or_default();
        if identity::link_public(key).is_none() {
            return Err(format!("line {}: not an Ed25519 public key", n + 1));
        }
        keys.push(key.to_owned());
    }
    Ok(keys)
}

/// Reads a certificate file: the JSON `noosphere cert issue` prints or
/// `noosphere enroll` saves.
pub fn read_cert(path: &Path) -> Result<NodeCert, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&text)
        .map_err(|e| format!("{} does not hold a node certificate: {e}", path.display()))
}

/// Seconds since 1970, as certificates count time.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// The `idp` identity source: trusts a node while it holds an unexpired
/// certificate signed by one of the organisation's keys. A trust list, if
/// given, still counts and comes first, for nodes outside the
/// organisation's sign-in (a partner's org node, a machine being set up).
pub struct CertTrust {
    issuers_path: PathBuf,
    store_path: Option<PathBuf>,
    overrides: Option<TrustFile>,
    clock: Clock,
    state: RwLock<CertState>,
}

#[derive(Default)]
struct CertState {
    issuers_text: String,
    issuers: Vec<String>,
    /// The newest certificate taken for each node.
    certs: BTreeMap<String, NodeCert>,
}

impl CertState {
    fn valid(&self, now: u64) -> impl Iterator<Item = &NodeCert> {
        let issuers = &self.issuers;
        self.certs
            .values()
            .filter(move |c| verify_cert(c, issuers, now).is_ok())
    }
}

impl CertTrust {
    /// Trusts certificates signed by the keys listed in `issuers_path`.
    /// Certificates taken are kept in `store_path`, so a restarted node
    /// still knows nodes it has not linked to since.
    pub fn open(
        issuers_path: &Path,
        store_path: Option<PathBuf>,
        overrides: Option<TrustFile>,
    ) -> Result<Self, String> {
        let text = std::fs::read_to_string(issuers_path)
            .map_err(|e| format!("cannot read {}: {e}", issuers_path.display()))?;
        let issuers =
            parse_issuers(&text).map_err(|e| format!("{}: {e}", issuers_path.display()))?;
        if issuers.is_empty() {
            return Err(format!(
                "{} names no organisation signing key",
                issuers_path.display()
            ));
        }
        let trust = Self {
            issuers_path: issuers_path.to_owned(),
            store_path,
            overrides,
            clock: Arc::new(now_secs),
            state: RwLock::new(CertState {
                issuers_text: text,
                issuers,
                certs: BTreeMap::new(),
            }),
        };
        // What was saved is checked each time it is used, so it is read
        // as it is.
        if let Some(path) = &trust.store_path {
            let mut state = trust.state.write().unwrap_or_else(|e| e.into_inner());
            for line in std::fs::read_to_string(path).unwrap_or_default().lines() {
                if let Ok(cert) = serde_json::from_str::<NodeCert>(line)
                    && state
                        .certs
                        .get(&cert.node)
                        .is_none_or(|have| have.issued < cert.issued)
                {
                    state.certs.insert(cert.node.clone(), cert);
                }
            }
        }
        Ok(trust)
    }

    /// Uses `clock` for the time instead of the system's, for tests.
    pub fn with_clock(mut self, clock: impl Fn() -> u64 + Send + Sync + 'static) -> Self {
        self.clock = Arc::new(clock);
        self
    }

    fn now(&self) -> u64 {
        (self.clock)()
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, CertState> {
        self.state.read().unwrap_or_else(|e| e.into_inner())
    }

    /// The organisation's signing keys this source trusts.
    pub fn issuers(&self) -> Vec<String> {
        self.read().issuers.clone()
    }

    /// The certificate taken for `node`, valid or not.
    pub fn cert_for(&self, node: &str) -> Option<NodeCert> {
        self.read().certs.get(node).cloned()
    }

    fn take(&self, cert: &NodeCert) -> CertOutcome {
        let now = self.now();
        let mut state = self.state.write().unwrap_or_else(|e| e.into_inner());
        if let Err(e) = verify_cert(cert, &state.issuers, now) {
            return CertOutcome::Refused(e);
        }
        if let Some(have) = state.certs.get(&cert.node)
            && (have == cert || have.issued > cert.issued)
        {
            return CertOutcome::Known;
        }
        state.certs.insert(cert.node.clone(), cert.clone());
        self.save(&state);
        CertOutcome::Taken
    }

    fn save(&self, state: &CertState) {
        let Some(path) = &self.store_path else {
            return;
        };
        let mut text = String::new();
        for cert in state.certs.values() {
            text.push_str(&serde_json::to_string(cert).expect("certificates serialise"));
            text.push('\n');
        }
        let tmp = path.with_extension("tmp");
        if let Err(e) = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path)) {
            tracing::warn!(error = %e, path = %path.display(), "certificates not saved");
        }
    }
}

impl IdentitySource for CertTrust {
    fn by_key(&self, key: &str) -> Option<NodeIdentity> {
        if let Some(id) = self.overrides.as_ref().and_then(|o| o.by_key(key)) {
            return Some(id);
        }
        let now = self.now();
        self.read()
            .valid(now)
            .find(|c| c.key == key)
            .map(identity_of)
    }

    fn by_name(&self, node: &str) -> Option<(String, NodeIdentity)> {
        if let Some(found) = self.overrides.as_ref().and_then(|o| o.by_name(node)) {
            return Some(found);
        }
        let now = self.now();
        self.read()
            .valid(now)
            .find(|c| c.node == node)
            .map(|c| (c.key.clone(), identity_of(c)))
    }

    fn describe(&self) -> String {
        let now = self.now();
        let state = self.read();
        let valid = state.valid(now).count();
        let keys = state.issuers.len();
        let mut out = format!(
            "organisation keys {} ({keys}), {valid} nodes with certificates",
            self.issuers_path.display()
        );
        if let Some(o) = &self.overrides {
            out.push_str(&format!(", and {}", o.describe()));
        }
        out
    }

    /// Reads the organisation's keys and the trust list again, and lets go
    /// of certificates that have expired. `Ok(true)` if who is trusted
    /// changed: links of an expired node close.
    fn reload(&self) -> Result<bool, String> {
        let mut changed = match &self.overrides {
            Some(o) => o.reload()?,
            None => false,
        };
        let text = std::fs::read_to_string(&self.issuers_path)
            .map_err(|e| format!("cannot read {}: {e}", self.issuers_path.display()))?;
        let now = self.now();
        let mut state = self.state.write().unwrap_or_else(|e| e.into_inner());
        if text != state.issuers_text {
            let issuers = parse_issuers(&text).map_err(|e| {
                format!(
                    "{}: {e}; keeping the keys as they were",
                    self.issuers_path.display()
                )
            })?;
            state.issuers_text = text;
            if issuers != state.issuers {
                state.issuers = issuers;
                changed = true;
            }
        }
        let issuers = state.issuers.clone();
        let before = state.certs.len();
        state
            .certs
            .retain(|_, c| verify_cert(c, &issuers, now).is_ok());
        if state.certs.len() != before {
            changed = true;
            self.save(&state);
        }
        Ok(changed)
    }

    fn key_changes(&self) -> Vec<KeyChange> {
        self.overrides
            .as_ref()
            .map(|o| o.key_changes())
            .unwrap_or_default()
    }

    /// Key changes count only for nodes in the trust list: a node with a
    /// certificate gets a new key by getting a new certificate.
    fn take_key_change(&self, change: &KeyChange) -> KeyChangeOutcome {
        match &self.overrides {
            Some(o) => o.take_key_change(change),
            None => KeyChangeOutcome::Unsupported,
        }
    }

    fn certificates(&self) -> Vec<NodeCert> {
        let now = self.now();
        self.read().valid(now).cloned().collect()
    }

    fn take_certificate(&self, cert: &NodeCert) -> CertOutcome {
        self.take(cert)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(node: &str, key: &NodeKey, at: u64) -> CertRequest {
        CertRequest {
            node: node.into(),
            key: key.public(),
            kind: CertKind::Person,
            subject: "ann".into(),
            groups: vec!["noosphere-members".into()],
            org: false,
            issued: at,
            not_after: at + 3600,
        }
    }

    fn source(dir: &Path, org: &NodeKey, clock: Arc<std::sync::atomic::AtomicU64>) -> CertTrust {
        let issuers = dir.join("org-ca");
        std::fs::write(&issuers, format!("{} acme\n", org.public())).unwrap();
        CertTrust::open(&issuers, Some(dir.join("certs.jsonl")), None)
            .unwrap()
            .with_clock(move || clock.load(std::sync::atomic::Ordering::SeqCst))
    }

    #[test]
    fn a_certificate_from_the_organisation_key_is_trusted_until_it_expires() {
        let dir = tempfile::tempdir().unwrap();
        let (org, laptop) = (NodeKey::generate(), NodeKey::generate());
        let clock = Arc::new(std::sync::atomic::AtomicU64::new(1_000));
        let trust = source(dir.path(), &org, clock.clone());
        let cert = issue(&org, request("laptop", &laptop, 1_000)).unwrap();

        assert!(trust.by_key(&laptop.public()).is_none());
        assert_eq!(trust.take_certificate(&cert), CertOutcome::Taken);
        assert_eq!(trust.take_certificate(&cert), CertOutcome::Known);
        let id = trust.by_key(&laptop.public()).unwrap();
        assert_eq!((id.person.as_str(), id.node.as_str()), ("ann", "laptop"));
        assert_eq!(trust.by_name("laptop").unwrap().0, laptop.public());

        // Kept on disk: a restarted node still knows it.
        let again = source(dir.path(), &org, clock.clone());
        assert!(again.by_key(&laptop.public()).is_some());

        clock.store(1_000 + 3600, std::sync::atomic::Ordering::SeqCst);
        assert!(trust.by_key(&laptop.public()).is_none());
        assert!(trust.reload().unwrap(), "an expiry changes who is trusted");
        assert!(trust.certificates().is_empty());
    }

    #[test]
    fn a_certificate_not_from_the_organisation_key_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (org, other, laptop) = (
            NodeKey::generate(),
            NodeKey::generate(),
            NodeKey::generate(),
        );
        let clock = Arc::new(std::sync::atomic::AtomicU64::new(1_000));
        let trust = source(dir.path(), &org, clock);

        let forged = issue(&other, request("laptop", &laptop, 1_000)).unwrap();
        assert_eq!(
            trust.take_certificate(&forged),
            CertOutcome::Refused(CertError::UnknownIssuer)
        );
        let mut changed = issue(&org, request("laptop", &laptop, 1_000)).unwrap();
        changed.org = true;
        assert_eq!(
            trust.take_certificate(&changed),
            CertOutcome::Refused(CertError::BadSignature)
        );
        let future = issue(
            &org,
            request("laptop", &laptop, 1_000 + CLOCK_SKEW_SECS + 1),
        )
        .unwrap();
        assert_eq!(
            trust.take_certificate(&future),
            CertOutcome::Refused(CertError::NotYetValid)
        );
        assert!(trust.by_key(&laptop.public()).is_none());
    }

    #[test]
    fn a_newer_certificate_replaces_the_key_and_a_service_node_reads_as_its_team() {
        let dir = tempfile::tempdir().unwrap();
        let (org, old, new, ci) = (
            NodeKey::generate(),
            NodeKey::generate(),
            NodeKey::generate(),
            NodeKey::generate(),
        );
        let clock = Arc::new(std::sync::atomic::AtomicU64::new(2_000));
        let trust = source(dir.path(), &org, clock);
        let first = issue(&org, request("laptop", &old, 1_000)).unwrap();
        let second = issue(&org, request("laptop", &new, 1_500)).unwrap();
        assert_eq!(trust.take_certificate(&second), CertOutcome::Taken);
        assert_eq!(trust.take_certificate(&first), CertOutcome::Known, "older");
        assert!(trust.by_key(&old.public()).is_none());
        assert!(trust.by_key(&new.public()).is_some());

        let mut svc = request("ci", &ci, 1_900);
        svc.kind = CertKind::Service;
        svc.subject = "payments".into();
        let svc = issue(&org, svc).unwrap();
        assert_eq!(trust.take_certificate(&svc), CertOutcome::Taken);
        assert_eq!(trust.by_key(&ci.public()).unwrap().person, "team:payments");
    }
}
