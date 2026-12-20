//! `noosphere console`: serves the console page on this machine, fed by the
//! node's journal (DESIGN.md, Observability, The console).
//!
//! A separate process that reads the node on its socket, so the node gains
//! no HTTP. It binds to loopback, puts a random token in the page's
//! address, and refuses any request without the token or whose `Host` or
//! `Origin` is not its own: a loopback page is otherwise open to any site a
//! browser visits. Read-only: it answers GET and nothing else.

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
    token: String,
    /// The `Host` values this console answers to.
    hosts: Vec<String>,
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
            .and_then(|o| o.strip_prefix("http://"))
            .is_some_and(|o| o == host);
        if !ok {
            return (StatusCode::FORBIDDEN, "wrong origin").into_response();
        }
    }
    if req.method() != axum::http::Method::GET {
        return (StatusCode::METHOD_NOT_ALLOWED, "the console is read-only").into_response();
    }
    let given = req
        .uri()
        .query()
        .unwrap_or("")
        .split('&')
        .find_map(|kv| kv.strip_prefix("t="))
        .unwrap_or("");
    if !constant_eq(given.as_bytes(), c.token.as_bytes()) {
        return (
            StatusCode::UNAUTHORIZED,
            "open the address `noosphere console` printed",
        )
            .into_response();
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
    let c = Arc::new(Console {
        socket,
        token,
        hosts,
    });
    Router::new()
        .route("/", get(page))
        .route("/api/snapshot", get(snapshot))
        .route("/api/events", get(events))
        .layer(middleware::from_fn_with_state(c.clone(), guard))
        .with_state(c)
}

pub async fn run(socket: PathBuf, port: u16, open: bool) -> Result<()> {
    // Fail early, and clearly, if there is no node to read.
    let mut n = connect_anon(socket.clone()).await?;
    call(&mut n, NodeRequest::Ping).await?;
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
        let _ = std::process::Command::new("xdg-open")
            .arg(&url)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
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
}
