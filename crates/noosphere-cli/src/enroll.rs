//! Enrollment: a node gets its certificate by its person signing in with
//! the organisation's identity provider (DESIGN.md, Sign-in).
//!
//! The org node runs with `--enroll <settings>`: it checks OIDC ID tokens
//! against the provider's published keys and signs certificates.
//! `noosphere enroll --org <host:port>` on the new node asks the org node
//! where to sign in, signs the person in with the OAuth device flow (works
//! over SSH and on machines with no browser), and sends the ID token over
//! the encrypted link connection, which is encrypted to the node's own key,
//! so a token cannot be used for a key its sender does not hold.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use noosphere_node::NodeKey;
use noosphere_node::cert::{self, CertKind, CertRequest, EnrollInfo, Enroller, NodeCert, Signer};
use noosphere_transport::{Request, Response};
use serde::Deserialize;

/// The org node's enrollment settings (`noosphere node --enroll <file>`),
/// a JSON file at the org layer.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct EnrollConfig {
    /// The identity provider's issuer URL, exactly as its tokens have it.
    pub issuer: String,
    /// The OAuth client registered for Noosphere at the provider, allowed
    /// the device flow.
    pub client_id: String,
    #[serde(default = "default_scopes")]
    pub scopes: Vec<String>,
    /// The group a person must be in to enroll a node. `null` lets anyone
    /// the provider signs in enroll.
    #[serde(default = "default_group")]
    pub required_group: Option<String>,
    /// The claim that lists the person's groups.
    #[serde(default = "default_groups_claim")]
    pub groups_claim: String,
    /// The claims to name the person by, first found wins; an email
    /// address gives its part before the `@`.
    #[serde(default = "default_name_claims")]
    pub name_claims: Vec<String>,
    /// How long a person's node certificate lasts, in hours.
    #[serde(default = "default_person_hours")]
    pub person_hours: u64,
    /// The organisation's signing key (`noosphere cert init`), in a file.
    /// Relative paths are read from the settings file's folder. Give this
    /// or `signer`.
    #[serde(default)]
    pub signing_key: Option<PathBuf>,
    /// A signer that keeps the key off this machine, in a KMS or on a
    /// hardware key: a command that signs stdin, and its public key.
    #[serde(default)]
    pub signer: Option<SignerConfig>,
    /// Where the provider publishes its keys, if not in its discovery
    /// document.
    #[serde(default)]
    pub jwks_uri: Option<String>,
    /// Rules for service nodes (CI runners, cloud agents) that enroll with
    /// their platform's workload token instead of a person's sign-in.
    #[serde(default)]
    pub services: Vec<ServiceRule>,
    /// A SCIM 2.0 endpoint the provider pushes users and groups to, so a
    /// person who leaves, or a team whose group is emptied, is revoked at
    /// once.
    #[serde(default)]
    pub scim: Option<crate::scim::ScimConfig>,
    /// The audit journal: every enrollment, renewal and revocation, one
    /// JSON line each, never pruned. Relative to the node's `--state-dir`
    /// if given, else to the settings file's folder; `off` keeps none.
    #[serde(default = "default_audit")]
    pub audit: String,
    /// Whether to split the audit journal into a file a day or a month
    /// (`daily`, `monthly`); `none` keeps one file.
    #[serde(default)]
    pub audit_split: noosphere_node::audit::Split,
}

fn default_audit() -> String {
    "audit.jsonl".into()
}

impl EnrollConfig {
    /// Where the audit journal goes, if anywhere: `dir` is the node's state
    /// folder, which is the settings file's folder unless `--state-dir`
    /// says otherwise.
    pub fn audit_path(&self, dir: &Path) -> Option<PathBuf> {
        (self.audit != "off").then(|| dir.join(&self.audit))
    }
}

/// `signer` in the enrollment settings.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SignerConfig {
    /// The command and its arguments. It reads the bytes to sign on stdin
    /// and prints the Ed25519 signature, raw or in base64.
    pub command: Vec<String>,
    /// Its public key, as in org-ca or PEM, or a file holding it.
    pub public_key: String,
}

fn default_scopes() -> Vec<String> {
    ["openid", "profile", "email", "offline_access"]
        .map(String::from)
        .to_vec()
}
fn default_group() -> Option<String> {
    Some("noosphere-members".into())
}
fn default_groups_claim() -> String {
    "groups".into()
}
fn default_name_claims() -> Vec<String> {
    ["preferred_username", "email"].map(String::from).to_vec()
}
fn default_person_hours() -> u64 {
    crate::cert::PERSON_HOURS
}

/// Signing algorithms taken from a provider. Never `none` or a shared
/// secret.
const ALGORITHMS: &[Algorithm] = &[
    Algorithm::RS256,
    Algorithm::RS384,
    Algorithm::RS512,
    Algorithm::PS256,
    Algorithm::PS384,
    Algorithm::PS512,
    Algorithm::ES256,
    Algorithm::ES384,
    Algorithm::EdDSA,
];

/// How long the provider's keys are kept before they are read again.
const JWKS_FOR: Duration = Duration::from_secs(600);
/// The provider's keys are read at most this often, however many tokens
/// name a key not among them: anyone can send such a token.
const JWKS_RETRY: Duration = Duration::from_secs(30);

/// An issuer's keys as last read, and when they were last asked for.
#[derive(Default)]
struct Keys {
    set: Option<(JwkSet, Instant)>,
    tried: Option<Instant>,
}

/// Checks ID tokens from one OIDC provider and signs certificates.
/// One token issuer: where its keys are, and the keys last read.
pub(crate) struct Issuer {
    issuer: String,
    audience: String,
    jwks_uri: Mutex<Option<String>>,
    jwks: tokio::sync::Mutex<Keys>,
}

impl Issuer {
    pub(crate) fn new(issuer: &str, audience: &str, jwks_uri: Option<String>) -> Self {
        Self {
            issuer: issuer.to_owned(),
            audience: audience.to_owned(),
            jwks_uri: Mutex::new(jwks_uri),
            jwks: tokio::sync::Mutex::new(Keys::default()),
        }
    }

    async fn jwks_uri(&self, http: &reqwest::Client) -> Result<String, String> {
        if let Some(uri) = self
            .jwks_uri
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            return Ok(uri);
        }
        let found = discover(http, &self.issuer).await?;
        let uri = found
            .jwks_uri
            .ok_or("the issuer's discovery document names no jwks_uri")?;
        *self.jwks_uri.lock().unwrap_or_else(|e| e.into_inner()) = Some(uri.clone());
        Ok(uri)
    }

    /// Reads the issuer's keys into `keys`.
    async fn fetch(&self, http: &reqwest::Client, keys: &mut Keys) -> Result<(), String> {
        keys.tried = Some(Instant::now());
        let uri = self.jwks_uri(http).await?;
        let set: JwkSet = get_json(http, &uri).await?;
        keys.set = Some((set, Instant::now()));
        Ok(())
    }

    /// The issuer's keys, read again when stale or when a token names a
    /// key not among them (the issuer rotated its keys), but not more
    /// often than every [`JWKS_RETRY`].
    async fn key_for(
        &self,
        http: &reqwest::Client,
        kid: Option<&str>,
    ) -> Result<jsonwebtoken::jwk::Jwk, String> {
        let mut keys = self.jwks.lock().await;
        let find = |keys: &Keys| {
            let (set, _) = keys.set.as_ref()?;
            match kid {
                Some(kid) => set.find(kid).cloned(),
                None if set.keys.len() == 1 => set.keys.first().cloned(),
                None => None,
            }
        };
        let may_fetch = |keys: &Keys| keys.tried.is_none_or(|t| t.elapsed() >= JWKS_RETRY);
        let stale = keys
            .set
            .as_ref()
            .is_none_or(|(_, at)| at.elapsed() > JWKS_FOR);
        let mut fetched = false;
        if stale && may_fetch(&keys) {
            fetched = true;
            if let Err(e) = self.fetch(http, &mut keys).await {
                // Stale keys are better than none.
                if keys.set.is_none() {
                    return Err(e);
                }
                tracing::warn!(issuer = %self.issuer, error = %e, "reading the issuer's keys");
            }
        }
        if let Some(jwk) = find(&keys) {
            return Ok(jwk);
        }
        if !fetched && may_fetch(&keys) {
            self.fetch(http, &mut keys).await?;
            if let Some(jwk) = find(&keys) {
                return Ok(jwk);
            }
        }
        if keys.set.is_none() {
            return Err("the issuer's keys could not be read; try again shortly".into());
        }
        Err("the token is signed with a key its issuer does not publish".into())
    }

    /// The claims of `token`, if this issuer signed it for this audience
    /// and it has not expired.
    pub(crate) async fn check(
        &self,
        http: &reqwest::Client,
        token: &str,
    ) -> Result<serde_json::Value, String> {
        let header =
            jsonwebtoken::decode_header(token).map_err(|e| format!("not a signed token: {e}"))?;
        if !ALGORITHMS.contains(&header.alg) {
            return Err(format!("tokens signed with {:?} are not taken", header.alg));
        }
        let jwk = self.key_for(http, header.kid.as_deref()).await?;
        let key = DecodingKey::from_jwk(&jwk).map_err(|e| format!("the issuer's key: {e}"))?;
        let mut validation = Validation::new(header.alg);
        validation.set_issuer(&[&self.issuer]);
        validation.set_audience(&[&self.audience]);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        validation.leeway = 60;
        let data = jsonwebtoken::decode::<serde_json::Value>(token, &key, &validation)
            .map_err(|e| format!("the token does not check out: {e}"))?;
        Ok(data.claims)
    }
}

/// A rule for enrolling service nodes with a workload token: a token from
/// `issuer` for `audience` whose claims match `claims` enrolls a node of
/// team `team`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ServiceRule {
    /// Such as `https://token.actions.githubusercontent.com`.
    pub issuer: String,
    #[serde(default = "default_audience")]
    pub audience: String,
    /// Claims the token must have, by name or, starting with `/`, a JSON
    /// pointer (`/kubernetes.io/namespace`). A value ending in `*` matches
    /// any value starting with the rest. At least one is required.
    pub claims: std::collections::BTreeMap<String, String>,
    /// The team that owns the node: a group at the identity provider.
    pub team: String,
    /// The node's name must start with this, so a service cannot take a
    /// person's node name.
    #[serde(default)]
    pub node_prefix: String,
    /// How long its certificate lasts, in hours.
    #[serde(default = "default_service_hours")]
    pub hours: u64,
    #[serde(default)]
    pub jwks_uri: Option<String>,
}

fn default_audience() -> String {
    "noosphere".into()
}
fn default_service_hours() -> u64 {
    crate::cert::SERVICE_HOURS
}

impl ServiceRule {
    /// Whether `claims` match every claim this rule names.
    fn matches(&self, claims: &serde_json::Value) -> bool {
        !self.claims.is_empty()
            && self.claims.iter().all(|(name, want)| {
                let got = if name.starts_with('/') {
                    claims.pointer(name)
                } else {
                    claims.get(name)
                };
                let got = match got {
                    Some(serde_json::Value::String(s)) => s.clone(),
                    Some(v @ (serde_json::Value::Bool(_) | serde_json::Value::Number(_))) => {
                        v.to_string()
                    }
                    _ => return false,
                };
                match want.strip_suffix('*') {
                    Some(prefix) => got.starts_with(prefix),
                    None => &got == want,
                }
            })
    }
}

/// Checks ID tokens from the organisation's OIDC provider, and workload
/// tokens under service rules, and signs certificates.
pub struct OidcEnroller {
    config: EnrollConfig,
    signer: std::sync::Arc<dyn Signer>,
    http: reqwest::Client,
    people: Issuer,
    services: Vec<(ServiceRule, Issuer)>,
    enrolled: std::sync::Arc<People>,
}

impl OidcEnroller {
    pub fn new(config: EnrollConfig, signer: std::sync::Arc<dyn Signer>) -> Self {
        let people = Issuer::new(&config.issuer, &config.client_id, config.jwks_uri.clone());
        let services = config
            .services
            .iter()
            .map(|r| {
                (
                    r.clone(),
                    Issuer::new(&r.issuer, &r.audience, r.jwks_uri.clone()),
                )
            })
            .collect();
        Self {
            config,
            signer,
            http: http_client(),
            people,
            services,
            enrolled: std::sync::Arc::new(People::in_memory()),
        }
    }

    /// Keeps who enrolled under which name in `people` (`people.json` in
    /// the node's state folder) instead of in memory only.
    pub fn with_people(mut self, people: std::sync::Arc<People>) -> Self {
        self.enrolled = people;
        self
    }

    /// Who enrolled under which name.
    pub fn people(&self) -> std::sync::Arc<People> {
        self.enrolled.clone()
    }

    /// Reads the settings at `path`, and the signing key they name.
    pub fn from_file(path: &Path) -> Result<Self> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let mut config: EnrollConfig = serde_json::from_str(&text)
            .with_context(|| format!("{} is not valid enrollment settings", path.display()))?;
        let dir = path.parent().unwrap_or(Path::new("."));
        let signer: std::sync::Arc<dyn Signer> = match (&config.signing_key, &config.signer) {
            (Some(key), None) => {
                let key = if key.is_relative() {
                    dir.join(key)
                } else {
                    key.clone()
                };
                config.signing_key = Some(key.clone());
                std::sync::Arc::new(crate::cert::read_signing_key(&key)?)
            }
            (None, Some(s)) => {
                let public = if Path::new(&s.public_key).is_relative() {
                    dir.join(&s.public_key)
                } else {
                    PathBuf::from(&s.public_key)
                };
                let public =
                    std::fs::read_to_string(&public).unwrap_or_else(|_| s.public_key.clone());
                std::sync::Arc::new(
                    cert::CommandSigner::new(s.command.clone(), &public)
                        .map_err(anyhow::Error::msg)?,
                )
            }
            _ => bail!("{}: give either signing-key or signer", path.display()),
        };
        for rule in &config.services {
            if rule.claims.is_empty() {
                bail!(
                    "the service rule for team {} names no claims: it would take any token from {}",
                    rule.team,
                    rule.issuer
                );
            }
        }
        Ok(Self::new(config, signer))
    }

    /// The settings.
    pub fn config(&self) -> &EnrollConfig {
        &self.config
    }

    /// What signs certificates and revocations.
    pub fn signer(&self) -> std::sync::Arc<dyn Signer> {
        self.signer.clone()
    }

    /// Who `claims` name, and their groups, if they may enroll a node.
    fn person(&self, claims: &serde_json::Value) -> Result<(String, Vec<String>), String> {
        let groups = string_list(&claims[&self.config.groups_claim]);
        if let Some(required) = &self.config.required_group
            && !groups.contains(required)
        {
            return Err(format!("not in group {required}"));
        }
        let (claim, value) = self
            .config
            .name_claims
            .iter()
            .find_map(|c| claims[c].as_str().map(|v| (c, v)))
            .ok_or("the token names no one Noosphere can use")?;
        // Anyone may type an email the provider has not checked.
        if claim == "email" && email_unverified(claims) {
            return Err(
                "the name would come from an email the identity provider marks unverified".into(),
            );
        }
        let name = person_name(value);
        if name.is_empty() {
            return Err("the token names no one Noosphere can use".into());
        }
        // A name stays the person's who first enrolled under it, told
        // apart by the account's `sub`: without one, every such account
        // would look alike.
        let sub = claims["sub"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("the token has no `sub`, so Noosphere cannot tell whose account it is")?;
        self.enrolled
            .bind(&name, sub, provider_names(claims, &self.config.name_claims))?;
        Ok((name, groups))
    }

    /// What `token` enrolls `node` as: a person's node, or a service node
    /// of a team, and for how long.
    async fn subject(
        &self,
        token: &str,
        node: &str,
    ) -> Result<(CertKind, String, Vec<String>, u64), String> {
        let issuer = unverified_issuer(token)?;
        if issuer == self.config.issuer {
            let claims = self.people.check(&self.http, token).await?;
            let (person, groups) = self.person(&claims)?;
            return Ok((CertKind::Person, person, groups, self.config.person_hours));
        }
        let mut last = None;
        for (rule, keys) in self.services.iter().filter(|(r, _)| r.issuer == issuer) {
            let claims = match keys.check(&self.http, token).await {
                Ok(c) => c,
                Err(e) => {
                    last = Some(e);
                    continue;
                }
            };
            if !rule.matches(&claims) {
                last = Some("no service rule matches the token's claims".into());
                continue;
            }
            if !node.starts_with(&rule.node_prefix) {
                last = Some(format!(
                    "team {}'s service nodes are named {}…",
                    rule.team, rule.node_prefix
                ));
                continue;
            }
            return Ok((CertKind::Service, rule.team.clone(), vec![], rule.hours));
        }
        Err(last.unwrap_or_else(|| format!("tokens from {issuer} enroll no nodes here")))
    }
}

/// The issuer a token claims, before it is checked: only to pick which
/// issuer's keys to check it with.
fn unverified_issuer(token: &str) -> Result<String, String> {
    use base64::Engine;
    let payload = token.split('.').nth(1).ok_or("not a signed token")?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .map_err(|_| "not a signed token")?;
    let claims: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_| "not a signed token")?;
    claims["iss"]
        .as_str()
        .map(String::from)
        .ok_or_else(|| "the token names no issuer".into())
}

impl Enroller for OidcEnroller {
    fn info(&self) -> EnrollInfo {
        EnrollInfo {
            issuer: self.config.issuer.clone(),
            client_id: self.config.client_id.clone(),
            scopes: self.config.scopes.clone(),
            cert: None,
        }
    }

    fn enroll<'a>(
        &'a self,
        token: &'a str,
        node: &'a str,
        key: &'a str,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<NodeCert, String>> + Send + 'a>> {
        Box::pin(async move {
            let (kind, subject, mut groups, hours) = self.subject(token, node).await?;
            groups.truncate(64);
            groups.retain(|g| g.len() <= 128);
            let now = cert::now_secs();
            cert::issue(
                self.signer.as_ref(),
                CertRequest {
                    node: node.to_owned(),
                    key: key.to_owned(),
                    kind,
                    subject,
                    groups,
                    org: false,
                    issued: now,
                    not_after: now + hours * 3600,
                },
            )
        })
    }
}

/// A claim that holds a list of strings, or one.
pub(crate) fn string_list(v: &serde_json::Value) -> Vec<String> {
    match v {
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(|i| i.as_str().map(String::from))
            .collect(),
        serde_json::Value::String(s) => vec![s.clone()],
        _ => Vec::new(),
    }
}

/// Whether the provider marks the token's email unverified: `false`, or
/// `"false"` from providers that send it as a string. A missing
/// `email_verified` counts as verified: some providers leave it out for
/// addresses they checked.
pub(crate) fn email_unverified(claims: &serde_json::Value) -> bool {
    match &claims["email_verified"] {
        serde_json::Value::Bool(b) => !b,
        serde_json::Value::String(s) => s.eq_ignore_ascii_case("false"),
        _ => false,
    }
}

/// The names a provider gives a person in a token, lowercased, as SCIM
/// may name them later: those in `name_claims`, the user name, the email
/// (if not marked unverified) and the UPN.
fn provider_names(claims: &serde_json::Value, name_claims: &[String]) -> Vec<String> {
    let usual = ["preferred_username", "email", "upn", "unique_name"];
    name_claims
        .iter()
        .map(String::as_str)
        .chain(usual)
        .filter(|c| *c != "email" || !email_unverified(claims))
        .filter_map(|c| claims[c].as_str())
        .map(str::to_lowercase)
        .collect()
}

/// Who enrolled under a person name: the provider's subject for them
/// (`sub`), and the names the provider gave them.
#[derive(Debug, Clone, Default, serde::Serialize, Deserialize)]
pub struct Enrolled {
    pub sub: String,
    #[serde(default)]
    pub names: std::collections::BTreeSet<String>,
}

/// Names a person kept, at most, for SCIM to find them by.
const NAMES_KEPT: usize = 16;

/// Who enrolled under each person name, kept in `people.json` in the org
/// node's state folder. A person name is the subject of certificates and
/// revocations, and different accounts at the provider can give the same
/// one (`ann@a.example` and `ann@b.example` both give `ann`), so a name
/// belongs to the account (`sub`) that first enrolled under it, and SCIM
/// finds the name a user enrolled under here.
pub struct People {
    path: Option<PathBuf>,
    map: Mutex<std::collections::BTreeMap<String, Enrolled>>,
}

impl People {
    /// Kept in memory only.
    pub fn in_memory() -> Self {
        Self {
            path: None,
            map: Mutex::new(Default::default()),
        }
    }

    /// Kept in `path`. A file that is missing starts empty; one that does
    /// not read is an error, so a damaged file never silently forgets who
    /// holds which name.
    pub fn open(path: PathBuf) -> Result<Self> {
        let map = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).with_context(|| {
                format!(
                    "{} is damaged: fix it, or move it away to start again",
                    path.display()
                )
            })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                tracing::warn!(
                    path = %path.display(),
                    "no record of enrolled people yet; starting one. Until each person enrolled before now enrolls again, SCIM revokes them by the name their userName gives, which misses anyone whose provider names them differently"
                );
                Default::default()
            }
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        Ok(Self {
            path: Some(path),
            map: Mutex::new(map),
        })
    }

    fn save(&self, map: &std::collections::BTreeMap<String, Enrolled>) {
        let Some(path) = &self.path else {
            return;
        };
        let tmp = path.with_extension("tmp");
        let text = serde_json::to_string_pretty(map).expect("people serialise");
        if let Err(e) = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path)) {
            tracing::warn!(error = %e, path = %path.display(), "record of enrolled people not saved");
        }
    }

    /// Records that account `sub` enrolls as `person`, known also by
    /// `names`; refused if another account holds the name.
    pub fn bind(&self, person: &str, sub: &str, names: Vec<String>) -> Result<(), String> {
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        let new = !map.contains_key(person);
        let entry = map.entry(person.to_owned()).or_insert_with(|| Enrolled {
            sub: sub.to_owned(),
            names: Default::default(),
        });
        if entry.sub != sub {
            return Err(format!(
                "the name {person} belongs to another account at the identity provider; \
                 ask the organisation to set `name-claims` to a claim that tells you apart"
            ));
        }
        let before = entry.names.len();
        for n in names {
            if entry.names.len() >= NAMES_KEPT {
                break;
            }
            entry.names.insert(n);
        }
        if new || before != entry.names.len() {
            self.save(&map);
        }
        Ok(())
    }

    /// The person names enrolled by someone the provider knows by any of
    /// `names` (matched without regard to case).
    pub fn find(&self, names: &[String]) -> Vec<String> {
        let names: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
        self.map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(_, e)| names.iter().any(|n| e.names.contains(n)))
            .map(|(p, _)| p.clone())
            .collect()
    }

    /// Who holds `person`, if anyone enrolled under it.
    pub fn get(&self, person: &str) -> Option<Enrolled> {
        self.map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(person)
            .cloned()
    }

    /// Frees `person` for another account: the one holding it was deleted
    /// at the provider.
    pub fn forget(&self, person: &str) {
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if map.remove(person).is_some() {
            self.save(&map);
        }
    }
}

/// A person's name as it goes in ids: `Ann.Lee@acme.com` gives `ann.lee`.
pub fn person_name(claim: &str) -> String {
    let local = claim.split('@').next().unwrap_or_default();
    let mut out: String = local
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '-'
            }
        })
        .collect();
    out.truncate(48);
    out
}

pub(crate) fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(concat!("noosphere/", env!("CARGO_PKG_VERSION")))
        .build()
        .expect("an HTTP client")
}

async fn get_json<T: serde::de::DeserializeOwned>(
    http: &reqwest::Client,
    url: &str,
) -> Result<T, String> {
    http.get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("reading {url}: {e}"))?
        .json()
        .await
        .map_err(|e| format!("reading {url}: {e}"))
}

/// The parts of a provider's discovery document Noosphere uses.
#[derive(Debug, Deserialize)]
pub(crate) struct Discovery {
    #[serde(default)]
    pub(crate) jwks_uri: Option<String>,
    #[serde(default)]
    pub(crate) authorization_endpoint: Option<String>,
    #[serde(default)]
    device_authorization_endpoint: Option<String>,
    #[serde(default)]
    pub(crate) token_endpoint: Option<String>,
}

pub(crate) async fn discover(http: &reqwest::Client, issuer: &str) -> Result<Discovery, String> {
    let url = format!(
        "{}/.well-known/openid-configuration",
        issuer.trim_end_matches('/')
    );
    get_json(http, &url).await
}

/// `noosphere enroll`.
#[derive(clap::Args, Debug)]
pub struct Args {
    /// The org node's link address, host:port.
    #[arg(long, required_unless_present = "renew")]
    pub org: Option<String>,
    /// Renew this node's certificate now, the way it enrolled (refresh
    /// token, token file or workload token), without signing in. A
    /// running node does this by itself two thirds of the way through.
    #[arg(long, conflicts_with_all = ["org", "token_file", "workload"])]
    pub renew: bool,
    /// Use this ID token instead of signing in: a file, or `-` for stdin.
    #[arg(long)]
    pub token_file: Option<PathBuf>,
    /// Print the sign-in link only; do not try to open a browser.
    #[arg(long)]
    pub no_browser: bool,
    /// Enroll as a service node with the token of the platform this runs
    /// on, instead of a person signing in. `github-actions` asks the job's
    /// OIDC token service (the workflow needs `permissions: id-token:
    /// write`). On Kubernetes, use --token-file with a projected service
    /// account token.
    #[arg(long, value_enum)]
    pub workload: Option<Workload>,
    /// The audience to ask the platform's token for; the org node's service
    /// rule names the same.
    #[arg(long, default_value = "noosphere")]
    pub audience: String,
}

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Workload {
    GithubActions,
}

/// A GitHub Actions job's OIDC token for `audience`.
async fn github_actions_token(audience: &str) -> Result<String> {
    let url = std::env::var("ACTIONS_ID_TOKEN_REQUEST_URL").context(
        "ACTIONS_ID_TOKEN_REQUEST_URL is not set: is this a GitHub Actions job with `id-token: write`?",
    )?;
    let bearer = std::env::var("ACTIONS_ID_TOKEN_REQUEST_TOKEN")
        .context("ACTIONS_ID_TOKEN_REQUEST_TOKEN is not set")?;
    #[derive(Deserialize)]
    struct Answer {
        value: String,
    }
    let answer: Answer = http_client()
        .get(&url)
        .query(&[("audience", audience)])
        .bearer_auth(bearer)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .context("asking GitHub for the job's token")?
        .json()
        .await
        .context("reading the job's token")?;
    Ok(answer.value)
}

/// What the client needs to enroll: its key and name, where its
/// organisation keys are, and where to keep the certificate.
pub struct Enrollee<'a> {
    pub key: &'a NodeKey,
    pub node: String,
    pub org_ca: PathBuf,
    pub cert_path: PathBuf,
    /// Where to keep the refresh token for renewing, readable only by its
    /// owner.
    pub refresh_path: PathBuf,
    /// Where to keep how this node enrolled, so the running node can renew
    /// the same way.
    pub record_path: PathBuf,
}

/// How a node enrolled, kept next to its key (`node-key.enroll.json`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Record {
    pub org: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workload: Option<Workload>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_file: Option<PathBuf>,
    pub audience: String,
}

/// An encrypted connection to the org node, after checking it is the
/// organisation's: what it says about signing in, and the organisation's
/// keys.
async fn connect(
    org: &str,
    me: &Enrollee<'_>,
) -> Result<(
    noosphere_transport::Client<noosphere_transport::BoxStream>,
    EnrollInfo,
    Vec<String>,
)> {
    let issuers = std::fs::read_to_string(&me.org_ca)
        .map_err(|e| e.to_string())
        .and_then(|t| cert::parse_issuers(&t))
        .map_err(|e| {
            anyhow::anyhow!(
                "{}: {e}\nPut the organisation's key there first: your organisation gives it out \
                 (`noosphere cert init` prints it), so this node can tell its org node from an impostor.",
                me.org_ca.display()
            )
        })?;
    let wait = Duration::from_secs(30);
    let (mut client, remote) =
        tokio::time::timeout(wait, noosphere_node::dial_encrypted(org, me.key))
            .await
            .map_err(|_| anyhow::anyhow!("reaching {org}: no answer in {}s", wait.as_secs()))?
            .map_err(|e| anyhow::anyhow!("reaching {org}: {e}"))?;
    let info = match tokio::time::timeout(wait, client.request(Request::EnrollInfo))
        .await
        .map_err(|_| anyhow::anyhow!("{org}: no answer in {}s", wait.as_secs()))??
    {
        Response::EnrollInfo { info } => *info,
        Response::Error { message, .. } => bail!("{org}: {message}"),
        other => bail!("{org}: unexpected answer {other:?}"),
    };
    // The org node must prove it is one: a certificate from the
    // organisation's key, marked org, for the key the connection is
    // encrypted to. Only then does a token go to it.
    let org_cert = info.cert.as_ref().context(
        "the org node shows no certificate of its own, so it cannot be told from an impostor",
    )?;
    cert::verify_cert(org_cert, &issuers, cert::now_secs())
        .map_err(|e| anyhow::anyhow!("the org node's certificate: {e}"))?;
    if !org_cert.org || noosphere_node::identity::link_public(&org_cert.key) != Some(remote) {
        bail!("{org} is not the org node its certificate names");
    }
    Ok((client, info, issuers))
}

/// Sends `token` to the org node for a certificate, checks it, and saves it.
async fn request_cert(
    client: &mut noosphere_transport::Client<noosphere_transport::BoxStream>,
    org: &str,
    me: &Enrollee<'_>,
    issuers: &[String],
    token: String,
) -> Result<NodeCert> {
    let cert = match client
        .request(Request::Enroll {
            node: me.node.clone(),
            key: me.key.public(),
            token,
        })
        .await?
    {
        Response::Enrolled { cert } => *cert,
        Response::Error { message, .. } => bail!("{org} refused: {message}"),
        other => bail!("{org}: unexpected answer {other:?}"),
    };
    if cert.key != me.key.public() || cert.node != me.node {
        bail!("the org node signed a certificate for another node");
    }
    cert::verify_cert(&cert, issuers, cert::now_secs())
        .map_err(|e| anyhow::anyhow!("the new certificate: {e}"))?;
    if let Some(dir) = me.cert_path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = me.cert_path.with_extension("cert.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&cert)? + "\n")
        .and_then(|()| std::fs::rename(&tmp, &me.cert_path))
        .with_context(|| format!("writing {}", me.cert_path.display()))?;
    Ok(cert)
}

/// Enrolls this node with the org node at `args.org`, and saves the
/// certificate and how it enrolled.
pub async fn run(args: &Args, me: Enrollee<'_>) -> Result<NodeCert> {
    if args.renew {
        let text = std::fs::read_to_string(&me.record_path).with_context(|| {
            format!(
                "{} says how this node enrolled; run `noosphere enroll --org …` first",
                me.record_path.display()
            )
        })?;
        let record: Record = serde_json::from_str(&text)
            .with_context(|| format!("reading {}", me.record_path.display()))?;
        return renew(&record, &me).await;
    }
    let org = args.org.clone().context("--org is needed")?;
    let (client, info, issuers) = connect(&org, &me).await?;
    let mut client = Some(client);
    let mut refresh = None;
    let token = match (&args.token_file, args.workload) {
        (Some(path), _) => read_token(path)?,
        (None, Some(Workload::GithubActions)) => github_actions_token(&args.audience).await?,
        (None, None) => {
            // Signing in may take the person minutes: hold no connection
            // to the org node meanwhile, and dial it again after.
            drop(client.take());
            let signed_in = device_sign_in(&info, !args.no_browser).await?;
            refresh = signed_in.refresh_token;
            signed_in.id_token
        }
    };
    let mut client = match client {
        Some(c) => c,
        None => connect(&org, &me).await?.0,
    };
    let cert = request_cert(&mut client, &org, &me, &issuers, token).await?;
    // Kept only for a node that got a certificate, to renew it.
    if let Some(refresh) = &refresh {
        write_private(&me.refresh_path, refresh)
            .with_context(|| format!("writing {}", me.refresh_path.display()))?;
    }
    let record = Record {
        org,
        workload: args.workload,
        // A token file renews only if it is replaced as it expires, as a
        // projected Kubernetes token is; stdin never.
        token_file: args
            .token_file
            .clone()
            .filter(|p| p != Path::new("-"))
            .and_then(|p| std::path::absolute(p).ok()),
        audience: args.audience.clone(),
    };
    std::fs::write(
        &me.record_path,
        serde_json::to_string_pretty(&record)? + "\n",
    )
    .with_context(|| format!("writing {}", me.record_path.display()))?;
    Ok(cert)
}

/// Gets a new certificate the way the node enrolled: with its refresh
/// token, a fresh workload token, or the token file read again.
pub async fn renew(record: &Record, me: &Enrollee<'_>) -> Result<NodeCert> {
    let (mut client, info, issuers) = connect(&record.org, me).await?;
    let token = match (&record.token_file, record.workload) {
        (Some(path), _) => read_token(path)?,
        (None, Some(Workload::GithubActions)) => github_actions_token(&record.audience).await?,
        (None, None) => {
            let refresh = std::fs::read_to_string(&me.refresh_path).with_context(|| {
                format!(
                    "no refresh token in {}: run `noosphere enroll` again",
                    me.refresh_path.display()
                )
            })?;
            let signed_in = refresh_sign_in(&info, refresh.trim()).await?;
            if let Some(refresh) = &signed_in.refresh_token {
                write_private(&me.refresh_path, refresh)
                    .with_context(|| format!("writing {}", me.refresh_path.display()))?;
            }
            signed_in.id_token
        }
    };
    request_cert(&mut client, &record.org, me, &issuers, token).await
}

/// Where a running node finds what it renews with.
pub struct Paths {
    pub node: String,
    pub key_path: PathBuf,
    pub org_ca: PathBuf,
    pub cert_path: PathBuf,
    pub refresh_path: PathBuf,
    pub record_path: PathBuf,
}

/// When to renew `cert`: two thirds of the way through its life.
pub fn renew_at(cert: &NodeCert) -> u64 {
    cert.issued + (cert.not_after - cert.issued) * 2 / 3
}

/// Renews this node's certificate in the background for as long as the
/// node runs, putting each new one in place and passing it on.
pub fn keep_renewed(node: std::sync::Arc<noosphere_node::Node>, record: Record, paths: Paths) {
    let Paths {
        node: name,
        key_path,
        org_ca,
        cert_path,
        refresh_path,
        record_path,
    } = paths;
    tokio::spawn(async move {
        loop {
            let Some(cert) = node.own_cert() else { return };
            let now = cert::now_secs();
            let at = renew_at(&cert);
            if at > now {
                tokio::time::sleep(Duration::from_secs(at - now)).await;
                continue;
            }
            let key = match NodeKey::load_or_create(&key_path) {
                Ok(k) => k,
                Err(e) => {
                    tracing::warn!(error = %e, "certificate not renewed: cannot read the node key");
                    return;
                }
            };
            let me = Enrollee {
                key: &key,
                node: name.clone(),
                org_ca: org_ca.clone(),
                cert_path: cert_path.clone(),
                refresh_path: refresh_path.clone(),
                record_path: record_path.clone(),
            };
            match renew(&record, &me).await {
                Ok(cert) => node.set_own_cert(cert).await,
                Err(e) => {
                    let left = cert.not_after.saturating_sub(cert::now_secs());
                    tracing::warn!(
                        error = %e,
                        left_secs = left,
                        "certificate not renewed; if it runs out, sign in again with `noosphere enroll`"
                    );
                    let wait = (left / 4).clamp(60, 3600);
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                }
            }
        }
    });
}

/// A new ID token from a refresh token (the refresh grant, with `openid`
/// asked for so the provider includes an ID token).
async fn refresh_sign_in(info: &EnrollInfo, refresh: &str) -> Result<SignedIn> {
    let http = http_client();
    let found = discover(&http, &info.issuer)
        .await
        .map_err(anyhow::Error::msg)?;
    let token_url = found
        .token_endpoint
        .context("the identity provider names no token endpoint")?;
    let mut form = vec![
        ("grant_type", "refresh_token".to_string()),
        ("refresh_token", refresh.to_string()),
        ("client_id", info.client_id.clone()),
        ("scope", info.scopes.join(" ")),
    ];
    if let Ok(secret) = std::env::var("NOOSPHERE_OIDC_CLIENT_SECRET") {
        form.push(("client_secret", secret));
    }
    let answer: TokenAnswer = http
        .post(&token_url)
        .form(&form)
        .send()
        .await
        .with_context(|| format!("asking {token_url} for a new token"))?
        .json()
        .await
        .context("reading the token answer")?;
    match (answer.id_token, answer.error) {
        (Some(id_token), _) => Ok(SignedIn {
            id_token,
            refresh_token: answer.refresh_token,
        }),
        (None, Some(e)) => bail!("the identity provider refused the refresh: {e}"),
        (None, None) => bail!("the identity provider gave no ID token on refresh"),
    }
}

fn read_token(path: &Path) -> Result<String> {
    let text = if path == Path::new("-") {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut s)?;
        s
    } else {
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?
    };
    Ok(text.trim().to_owned())
}

fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::io::Write::write_all(&mut options.open(path)?, text.as_bytes())
}

/// What a sign-in gives.
pub struct SignedIn {
    pub id_token: String,
    pub refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct DeviceCode {
    device_code: String,
    user_code: String,
    verification_uri: String,
    #[serde(default)]
    verification_uri_complete: Option<String>,
    #[serde(default = "five")]
    interval: u64,
    #[serde(default = "ten_minutes")]
    expires_in: u64,
}
fn five() -> u64 {
    5
}
fn ten_minutes() -> u64 {
    600
}

#[derive(Deserialize)]
struct TokenAnswer {
    #[serde(default)]
    id_token: Option<String>,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

/// Signs the person in with the OAuth 2.0 device flow (RFC 8628): prints a
/// link and a code, and waits while they sign in with a browser anywhere.
/// A provider that wants a client secret even here gets
/// `$NOOSPHERE_OIDC_CLIENT_SECRET`.
pub async fn device_sign_in(info: &EnrollInfo, open_browser: bool) -> Result<SignedIn> {
    let http = http_client();
    let found = discover(&http, &info.issuer)
        .await
        .map_err(anyhow::Error::msg)?;
    let device_url = found.device_authorization_endpoint.context(
        "the identity provider offers no device sign-in (device_authorization_endpoint)",
    )?;
    let token_url = found
        .token_endpoint
        .context("the identity provider names no token endpoint")?;
    let secret = std::env::var("NOOSPHERE_OIDC_CLIENT_SECRET").ok();
    let mut form = vec![
        ("client_id", info.client_id.clone()),
        ("scope", info.scopes.join(" ")),
    ];
    if let Some(s) = &secret {
        form.push(("client_secret", s.clone()));
    }
    let code: DeviceCode = http
        .post(&device_url)
        .form(&form)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .with_context(|| format!("asking {device_url} for a sign-in code"))?
        .json()
        .await
        .context("reading the sign-in code")?;
    let link = code
        .verification_uri_complete
        .clone()
        .unwrap_or_else(|| code.verification_uri.clone());
    eprintln!(
        "Sign in at {link}\nand enter the code {} if asked. Waiting…",
        code.user_code
    );
    if open_browser {
        crate::browser::open(&link);
    }
    let deadline = Instant::now() + Duration::from_secs(code.expires_in);
    let mut interval = code.interval.max(1);
    let mut form = vec![
        (
            "grant_type",
            "urn:ietf:params:oauth:grant-type:device_code".to_string(),
        ),
        ("device_code", code.device_code.clone()),
        ("client_id", info.client_id.clone()),
    ];
    if let Some(s) = &secret {
        form.push(("client_secret", s.clone()));
    }
    loop {
        if Instant::now() > deadline {
            bail!("the sign-in code expired; run `noosphere enroll` again");
        }
        tokio::time::sleep(Duration::from_secs(interval)).await;
        let answer: TokenAnswer = http
            .post(&token_url)
            .form(&form)
            .send()
            .await
            .with_context(|| format!("asking {token_url} for the token"))?
            .json()
            .await
            .context("reading the token answer")?;
        match (answer.id_token, answer.error.as_deref()) {
            (Some(id_token), _) => {
                return Ok(SignedIn {
                    id_token,
                    refresh_token: answer.refresh_token,
                });
            }
            (None, Some("authorization_pending")) => {}
            (None, Some("slow_down")) => interval += 5,
            (None, Some("access_denied")) => bail!("the sign-in was declined"),
            (None, Some("expired_token")) => {
                bail!("the sign-in code expired; run `noosphere enroll` again")
            }
            (None, Some(e)) => bail!("the identity provider said: {e}"),
            (None, None) => {
                bail!("the identity provider gave no ID token: is `openid` among the scopes?")
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
    use std::sync::Arc;

    /// A stand-in identity provider: discovery, keys, the device flow, and
    /// ID tokens signed with an Ed25519 key made here.
    struct FakeIdp {
        url: String,
        encoding: jsonwebtoken::EncodingKey,
    }

    impl FakeIdp {
        async fn start(claims: serde_json::Value) -> Self {
            let (encoding, jwks) = token_key();
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let polls = Arc::new(std::sync::atomic::AtomicU32::new(0));
            let token = sign(&encoding, &url, claims.clone());
            let (fresh_key, fresh_url) = (encoding.clone(), url.clone());
            let base = url.clone();
            let app = axum::Router::new()
                .route(
                    "/.well-known/openid-configuration",
                    axum::routing::get(move || {
                        let b = base.clone();
                        async move {
                            axum::Json(serde_json::json!({
                                "issuer": b,
                                "jwks_uri": format!("{b}/keys"),
                                "device_authorization_endpoint": format!("{b}/device"),
                                "token_endpoint": format!("{b}/token"),
                            }))
                        }
                    }),
                )
                .route(
                    "/keys",
                    axum::routing::get(move || {
                        let j = jwks.clone();
                        async move { axum::Json(j) }
                    }),
                )
                .route(
                    "/device",
                    axum::routing::post(|| async {
                        axum::Json(serde_json::json!({
                            "device_code": "dc", "user_code": "ABCD-EFGH",
                            "verification_uri": "http://idp.invalid/device", "interval": 1,
                            "expires_in": 30,
                        }))
                    }),
                )
                .route(
                    "/token",
                    axum::routing::post(move |body: String| {
                        let (polls, token) = (polls.clone(), token.clone());
                        let (key, url, claims) = (fresh_key.clone(), fresh_url.clone(), claims.clone());
                        async move {
                            // A refresh gives a fresh ID token for the
                            // refresh token it handed out, and a new one.
                            if body.contains("grant_type=refresh_token") {
                                return if body.contains("refresh_token=r1&") {
                                    axum::Json(serde_json::json!({
                                        "id_token": sign(&key, &url, claims), "refresh_token": "r2",
                                    }))
                                } else {
                                    axum::Json(serde_json::json!({"error": "invalid_grant"}))
                                };
                            }
                            // The person signs in while the node waits.
                            if polls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                                axum::Json(serde_json::json!({"error": "authorization_pending"}))
                            } else {
                                axum::Json(serde_json::json!({
                                    "id_token": token, "refresh_token": "r1", "token_type": "Bearer",
                                }))
                            }
                        }
                    }),
                );
            tokio::spawn(async move { axum::serve(listener, app).await });
            Self { url, encoding }
        }
    }

    /// A provider's signing key made here, and its JWKS (key id `k1`).
    pub(crate) fn token_key() -> (jsonwebtoken::EncodingKey, serde_json::Value) {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).unwrap();
        let signing = ed25519_dalek::SigningKey::from_bytes(&seed);
        // PKCS#8 for an Ed25519 key: a fixed prefix, then the seed.
        let mut der = hex("302e020100300506032b657004220420");
        der.extend_from_slice(&seed);
        let encoding = jsonwebtoken::EncodingKey::from_ed_der(&der);
        let jwks = serde_json::json!({"keys": [{
            "kty": "OKP", "crv": "Ed25519", "alg": "EdDSA", "use": "sig", "kid": "k1",
            "x": B64URL.encode(signing.verifying_key().to_bytes()),
        }]});
        (encoding, jwks)
    }

    pub(crate) fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// An ID token from `issuer`, with defaults for the claims not given
    /// (audience `noosphere`, five minutes).
    pub(crate) fn sign(
        key: &jsonwebtoken::EncodingKey,
        issuer: &str,
        mut claims: serde_json::Value,
    ) -> String {
        let now = cert::now_secs();
        let defaults = serde_json::json!({
            "iss": issuer, "aud": "noosphere", "sub": "u-1", "iat": now, "exp": now + 300,
        });
        for (k, v) in defaults.as_object().unwrap() {
            if claims.get(k).is_none() {
                claims[k] = v.clone();
            }
        }
        let mut header = jsonwebtoken::Header::new(Algorithm::EdDSA);
        header.kid = Some("k1".into());
        jsonwebtoken::encode(&header, &claims, key).unwrap()
    }

    fn config(issuer: &str, dir: &Path) -> EnrollConfig {
        EnrollConfig {
            issuer: issuer.into(),
            client_id: "noosphere".into(),
            scopes: default_scopes(),
            required_group: default_group(),
            groups_claim: default_groups_claim(),
            name_claims: default_name_claims(),
            person_hours: 168,
            signing_key: Some(dir.join("signing-key")),
            signer: None,
            jwks_uri: None,
            services: vec![],
            scim: None,
            audit: "off".into(),
            audit_split: Default::default(),
        }
    }

    /// An org node that enrolls with `idp`, and the line for `org-ca`.
    async fn org_node(idp: &FakeIdp, dir: &Path) -> (Arc<noosphere_node::Node>, String, PathBuf) {
        org_node_with(idp, dir, vec![]).await
    }

    async fn org_node_with(
        idp: &FakeIdp,
        dir: &Path,
        services: Vec<ServiceRule>,
    ) -> (Arc<noosphere_node::Node>, String, PathBuf) {
        org_node_limited(idp, dir, services, Default::default()).await
    }

    async fn org_node_limited(
        idp: &FakeIdp,
        dir: &Path,
        services: Vec<ServiceRule>,
        limits: noosphere_node::LinkLimits,
    ) -> (Arc<noosphere_node::Node>, String, PathBuf) {
        let signing = NodeKey::load_or_create(&dir.join("signing-key")).unwrap();
        let org_ca = dir.join("org-ca");
        std::fs::write(&org_ca, format!("{} acme\n", signing.public())).unwrap();
        let org_key = NodeKey::generate();
        let now = cert::now_secs();
        let org_cert = cert::issue(
            &signing,
            CertRequest {
                node: "org".into(),
                key: org_key.public(),
                kind: CertKind::Person,
                subject: "platform".into(),
                groups: vec![],
                org: true,
                issued: now,
                not_after: now + 3600,
            },
        )
        .unwrap();
        let trust =
            cert::CertTrust::open(&org_ca, Some(dir.join("org-certs.jsonl")), None).unwrap();
        let mut settings = config(&idp.url, dir);
        settings.services = services;
        let enroller = OidcEnroller::new(settings, Arc::new(signing));
        let node = noosphere_node::Node::builder()
            .name("org")
            .person("platform")
            .key(org_key)
            .trust(Arc::new(trust))
            .own_cert(Some(org_cert))
            .enroller(Arc::new(enroller))
            .audit(noosphere_node::audit::Audit::open(&dir.join("audit.jsonl")).unwrap())
            .hub(true)
            .build();
        let links = noosphere_transport::tcp::TcpAcceptor::bind("127.0.0.1:0")
            .await
            .unwrap();
        let addr = links.local_addr().unwrap().to_string();
        tokio::spawn(noosphere_node::serve_links_with(
            node.clone(),
            links,
            limits,
        ));
        (node, addr, org_ca)
    }

    fn enrollee<'a>(key: &'a NodeKey, dir: &Path, org_ca: &Path) -> Enrollee<'a> {
        Enrollee {
            key,
            node: "laptop".into(),
            org_ca: org_ca.to_owned(),
            cert_path: dir.join("laptop.cert"),
            refresh_path: dir.join("laptop.refresh-token"),
            record_path: dir.join("laptop.enroll.json"),
        }
    }

    #[tokio::test]
    async fn a_person_in_the_group_signs_in_and_gets_a_certificate() {
        let dir = tempfile::tempdir().unwrap();
        let idp = FakeIdp::start(serde_json::json!({
            "preferred_username": "Ann.Lee@acme.example", "groups": ["noosphere-members", "eng"],
        }))
        .await;
        let (org, addr, org_ca) = org_node(&idp, dir.path()).await;
        let key = NodeKey::generate();
        let args = Args {
            org: Some(addr),
            renew: false,
            token_file: None,
            no_browser: true,
            workload: None,
            audience: default_audience(),
        };
        let cert = run(&args, enrollee(&key, dir.path(), &org_ca))
            .await
            .unwrap();
        assert_eq!(cert.subject, "ann.lee");
        assert_eq!(cert.node, "laptop");
        assert_eq!(cert.kind, CertKind::Person);
        assert!(cert.groups.contains(&"eng".to_string()));
        assert!(cert.not_after - cert.issued == 168 * 3600);
        // Saved, with the refresh token kept privately for renewal.
        assert_eq!(
            cert::read_cert(&dir.path().join("laptop.cert")).unwrap(),
            cert
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("laptop.refresh-token")).unwrap(),
            "r1"
        );
        // The org node trusts the new node at once: it links with the
        // certificate and nothing else.
        let trust = cert::CertTrust::open(&org_ca, None, None).unwrap();
        let laptop = noosphere_node::Node::builder()
            .name("laptop")
            .person("ann.lee")
            .key(key)
            .trust(Arc::new(trust))
            .own_cert(Some(cert))
            .build();
        laptop.link(args.org.as_deref().unwrap());
        let deadline = Instant::now() + Duration::from_secs(5);
        while org.links().len() != 1 {
            assert!(Instant::now() < deadline, "the enrolled node never linked");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    #[tokio::test]
    async fn connections_that_ask_and_go_quiet_do_not_keep_others_from_enrolling() {
        let dir = tempfile::tempdir().unwrap();
        let idp = FakeIdp::start(serde_json::json!({
            "preferred_username": "ann", "groups": ["noosphere-members"],
        }))
        .await;
        let limits = noosphere_node::LinkLimits {
            enrolling: 2,
            ..Default::default()
        };
        let (_org, addr, org_ca) = org_node_limited(&idp, dir.path(), vec![], limits).await;
        // Anyone can ask how to enroll, with any key, and then say nothing.
        let mut quiet = Vec::new();
        for _ in 0..2 {
            let (mut c, _) = noosphere_node::dial_encrypted(&addr, &NodeKey::generate())
                .await
                .unwrap();
            assert!(matches!(
                c.request(Request::EnrollInfo).await.unwrap(),
                Response::EnrollInfo { .. }
            ));
            quiet.push(c);
        }
        // A person signing in in a browser still enrolls: the node dials
        // again once it has the token.
        let key = NodeKey::generate();
        let args = Args {
            org: Some(addr.clone()),
            renew: false,
            token_file: None,
            no_browser: true,
            workload: None,
            audience: default_audience(),
        };
        let cert = run(&args, enrollee(&key, dir.path(), &org_ca))
            .await
            .unwrap();
        assert_eq!(cert.subject, "ann");
        // So does one with its token at hand, on the connection it asked on.
        let token = dir.path().join("token");
        std::fs::write(
            &token,
            sign(
                &idp.encoding,
                &idp.url,
                serde_json::json!({"preferred_username": "ann", "groups": ["noosphere-members"]}),
            ),
        )
        .unwrap();
        let key = NodeKey::generate();
        let mut me = enrollee(&key, dir.path(), &org_ca);
        me.node = "desk".into();
        let args = Args {
            token_file: Some(token),
            ..args
        };
        assert_eq!(run(&args, me).await.unwrap().node, "desk");
        drop(quiet);
    }

    #[tokio::test]
    async fn tokens_that_do_not_check_out_get_no_certificate() {
        let dir = tempfile::tempdir().unwrap();
        let idp = FakeIdp::start(serde_json::json!({"preferred_username": "ann"})).await;
        let (_org, addr, org_ca) = org_node(&idp, dir.path()).await;
        let key = NodeKey::generate();
        let try_token = |token: String| {
            let path = dir.path().join("token");
            std::fs::write(&path, token).unwrap();
            Args {
                org: Some(addr.clone()),
                renew: false,
                token_file: Some(path),
                no_browser: true,
                workload: None,
                audience: default_audience(),
            }
        };
        let refused = |r: Result<NodeCert>| r.unwrap_err().to_string();

        // Not in the group.
        let args = try_token(sign(
            &idp.encoding,
            &idp.url,
            serde_json::json!({"preferred_username": "ann"}),
        ));
        let e = refused(run(&args, enrollee(&key, dir.path(), &org_ca)).await);
        assert!(e.contains("not in group noosphere-members"), "{e}");

        let member = |extra: serde_json::Value| {
            let mut c =
                serde_json::json!({"preferred_username": "ann", "groups": ["noosphere-members"]});
            for (k, v) in extra.as_object().unwrap() {
                c[k] = v.clone();
            }
            c
        };
        // For another client.
        let args = try_token(sign(
            &idp.encoding,
            &idp.url,
            member(serde_json::json!({"aud": "someone-else"})),
        ));
        let e = refused(run(&args, enrollee(&key, dir.path(), &org_ca)).await);
        assert!(e.contains("does not check out"), "{e}");
        // Expired.
        let args = try_token(sign(
            &idp.encoding,
            &idp.url,
            member(serde_json::json!({"exp": 1000})),
        ));
        let e = refused(run(&args, enrollee(&key, dir.path(), &org_ca)).await);
        assert!(e.contains("does not check out"), "{e}");
        // From another issuer.
        let args = try_token(sign(
            &idp.encoding,
            "https://evil.example",
            member(serde_json::json!({})),
        ));
        let e = refused(run(&args, enrollee(&key, dir.path(), &org_ca)).await);
        assert!(e.contains("enroll no nodes here"), "{e}");
        // Signed by a key the provider does not publish.
        let other = FakeIdp::start(serde_json::json!({})).await;
        let args = try_token(sign(
            &other.encoding,
            &idp.url,
            member(serde_json::json!({})),
        ));
        let e = refused(run(&args, enrollee(&key, dir.path(), &org_ca)).await);
        assert!(e.contains("does not check out"), "{e}");
        // Unsigned.
        let unsigned = format!(
            "{}.{}.",
            B64URL.encode(r#"{"alg":"none"}"#),
            B64URL.encode(member(serde_json::json!({})).to_string())
        );
        let args = try_token(unsigned);
        let e = refused(run(&args, enrollee(&key, dir.path(), &org_ca)).await);
        assert!(e.contains("refused"), "{e}");

        // And a good one works.
        let args = try_token(sign(&idp.encoding, &idp.url, member(serde_json::json!({}))));
        run(&args, enrollee(&key, dir.path(), &org_ca))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_node_does_not_send_its_token_to_an_impostor() {
        let dir = tempfile::tempdir().unwrap();
        let idp = FakeIdp::start(serde_json::json!({})).await;
        let (_org, addr, _) = org_node(&idp, dir.path()).await;
        // This node was given another organisation's key.
        let elsewhere = dir.path().join("other-ca");
        std::fs::write(&elsewhere, format!("{}\n", NodeKey::generate().public())).unwrap();
        let key = NodeKey::generate();
        let args = Args {
            org: Some(addr),
            renew: false,
            token_file: None,
            no_browser: true,
            workload: None,
            audience: default_audience(),
        };
        let e = run(&args, enrollee(&key, dir.path(), &elsewhere))
            .await
            .unwrap_err()
            .to_string();
        assert!(e.contains("org node's certificate"), "{e}");
    }

    #[tokio::test]
    async fn a_ci_job_enrolls_a_service_node_its_team_owns() {
        let dir = tempfile::tempdir().unwrap();
        let people = FakeIdp::start(serde_json::json!({})).await;
        let ci = FakeIdp::start(serde_json::json!({})).await;
        let rule = ServiceRule {
            issuer: ci.url.clone(),
            audience: "noosphere".into(),
            claims: [
                ("repository".to_string(), "acme/payments".to_string()),
                ("ref".to_string(), "refs/heads/*".to_string()),
            ]
            .into(),
            team: "payments".into(),
            node_prefix: "ci-".into(),
            hours: 24,
            jwks_uri: None,
        };
        let (_org, addr, org_ca) = org_node_with(&people, dir.path(), vec![rule]).await;
        let key = NodeKey::generate();
        let job = |claims: serde_json::Value, node: &str| {
            let path = dir.path().join("token");
            std::fs::write(&path, sign(&ci.encoding, &ci.url, claims)).unwrap();
            let args = Args {
                org: Some(addr.clone()),
                renew: false,
                token_file: Some(path),
                no_browser: true,
                workload: None,
                audience: default_audience(),
            };
            let mut me = enrollee(&key, dir.path(), &org_ca);
            me.node = node.into();
            (args, me)
        };
        let main = serde_json::json!({"repository": "acme/payments", "ref": "refs/heads/main"});

        let (args, me) = job(main.clone(), "ci-payments");
        let cert = run(&args, me).await.unwrap();
        assert_eq!(cert.kind, CertKind::Service);
        assert_eq!(cert.subject, "payments");
        assert_eq!(cert.not_after - cert.issued, 24 * 3600);
        assert_eq!(cert::identity_of(&cert).person, "team:payments");

        // Another repository, or a name outside the team's, gets nothing.
        let (args, me) = job(
            serde_json::json!({"repository": "acme/other", "ref": "refs/heads/main"}),
            "ci-payments",
        );
        let e = run(&args, me).await.unwrap_err().to_string();
        assert!(e.contains("no service rule matches"), "{e}");
        let (args, me) = job(main, "laptop");
        let e = run(&args, me).await.unwrap_err().to_string();
        assert!(e.contains("named ci-"), "{e}");
    }

    #[tokio::test]
    async fn a_person_outside_the_group_keeps_no_refresh_token() {
        let dir = tempfile::tempdir().unwrap();
        let idp = FakeIdp::start(serde_json::json!({
            "preferred_username": "eve", "groups": ["contractors"],
        }))
        .await;
        let (_org, addr, org_ca) = org_node(&idp, dir.path()).await;
        let key = NodeKey::generate();
        let args = Args {
            org: Some(addr),
            renew: false,
            token_file: None,
            no_browser: true,
            workload: None,
            audience: default_audience(),
        };
        let me = enrollee(&key, dir.path(), &org_ca);
        let e = run(&args, me).await.unwrap_err().to_string();
        assert!(e.contains("not in group"), "{e}");
        assert!(!dir.path().join("laptop.refresh-token").exists());
        assert!(!dir.path().join("laptop.enroll.json").exists());
    }

    #[tokio::test]
    async fn a_signed_in_node_renews_with_its_refresh_token() {
        let dir = tempfile::tempdir().unwrap();
        let idp = FakeIdp::start(serde_json::json!({
            "preferred_username": "ann", "groups": ["noosphere-members"],
        }))
        .await;
        let (_org, addr, org_ca) = org_node(&idp, dir.path()).await;
        let key = NodeKey::generate();
        let args = Args {
            org: Some(addr.clone()),
            renew: false,
            token_file: None,
            no_browser: true,
            workload: None,
            audience: default_audience(),
        };
        let first = run(&args, enrollee(&key, dir.path(), &org_ca))
            .await
            .unwrap();
        let record: Record = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("laptop.enroll.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(record.org, addr);
        assert_eq!(record.workload, None);

        tokio::time::sleep(Duration::from_millis(1_100)).await;
        let me = enrollee(&key, dir.path(), &org_ca);
        let second = renew(&record, &me).await.unwrap();
        assert!(second.issued > first.issued);
        assert_eq!(cert::read_cert(&me.cert_path).unwrap(), second);
        // The provider handed out a new refresh token; it is kept.
        assert_eq!(std::fs::read_to_string(&me.refresh_path).unwrap(), "r2");
        // The old one is spent at the provider, so renewing again with a
        // stale token fails, and says to sign in again.
        std::fs::write(&me.refresh_path, "stale").unwrap();
        let e = renew(&record, &me).await.unwrap_err().to_string();
        assert!(e.contains("refused the refresh"), "{e}");
        // `noosphere enroll --renew` takes the same path, from the record.
        let now = Args {
            org: None,
            renew: true,
            token_file: None,
            no_browser: true,
            workload: None,
            audience: default_audience(),
        };
        let e = run(&now, enrollee(&key, dir.path(), &org_ca))
            .await
            .unwrap_err()
            .to_string();
        assert!(e.contains("refused the refresh"), "{e}");
        // The audit journal tells the enrollment from the renewal.
        let audit = noosphere_node::audit::read(&dir.path().join("audit.jsonl"));
        let states: Vec<&str> = audit
            .iter()
            .filter(|e| e["kind"] == "enroll" && e["node"] == "laptop")
            .filter_map(|e| e["state"].as_str())
            .collect();
        assert_eq!(states, ["enrolled", "renewed"]);
        assert!(audit.iter().all(|e| e["by"] == "org"));
    }

    #[tokio::test]
    async fn a_running_node_renews_before_its_certificate_runs_out() {
        let dir = tempfile::tempdir().unwrap();
        let ci = FakeIdp::start(serde_json::json!({})).await;
        let rule = ServiceRule {
            issuer: ci.url.clone(),
            audience: "noosphere".into(),
            claims: [("repository".to_string(), "acme/payments".to_string())].into(),
            team: "payments".into(),
            node_prefix: String::new(),
            hours: 1,
            jwks_uri: None,
        };
        let people = FakeIdp::start(serde_json::json!({})).await;
        let (org, addr, org_ca) = org_node_with(&people, dir.path(), vec![rule]).await;
        // A token file the platform keeps fresh, as Kubernetes does.
        let token_file = dir.path().join("token");
        std::fs::write(
            &token_file,
            sign(
                &ci.encoding,
                &ci.url,
                serde_json::json!({"repository": "acme/payments"}),
            ),
        )
        .unwrap();
        // The node starts with a certificate that runs out in 6 seconds.
        let key_path = dir.path().join("laptop-key");
        let key = NodeKey::load_or_create(&key_path).unwrap();
        let signing = NodeKey::load_or_create(&dir.path().join("signing-key")).unwrap();
        let now = cert::now_secs();
        let short = cert::issue(
            &signing,
            CertRequest {
                node: "laptop".into(),
                key: key.public(),
                kind: CertKind::Service,
                subject: "payments".into(),
                groups: vec![],
                org: false,
                issued: now,
                not_after: now + 6,
            },
        )
        .unwrap();
        let trust = cert::CertTrust::open(&org_ca, None, None).unwrap();
        let laptop = noosphere_node::Node::builder()
            .name("laptop")
            .person("team:payments")
            .key(key)
            .trust(Arc::new(trust))
            .own_cert(Some(short.clone()))
            .build();
        laptop.watch_trust(Duration::from_millis(100));
        laptop.link(&addr);
        let record = Record {
            org: addr,
            workload: None,
            token_file: Some(token_file),
            audience: default_audience(),
        };
        keep_renewed(
            laptop.clone(),
            record,
            Paths {
                node: "laptop".into(),
                key_path,
                org_ca,
                cert_path: dir.path().join("laptop.cert"),
                refresh_path: dir.path().join("laptop.refresh-token"),
                record_path: dir.path().join("laptop.enroll.json"),
            },
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while org.links().len() != 1 {
            assert!(Instant::now() < deadline, "never linked");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // Past the first certificate's end, the node holds a renewed one and
        // its link never closed.
        tokio::time::sleep(Duration::from_secs(8)).await;
        let now_cert = laptop.own_cert().unwrap();
        assert!(now_cert.not_after > short.not_after + 3000, "{now_cert:?}");
        assert_eq!(org.links().len(), 1);
        assert_eq!(laptop.links().len(), 1);
    }

    #[test]
    fn names_from_the_provider_become_ids() {
        assert_eq!(person_name("Ann.Lee@acme.example"), "ann.lee");
        assert_eq!(person_name("o'brien"), "o-brien");
        assert_eq!(person_name("ann"), "ann");
    }

    #[test]
    fn a_name_stays_with_the_account_that_first_enrolled_under_it() {
        // Inputs person_name gives the same name.
        for (first, second) in [
            ("alice@a.example", "alice@b.example"),
            ("a b", "a-b"),
            (&"x".repeat(60), &("x".repeat(48) + "y")),
        ] {
            assert_eq!(person_name(first), person_name(second));
            let people = People::in_memory();
            let name = person_name(first);
            people.bind(&name, "sub-1", vec![first.into()]).unwrap();
            // The same account again (a renewal) keeps it.
            people.bind(&name, "sub-1", vec![first.into()]).unwrap();
            let err = people
                .bind(&name, "sub-2", vec![second.into()])
                .unwrap_err();
            assert!(err.contains("another account"), "{err}");
            assert_eq!(people.find(&[first.to_uppercase()]), vec![name.clone()]);
            assert!(people.find(&[second.into()]).is_empty());
        }
    }

    #[test]
    fn the_record_of_people_survives_a_restart_and_a_damaged_one_stops_the_node() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("people.json");
        let people = People::open(path.clone()).unwrap();
        people
            .bind("ann", "s", vec!["ann@acme.example".into()])
            .unwrap();
        let again = People::open(path.clone()).unwrap();
        assert_eq!(again.get("ann").unwrap().sub, "s");
        assert!(again.bind("ann", "other", vec![]).is_err());
        std::fs::write(&path, "{").unwrap();
        assert!(People::open(path).is_err());
    }

    #[test]
    fn a_name_from_an_unverified_email_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let enroller = OidcEnroller::new(
            config("https://idp.invalid", dir.path()),
            Arc::new(NodeKey::generate()),
        );
        let groups = serde_json::json!(["noosphere-members"]);
        for (claims, ok) in [
            (
                serde_json::json!({"email": "x@acme.example", "email_verified": false}),
                false,
            ),
            (
                serde_json::json!({"email": "x@acme.example", "email_verified": "false"}),
                false,
            ),
            (
                serde_json::json!({"email": "x@acme.example", "email_verified": true}),
                true,
            ),
            (serde_json::json!({"email": "y@acme.example"}), true),
            // The name comes from preferred_username: the email is not used.
            (
                serde_json::json!({"preferred_username": "z", "email": "z@acme.example", "email_verified": false}),
                true,
            ),
        ] {
            let mut claims = claims;
            claims["groups"] = groups.clone();
            claims["sub"] = serde_json::json!(claims.to_string());
            assert_eq!(enroller.person(&claims).is_ok(), ok, "{claims}");
        }
        // An empty `sub` would make every such account look alike.
        let mut claims = serde_json::json!({"preferred_username": "w", "sub": ""});
        claims["groups"] = groups.clone();
        assert!(enroller.person(&claims).is_err());
        // The unverified email is not kept as a name SCIM can find z by.
        assert!(
            enroller
                .people()
                .find(&["z@acme.example".into()])
                .is_empty()
        );
        assert_eq!(enroller.people().find(&["Z".into()]), vec!["z".to_string()]);
    }

    #[tokio::test]
    async fn tokens_naming_unknown_keys_do_not_make_the_issuer_read_its_keys_each_time() {
        let (encoding, jwks) = token_key();
        let reads = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let counted = reads.clone();
        let app = axum::Router::new().route(
            "/keys",
            axum::routing::get(move || {
                let (j, c) = (jwks.clone(), counted.clone());
                async move {
                    c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    axum::Json(j)
                }
            }),
        );
        tokio::spawn(async move { axum::serve(listener, app).await });
        let issuer = Issuer::new(&url, "noosphere", Some(format!("{url}/keys")));
        let http = http_client();
        let now = cert::now_secs();
        let claims =
            serde_json::json!({"iss": url, "aud": "noosphere", "sub": "u", "exp": now + 300});
        for i in 0..100 {
            let mut header = jsonwebtoken::Header::new(Algorithm::EdDSA);
            header.kid = Some(format!("unknown-{i}"));
            let token = jsonwebtoken::encode(&header, &claims, &encoding).unwrap();
            assert!(issuer.check(&http, &token).await.is_err());
        }
        assert!(
            reads.load(std::sync::atomic::Ordering::SeqCst) <= 2,
            "{} reads",
            reads.load(std::sync::atomic::Ordering::SeqCst)
        );
        // A real token still checks out, from the keys already read.
        let good = sign(&encoding, &url, serde_json::json!({}));
        issuer.check(&http, &good).await.unwrap();
    }
}
