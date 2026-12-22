//! Health checks over HTTP for `noosphere node --health`, for Kubernetes
//! probes and load balancers: `/livez` answers while the process runs,
//! `/readyz` once the node listens on its socket and for links.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use axum::http::StatusCode;

/// The running health endpoint. Ready is false until `ready` is called.
pub struct Health {
    ready: Arc<AtomicBool>,
}

impl Health {
    /// Listens on `addr` (host:port) and serves until the process exits.
    pub async fn serve(addr: &str) -> Result<Self> {
        let ready = Arc::new(AtomicBool::new(false));
        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .with_context(|| format!("serving health checks on {addr}"))?;
        tracing::info!(addr = %listener.local_addr()?, "health checks");
        let app = router(ready.clone());
        tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, app).await {
                tracing::warn!(error = %e, "health checks stopped");
            }
        });
        Ok(Self { ready })
    }

    /// The node listens: `/readyz` answers 200 from now on.
    pub fn ready(&self) {
        self.ready.store(true, Ordering::Relaxed);
    }
}

fn router(ready: Arc<AtomicBool>) -> axum::Router {
    axum::Router::new()
        .route("/livez", axum::routing::get(|| async { "ok\n" }))
        .route(
            "/readyz",
            axum::routing::get(move || {
                let ready = ready.load(Ordering::Relaxed);
                async move {
                    if ready {
                        (StatusCode::OK, "ready\n")
                    } else {
                        (StatusCode::SERVICE_UNAVAILABLE, "starting\n")
                    }
                }
            }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn get(addr: std::net::SocketAddr, path: &str) -> u16 {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        s.write_all(
            format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes(),
        )
        .await
        .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out[9..12].parse().unwrap()
    }

    #[tokio::test]
    async fn ready_only_once_the_node_listens() {
        let ready = Arc::new(AtomicBool::new(false));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(axum::serve(listener, router(ready.clone())).into_future());
        assert_eq!(get(addr, "/livez").await, 200);
        assert_eq!(get(addr, "/readyz").await, 503);
        ready.store(true, Ordering::Relaxed);
        assert_eq!(get(addr, "/readyz").await, 200);
        assert_eq!(get(addr, "/other").await, 404);
    }
}
