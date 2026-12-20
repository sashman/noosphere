//! `noosphere github`, `noosphere linear` and `noosphere devin`: speak for
//! a hosted factory (DESIGN.md, Patterns 4, 2 and 3). The first two receive
//! their factory's webhooks and check their signatures; Devin has none and
//! is polled. Each passes what it sees to the shared driver (`factory`),
//! which announces new work and posts what comes back. See
//! `noosphere_client::github`, `linear` and `devin` for how each reads its
//! factory.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use noosphere_client::github::GithubQueue;
use noosphere_client::hosted::{Mesh, secret_from_env};
use noosphere_client::linear::LinearQueue;
use noosphere_client::queue::{OnNewWork, WorkQueue};
use noosphere_client::{Connection, ProjectConfig};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::ambassador::AgentJudge;
use crate::factory::Factory;

/// Which factory's deliveries a receiver checks.
#[derive(Clone, Copy)]
enum Kind {
    Github,
    Linear,
}

struct Receiver {
    kind: Kind,
    secret: String,
    tx: mpsc::UnboundedSender<Value>,
    /// Delivery ids already passed on, so a redelivery is not read twice.
    seen: Mutex<VecDeque<String>>,
}

impl Receiver {
    /// Checks a delivery and says which event it is: `{"event", "delivery",
    /// "payload"}`.
    fn check(&self, headers: &HeaderMap, body: &[u8]) -> Result<Value, StatusCode> {
        let h = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
        let (ok, event, delivery) = match self.kind {
            Kind::Github => (
                noosphere_client::github::verify(
                    &self.secret,
                    body,
                    h("x-hub-signature-256").unwrap_or_default(),
                ),
                h("x-github-event").map(str::to_owned),
                h("x-github-delivery").map(str::to_owned),
            ),
            Kind::Linear => (
                noosphere_client::linear::verify(
                    &self.secret,
                    body,
                    h("linear-signature").unwrap_or_default(),
                    noosphere_client::now_ms(),
                ),
                h("linear-event").map(str::to_owned),
                h("linear-delivery").map(str::to_owned),
            ),
        };
        if !ok {
            return Err(StatusCode::UNAUTHORIZED);
        }
        let payload: Value = serde_json::from_slice(body).map_err(|_| StatusCode::BAD_REQUEST)?;
        let event = event
            .or_else(|| payload["type"].as_str().map(str::to_owned))
            .unwrap_or_default();
        Ok(json!({ "event": event, "delivery": delivery, "payload": payload }))
    }

    fn first_time(&self, delivery: Option<&str>) -> bool {
        let Some(d) = delivery else {
            return true;
        };
        let Ok(mut seen) = self.seen.lock() else {
            return true;
        };
        if seen.iter().any(|s| s == d) {
            return false;
        }
        seen.push_back(d.to_owned());
        if seen.len() > 1000 {
            seen.pop_front();
        }
        true
    }
}

/// Answers at once, as both hosts ask, and reads the delivery afterwards.
async fn deliver(
    State(r): State<Arc<Receiver>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> StatusCode {
    match r.check(&headers, &body) {
        Ok(ev) => {
            if r.first_time(ev["delivery"].as_str()) {
                let _ = r.tx.send(ev);
            }
            StatusCode::OK
        }
        Err(code) => {
            eprintln!("noosphere: refused a delivery: {code}");
            code
        }
    }
}

async fn serve(
    kind: Kind,
    listen: &str,
    secret: String,
) -> Result<(
    impl Future<Output = Result<()>> + use<>,
    mpsc::UnboundedReceiver<Value>,
)> {
    let (tx, rx) = mpsc::unbounded_channel();
    let r = Arc::new(Receiver {
        kind,
        secret,
        tx,
        seen: Mutex::new(VecDeque::new()),
    });
    let app = axum::Router::new()
        .route(
            "/",
            axum::routing::post(deliver).get(|| async { "noosphere\n" }),
        )
        .with_state(r);
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .with_context(|| format!("listening on {listen}"))?;
    let addr = listener.local_addr()?;
    eprintln!("noosphere: receiving webhooks at http://{addr}/");
    let server = async move {
        axum::serve(listener, app)
            .await
            .context("the webhook receiver stopped")
    };
    Ok((server, rx))
}

/// Opens the two connections a hosted adapter needs: one it announces on,
/// one the driver collects on.
async fn connections(project: &ProjectConfig) -> Result<(Connection, Connection)> {
    let mut collect = Connection::open(project).await?;
    let resolved = collect.join(project).await?;
    if !resolved.config.participate {
        bail!("`{}` has not opted in to the mesh", project.participant);
    }
    let mut announce = Connection::open(project).await?;
    announce.join(project).await?;
    Ok((collect, announce))
}

/// The judge for a project with a `judge` section, announced on stderr.
fn judge_for(system: &str, project: &ProjectConfig, dir: &Path) -> Option<Arc<AgentJudge>> {
    let Some(j) = &project.judge else {
        eprintln!(
            "noosphere {system}: other factories' intents and asks are not judged (add a \"judge\" section to judge them)"
        );
        return None;
    };
    let cfg = project.ambassador.clone();
    eprintln!(
        "noosphere {system}: judging other factories' intents and asks with {} ({}){}",
        cfg.command(),
        cfg.model().unwrap_or(match cfg.engine {
            noosphere_client::Engine::Claude => "sonnet",
            noosphere_client::Engine::Codex => "its default model",
        }),
        j.root
            .as_ref()
            .map(|r| format!(", reading {}", r.display()))
            .unwrap_or_default()
    );
    Some(Arc::new(AgentJudge {
        cfg,
        root: j.root.clone().unwrap_or_else(|| dir.to_path_buf()),
    }))
}

/// Judges at the front door if there is a judge; otherwise never returns.
async fn judging<Q: WorkQueue>(f: &Factory<Q>, judge: Option<Arc<AgentJudge>>) -> Result<()> {
    match judge {
        Some(j) => f.judge_to_factory(j).await,
        None => std::future::pending().await,
    }
}

async fn drive<Q: WorkQueue>(
    f: Factory<Q>,
    conn: Connection,
    server: impl Future<Output = Result<()>>,
    mut rx: mpsc::UnboundedReceiver<Value>,
) -> Result<()> {
    let judge = judge_for(f.queue.system(), &f.project, &f.dir);
    let read = async {
        while let Some(ev) = rx.recv().await {
            f.on_event(&ev).await;
        }
        Ok(())
    };
    tokio::select! {
        r = server => r,
        r = read => r,
        r = f.mesh_to_factory(conn) => r,
        r = f.backstop() => r,
        r = judging(&f, judge) => r,
        () = crate::stopped()? => Ok(()),
    }
}

fn dir_of(file: &Path) -> PathBuf {
    file.parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn treatment(on: OnNewWork, minutes: u32) -> String {
    match on {
        OnNewWork::Annotate => "annotated".into(),
        OnNewWork::Hold => format!("held for at most {minutes} minutes"),
    }
}

pub async fn github(file: PathBuf, project: ProjectConfig) -> Result<()> {
    let Some(cfg) = project.github.clone() else {
        bail!(
            "{} has no \"github\" section: it needs at least {{}} and the webhook secret in $NOOSPHERE_GITHUB_WEBHOOK_SECRET",
            file.display()
        );
    };
    noosphere_client::set_harness("github");
    let secret = secret_from_env(&cfg.secret_env).map_err(anyhow::Error::msg)?;
    let (collect, announce) = connections(&project).await?;
    let (server, rx) = serve(Kind::Github, &cfg.listen, secret).await?;
    let dir = dir_of(&file);
    let on_new = cfg.on_new_work;
    eprintln!(
        "noosphere github: {} speaks for the repositories that send it webhooks; new work {}",
        project.participant,
        treatment(on_new, cfg.hold_minutes)
    );
    let mesh = Mesh::new(announce, project.repo.clone());
    let f = Factory::new(GithubQueue::new(cfg, mesh, &dir), project, dir, on_new);
    drive(f, collect, server, rx).await
}

pub async fn devin(file: PathBuf, project: ProjectConfig) -> Result<()> {
    let Some(cfg) = project.devin.clone() else {
        bail!(
            "{} has no \"devin\" section: it needs at least {{}}, a service user's key in $NOOSPHERE_DEVIN_TOKEN and the organization in devin.org or $NOOSPHERE_DEVIN_ORG",
            file.display()
        );
    };
    noosphere_client::set_harness("devin");
    secret_from_env(&cfg.token_env).map_err(anyhow::Error::msg)?;
    let (collect, announce) = connections(&project).await?;
    let dir = dir_of(&file);
    let on_new = cfg.on_new_work;
    let every = std::time::Duration::from_secs(u64::from(cfg.poll_secs.max(15)));
    let mesh = Mesh::new(announce, project.repo.clone());
    let queue = noosphere_client::devin::DevinQueue::new(cfg, mesh, &dir);
    let org = queue.org().map_err(anyhow::Error::msg)?;
    eprintln!(
        "noosphere devin: {} speaks for Devin organization {org}, polling every {}s; new sessions are announced, not held",
        project.participant,
        every.as_secs()
    );
    let f = Factory::new(queue, project, dir, on_new);
    let judge = judge_for("devin", &f.project, &f.dir);
    tokio::select! {
        r = f.poll(every) => r,
        r = f.mesh_to_factory(collect) => r,
        r = judging(&f, judge) => r,
        () = crate::stopped()? => Ok(()),
    }
}

pub async fn linear(file: PathBuf, project: ProjectConfig) -> Result<()> {
    let Some(cfg) = project.linear.clone() else {
        bail!(
            "{} has no \"linear\" section: it needs at least {{}}, the token in $NOOSPHERE_LINEAR_TOKEN and the webhook secret in $NOOSPHERE_LINEAR_WEBHOOK_SECRET",
            file.display()
        );
    };
    noosphere_client::set_harness("linear");
    let secret = secret_from_env(&cfg.secret_env).map_err(anyhow::Error::msg)?;
    secret_from_env(&cfg.token_env).map_err(anyhow::Error::msg)?;
    let (collect, announce) = connections(&project).await?;
    let (server, rx) = serve(Kind::Linear, &cfg.listen, secret).await?;
    let dir = dir_of(&file);
    let on_new = cfg.on_new_work;
    eprintln!(
        "noosphere linear: {} speaks for the Linear workspace that sends it webhooks; new work {}",
        project.participant,
        treatment(on_new, cfg.hold_minutes)
    );
    let mesh = Mesh::new(announce, project.repo.clone());
    let f = Factory::new(LinearQueue::new(cfg, mesh, &dir), project, dir, on_new);
    drive(f, collect, server, rx).await
}
