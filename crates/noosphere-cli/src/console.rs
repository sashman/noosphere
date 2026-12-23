//! `noosphere console`: serves the console page on this machine, fed by the
//! node's journal (DESIGN.md, Observability, The console).
//!
//! A separate process that reads the node on its socket, so the node gains
//! no HTTP. It binds to loopback, puts a random token in the page's
//! address, and refuses any request without the token or whose `Host` or
//! `Origin` is not its own: a loopback page is otherwise open to any site a
//! browser visits. Read-only: it answers GET and nothing else.
//!
//! An org node's console can instead be opened from other machines, by the
//! people the organisation's sign-in admits (`--sign-in`, src/signin.rs).

use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use noosphere_client::{call, connect_anon};
use noosphere_transport::Request as NodeRequest;
use noosphere_transport::Response as NodeResponse;
use serde_json::{Value, json};

/// The page: the prototype in design/, the one file for both.
const PAGE: &str = include_str!("../../../design/console.html");

/// How long one wait on the journal lasts before the page is sent a
/// keep-alive.
const WAIT_MS: u64 = 25_000;

struct Console {
    socket: PathBuf,
    auth: Auth,
    /// The `Host` values this console answers to.
    hosts: Vec<String>,
    /// The `Origin` values its own page sends.
    origins: Vec<String>,
}

/// How a request shows it may look.
enum Auth {
    /// The random token in the address printed at start.
    Token(String),
    /// The organisation's sign-in.
    SignIn(Arc<crate::signin::SignIn>),
}

fn token() -> Result<String> {
    let mut b = [0u8; 24];
    getrandom::fill(&mut b).map_err(|e| anyhow::anyhow!("no randomness for a token: {e}"))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// The page as served live: marked live, and with nothing fetched from
/// elsewhere, so opening it tells no other site anything.
pub fn live_page() -> String {
    let page: String = PAGE
        .lines()
        .filter(|l| !l.contains("fonts.googleapis.com") && !l.contains("fonts.gstatic.com"))
        .collect::<Vec<_>>()
        .join("\n");
    page.replacen(
        "</head>",
        "<meta name=\"noosphere-live\" content=\"1\">\n</head>",
        1,
    )
}

/// Refuses what did not come from this console's own page: a missing or
/// wrong token, another `Host` (DNS rebinding) or another `Origin`, and
/// anything but GET.
async fn guard(State(c): State<Arc<Console>>, req: Request, next: Next) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    if !c.hosts.iter().any(|h| h == host) {
        return (StatusCode::FORBIDDEN, "wrong host").into_response();
    }
    if let Some(origin) = req.headers().get(header::ORIGIN) {
        let ok = origin
            .to_str()
            .ok()
            .is_some_and(|o| c.origins.iter().any(|x| x == o));
        if !ok {
            return (StatusCode::FORBIDDEN, "wrong origin").into_response();
        }
    }
    if req.method() != axum::http::Method::GET {
        return (StatusCode::METHOD_NOT_ALLOWED, "the console is read-only").into_response();
    }
    match &c.auth {
        Auth::Token(token) => {
            let given = req
                .uri()
                .query()
                .unwrap_or("")
                .split('&')
                .find_map(|kv| kv.strip_prefix("t="))
                .unwrap_or("");
            if !constant_eq(given.as_bytes(), token.as_bytes()) {
                return (
                    StatusCode::UNAUTHORIZED,
                    "open the address `noosphere console` printed",
                )
                    .into_response();
            }
        }
        Auth::SignIn(si) => {
            let path = req.uri().path();
            let signing_in = matches!(path, "/sign-in" | "/callback" | "/sign-out");
            if !signing_in {
                match si.who(req.headers()).await {
                    Ok(who) => {
                        if path == "/" {
                            si.audit("console", json!({"who": who.name, "state": "opened"}));
                        }
                    }
                    Err(why) => {
                        if let Some(reason) = &why {
                            si.audit(
                                "console",
                                json!({"state": "refused", "reason": reason, "path": path}),
                            );
                        }
                        return if path == "/" && si.is_builtin() && why.is_none() {
                            see_other("/sign-in")
                        } else {
                            (
                                StatusCode::UNAUTHORIZED,
                                why.unwrap_or_else(|| "sign in first".into()),
                            )
                                .into_response()
                        };
                    }
                }
            }
        }
    }
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    res
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn page() -> Html<String> {
    Html(live_page())
}

fn see_other(to: &str) -> Response {
    (StatusCode::SEE_OTHER, [(header::LOCATION, to.to_owned())]).into_response()
}

fn sign_in_of(c: &Console) -> Option<&Arc<crate::signin::SignIn>> {
    match &c.auth {
        Auth::SignIn(si) if si.is_builtin() => Some(si),
        _ => None,
    }
}

/// Sends the browser to the provider.
async fn sign_in(State(c): State<Arc<Console>>) -> Response {
    let Some(si) = sign_in_of(&c) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match si.start() {
        Some(to) => see_other(&to),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Where the provider sends the browser back.
async fn callback(State(c): State<Arc<Console>>, uri: Uri) -> Response {
    let Some(si) = sign_in_of(&c) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let q = uri.query().unwrap_or("");
    let value = |k| crate::signin::query_value(q, k);
    if let Some(e) = value("error") {
        let said = value("error_description").unwrap_or(e);
        si.audit("console", json!({"state": "refused", "reason": said}));
        return (
            StatusCode::FORBIDDEN,
            format!("The identity provider said: {said}"),
        )
            .into_response();
    }
    let (Some(code), Some(state)) = (value("code"), value("state")) else {
        return (StatusCode::BAD_REQUEST, "no code or state").into_response();
    };
    match si.finish(&code, &state).await {
        crate::signin::Outcome::SignedIn(id) => {
            let mut res = see_other("/");
            if let Ok(v) = HeaderValue::from_str(&si.set_cookie(Some(&id))) {
                res.headers_mut().insert(header::SET_COOKIE, v);
            }
            res
        }
        crate::signin::Outcome::Refused(why) => (StatusCode::FORBIDDEN, why).into_response(),
    }
}

async fn sign_out(State(c): State<Arc<Console>>, headers: axum::http::HeaderMap) -> Response {
    let Some(si) = sign_in_of(&c) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    si.sign_out(&headers);
    let mut res = Html("Signed out. <a href=\"/sign-in\">Sign in again</a>").into_response();
    if let Ok(v) = HeaderValue::from_str(&si.set_cookie(None)) {
        res.headers_mut().insert(header::SET_COOKIE, v);
    }
    res
}

fn unavailable(e: impl std::fmt::Display) -> Response {
    (
        StatusCode::BAD_GATEWAY,
        Json(json!({"error": format!("the node did not answer: {e}")})),
    )
        .into_response()
}

/// Everything the page needs at once: the journal, the messages it refers
/// to, and who is on the mesh.
async fn snapshot(State(c): State<Arc<Console>>) -> Response {
    match read_all(&c.socket).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => unavailable(e),
    }
}

async fn read_all(socket: &std::path::Path) -> Result<Value> {
    let mut n = connect_anon(socket.to_owned()).await?;
    let mut items = Vec::new();
    let mut after = None;
    let (node, person, org, on, first, next) = loop {
        match call(
            &mut n,
            NodeRequest::Journal {
                after,
                wait_ms: 0,
                conversation: None,
                limit: None,
            },
        )
        .await?
        {
            NodeResponse::Journal {
                node,
                person,
                org,
                on,
                first,
                next,
                items: page,
            } => {
                let done = page.is_empty() || Some(next) == after;
                items.extend(page);
                after = Some(next);
                if done {
                    break (node, person, org, on, first, next);
                }
            }
            other => anyhow::bail!("unexpected answer {other:?}"),
        }
    };
    // The categories the views read, each by itself, so reports and
    // presence do not crowd plans out.
    let mut messages = Vec::new();
    for category in ["intent", "ask", "finding", "receipt"] {
        if let NodeResponse::Messages { items } = call(
            &mut n,
            NodeRequest::Messages {
                category: Some(noosphere_core::CategoryId::new(category)?),
                limit: Some(1_000),
            },
        )
        .await?
        {
            messages.extend(items);
        }
    }
    messages.sort_by_key(|m| std::cmp::Reverse(m.envelope.sent_at_ms));
    let messages: Vec<Value> = messages
        .into_iter()
        .map(|m| {
            let mut v = serde_json::to_value(m).unwrap_or_default();
            if org {
                v["body"] = scope_only(&v["category"], &v["body"]);
            }
            v
        })
        .collect();
    let participants = match call(&mut n, NodeRequest::Participants).await? {
        NodeResponse::Participants { items } => serde_json::to_value(items)?,
        _ => json!([]),
    };
    // What linked nodes offered and this node has not taken; a node older
    // than 0.6.4 does not say.
    let (waiting, trust_problem) = match call(&mut n, NodeRequest::Waiting).await {
        Ok(NodeResponse::Waiting { items, trust }) => {
            (serde_json::to_value(items)?, serde_json::to_value(trust)?)
        }
        _ => (json!([]), json!(null)),
    };
    Ok(json!({
        "node": node,
        "person": person,
        "org": org,
        "on": on,
        "first": first,
        "next": next,
        "now_ms": noosphere_client::now_ms(),
        "journal": items,
        "messages": messages,
        "participants": participants,
        "waiting": waiting,
        "trust_problem": trust_problem,
    }))
}

/// What an org console shows of a message: its scope, never its text. A
/// plan keeps its summary, repo, paths and topics, which every linked node
/// already got; a finding keeps its kind and urgency; a receipt its status.
fn scope_only(category: &Value, body: &Value) -> Value {
    let keep: &[&str] = match category.as_str().unwrap_or("") {
        "intent" | "in-flight" | "decision" => {
            &["summary", "repo", "paths", "topics", "refs", "progress"]
        }
        "ask" => &["summary", "repo", "paths", "topics", "refs"],
        "finding" => &["kind", "urgency", "about"],
        "receipt" => &["status"],
        _ => &[],
    };
    let mut out = serde_json::Map::new();
    for k in keep {
        if let Some(v) = body.get(*k) {
            out.insert((*k).to_owned(), v.clone());
        }
    }
    Value::Object(out)
}

/// A number from the query string.
fn query_u64(uri: &Uri, key: &str) -> Option<u64> {
    uri.query()?
        .split('&')
        .find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))?
        .parse()
        .ok()
}

/// Server-sent events: one `entry` event per journal entry after `after`,
/// as the node writes them, and `down` while the node cannot be reached.
async fn events(
    State(c): State<Arc<Console>>,
    uri: Uri,
) -> Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>> {
    let socket = c.socket.clone();
    let stream = futures_util::stream::unfold(
        (socket, query_u64(&uri, "after"), Vec::<Event>::new()),
        |(socket, mut after, mut queued)| async move {
            loop {
                if let Some(e) = queued.pop() {
                    return Some((Ok(e), (socket, after, queued)));
                }
                let answer = async {
                    let mut n = connect_anon(socket.clone()).await?;
                    call(
                        &mut n,
                        NodeRequest::Journal {
                            after,
                            wait_ms: WAIT_MS,
                            conversation: None,
                            limit: Some(500),
                        },
                    )
                    .await
                    .map_err(anyhow::Error::from)
                }
                .await;
                match answer {
                    Ok(NodeResponse::Journal { items, next, .. }) => {
                        after = Some(next);
                        // Popped from the end, so pushed newest first.
                        for e in items.iter().rev() {
                            let data = serde_json::to_string(e).unwrap_or_default();
                            queued.push(Event::default().event("entry").data(data));
                        }
                        if queued.is_empty() {
                            queued.push(Event::default().comment("waiting"));
                        }
                    }
                    _ => {
                        tokio::time::sleep(Duration::from_secs(3)).await;
                        queued.push(Event::default().event("down").data("{}"));
                    }
                }
            }
        },
    );
    Sse::new(stream).keep_alive(KeepAlive::default())
}

pub fn router(socket: PathBuf, token: String, hosts: Vec<String>) -> Router {
    let origins = hosts.iter().map(|h| format!("http://{h}")).collect();
    serve_console(Console {
        socket,
        auth: Auth::Token(token),
        hosts,
        origins,
    })
}

/// The console behind the organisation's sign-in.
pub fn signed_in_router(socket: PathBuf, sign_in: Arc<crate::signin::SignIn>) -> Router {
    let (host, origin) = sign_in.host_and_origin();
    serve_console(Console {
        socket,
        auth: Auth::SignIn(sign_in),
        hosts: vec![host],
        origins: vec![origin],
    })
}

fn serve_console(c: Console) -> Router {
    let c = Arc::new(c);
    Router::new()
        .route("/", get(page))
        .route("/api/snapshot", get(snapshot))
        .route("/api/events", get(events))
        .route("/sign-in", get(sign_in))
        .route("/callback", get(callback))
        .route("/sign-out", get(sign_out))
        .layer(middleware::from_fn_with_state(c.clone(), guard))
        .with_state(c)
}

pub async fn run(socket: PathBuf, port: u16, open: bool, sign_in: Option<PathBuf>) -> Result<()> {
    // Fail early, and clearly, if there is no node to read.
    let mut n = connect_anon(socket.clone()).await?;
    call(&mut n, NodeRequest::Ping).await?;
    if let Some(path) = sign_in {
        // Only an org console leaves the machine: it shows what crossed
        // the org node, never message text. A person's console stays
        // theirs.
        let org = match call(
            &mut n,
            NodeRequest::Journal {
                after: None,
                wait_ms: 0,
                conversation: None,
                limit: Some(1),
            },
        )
        .await?
        {
            NodeResponse::Journal { org, .. } => org,
            _ => false,
        };
        if !org {
            anyhow::bail!(
                "--sign-in is for an org node's console (`noosphere node --hub`): a person's console shows their messages and stays on their machine"
            );
        }
        drop(n);
        let si = Arc::new(crate::signin::SignIn::open(&path).await?);
        let listener = tokio::net::TcpListener::bind(&si.config.listen)
            .await
            .with_context(|| format!("listening on {}", si.config.listen))?;
        println!(
            "The org console is at {} (listening on {}).",
            si.config.public_url, si.config.listen
        );
        println!("Read-only, for the people `allow` admits. Stop it with Ctrl-C.");
        let app = signed_in_router(socket, si);
        tokio::select! {
            r = axum::serve(listener, app) => r.context("serving the console")?,
            _ = crate::stopped()? => {}
        }
        return Ok(());
    }
    drop(n);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .with_context(|| format!("listening on 127.0.0.1:{port}"))?;
    let port = listener.local_addr()?.port();
    let token = token()?;
    let hosts = vec![format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    let url = format!("http://127.0.0.1:{port}/?t={token}");
    println!("The console is at {url}");
    println!("Read-only, on this machine only. Stop it with Ctrl-C.");
    if open {
        crate::browser::open(&url);
    }
    let app = router(socket, token, hosts);
    tokio::select! {
        r = axum::serve(listener, app) => r.context("serving the console")?,
        _ = crate::stopped()? => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_live_page_fetches_nothing_from_elsewhere() {
        let p = live_page();
        assert!(p.contains("name=\"noosphere-live\""));
        assert!(!p.contains("fonts.googleapis.com"));
        assert!(!p.contains("https://"), "the page loads nothing remote");
    }

    async fn status(app: Router, uri: &str, host: &str, origin: Option<&str>) -> StatusCode {
        use tower::ServiceExt;
        let mut req = axum::http::Request::get(uri).header(header::HOST, host);
        if let Some(o) = origin {
            req = req.header(header::ORIGIN, o);
        }
        app.oneshot(req.body(axum::body::Body::empty()).unwrap())
            .await
            .unwrap()
            .status()
    }

    #[tokio::test]
    async fn only_its_own_page_with_the_token_gets_in() {
        let app = || {
            router(
                PathBuf::from("/nonexistent"),
                "abc".into(),
                vec!["127.0.0.1:9".into()],
            )
        };
        assert_eq!(
            status(app(), "/?t=abc", "127.0.0.1:9", None).await,
            StatusCode::OK
        );
        assert_eq!(
            status(app(), "/?t=abd", "127.0.0.1:9", None).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            status(app(), "/", "127.0.0.1:9", None).await,
            StatusCode::UNAUTHORIZED
        );
        // A name that resolves to 127.0.0.1 from another site.
        assert_eq!(
            status(app(), "/?t=abc", "evil.example:9", None).await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            status(
                app(),
                "/api/snapshot?t=abc",
                "127.0.0.1:9",
                Some("https://evil.example")
            )
            .await,
            StatusCode::FORBIDDEN
        );
        // No node behind it: the API says so rather than hanging.
        assert_eq!(
            status(
                app(),
                "/api/snapshot?t=abc",
                "127.0.0.1:9",
                Some("http://127.0.0.1:9")
            )
            .await,
            StatusCode::BAD_GATEWAY
        );
    }

    /// A stand-in provider for the console's sign-in: discovery, keys, and
    /// a token endpoint that answers with whatever ID token the test set,
    /// keeping what it was sent.
    struct Provider {
        url: String,
        key: jsonwebtoken::EncodingKey,
        answer: Arc<std::sync::Mutex<String>>,
        sent: Arc<std::sync::Mutex<String>>,
    }

    impl Provider {
        async fn start() -> Self {
            let (key, jwks) = crate::enroll::tests::token_key();
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let answer = Arc::new(std::sync::Mutex::new(String::new()));
            let sent = Arc::new(std::sync::Mutex::new(String::new()));
            let (b, a, s) = (url.clone(), answer.clone(), sent.clone());
            let app = Router::new()
                .route(
                    "/.well-known/openid-configuration",
                    get(move || {
                        let b = b.clone();
                        async move {
                            Json(json!({
                                "issuer": b, "jwks_uri": format!("{b}/keys"),
                                "authorization_endpoint": format!("{b}/authorize"),
                                "token_endpoint": format!("{b}/token"),
                            }))
                        }
                    }),
                )
                .route(
                    "/keys",
                    get(move || {
                        let j = jwks.clone();
                        async move { Json(j) }
                    }),
                )
                .route(
                    "/token",
                    axum::routing::post(move |body: String| {
                        let (a, s) = (a.clone(), s.clone());
                        async move {
                            *s.lock().unwrap() = body;
                            Json(json!({"id_token": a.lock().unwrap().clone()}))
                        }
                    }),
                );
            tokio::spawn(async move { axum::serve(listener, app).await });
            Self {
                url,
                key,
                answer,
                sent,
            }
        }

        fn token(&self, claims: Value) -> String {
            crate::enroll::tests::sign(&self.key, &self.url, claims)
        }
    }

    const PUBLIC: &str = "console.acme.example";

    fn settings(oidc: Option<Value>, proxy: Option<Value>) -> crate::signin::SignInConfig {
        serde_json::from_value(json!({
            "public-url": format!("https://{PUBLIC}"),
            "oidc": oidc,
            "proxy": proxy,
            "allow": {"emails": ["boss@else.example"], "domains": ["acme.example"], "groups": ["sre"]},
        }))
        .unwrap()
    }

    async fn get_with(app: &Router, uri: &str, headers: &[(&str, &str)]) -> Response {
        use tower::ServiceExt;
        let mut req = axum::http::Request::get(uri).header(header::HOST, PUBLIC);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        app.clone()
            .oneshot(req.body(axum::body::Body::empty()).unwrap())
            .await
            .unwrap()
    }

    fn location(res: &Response) -> String {
        res.headers()[header::LOCATION].to_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn the_org_console_signs_people_in_and_lets_in_only_whom_allow_names() {
        let dir = tempfile::tempdir().unwrap();
        let idp = Provider::start().await;
        let audit_path = dir.path().join("audit.jsonl");
        let si = crate::signin::SignIn::new(
            settings(
                Some(json!({"issuer": idp.url, "client-id": "console"})),
                None,
            ),
            dir.path(),
            noosphere_node::audit::Audit::open(&audit_path).unwrap(),
        )
        .await
        .unwrap();
        let app = signed_in_router(PathBuf::from("/nonexistent"), Arc::new(si));

        // Nobody signed in: the page sends them to sign in, the API refuses,
        // and the token of a loopback console means nothing here.
        let res = get_with(&app, "/", &[]).await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        assert_eq!(location(&res), "/sign-in");
        assert_eq!(
            get_with(&app, "/api/snapshot?t=abc", &[]).await.status(),
            StatusCode::UNAUTHORIZED
        );

        // One sign-in at the provider, as a person with a given email.
        let sign_in = |claims: Value| {
            let (app, idp) = (&app, &idp);
            async move {
                let res = get_with(app, "/sign-in", &[]).await;
                assert_eq!(res.status(), StatusCode::SEE_OTHER);
                let to = location(&res);
                assert!(to.starts_with(&format!("{}/authorize?", idp.url)), "{to}");
                let q = to.split_once('?').unwrap().1;
                let v = |k| crate::signin::query_value(q, k).unwrap();
                assert_eq!(v("redirect_uri"), format!("https://{PUBLIC}/callback"));
                assert_eq!(v("code_challenge_method"), "S256");
                let mut claims = claims;
                claims["aud"] = json!("console");
                if claims.get("nonce").is_none() {
                    claims["nonce"] = json!(v("nonce"));
                }
                *idp.answer.lock().unwrap() = idp.token(claims);
                let res =
                    get_with(app, &format!("/callback?code=c1&state={}", v("state")), &[]).await;
                // PKCE: the verifier sent hashes to the challenge.
                let sent = idp.sent.lock().unwrap().clone();
                let verifier = crate::signin::query_value(&sent, "code_verifier").unwrap();
                use base64::Engine;
                use sha2::Digest;
                assert_eq!(
                    base64::engine::general_purpose::URL_SAFE_NO_PAD
                        .encode(sha2::Sha256::digest(verifier.as_bytes())),
                    v("code_challenge")
                );
                res
            }
        };

        let res = sign_in(json!({"email": "ann@acme.example", "email_verified": true})).await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        let set = res.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .to_owned();
        assert!(set.starts_with("__Host-noosphere="), "{set}");
        assert!(set.contains("HttpOnly") && set.contains("Secure"), "{set}");
        let cookie = set.split(';').next().unwrap().to_owned();
        assert_eq!(
            get_with(&app, "/", &[("cookie", &cookie)]).await.status(),
            StatusCode::OK
        );
        // A state it never handed out, or one already used, is refused.
        assert_eq!(
            get_with(&app, "/callback?code=c1&state=forged", &[])
                .await
                .status(),
            StatusCode::FORBIDDEN
        );

        // Someone the provider signs in but `allow` does not name; an
        // unverified email at the right domain; a token for another
        // sign-in. All refused, and no session.
        for claims in [
            json!({"email": "eve@other.example"}),
            json!({"email": "eve@acme.example", "email_verified": false}),
            json!({"email": "ann@acme.example", "nonce": "not-this-one"}),
        ] {
            let res = sign_in(claims.clone()).await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "{claims}");
            assert!(res.headers().get(header::SET_COOKIE).is_none());
        }
        // In by group, and by a named email at another domain.
        for claims in [
            json!({"email": "ops@other.example", "groups": ["sre"]}),
            json!({"email": "Boss@else.example"}),
        ] {
            assert_eq!(
                sign_in(claims.clone()).await.status(),
                StatusCode::SEE_OTHER,
                "{claims}"
            );
        }

        // Signing out ends the session.
        let res = get_with(&app, "/sign-out", &[("cookie", &cookie)]).await;
        assert!(
            res.headers()[header::SET_COOKIE]
                .to_str()
                .unwrap()
                .contains("Max-Age=0")
        );
        assert_eq!(
            get_with(&app, "/", &[("cookie", &cookie)]).await.status(),
            StatusCode::SEE_OTHER
        );

        // Another site's page, or the console reached by another name.
        assert_eq!(
            get_with(&app, "/api/snapshot", &[("origin", "https://evil.example")])
                .await
                .status(),
            StatusCode::FORBIDDEN
        );

        let audit = noosphere_node::audit::read(&audit_path);
        let states: Vec<(String, String)> = audit
            .iter()
            .map(|e| {
                (
                    e["who"].as_str().unwrap_or("").to_owned(),
                    e["state"].as_str().unwrap_or("").to_owned(),
                )
            })
            .collect();
        assert_eq!(states[0], ("ann@acme.example".into(), "signed-in".into()));
        assert_eq!(states[1], ("ann@acme.example".into(), "opened".into()));
        assert!(states.contains(&("eve@other.example".into(), "refused".into())));
        assert!(states.contains(&("ann@acme.example".into(), "signed-out".into())));
        assert!(audit.iter().all(|e| e["by"] == "console"));
    }

    #[tokio::test]
    async fn behind_a_proxy_only_its_signed_token_counts() {
        let dir = tempfile::tempdir().unwrap();
        let idp = Provider::start().await;
        let si = crate::signin::SignIn::new(
            settings(
                None,
                Some(json!({
                    "header": "Cf-Access-Jwt-Assertion", "issuer": idp.url,
                    "audience": "app-1", "jwks-uri": format!("{}/keys", idp.url),
                })),
            ),
            dir.path(),
            noosphere_node::audit::Audit::off(),
        )
        .await
        .unwrap();
        let app = signed_in_router(PathBuf::from("/nonexistent"), Arc::new(si));
        let ann = idp.token(json!({"email": "ann@acme.example", "aud": "app-1"}));
        assert_eq!(
            get_with(&app, "/", &[("cf-access-jwt-assertion", &ann)])
                .await
                .status(),
            StatusCode::OK
        );
        // No token, a token for another application, someone not allowed,
        // an identity header on its own: all refused.
        let other_app = idp.token(json!({"email": "ann@acme.example", "aud": "app-2"}));
        let eve = idp.token(json!({"email": "eve@other.example", "aud": "app-1"}));
        for headers in [
            vec![],
            vec![("cf-access-jwt-assertion", other_app.as_str())],
            vec![("cf-access-jwt-assertion", eve.as_str())],
            vec![("cf-access-authenticated-user-email", "ann@acme.example")],
        ] {
            assert_eq!(
                get_with(&app, "/", &headers).await.status(),
                StatusCode::UNAUTHORIZED,
                "{headers:?}"
            );
        }
        // Built-in sign-in routes are not there behind a proxy.
        assert_eq!(
            get_with(&app, "/sign-in", &[("cf-access-jwt-assertion", &ann)])
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn a_flood_of_sign_ins_under_way_does_not_shut_out_a_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let idp = Provider::start().await;
        let si = Arc::new(
            crate::signin::SignIn::new(
                settings(
                    Some(json!({"issuer": idp.url, "client-id": "console"})),
                    None,
                ),
                dir.path(),
                noosphere_node::audit::Audit::off(),
            )
            .await
            .unwrap(),
        );
        let app = signed_in_router(PathBuf::from("/nonexistent"), si.clone());
        let state_of =
            |to: &str| crate::signin::query_value(to.split_once('?').unwrap().1, "state").unwrap();
        let first = state_of(&si.start().unwrap());
        for _ in 0..crate::signin::MAX_PENDING {
            si.start().unwrap();
        }
        // Another person still starts one, and finishes it.
        let res = get_with(&app, "/sign-in", &[]).await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        let to = location(&res);
        let nonce = crate::signin::query_value(to.split_once('?').unwrap().1, "nonce").unwrap();
        *idp.answer.lock().unwrap() =
            idp.token(json!({"email": "ann@acme.example", "aud": "console", "nonce": nonce}));
        let res = get_with(
            &app,
            &format!("/callback?code=c&state={}", state_of(&to)),
            &[],
        )
        .await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        // The oldest made way.
        let res = get_with(&app, &format!("/callback?code=c&state={first}"), &[]).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }
}
