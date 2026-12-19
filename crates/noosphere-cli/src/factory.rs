//! What every work-queue adapter process shares, whatever its factory:
//! `noosphere rig` (OpenRig), `noosphere beads` (Beads), and the hosted
//! factories, `noosphere github` and `noosphere linear`.
//!
//! It runs beside the factory and speaks for it, in two directions:
//!
//! - **Work to the mesh.** Each event the adapter reads (followed from a
//!   feed, or polled) goes through [`queue::process`]: new work is raised
//!   with the factory's ambassador and held or annotated. When the
//!   factory's block has no time limit of its own, the hold is ended here
//!   once it runs out.
//! - **The mesh to the factory.** It watches what is held for the
//!   participant, without collecting it, and hands the ambassador each
//!   message the way the factory hands out work, which wakes it. The
//!   ambassador collects and answers with its Noosphere tools. A hosted
//!   factory has no ambassador: there the driver collects each message and
//!   the adapter posts it where the work's people read, on the work it
//!   answers.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use noosphere_client::queue::{self, OnNewWork, Outcome, WorkQueue};
use noosphere_client::{Connection, ProjectConfig, format};
use noosphere_transport::protocol::Delivered;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Mutex;

/// How long a message stays uncollected before the ambassador is told
/// about it. A reply the ambassador is already waiting for is collected
/// sooner.
const GRACE: Duration = Duration::from_secs(10);

/// What the adapter remembers between runs, in `.noosphere/` next to
/// `.noosphere.json`.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// The last event read from a feed, so a restart picks up where it
    /// stopped.
    pub last_event: Option<u64>,
    /// Pieces of work already raised with the ambassador, by key.
    pub work: BTreeMap<String, String>,
    /// Mesh messages already handed to the ambassador.
    pub raised: BTreeSet<String>,
    /// Holds the adapter must end itself, by handle, with when they began.
    pub held: BTreeMap<String, u64>,
}

/// One factory and what the adapter knows about it.
pub struct Factory<Q> {
    pub queue: Q,
    pub project: ProjectConfig,
    pub dir: PathBuf,
    /// What happens to new work, from the factory's section of the config.
    pub on_new: OnNewWork,
    pub state: Mutex<State>,
}

impl<Q: WorkQueue> Factory<Q> {
    pub fn new(queue: Q, project: ProjectConfig, dir: PathBuf, on_new: OnNewWork) -> Self {
        let file = state_file(&dir, queue.system());
        let state = std::fs::read_to_string(file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Self {
            queue,
            project,
            dir,
            on_new,
            state: Mutex::new(state),
        }
    }

    fn log(&self, text: impl std::fmt::Display) {
        eprintln!("noosphere {}: {text}", self.queue.system());
    }

    pub async fn save(&self) {
        let st = self.state.lock().await;
        let path = state_file(&self.dir, self.queue.system());
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(text) = serde_json::to_string_pretty(&*st) {
            let _ = std::fs::write(&path, text);
        }
    }

    /// Raises one of the factory's events if it starts new work.
    pub async fn on_event(&self, ev: &Value) {
        let known = self.state.lock().await.work.clone();
        let id = ["qitemId", "id", "task_id", "delivery"]
            .iter()
            .find_map(|k| ev[*k].as_str())
            .unwrap_or("an event");
        match queue::process(&self.queue, self.on_new, &known, ev).await {
            Ok(Outcome::Ignored) => {}
            Ok(Outcome::Inside(why)) => self.log(format!("{why}; observed")),
            Ok(Outcome::Released { handle, why }) => {
                self.log(format!("{why}: released {handle}"));
                self.state.lock().await.held.remove(&handle);
                self.save().await;
            }
            Ok(Outcome::More { key, handle }) => self.log(format!(
                "{id} is more of {key} (raised as {handle}); observed"
            )),
            Ok(Outcome::Raised {
                key,
                handle,
                kept,
                failed,
            }) => {
                let mut st = self.state.lock().await;
                match (kept, &failed) {
                    (OnNewWork::Hold, None) => {
                        self.log(format!("{id} starts {key}: held on {handle}"));
                        if self.queue.backstop().is_some() {
                            st.held.insert(handle.clone(), noosphere_client::now_ms());
                        }
                    }
                    (OnNewWork::Annotate, None) => {
                        self.log(format!("{id} starts {key}: noted, raised as {handle}"))
                    }
                    (_, Some(e)) => self.log(format!(
                        "{id} starts {key}: raised as {handle}, but not {}: {e}",
                        if kept == OnNewWork::Hold {
                            "held"
                        } else {
                            "noted"
                        }
                    )),
                }
                st.work.insert(key, handle);
                drop(st);
                self.save().await;
            }
            Err(e) => self.log(format!("could not raise {id}: {e}")),
        }
    }

    /// For a queue without a feed: asks it for new events every `every`.
    pub async fn poll(&self, every: Duration) -> Result<()> {
        loop {
            match self.queue.ready().await {
                Ok(events) => {
                    for ev in &events {
                        self.on_event(ev).await;
                    }
                }
                Err(e) => self.log(format!("reading the queue: {e}")),
            }
            tokio::time::sleep(every).await;
        }
    }

    /// Ends holds that ran out, for a factory whose block does not.
    pub async fn backstop(&self) -> Result<()> {
        let Some(limit) = self.queue.backstop() else {
            return std::future::pending().await;
        };
        let limit_ms = limit.as_millis() as u64;
        loop {
            let now = noosphere_client::now_ms();
            let due: Vec<String> = self
                .state
                .lock()
                .await
                .held
                .iter()
                .filter(|(_, since)| now.saturating_sub(**since) >= limit_ms)
                .map(|(h, _)| h.clone())
                .collect();
            for handle in due {
                match self
                    .queue
                    .release(&handle, "Noosphere: the hold ran out")
                    .await
                {
                    Ok(()) => {
                        self.log(format!("hold on {handle} ran out; released"));
                        self.state.lock().await.held.remove(&handle);
                        self.save().await;
                    }
                    Err(e) => self.log(format!("could not release {handle}: {e}")),
                }
            }
            tokio::time::sleep(Duration::from_secs(20).min(limit)).await;
        }
    }

    /// The handle of announced work that a message answers, if any.
    async fn answers(&self, d: &Delivered) -> Option<String> {
        let e = &d.envelope;
        let mut ids: Vec<String> = e.in_reply_to.iter().map(ToString::to_string).collect();
        if let Some(about) = e.body["about"].as_array() {
            ids.extend(about.iter().filter_map(|v| v.as_str().map(str::to_owned)));
        }
        let st = self.state.lock().await;
        ids.into_iter().find(|id| st.work.values().any(|h| h == id))
    }

    /// Hands the factory each message held for the participant.
    pub async fn mesh_to_factory(&self, conn: Connection) -> Result<()> {
        if self.queue.collects() {
            self.collect_to_factory(conn).await
        } else {
            self.peek_to_factory(conn).await
        }
    }

    async fn rejoin(&self, conn: &mut Connection, e: impl std::fmt::Display) {
        self.log(format!("node: {e}; joining again"));
        tokio::time::sleep(Duration::from_secs(3)).await;
        if let Ok(mut c) = Connection::open(&self.project).await
            && c.join(&self.project).await.is_ok()
        {
            *conn = c;
        }
    }

    /// For a factory with no ambassador: collects each message and has the
    /// adapter post it.
    async fn collect_to_factory(&self, mut conn: Connection) -> Result<()> {
        loop {
            let items = match conn.inbox(25_000, None).await {
                Ok(items) => items,
                Err(e) => {
                    self.rejoin(&mut conn, e).await;
                    continue;
                }
            };
            for d in items {
                let id = d.envelope.id.to_string();
                let about = self.answers(&d).await;
                let body = noosphere_client::hosted::for_people(&d);
                let summary = format::gist(&d.envelope);
                match self.queue.tell(about.as_deref(), &summary, &body).await {
                    Ok(place) => self.log(format!("{id} from the mesh -> {place}")),
                    Err(e) => self.log(format!(
                        "{id} from {} ({summary}) not posted: {e}",
                        d.envelope.from
                    )),
                }
            }
        }
    }

    /// For a factory with an ambassador: leaves each message for it to
    /// collect, and wakes it with an item.
    async fn peek_to_factory(&self, mut conn: Connection) -> Result<()> {
        let mut first_seen: HashMap<String, tokio::time::Instant> = HashMap::new();
        loop {
            let items = match conn.peek(25_000).await {
                Ok(items) => items,
                Err(e) => {
                    self.rejoin(&mut conn, e).await;
                    continue;
                }
            };
            let now = tokio::time::Instant::now();
            let present: BTreeSet<String> =
                items.iter().map(|d| d.envelope.id.to_string()).collect();
            first_seen.retain(|id, _| present.contains(id));
            let mut due = Vec::new();
            {
                let st = self.state.lock().await;
                for d in &items {
                    let id = d.envelope.id.to_string();
                    if st.raised.contains(&id) {
                        continue;
                    }
                    let seen = *first_seen.entry(id).or_insert(now);
                    if now.duration_since(seen) >= GRACE {
                        due.push(d.clone());
                    }
                }
            }
            for d in due {
                let id = d.envelope.id.to_string();
                let (summary, body) = message_for_ambassador(&d);
                let about = self.answers(&d).await;
                match self.queue.tell(about.as_deref(), &summary, &body).await {
                    Ok(item) => {
                        self.log(format!("{id} from the mesh -> {item}"));
                        self.state.lock().await.raised.insert(id);
                        self.save().await;
                    }
                    Err(e) => self.log(format!("could not raise {id}: {e}")),
                }
            }
            // Peeking returns at once while anything is uncollected.
            if !items.is_empty() {
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    }
}

fn state_file(dir: &std::path::Path, system: &str) -> PathBuf {
    dir.join(".noosphere").join(format!("{system}-state.json"))
}

/// The one-line summary and the body of the item that tells the
/// ambassador about a message.
fn message_for_ambassador(d: &Delivered) -> (String, String) {
    let e = &d.envelope;
    let body = format!(
        "# From the mesh: {} from {}\n\n{}\n\
         Collect it with noosphere_inbox (it may already be collected, if you were waiting for it), \
         judge it as the factory's ambassador, and answer the sender with the Noosphere tools if it \
         needs an answer.",
        e.category,
        e.from,
        format::for_session(std::slice::from_ref(d)),
    );
    let summary = format!(
        "From the mesh: {} from {}: {}",
        e.category,
        e.from,
        format::gist(e)
    );
    (summary, body)
}
