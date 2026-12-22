//! Sign-in for the org console (`noosphere console --sign-in <file>`,
//! DESIGN.md, Sign-in). Noosphere keeps no accounts: either the console
//! signs people in with the organisation's identity provider itself (OIDC,
//! the authorization code flow with PKCE), or a sign-in proxy in front of
//! it does, and the console checks the signed token the proxy attaches to
//! each request. An identity header on its own is never trusted.
//!
//! Who may look is a list of emails, domains or groups; nobody by default.
//! Each sign-in, refusal and page opened goes to the audit journal.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use axum::http::{HeaderMap, header};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use noosphere_node::audit::Audit;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::enroll::{Issuer, discover, http_client, string_list};

/// The settings file.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SignInConfig {
    /// Where the console listens. Put the organisation's TLS proxy in
    /// front of it.
    #[serde(default = "default_listen")]
    pub listen: String,
    /// The address people open, such as `https://noosphere.example.com`.
    pub public_url: String,
    /// The console signs people in itself.
    #[serde(default)]
    pub oidc: Option<OidcLogin>,
    /// A sign-in proxy signs people in and attaches a signed token.
    #[serde(default)]
    pub proxy: Option<ProxyLogin>,
    /// Who may look. Empty lets nobody in.
    #[serde(default)]
    pub allow: Allow,
    /// How long a sign-in lasts, in hours.
    #[serde(default = "default_session_hours")]
    pub session_hours: u64,
    /// The audit journal, relative to this file's folder; `off` keeps
    /// none. The org node's own (`audit` in its enrollment settings) by
    /// default, when this file sits next to those.
    #[serde(default = "default_audit")]
    pub audit: String,
    /// Whether to split the audit journal into a file a day or a month
    /// (`daily`, `monthly`); `none` keeps one file. Set it as the node's
    /// enrollment settings do when both write the same journal.
    #[serde(default)]
    pub audit_split: noosphere_node::audit::Split,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct OidcLogin {
    pub issuer: String,
    /// A web client at the provider, its redirect URI
    /// `<public-url>/callback`.
    pub client_id: String,
    /// A file holding the client's secret, if the provider gave it one.
    /// `$NOOSPHERE_CONSOLE_CLIENT_SECRET` also works.
    #[serde(default)]
    pub client_secret_file: Option<PathBuf>,
    #[serde(default = "default_scopes")]
    pub scopes: Vec<String>,
    #[serde(default = "default_groups_claim")]
    pub groups_claim: String,
    #[serde(default)]
    pub jwks_uri: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ProxyLogin {
    /// The header carrying the proxy's signed token, such as
    /// `Cf-Access-Jwt-Assertion`, `X-Goog-Iap-Jwt-Assertion` or
    /// `X-Pomerium-Jwt-Assertion`. `Authorization` takes a bearer token.
    pub header: String,
    /// The token's issuer.
    pub issuer: String,
    /// The token's audience: the application's id at the proxy.
    pub audience: String,
    /// Where the issuer publishes its keys, if not in its discovery
    /// document.
    #[serde(default)]
    pub jwks_uri: Option<String>,
    #[serde(default = "default_groups_claim")]
    pub groups_claim: String,
}

/// Who may open the console: anyone matching one entry.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Allow {
    /// Email addresses. Matched only against an email the provider has not
    /// marked unverified, never against a user name or subject.
    #[serde(default)]
    pub emails: Vec<String>,
    /// Email domains, such as `acme.example`. Only verified emails count.
    #[serde(default)]
    pub domains: Vec<String>,
    #[serde(default)]
    pub groups: Vec<String>,
}

fn default_listen() -> String {
    "127.0.0.1:7720".into()
}
fn default_session_hours() -> u64 {
    8
}
fn default_audit() -> String {
    "audit.jsonl".into()
}
fn default_scopes() -> Vec<String> {
    ["openid", "profile", "email"].map(String::from).to_vec()
}
fn default_groups_claim() -> String {
    "groups".into()
}

/// Someone signed in.
#[derive(Debug, Clone, PartialEq)]
pub struct Who {
    /// Their email, or failing that their user name or subject.
    pub name: String,
    pub groups: Vec<String>,
}

impl Who {
    fn from_claims(claims: &serde_json::Value, groups_claim: &str) -> (Self, Option<String>) {
        let email = claims["email"].as_str().map(str::to_lowercase);
        // `allow` takes an email or a domain only from an email the provider
        // has not marked unverified (a missing `email_verified` counts as
        // verified: some providers leave it out for addresses they checked).
        let verified = email
            .clone()
            .filter(|_| !crate::enroll::email_unverified(claims));
        let name = email
            .or_else(|| claims["preferred_username"].as_str().map(str::to_owned))
            .or_else(|| claims["sub"].as_str().map(str::to_owned))
            .unwrap_or_default();
        let who = Who {
            name,
            groups: string_list(&claims[groups_claim]),
        };
        (who, verified)
    }
}

impl Allow {
    fn admits(&self, who: &Who, verified_email: Option<&str>) -> bool {
        verified_email.is_some_and(|e| self.emails.iter().any(|a| a.eq_ignore_ascii_case(e)))
            || verified_email.is_some_and(|e| {
                self.domains.iter().any(|d| {
                    e.rsplit_once('@')
                        .is_some_and(|(_, host)| host.eq_ignore_ascii_case(d))
                })
            })
            || self.groups.iter().any(|g| who.groups.contains(g))
    }
}

/// The provider's endpoints for the built-in sign-in.
struct Endpoints {
    authorize: String,
    token: String,
    secret: Option<String>,
}

/// A sign-in under way: the browser is at the provider.
struct Pending {
    nonce: String,
    verifier: String,
    at: Instant,
}

struct Session {
    who: Who,
    until: Instant,
}

/// How long a sign-in may take at the provider.
const PENDING_FOR: Duration = Duration::from_secs(600);
/// Sign-ins under way kept at most, so a flood cannot fill memory; past
/// this the oldest is dropped, so a new one can always start.
pub(crate) const MAX_PENDING: usize = 1_000;
/// Refusals are written to the audit journal at most this many to a
/// minute, each different one once; the rest are counted in one line.
const REFUSALS_A_MINUTE: usize = 20;
const REFUSALS_EVERY: Duration = Duration::from_secs(60);

/// Refusals written in the current minute, and how many were not.
struct Refusals {
    since: Instant,
    written: std::collections::HashSet<String>,
    held: u64,
}

/// The console's sign-in, either kind.
pub struct SignIn {
    pub config: SignInConfig,
    issuer: Issuer,
    endpoints: Option<Endpoints>,
    groups_claim: String,
    http: reqwest::Client,
    pending: Mutex<HashMap<String, Pending>>,
    sessions: Mutex<HashMap<String, Session>>,
    audit: Audit,
    refusals: Mutex<Refusals>,
}

pub enum Outcome {
    /// Signed in: a session cookie to set.
    SignedIn(String),
    /// Refused, with why.
    Refused(String),
}

impl SignIn {
    /// Reads the settings file, and the provider's endpoints for the
    /// built-in sign-in.
    pub async fn open(path: &Path) -> Result<Self> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let config: SignInConfig =
            serde_json::from_str(&text).with_context(|| format!("reading {}", path.display()))?;
        let dir = path.parent().unwrap_or(Path::new("."));
        let audit = match config.audit.as_str() {
            "off" => Audit::off(),
            file => {
                let p = dir.join(file);
                Audit::open_split(&p, config.audit_split)
                    .with_context(|| format!("opening {}", p.display()))?
            }
        };
        Self::new(config, dir, audit).await
    }

    pub async fn new(config: SignInConfig, dir: &Path, audit: Audit) -> Result<Self> {
        if url_origin(&config.public_url).is_none() {
            bail!("public-url should be like https://noosphere.example.com");
        }
        let http = http_client();
        let (issuer, endpoints, groups_claim) = match (&config.oidc, &config.proxy) {
            (Some(o), None) => {
                let found = discover(&http, &o.issuer)
                    .await
                    .map_err(anyhow::Error::msg)?;
                let (Some(authorize), Some(token)) =
                    (found.authorization_endpoint, found.token_endpoint)
                else {
                    bail!("{} publishes no authorization or token endpoint", o.issuer);
                };
                let secret = match (
                    &o.client_secret_file,
                    std::env::var("NOOSPHERE_CONSOLE_CLIENT_SECRET"),
                ) {
                    (Some(f), _) => {
                        let f = dir.join(f);
                        Some(
                            std::fs::read_to_string(&f)
                                .with_context(|| format!("reading {}", f.display()))?
                                .trim()
                                .to_owned(),
                        )
                    }
                    (None, Ok(s)) if !s.is_empty() => Some(s),
                    _ => None,
                };
                (
                    Issuer::new(
                        &o.issuer,
                        &o.client_id,
                        o.jwks_uri.clone().or(found.jwks_uri),
                    ),
                    Some(Endpoints {
                        authorize,
                        token,
                        secret,
                    }),
                    o.groups_claim.clone(),
                )
            }
            (None, Some(p)) => (
                Issuer::new(&p.issuer, &p.audience, p.jwks_uri.clone()),
                None,
                p.groups_claim.clone(),
            ),
            _ => bail!("give `oidc` or `proxy` in the sign-in settings, not both"),
        };
        let a = &config.allow;
        if a.emails.is_empty() && a.domains.is_empty() && a.groups.is_empty() {
            tracing::warn!("`allow` lists nobody: nobody can open the console");
        }
        Ok(Self {
            config,
            issuer,
            endpoints,
            groups_claim,
            http,
            pending: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
            audit,
            refusals: Mutex::new(Refusals {
                since: Instant::now(),
                written: Default::default(),
                held: 0,
            }),
        })
    }

    /// The `Host` this console answers to, and the `Origin` its page has.
    pub fn host_and_origin(&self) -> (String, String) {
        url_origin(&self.config.public_url).expect("checked when opened")
    }

    /// Whether the console signs people in itself.
    pub fn is_builtin(&self) -> bool {
        self.endpoints.is_some()
    }

    /// Whether cookies need `Secure`: the public address is https.
    fn secure(&self) -> bool {
        self.config.public_url.starts_with("https://")
    }

    pub fn cookie_name(&self) -> &'static str {
        if self.secure() {
            "__Host-noosphere"
        } else {
            "noosphere"
        }
    }

    fn redirect_uri(&self) -> String {
        format!("{}/callback", self.config.public_url.trim_end_matches('/'))
    }

    /// Writes to the audit journal. Anyone who can reach the console can
    /// be refused, so refusals are coalesced: the same refusal (who and
    /// why, whatever the path) is written once a minute, at most
    /// [`REFUSALS_A_MINUTE`] are written a minute, and the rest are
    /// counted in one `refusals-not-written` line after the minute.
    pub fn audit(&self, kind: &str, data: serde_json::Value) {
        {
            let mut r = self.refusals.lock().unwrap_or_else(|e| e.into_inner());
            if r.since.elapsed() >= REFUSALS_EVERY {
                if r.held > 0 {
                    self.audit.write(
                        noosphere_client::now_ms(),
                        "console",
                        "console",
                        serde_json::json!({"state": "refusals-not-written", "count": r.held, "seconds": r.since.elapsed().as_secs()}),
                    );
                }
                r.since = Instant::now();
                r.written.clear();
                r.held = 0;
            }
            if data["state"] == "refused" {
                let key = format!("{}|{}", data["who"], data["reason"]);
                if r.written.len() >= REFUSALS_A_MINUTE || !r.written.insert(key) {
                    r.held += 1;
                    return;
                }
            }
        }
        self.audit
            .write(noosphere_client::now_ms(), "console", kind, data);
    }

    /// Starts a built-in sign-in: where to send the browser.
    pub fn start(&self) -> Option<String> {
        let ep = self.endpoints.as_ref()?;
        let (state, nonce, verifier) = (random(), random(), random());
        let challenge = B64URL.encode(Sha256::digest(verifier.as_bytes()));
        {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending.retain(|_, p| p.at.elapsed() < PENDING_FOR);
            // Anyone can start sign-ins: the oldest makes way, so a flood
            // cannot shut real people out.
            while pending.len() >= MAX_PENDING {
                let Some(oldest) = pending
                    .iter()
                    .min_by_key(|(_, p)| p.at)
                    .map(|(k, _)| k.clone())
                else {
                    break;
                };
                pending.remove(&oldest);
            }
            pending.insert(
                state.clone(),
                Pending {
                    nonce: nonce.clone(),
                    verifier,
                    at: Instant::now(),
                },
            );
        }
        let o = self.config.oidc.as_ref()?;
        let query = [
            ("response_type", "code"),
            ("client_id", &o.client_id),
            ("redirect_uri", &self.redirect_uri()),
            ("scope", &o.scopes.join(" ")),
            ("state", &state),
            ("nonce", &nonce),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ]
        .iter()
        .map(|(k, v)| format!("{k}={}", encode(v)))
        .collect::<Vec<_>>()
        .join("&");
        let sep = if ep.authorize.contains('?') { '&' } else { '?' };
        Some(format!("{}{sep}{query}", ep.authorize))
    }

    /// Finishes a built-in sign-in: trades the code for an ID token,
    /// checks it, and opens a session if the person may look.
    pub async fn finish(&self, code: &str, state: &str) -> Outcome {
        let outcome = self.finish_inner(code, state).await;
        match &outcome {
            Ok((who, _)) => self.audit(
                "console",
                serde_json::json!({"who": who.name, "state": "signed-in"}),
            ),
            Err((who, reason)) => self.audit(
                "console",
                serde_json::json!({"who": who, "state": "refused", "reason": reason}),
            ),
        }
        match outcome {
            Ok((_, id)) => Outcome::SignedIn(id),
            Err((_, reason)) => Outcome::Refused(reason),
        }
    }

    async fn finish_inner(
        &self,
        code: &str,
        state: &str,
    ) -> Result<(Who, String), (Option<String>, String)> {
        let refuse = |r: &str| (None, r.to_owned());
        let Some(ep) = &self.endpoints else {
            return Err(refuse("this console does not sign people in itself"));
        };
        let Some(pending) = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(state)
            .filter(|p| p.at.elapsed() < PENDING_FOR)
        else {
            return Err(refuse("that sign-in is unknown or too old; start again"));
        };
        let o = self.config.oidc.as_ref().expect("built-in sign-in");
        let redirect = self.redirect_uri();
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect.as_str()),
            ("client_id", o.client_id.as_str()),
            ("code_verifier", pending.verifier.as_str()),
        ];
        if let Some(secret) = &ep.secret {
            form.push(("client_secret", secret));
        }
        #[derive(Deserialize)]
        struct Answer {
            id_token: Option<String>,
            error: Option<String>,
        }
        let answer: Answer = match self.http.post(&ep.token).form(&form).send().await {
            Ok(r) => match r.json().await {
                Ok(a) => a,
                Err(e) => return Err((None, format!("reading the provider's answer: {e}"))),
            },
            Err(e) => return Err((None, format!("asking the provider: {e}"))),
        };
        let Some(token) = answer.id_token else {
            return Err((
                None,
                format!(
                    "the provider gave no ID token: {}",
                    answer.error.unwrap_or_default()
                ),
            ));
        };
        let claims = self
            .issuer
            .check(&self.http, &token)
            .await
            .map_err(|e| (None, e))?;
        let (who, verified) = Who::from_claims(&claims, &self.groups_claim);
        if claims["nonce"].as_str() != Some(pending.nonce.as_str()) {
            return Err((Some(who.name), "the token is for another sign-in".into()));
        }
        if !self.config.allow.admits(&who, verified.as_deref()) {
            return Err((Some(who.name), "not allowed to open the console".into()));
        }
        let id = random();
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.retain(|_, s| s.until > Instant::now());
        sessions.insert(
            id.clone(),
            Session {
                who: who.clone(),
                until: Instant::now() + Duration::from_secs(self.config.session_hours * 3600),
            },
        );
        Ok((who, id))
    }

    /// Who made this request, if they are signed in and may look.
    /// `Err` says why not, for a refusal worth auditing.
    pub async fn who(&self, headers: &HeaderMap) -> Result<Who, Option<String>> {
        if self.endpoints.is_some() {
            let id = cookie(headers, self.cookie_name()).ok_or(None)?;
            let sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            return sessions
                .get(id)
                .filter(|s| s.until > Instant::now())
                .map(|s| s.who.clone())
                .ok_or(None);
        }
        let p = self.config.proxy.as_ref().expect("proxy sign-in");
        let value = headers
            .get(p.header.as_str())
            .and_then(|v| v.to_str().ok())
            .ok_or(None)?;
        let token = if p.header.eq_ignore_ascii_case("authorization") {
            value.strip_prefix("Bearer ").ok_or(None)?
        } else {
            value
        };
        let claims = self.issuer.check(&self.http, token).await.map_err(Some)?;
        let (who, verified) = Who::from_claims(&claims, &self.groups_claim);
        if self.config.allow.admits(&who, verified.as_deref()) {
            Ok(who)
        } else {
            Err(Some(format!(
                "{} is not allowed to open the console",
                who.name
            )))
        }
    }

    /// Ends a built-in sign-in.
    pub fn sign_out(&self, headers: &HeaderMap) {
        if let Some(id) = cookie(headers, self.cookie_name()) {
            let gone = self
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(id);
            if let Some(s) = gone {
                self.audit(
                    "console",
                    serde_json::json!({"who": s.who.name, "state": "signed-out"}),
                );
            }
        }
    }

    /// The `Set-Cookie` value for a session, or to clear it.
    pub fn set_cookie(&self, id: Option<&str>) -> String {
        let secure = if self.secure() { "; Secure" } else { "" };
        match id {
            Some(id) => format!(
                "{}={id}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{secure}",
                self.cookie_name(),
                self.config.session_hours * 3600
            ),
            None => format!(
                "{}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{secure}",
                self.cookie_name()
            ),
        }
    }
}

/// `https://host[:port]` gives the host as a `Host` header has it, and the
/// origin.
fn url_origin(url: &str) -> Option<(String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    if scheme != "https" && scheme != "http" {
        return None;
    }
    let host = rest.split('/').next()?;
    if host.is_empty() {
        return None;
    }
    Some((host.to_owned(), format!("{scheme}://{host}")))
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|kv| kv.trim().strip_prefix(name)?.strip_prefix('='))
}

fn random() -> String {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).expect("randomness");
    B64URL.encode(b)
}

/// Percent-encodes a query value.
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Decodes a percent-encoded query value.
pub fn decode(s: &str) -> String {
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let (Some(&h), Some(&l)) = (b.get(i + 1), b.get(i + 2))
            && let (Some(h), Some(l)) = (hex(h), hex(l))
        {
            out.push(h << 4 | l);
            i += 3;
            continue;
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A value from a query string, decoded.
pub fn query_value(query: &str, key: &str) -> Option<String> {
    query
        .split('&')
        .find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
        .map(decode)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn admitted(allow: serde_json::Value, claims: serde_json::Value) -> bool {
        let allow: Allow = serde_json::from_value(allow).unwrap();
        let (who, verified) = Who::from_claims(&claims, "groups");
        allow.admits(&who, verified.as_deref())
    }

    #[test]
    fn allowed_emails_must_be_verified() {
        let allow = json!({"emails": ["alice@example.com"]});
        assert!(admitted(
            allow.clone(),
            json!({"email": "Alice@example.com", "email_verified": true})
        ));
        assert!(admitted(
            allow.clone(),
            json!({"email": "alice@example.com"})
        ));
        assert!(!admitted(
            allow.clone(),
            json!({"email": "alice@example.com", "email_verified": false})
        ));
        // A user name or subject that looks like the address is not an email.
        assert!(!admitted(
            allow.clone(),
            json!({"preferred_username": "alice@example.com"})
        ));
        assert!(!admitted(allow, json!({"sub": "alice@example.com"})));
    }

    #[tokio::test]
    async fn a_flood_of_refusals_writes_a_bounded_number_of_audit_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let config: SignInConfig = serde_json::from_value(json!({
            "public-url": "https://console.acme.example",
            "proxy": {"header": "X-Token", "issuer": "https://idp.invalid", "audience": "app", "jwks-uri": "https://idp.invalid/keys"},
            "allow": {"domains": ["acme.example"]},
        }))
        .unwrap();
        let si = SignIn::new(config, dir.path(), Audit::open(&path).unwrap())
            .await
            .unwrap();
        for i in 0..10_000 {
            si.audit(
                "console",
                json!({"state": "refused", "reason": "not a signed token", "path": format!("/p{i}")}),
            );
            si.audit(
                "console",
                json!({"state": "refused", "reason": format!("varied {i}")}),
            );
        }
        // Not refusals: always written.
        si.audit(
            "console",
            json!({"who": "ann@acme.example", "state": "opened"}),
        );
        let lines = noosphere_node::audit::read(&path);
        assert!(lines.len() <= REFUSALS_A_MINUTE + 1, "{}", lines.len());
        assert_eq!(lines.last().unwrap()["state"], "opened");
        // The next minute counts what was not written in one line.
        si.refusals.lock().unwrap().since -= REFUSALS_EVERY;
        si.audit(
            "console",
            json!({"state": "refused", "reason": "not a signed token"}),
        );
        let lines = noosphere_node::audit::read(&path);
        let held = lines
            .iter()
            .find(|l| l["state"] == "refusals-not-written")
            .expect("a count");
        assert_eq!(held["count"], 20_000 - REFUSALS_A_MINUTE as u64);
        assert_eq!(lines.last().unwrap()["state"], "refused");
    }
}
