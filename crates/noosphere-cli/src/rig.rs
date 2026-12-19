//! `noosphere rig`: the adapter that lets an OpenRig rig take part in the
//! mesh as one participant (DESIGN.md, "Factories of many agents: OpenRig").
//!
//! It runs beside the OpenRig daemon and does two things for the rig's
//! ambassador seat, writing to the rig's queue as that seat:
//!
//! - **Work to the mesh.** It reads the daemon's event feed. When a work item
//!   starts a piece of work the rig has not announced (a new ticket, mission
//!   or slice, or work arriving from outside the rig), it gives the
//!   ambassador seat a work item asking it to tell the mesh, and parks the
//!   new work on that item. Closing it releases the work; so does the hold
//!   running out. Handoffs inside work already announced are left alone.
//! - **The mesh to the rig.** It watches what is held for the participant,
//!   without collecting it, and gives the ambassador seat a work item for
//!   each message, which wakes the seat. The seat collects and answers with
//!   its Noosphere tools.
//!
//! The event feed stays out of every agent's context: the seat sees only the
//! items this process makes.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use noosphere_client::openrig::{self, NewItem, RigQueue};
use noosphere_client::queue::{self, OnNewWork, Outcome};
use noosphere_client::{Connection, ProjectConfig, format};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;

/// How long a message stays uncollected before the seat is told about it.
/// A reply the seat is already waiting for is collected sooner.
const GRACE: Duration = Duration::from_secs(10);

/// What the adapter remembers between runs, next to `.noosphere.json`.
#[derive(Debug, Default, Serialize, Deserialize)]
struct State {
    /// The last event read, so a restart picks up where it stopped.
    last_event: Option<u64>,
    /// Pieces of work already raised with the ambassador seat, by key.
    work: BTreeMap<String, String>,
    /// Mesh messages already raised.
    raised: BTreeSet<String>,
}

struct Rig {
    queue: RigQueue,
    project: ProjectConfig,
    dir: PathBuf,
    state: Mutex<State>,
}

impl Rig {
    fn state_file(&self) -> PathBuf {
        self.dir.join(".noosphere").join("openrig-state.json")
    }

    fn note_dir(&self, kind: &str) -> Result<PathBuf> {
        let d = self.dir.join(".noosphere").join(kind);
        std::fs::create_dir_all(&d).with_context(|| format!("creating {}", d.display()))?;
        Ok(d)
    }

    async fn save(&self) {
        let st = self.state.lock().await;
        let path = self.state_file();
        if let Ok(text) = serde_json::to_string_pretty(&*st) {
            let _ = std::fs::write(&path, text);
        }
    }
}

pub async fn run(file: PathBuf, project: ProjectConfig) -> Result<()> {
    let Some(cfg) = project.openrig.clone() else {
        bail!(
            "{} has no \"openrig\" section: it needs at least \"rig\" and \"seat\"",
            file.display()
        );
    };
    noosphere_client::set_harness("openrig");
    let dir = file
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut conn = Connection::open(&project).await?;
    let resolved = conn.join(&project).await?;
    if !resolved.config.participate {
        bail!("`{}` has not opted in to the mesh", project.participant);
    }
    let state = std::fs::read_to_string(dir.join(".noosphere").join("openrig-state.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let rig = Arc::new(Rig {
        queue: RigQueue {
            cfg,
            notes: dir.join(".noosphere").join("work"),
        },
        project,
        dir,
        state: Mutex::new(state),
    });
    eprintln!(
        "noosphere rig: {} speaks for rig {} through {}{}",
        rig.project.participant,
        rig.queue.cfg.rig,
        rig.queue.cfg.seat,
        rig.queue
            .cfg
            .human
            .as_deref()
            .map(|h| format!(", sends approved on {h}"))
            .unwrap_or_default()
    );
    let mesh = tokio::spawn(mesh_to_rig(rig.clone(), conn));
    let events = tokio::spawn(work_to_mesh(rig.clone()));
    tokio::select! {
        r = mesh => r?,
        r = events => r?,
        () = crate::stopped()? => Ok(()),
    }
}

/// Tells the ambassador seat about each message held for the rig.
async fn mesh_to_rig(rig: Arc<Rig>, mut conn: Connection) -> Result<()> {
    let mut first_seen: HashMap<String, tokio::time::Instant> = HashMap::new();
    loop {
        let items = match conn.peek(25_000).await {
            Ok(items) => items,
            Err(e) => {
                eprintln!("noosphere rig: node: {e}; joining again");
                tokio::time::sleep(Duration::from_secs(3)).await;
                if let Ok(mut c) = Connection::open(&rig.project).await
                    && c.join(&rig.project).await.is_ok()
                {
                    conn = c;
                }
                continue;
            }
        };
        let now = tokio::time::Instant::now();
        let present: BTreeSet<String> = items.iter().map(|d| d.envelope.id.to_string()).collect();
        first_seen.retain(|id, _| present.contains(id));
        let mut due = Vec::new();
        {
            let st = rig.state.lock().await;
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
            match raise_message(&rig, &d).await {
                Ok(item) => {
                    eprintln!("noosphere rig: {id} from the mesh -> {item}");
                    rig.state.lock().await.raised.insert(id);
                    rig.save().await;
                }
                Err(e) => eprintln!("noosphere rig: could not raise {id}: {e}"),
            }
        }
        // Peeking returns at once while anything is uncollected.
        if !items.is_empty() {
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
}

async fn raise_message(rig: &Rig, d: &noosphere_transport::protocol::Delivered) -> Result<String> {
    let e = &d.envelope;
    let item = openrig::new_item_id("mesh");
    let file = rig.note_dir("inbox")?.join(format!("{item}.md"));
    let text = format!(
        "# From the mesh: {} from {}\n\n{}\n\
         Collect it with noosphere_inbox (it may already be collected, if you were waiting for it), \
         judge it as the rig's ambassador, and answer the sender with the Noosphere tools if it needs \
         an answer. If it concerns work in the rig, pass it to the seat that owns that work with \
         `rig queue create`, or park that work on the human seat if a person must decide. \
         Then close this item with a one-line resolution.\n",
        e.category,
        e.from,
        format::for_session(std::slice::from_ref(d)),
    );
    std::fs::write(&file, text)?;
    let summary = format!(
        "From the mesh: {} from {}: {}",
        e.category,
        e.from,
        format::gist(e)
    );
    let summary: String = summary.chars().take(200).collect();
    openrig::create(
        &rig.queue.cfg.seat,
        &item,
        &NewItem {
            source: Some(&rig.queue.cfg.source()),
            destination: &rig.queue.cfg.seat,
            summary: &summary,
            body_file: &file,
            evidence_ref: None,
            tags: "noosphere,mesh",
        },
    )
    .await
    .map_err(anyhow::Error::msg)?;
    Ok(item)
}

/// Reads the daemon's events and raises each new piece of work.
async fn work_to_mesh(rig: Arc<Rig>) -> Result<()> {
    let addr = daemon_addr()?;
    loop {
        let last = rig.state.lock().await.last_event;
        if let Err(e) = follow_events(&rig, &addr, last).await {
            eprintln!("noosphere rig: event feed at {addr}: {e}; reconnecting");
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

/// The daemon's address: `$OPENRIG_URL`, else the port in
/// `$OPENRIG_HOME/daemon.json`, else `127.0.0.1:7433`.
fn daemon_addr() -> Result<String> {
    if let Ok(url) = std::env::var("OPENRIG_URL") {
        let rest = url
            .strip_prefix("http://")
            .context("OPENRIG_URL must be an http:// address")?;
        return Ok(rest.trim_end_matches('/').to_owned());
    }
    let home = std::env::var_os("OPENRIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".openrig")))
        .context("no OPENRIG_HOME or HOME")?;
    let d: Value = std::fs::read_to_string(home.join("daemon.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    let host = d["host"].as_str().unwrap_or("127.0.0.1");
    let port = d["port"].as_u64().unwrap_or(7433);
    Ok(format!("{host}:{port}"))
}

async fn follow_events(rig: &Rig, addr: &str, last: Option<u64>) -> Result<()> {
    let mut stream = tokio::net::TcpStream::connect(addr).await?;
    let resume = last
        .map(|n| format!("Last-Event-ID: {n}\r\n"))
        .unwrap_or_default();
    stream
        .write_all(
            format!(
                "GET /api/events?replay=0 HTTP/1.1\r\nHost: {addr}\r\nAccept: text/event-stream\r\n{resume}\r\n"
            )
            .as_bytes(),
        )
        .await?;
    let mut reader = BufReader::new(stream);
    let chunked = read_headers(&mut reader).await?;
    let mut sse = Sse::default();
    let mut body = Body::new(reader, chunked);
    eprintln!("noosphere rig: reading events from {addr}");
    while let Some(text) = body.next().await? {
        for (id, data) in sse.feed(&text) {
            if let Ok(ev) = serde_json::from_str::<Value>(&data) {
                on_event(rig, &ev).await;
            }
            if let Some(id) = id {
                rig.state.lock().await.last_event = Some(id);
            }
        }
    }
    rig.save().await;
    bail!("the daemon closed the feed")
}

/// Reads the response head; true if the body is chunked.
async fn read_headers<R: AsyncRead + Unpin>(r: &mut BufReader<R>) -> Result<bool> {
    let mut line = String::new();
    r.read_line(&mut line).await?;
    if !line.contains(" 200") {
        bail!("unexpected response: {}", line.trim());
    }
    let mut chunked = false;
    loop {
        line.clear();
        if r.read_line(&mut line).await? == 0 {
            bail!("the daemon closed the connection");
        }
        let l = line.trim();
        if l.is_empty() {
            return Ok(chunked);
        }
        if l.to_ascii_lowercase()
            .starts_with("transfer-encoding: chunked")
        {
            chunked = true;
        }
    }
}

/// An HTTP body, chunked or not, read as text as it arrives.
struct Body<R> {
    r: BufReader<R>,
    chunked: bool,
}

impl<R: AsyncRead + Unpin> Body<R> {
    fn new(r: BufReader<R>, chunked: bool) -> Self {
        Self { r, chunked }
    }

    async fn next(&mut self) -> Result<Option<String>> {
        if !self.chunked {
            let mut buf = vec![0; 8192];
            let n = self.r.read(&mut buf).await?;
            return Ok((n > 0).then(|| String::from_utf8_lossy(&buf[..n]).into_owned()));
        }
        let mut size = String::new();
        if self.r.read_line(&mut size).await? == 0 {
            return Ok(None);
        }
        let n = usize::from_str_radix(size.trim().split(';').next().unwrap_or("0"), 16)
            .context("bad chunk size")?;
        if n == 0 {
            return Ok(None);
        }
        let mut buf = vec![0; n + 2];
        self.r.read_exact(&mut buf).await?;
        buf.truncate(n);
        Ok(Some(String::from_utf8_lossy(&buf).into_owned()))
    }
}

/// Server-sent events, split from text that may arrive in any pieces.
#[derive(Default)]
struct Sse {
    pending: String,
    data: String,
    id: Option<u64>,
}

impl Sse {
    /// Takes more text; returns each event completed, with its id.
    fn feed(&mut self, text: &str) -> Vec<(Option<u64>, String)> {
        self.pending.push_str(text);
        let mut out = Vec::new();
        while let Some(i) = self.pending.find('\n') {
            let line: String = self.pending.drain(..=i).collect();
            let line = line.trim_end_matches(['\n', '\r']);
            if line.is_empty() {
                if !self.data.is_empty() {
                    out.push((self.id.take(), std::mem::take(&mut self.data)));
                }
            } else if let Some(d) = line.strip_prefix("data:") {
                if !self.data.is_empty() {
                    self.data.push('\n');
                }
                self.data.push_str(d.trim_start());
            } else if let Some(id) = line.strip_prefix("id:") {
                self.id = id.trim().parse().ok();
            }
        }
        out
    }
}

/// Raises each new piece of work through the rig's work-queue adapter.
async fn on_event(rig: &Rig, ev: &Value) {
    let known = rig.state.lock().await.work.clone();
    let id = ev["qitemId"].as_str().unwrap_or("?");
    match queue::process(&rig.queue, rig.queue.cfg.on_new_work, &known, ev).await {
        Ok(Outcome::Ignored) => {}
        Ok(Outcome::Inside(why)) => eprintln!("noosphere rig: {why}; observed"),
        Ok(Outcome::More { key, handle }) => {
            eprintln!("noosphere rig: {id} is more of {key} (raised as {handle}); observed")
        }
        Ok(Outcome::Raised {
            key,
            handle,
            kept,
            failed,
        }) => {
            match (kept, failed) {
                (OnNewWork::Hold, None) => {
                    eprintln!("noosphere rig: {id} starts {key}: held on {handle}")
                }
                (OnNewWork::Annotate, None) => {
                    eprintln!("noosphere rig: {id} starts {key}: noted, raised as {handle}")
                }
                (_, Some(e)) => eprintln!(
                    "noosphere rig: {id} starts {key}: raised as {handle}, but not {}: {e}",
                    if kept == OnNewWork::Hold {
                        "held"
                    } else {
                        "noted"
                    }
                ),
            }
            rig.state.lock().await.work.insert(key, handle);
            rig.save().await;
        }
        Err(e) => eprintln!("noosphere rig: could not raise {id}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_events_across_pieces() {
        let mut s = Sse::default();
        assert!(s.feed("data: {\"a\":").is_empty());
        let out = s.feed("1}\nid: 7\n\ndata: x\n");
        assert_eq!(out, vec![(Some(7), "{\"a\":1}".to_owned())]);
        assert_eq!(s.feed("\r\n"), vec![(None, "x".to_owned())]);
    }

    #[tokio::test]
    async fn reads_chunked_bodies() {
        let raw: &[u8] = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        let mut r = BufReader::new(raw);
        assert!(read_headers(&mut r).await.unwrap());
        let mut b = Body::new(r, true);
        let mut text = String::new();
        while let Some(t) = b.next().await.unwrap() {
            text.push_str(&t);
        }
        assert_eq!(text, "hello world");
    }
}
