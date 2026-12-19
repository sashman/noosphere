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
use noosphere_client::openrig::{self, NewItem, RigConfig};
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
    cfg: RigConfig,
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
        cfg,
        project,
        dir,
        state: Mutex::new(state),
    });
    eprintln!(
        "noosphere rig: {} speaks for rig {} through {}{}",
        rig.project.participant,
        rig.cfg.rig,
        rig.cfg.seat,
        rig.cfg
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
        &rig.cfg.seat,
        &item,
        &NewItem {
            source: Some(&rig.cfg.source()),
            destination: &rig.cfg.seat,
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

/// What a new work item is to the adapter.
#[derive(Debug, PartialEq)]
enum Work {
    /// Not the rig's, or the adapter's own, or a human's: nothing to do.
    Ignore,
    /// A piece of work, under this key.
    Piece(String),
    /// A handoff inside the rig that names no piece of work.
    Handoff,
}

fn classify(cfg: &RigConfig, ev: &Value, tags: Option<&Value>) -> Work {
    let s = |k: &str| ev[k].as_str().unwrap_or_default();
    let (id, src, dst) = (s("qitemId"), s("sourceSession"), s("destinationSession"));
    if !cfg.owns(dst)
        || dst == cfg.seat
        || cfg.human.as_deref() == Some(dst)
        || src == cfg.source()
        || id.starts_with("qitem-noosphere-")
    {
        return Work::Ignore;
    }
    if let Some(t) = openrig::ticket_in(s("summary")) {
        return Work::Piece(format!("ticket:{t}"));
    }
    if let Some(scope) = tags.and_then(openrig::scope_in) {
        return Work::Piece(scope);
    }
    if !cfg.owns(src) {
        return Work::Piece(format!("item:{id}"));
    }
    Work::Handoff
}

async fn on_event(rig: &Rig, ev: &Value) {
    if ev["type"] != "queue.created" {
        return;
    }
    let id = ev["qitemId"].as_str().unwrap_or_default().to_owned();
    let mut kind = classify(&rig.cfg, ev, None);
    let mut item = Value::Null;
    if kind == Work::Handoff || matches!(&kind, Work::Piece(k) if k.starts_with("item:")) {
        // The event has no tags; the item does.
        if let Ok(v) = openrig::show(&rig.cfg.seat, &id).await {
            item = openrig::item_of(&v).clone();
            kind = classify(&rig.cfg, ev, Some(&item["tags"]));
        }
    }
    let key = match kind {
        Work::Ignore => return,
        Work::Handoff => {
            eprintln!("noosphere rig: {id} is a handoff inside the rig; observed");
            return;
        }
        Work::Piece(k) => k,
    };
    if let Some(check) = rig.state.lock().await.work.get(&key) {
        eprintln!("noosphere rig: {id} is more of {key} (raised as {check}); observed");
        return;
    }
    match raise_work(rig, ev, &id, &key, item).await {
        Ok(check) => {
            eprintln!("noosphere rig: {id} starts {key}: held on {check}");
            rig.state.lock().await.work.insert(key, check);
            rig.save().await;
        }
        Err(e) => eprintln!("noosphere rig: could not raise {id} ({key}): {e}"),
    }
}

async fn raise_work(rig: &Rig, ev: &Value, id: &str, key: &str, mut item: Value) -> Result<String> {
    let seat = &rig.cfg.seat;
    if item.is_null() {
        item = openrig::show(seat, id)
            .await
            .map(|v| openrig::item_of(&v).clone())
            .unwrap_or(Value::Null);
    }
    let s = |k: &str| ev[k].as_str().unwrap_or("?").to_owned();
    let (summary, owner, source) = (s("summary"), s("destinationSession"), s("sourceSession"));
    let body = item["body"]
        .as_str()
        .unwrap_or("(the body could not be read)");
    let check = openrig::new_item_id("work");
    let file = rig.note_dir("work")?.join(format!("{check}.md"));
    std::fs::write(
        &file,
        format!(
            "# New work in the rig: {key}\n\n\
             Work item `{id}`, from {source} to {owner}:\n\n> {summary}\n\n{body}\n\n\
             ---\n\nThis work is held until you close this item, for at most {} minutes. \
             Decide whether the mesh should hear about it. If so, announce it with \
             noosphere_publish_intent (one-line summary, the plan, the paths it touches), which waits for replies. \
             If a reply says the work should change, do not release it as it is: add a note to `{id}` for {owner}, \
             and park it on the human seat if a person must decide. Close this item with a one-line resolution; \
             closing it releases the work.\n\nBody file (the evidence for a human decision): {}\n",
            rig.cfg.hold_minutes,
            file.display()
        ),
    )?;
    let short: String = summary.chars().take(150).collect();
    openrig::create(
        seat,
        &check,
        &NewItem {
            source: Some(&rig.cfg.source()),
            destination: seat,
            summary: &format!("Tell the mesh before {owner} starts? {short}"),
            body_file: &file,
            evidence_ref: None,
            tags: "noosphere,work",
        },
    )
    .await
    .map_err(anyhow::Error::msg)?;
    if let Err(e) = openrig::hold(
        seat,
        id,
        &check,
        "Noosphere: the rig's ambassador is asking the mesh about this work first",
        rig.cfg.hold_minutes,
    )
    .await
    {
        eprintln!("noosphere rig: {id} is not held: {e}");
    }
    Ok(check)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cfg() -> RigConfig {
        serde_json::from_value(json!({"rig": "r", "seat": "amb-seat@r", "human": "ops-human@r"}))
            .unwrap()
    }

    fn created(src: &str, dst: &str, summary: &str) -> Value {
        json!({"type": "queue.created", "qitemId": "qitem-1", "sourceSession": src,
               "destinationSession": dst, "summary": summary})
    }

    #[test]
    fn sorts_new_work_from_handoffs() {
        let c = cfg();
        let w = |ev: &Value, tags: Option<&Value>| classify(&c, ev, tags);
        assert_eq!(
            w(
                &created("orch-lead@r", "dev-build@r", "DEMO-1 add retries"),
                None
            ),
            Work::Piece("ticket:DEMO-1".into())
        );
        assert_eq!(
            w(
                &created("dev-build@r", "dev-qa@r", "please test the client"),
                None
            ),
            Work::Handoff
        );
        assert_eq!(
            w(
                &created("dev-build@r", "dev-qa@r", "please test"),
                Some(&json!(["mission:m1"]))
            ),
            Work::Piece("mission:m1".into())
        );
        assert_eq!(
            w(
                &created("alice@elsewhere", "dev-build@r", "a request"),
                None
            ),
            Work::Piece("item:qitem-1".into())
        );
        // Not the rig's, the adapter's own, the ambassador's or the human's.
        assert_eq!(w(&created("a@x", "b@x", "X-1"), None), Work::Ignore);
        assert_eq!(
            w(&created("noosphere@r", "amb-seat@r", "X-1"), None),
            Work::Ignore
        );
        assert_eq!(
            w(&created("dev@r", "ops-human@r", "X-1"), None),
            Work::Ignore
        );
    }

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
