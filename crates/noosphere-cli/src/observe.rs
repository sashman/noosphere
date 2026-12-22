//! `noosphere observe`: receives a factory's telemetry (OTLP/HTTP in
//! protobuf or JSON, and CloudEvents) and tells the node
//! what the factory was seen working on (DESIGN.md, Pattern 7). See
//! `noosphere_client::observe` for what is read and what is kept.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use noosphere_client::observe::{
    ObserveConfig, Signal, Window, from_cloudevents, from_otlp, from_otlp_protobuf,
};
use noosphere_client::{Connection, ProjectConfig};
use noosphere_core::Recipient;
use serde_json::Value;

struct Shared {
    window: Mutex<Window>,
    roots: Vec<String>,
    token: Option<String>,
    /// On a loopback address, the `Host` values a sender may use.
    hosts: Option<Vec<String>>,
}

/// Why a request is refused, if it is, before its body is read. OTLP and
/// CloudEvents senders are programs, not browsers, so a request a web page
/// could send without asking first is refused: one carrying `Origin`, one
/// whose `Host` is not this receiver's (a page rebinding its name to this
/// address), and one whose `Content-Type` a page may send freely.
fn refuse(headers: &HeaderMap, hosts: Option<&[String]>) -> Option<(StatusCode, &'static str)> {
    if headers.contains_key(axum::http::header::ORIGIN) {
        return Some((StatusCode::FORBIDDEN, "browsers may not send here"));
    }
    if let Some(hosts) = hosts {
        let host = headers
            .get(axum::http::header::HOST)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        if !hosts.iter().any(|h| h.eq_ignore_ascii_case(host)) {
            return Some((StatusCode::FORBIDDEN, "not this receiver's address"));
        }
    }
    let kind = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    // CloudEvents' binary mode sets ce-* headers, which a page cannot send
    // without asking first, so its data may be of any type.
    let binary_event = headers.contains_key("ce-type");
    let safelisted = kind.is_empty()
        || matches!(
            kind.as_str(),
            "text/plain" | "application/x-www-form-urlencoded" | "multipart/form-data"
        );
    if safelisted && !binary_event {
        return Some((
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "send application/json or application/x-protobuf",
        ));
    }
    None
}

/// The `Host` values a sender to `addr` may use: the address itself, and
/// `localhost` on the same port.
fn loopback_hosts(addr: std::net::SocketAddr) -> Vec<String> {
    let port = addr.port();
    let mut hosts = vec![
        addr.to_string(),
        format!("localhost:{port}"),
        format!("127.0.0.1:{port}"),
        format!("[::1]:{port}"),
    ];
    hosts.dedup();
    hosts
}

impl Shared {
    /// Why a request is refused, if it is.
    fn refused(&self, headers: &HeaderMap) -> Option<axum::response::Response> {
        if !self.authorised(headers) {
            return Some((StatusCode::UNAUTHORIZED, "").into_response());
        }
        refuse(headers, self.hosts.as_deref()).map(IntoResponse::into_response)
    }

    fn authorised(&self, headers: &HeaderMap) -> bool {
        let Some(t) = &self.token else {
            return true;
        };
        let given = headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .unwrap_or_default();
        given.len() == t.len()
            && given
                .bytes()
                .zip(t.bytes())
                .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                == 0
    }

    fn take_in(&self, seen: Vec<noosphere_client::observe::Seen>) {
        if let Ok(mut w) = self.window.lock() {
            w.add(seen, &self.roots);
        }
    }
}

/// Reads a JSON body, or says why not.
fn json_body(body: &[u8]) -> Result<Value, (StatusCode, &'static str)> {
    serde_json::from_slice(body).map_err(|_| (StatusCode::BAD_REQUEST, "not JSON"))
}

/// Whether the body is protobuf, and whether it is compressed (not read).
fn encoding(headers: &HeaderMap) -> (bool, bool) {
    let h = |n| {
        headers
            .get(n)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    let compressed = !matches!(
        h(axum::http::header::CONTENT_ENCODING).as_str(),
        "" | "identity"
    );
    (
        h(axum::http::header::CONTENT_TYPE).contains("protobuf"),
        compressed,
    )
}

async fn otlp_export(
    s: Arc<Shared>,
    signal: Signal,
    headers: HeaderMap,
    body: Bytes,
) -> axum::response::Response {
    if let Some(r) = s.refused(&headers) {
        return r;
    }
    let (protobuf, compressed) = encoding(&headers);
    if compressed {
        return (
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "send OTLP uncompressed: set OTEL_EXPORTER_OTLP_COMPRESSION=none",
        )
            .into_response();
    }
    if protobuf {
        return match from_otlp_protobuf(signal, &body) {
            Ok(seen) => {
                s.take_in(seen);
                // An empty export response is zero bytes in protobuf.
                (
                    [(axum::http::header::CONTENT_TYPE, "application/x-protobuf")],
                    Vec::<u8>::new(),
                )
                    .into_response()
            }
            Err(e) => (StatusCode::BAD_REQUEST, e).into_response(),
        };
    }
    match json_body(&body) {
        Ok(v) => {
            s.take_in(from_otlp(&v));
            axum::Json(serde_json::json!({})).into_response()
        }
        Err(e) => e.into_response(),
    }
}

async fn traces(
    State(s): State<Arc<Shared>>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    otlp_export(s, Signal::Traces, headers, body).await
}

async fn logs(State(s): State<Arc<Shared>>, headers: HeaderMap, body: Bytes) -> impl IntoResponse {
    otlp_export(s, Signal::Logs, headers, body).await
}

/// Metrics carry no paths; they are accepted so exporters do not complain.
async fn metrics(State(s): State<Arc<Shared>>, headers: HeaderMap) -> impl IntoResponse {
    if let Some(r) = s.refused(&headers) {
        return r;
    }
    axum::Json(serde_json::json!({})).into_response()
}

async fn events(
    State(s): State<Arc<Shared>>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    if let Some(r) = s.refused(&headers) {
        return r;
    }
    let h = |n: &str| headers.get(n).and_then(|v| v.to_str().ok());
    let v = match h("ce-type") {
        // Binary mode: the attributes are headers and the body is the data.
        Some(t) => {
            let data = serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null);
            serde_json::json!({"type": t, "source": h("ce-source"), "data": data})
        }
        None => match json_body(&body) {
            Ok(v) => v,
            Err(e) => return e.into_response(),
        },
    };
    s.take_in(from_cloudevents(&v));
    StatusCode::ACCEPTED.into_response()
}

/// Hands the node what the window holds, if anything is new.
async fn flush(project: &ProjectConfig, cfg: &ObserveConfig, shared: &Shared) {
    let default_repo = cfg.repo.clone().or_else(|| project.repo.clone());
    let taken = match shared.window.lock() {
        Ok(mut w) => w.take(
            default_repo.as_deref(),
            cfg.max_paths,
            noosphere_client::now_ms(),
        ),
        Err(_) => None,
    };
    let Some(observations) = taken else {
        return;
    };
    let mut conn = match Connection::open(project).await {
        Ok(c) => c,
        Err(e) => {
            eprintln!(
                "noosphere observe: the node cannot be reached, so what was seen is dropped: {e}"
            );
            return;
        }
    };
    if let Err(e) = conn.join(project).await {
        eprintln!("noosphere observe: joining: {e}");
        return;
    }
    for o in observations {
        let r = if cfg.share {
            conn.publish(Recipient::Mesh, &o, vec![], None)
                .await
                .map(|(id, n)| format!("{id}, reaching {n}"))
        } else {
            conn.observe(&o).await.map(|id| id.to_string())
        };
        match r {
            Ok(id) => eprintln!(
                "noosphere observe: {} ({}): {id}",
                o.summary,
                o.repo.as_deref().unwrap_or("no repo")
            ),
            Err(e) => eprintln!("noosphere observe: handing over an observation: {e}"),
        }
    }
}

pub async fn run(file: PathBuf, project: ProjectConfig) -> Result<()> {
    let mut cfg = project.observe.clone().unwrap_or_default();
    if cfg.roots.is_empty()
        && let Some(dir) = file.parent()
    {
        let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        cfg.roots.push(dir.to_string_lossy().into_owned());
    }
    let addr: std::net::SocketAddr = cfg
        .listen
        .parse()
        .with_context(|| format!("observe.listen `{}` is not host:port", cfg.listen))?;
    let token = std::env::var(&cfg.token_env)
        .ok()
        .filter(|t| !t.trim().is_empty());
    if !addr.ip().is_loopback() && token.is_none() {
        bail!(
            "{addr} is not a loopback address: set ${} so only senders holding the token are read",
            cfg.token_env
        );
    }
    let shared = Arc::new(Shared {
        window: Mutex::new(Window::default()),
        roots: cfg.roots.clone(),
        token,
        hosts: addr.ip().is_loopback().then(|| loopback_hosts(addr)),
    });
    let app = axum::Router::new()
        .route("/v1/traces", axum::routing::post(traces))
        .route("/v1/logs", axum::routing::post(logs))
        .route("/v1/metrics", axum::routing::post(metrics))
        .route("/events", axum::routing::post(events))
        .with_state(shared.clone());
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("listening on {addr}"))?;
    eprintln!(
        "noosphere observe: OTLP/HTTP on http://{addr}/v1/traces and /v1/logs, CloudEvents on http://{addr}/events; telling the node every {} min as `{}`",
        cfg.every_minutes, project.participant
    );
    let server = axum::serve(listener, app);
    let ticker = {
        let shared = shared.clone();
        let project = project.clone();
        let cfg = cfg.clone();
        async move {
            let every = std::time::Duration::from_secs(u64::from(cfg.every_minutes.max(1)) * 60);
            let mut t = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
            loop {
                t.tick().await;
                flush(&project, &cfg, &shared).await;
            }
        }
    };
    let stop = crate::stopped()?;
    tokio::select! {
        r = server => r?,
        () = ticker => {}
        () = stop => {}
    }
    // What was seen since the last tick is not lost on the way out.
    flush(&project, &cfg, &shared).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn what_a_web_page_could_send_is_refused() {
        let hosts = loopback_hosts("127.0.0.1:4318".parse().unwrap());
        let hosts = Some(hosts.as_slice());
        let code = |h: &[(&'static str, &str)]| refuse(&headers(h), hosts).map(|r| r.0);
        let json = ("content-type", "application/json");
        assert_eq!(code(&[("host", "127.0.0.1:4318"), json]), None);
        assert_eq!(
            code(&[
                ("host", "localhost:4318"),
                ("content-type", "application/x-protobuf")
            ]),
            None
        );
        assert_eq!(
            code(&[
                ("host", "127.0.0.1:4318"),
                (
                    "content-type",
                    "application/cloudevents+json; charset=utf-8"
                )
            ]),
            None
        );
        // Binary-mode CloudEvents: a ce-* header a page cannot send freely.
        assert_eq!(
            code(&[
                ("host", "127.0.0.1:4318"),
                ("ce-type", "x"),
                ("content-type", "text/plain")
            ]),
            None
        );
        assert_eq!(
            code(&[("host", "127.0.0.1:4318"), ("content-type", "text/plain")]),
            Some(StatusCode::UNSUPPORTED_MEDIA_TYPE)
        );
        assert_eq!(
            code(&[("host", "127.0.0.1:4318")]),
            Some(StatusCode::UNSUPPORTED_MEDIA_TYPE)
        );
        assert_eq!(
            code(&[
                ("host", "127.0.0.1:4318"),
                ("origin", "https://evil.example"),
                json
            ]),
            Some(StatusCode::FORBIDDEN)
        );
        assert_eq!(
            code(&[("host", "attacker.example:4318"), json]),
            Some(StatusCode::FORBIDDEN)
        );
        // Off loopback, behind a token, any Host will do.
        assert_eq!(
            refuse(&headers(&[("host", "observe.example"), json]), None),
            None
        );
    }
}
