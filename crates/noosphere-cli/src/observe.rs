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
}

impl Shared {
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
    if !s.authorised(&headers) {
        return (StatusCode::UNAUTHORIZED, "").into_response();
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
    if !s.authorised(&headers) {
        return (StatusCode::UNAUTHORIZED, "").into_response();
    }
    axum::Json(serde_json::json!({})).into_response()
}

async fn events(
    State(s): State<Arc<Shared>>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    if !s.authorised(&headers) {
        return (StatusCode::UNAUTHORIZED, "").into_response();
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
