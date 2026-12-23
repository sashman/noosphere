//! Linked nodes, as on several people's machines: real TCP between the
//! nodes, and each participant on its own node's local transport.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use noosphere_core::config::{Layer, Layers, PartialConfig, SharePlans};
use noosphere_core::{
    Body, CategoryId, Envelope, Finding, FindingKind, InFlight, Intent, MessageId, ParticipantId,
    Presence, Recipient, Urgency,
};
use noosphere_node::store::{DEFAULT_STORE_MAX, FileStore};
use noosphere_node::{IdentitySource, Node, NodeKey, TrustList, serve, serve_links};
use noosphere_transport::memory::{self, MemoryDialer};
use noosphere_transport::protocol::{
    Delivered, Draft, ErrorCode, JournalEntry, ParticipantInfo, Seat,
};
use noosphere_transport::tcp::TcpAcceptor;
use noosphere_transport::two_way::TwoWay;
use noosphere_transport::{BoxStream, Client, Request, Response};
use tokio::io::DuplexStream;

type C = Client<DuplexStream>;

/// The nodes of a test organisation: each one's key and owner, and the
/// trust list every node shares.
struct Org {
    keys: HashMap<String, NodeKey>,
    owners: HashMap<String, String>,
    trust: Arc<TrustList>,
    list: String,
}

/// `nodes` as (node, person) pairs.
fn org(nodes: &[(&str, &str)]) -> Org {
    let mut keys = HashMap::new();
    let mut owners = HashMap::new();
    let mut list = String::new();
    for (node, person) in nodes {
        let key = NodeKey::generate();
        // Nodes called "org…" are org nodes.
        let mark = if node.starts_with("org") { " org" } else { "" };
        list.push_str(&format!("{} {person} {node}{mark}\n", key.public()));
        keys.insert(node.to_string(), key);
        owners.insert(node.to_string(), person.to_string());
    }
    Org {
        keys,
        owners,
        trust: Arc::new(TrustList::parse(&list, "test").unwrap()),
        list,
    }
}

/// Gives `node` the key kept at `path`, so it can be started again with the
/// same key. Before any node starts: they share the trust list.
fn key_from_file(org: &mut Org, node: &str, path: &std::path::Path) {
    let old = org.keys.remove(node).unwrap().public();
    let key = NodeKey::load_or_create(path).unwrap();
    org.list = org
        .list
        .replace(&old.to_string(), &key.public().to_string());
    org.trust = Arc::new(TrustList::parse(&org.list, "test").unwrap());
    org.keys.insert(node.to_owned(), key);
}

fn pid(s: &str) -> ParticipantId {
    ParticipantId::new(s).unwrap()
}

fn draft<B: Body>(from: &str, to: Recipient, body: &B, reply_to: Option<&MessageId>) -> Draft {
    Draft {
        from: pid(from),
        to,
        category: CategoryId::new(B::CATEGORY).unwrap(),
        concerns: vec![],
        in_reply_to: reply_to.cloned(),
        body: serde_json::to_value(body).unwrap(),
    }
}

struct Started {
    node: Arc<Node>,
    local: MemoryDialer,
    link_addr: String,
    tasks: Vec<tokio::task::AbortHandle>,
}

impl Started {
    /// Stops listening and closes its links, as when the node's process
    /// stops.
    async fn stop(&self) {
        for t in &self.tasks {
            t.abort();
        }
        self.node.stop_links().await;
    }
}

/// A node with a local transport and a link listener on localhost.
async fn start(org: &mut Org, name: &str, peers: &[&str]) -> Started {
    start_as(org, name, peers, false).await
}

async fn start_as(org: &mut Org, name: &str, peers: &[&str], hub: bool) -> Started {
    start_with(org, name, peers, hub, None).await
}

async fn start_with(
    org: &mut Org,
    name: &str,
    peers: &[&str],
    hub: bool,
    files: Option<&std::path::Path>,
) -> Started {
    start_on(org, name, peers, hub, files, "127.0.0.1:0").await
}

async fn start_on(
    org: &mut Org,
    name: &str,
    peers: &[&str],
    hub: bool,
    files: Option<&std::path::Path>,
    listen: &str,
) -> Started {
    start_node(org, name, peers, hub, files, Some(listen)).await
}

/// A node nobody can reach, as a laptop behind a VPN: it dials `peers`
/// and takes no links.
async fn start_outbound(org: &mut Org, name: &str, peers: &[&str]) -> Started {
    start_node(org, name, peers, false, None, None).await
}

async fn start_node(
    org: &mut Org,
    name: &str,
    peers: &[&str],
    hub: bool,
    files: Option<&std::path::Path>,
    listen: Option<&str>,
) -> Started {
    let links = match listen {
        Some(addr) => Some(TcpAcceptor::bind(addr).await.unwrap()),
        None => None,
    };
    let link_addr = links
        .as_ref()
        .map(|l| l.local_addr().unwrap().to_string())
        .unwrap_or_default();
    let node = Node::builder()
        .name(name)
        .person(org.owners[name].clone())
        .key(org.keys.remove(name).unwrap())
        .trust(org.trust.clone())
        .hub(hub)
        .poll_every(Duration::from_millis(50));
    let node = if link_addr.is_empty() {
        node
    } else {
        node.advertise(link_addr.clone())
    };
    // With a folder, the node keeps its relay log, store, cursors and who
    // had joined there.
    let node = match files {
        Some(dir) => node
            .log_file(dir.join("relay-log.jsonl"))
            .cursor_file(dir.join("cursors.json"))
            .members_file(dir.join("members.json"))
            .store(Box::new(FileStore::open(
                dir.join("messages.jsonl"),
                DEFAULT_STORE_MAX,
            ))),
        None => node,
    }
    .build();
    node.rejoin_saved().await;
    let (local, acceptor) = memory::pair();
    let mut tasks = vec![tokio::spawn(serve(node.clone(), acceptor)).abort_handle()];
    if let Some(links) = links {
        tasks.push(tokio::spawn(serve_links(node.clone(), links)).abort_handle());
    }
    for p in peers {
        node.link(p);
    }
    Started {
        node,
        local,
        link_addr,
        tasks,
    }
}

async fn join(dialer: &MemoryDialer, who: &str) -> C {
    join_with(dialer, who, None, None).await
}

async fn join_with(
    dialer: &MemoryDialer,
    who: &str,
    purpose: Option<&str>,
    share: Option<SharePlans>,
) -> C {
    let mut c = Client::connect(dialer).await.unwrap();
    let r = c
        .request(Request::Join {
            participant: pid(who),
            presence: Presence {
                name: format!("{who}'s session"),
                purpose: purpose.map(str::to_owned),
                repos: vec![],
                uses: vec![],
                owner: None,
                harness: None,
            },
            layers: Layers::new().with(
                Layer::Instance,
                PartialConfig {
                    participate: Some(true),
                    share_plans: share,
                    ..Default::default()
                },
            ),
        })
        .await
        .unwrap();
    assert!(matches!(r, Response::Joined { .. }), "{r:?}");
    c
}

async fn publish(c: &mut C, d: Draft) -> (MessageId, usize) {
    match c.request(Request::Publish { draft: d }).await.unwrap() {
        Response::Published { id, delivered_to } => (id, delivered_to),
        other => panic!("{other:?}"),
    }
}

async fn inbox(c: &mut C, who: &str, wait_ms: u64, reply_to: Option<&MessageId>) -> Vec<Delivered> {
    match c
        .request(Request::Inbox {
            participant: pid(who),
            wait_ms,
            reply_to: reply_to.cloned(),
            seat: Seat::Session,
            peek: false,
        })
        .await
        .unwrap()
    {
        Response::Inbox { items } => items,
        other => panic!("{other:?}"),
    }
}

async fn participants(c: &mut C) -> Vec<ParticipantInfo> {
    match c.request(Request::Participants).await.unwrap() {
        Response::Participants { items } => items,
        other => panic!("{other:?}"),
    }
}

/// Waits until `c`'s node lists `who` as being on `node`.
async fn until_listed(c: &mut C, who: &str, node: &str) {
    for _ in 0..100 {
        if participants(c)
            .await
            .iter()
            .any(|p| p.id.as_str() == who && p.node.as_deref() == Some(node))
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{who} never listed on {node}");
}

async fn messages(c: &mut C) -> Vec<Envelope> {
    match c
        .request(Request::Messages {
            category: None,
            limit: None,
        })
        .await
        .unwrap()
    {
        Response::Messages { items } => items.into_iter().map(|l| l.envelope).collect(),
        other => panic!("{other:?}"),
    }
}

fn retry_intent(plan: &str) -> Intent {
    Intent {
        summary: "Add a retry wrapper to the HTTP client".into(),
        repo: Some("github.com/bob/api".into()),
        paths: vec!["src/http".into()],
        plan: Some(plan.into()),
        topics: vec!["HTTP client".into(), "exponential backoff".into()],
        ..Default::default()
    }
}

fn is_error(r: &Response, code: ErrorCode) -> bool {
    matches!(r, Response::Error { code: c, .. } if *c == code)
}

#[tokio::test]
async fn an_overlap_is_caught_across_two_nodes() {
    let mut o = org(&[("alpha", "sash"), ("bravo", "bea")]);
    // Only bravo is told about alpha; alpha links back on its own.
    let alpha = start(&mut o, "alpha", &[]).await;
    let bravo = start(&mut o, "bravo", &[&alpha.link_addr]).await;

    let mut alice = join(&alpha.local, "alice").await;
    let mut bob = join(&bravo.local, "bob").await;
    // On other machines, participants are known by person and node.
    until_listed(&mut alice, "bea/bravo/bob", "bravo").await;
    until_listed(&mut bob, "sash/alpha/alice", "alpha").await;

    // Each node lists its own participant as local, once.
    let on_prime = participants(&mut alice).await;
    assert_eq!(on_prime.len(), 2, "{on_prime:?}");
    assert!(
        on_prime
            .iter()
            .any(|p| p.id.as_str() == "alice" && p.node.is_none())
    );

    publish(
        &mut alice,
        draft(
            "alice",
            Recipient::Mesh,
            &InFlight {
                summary: "Retry library with exponential backoff".into(),
                repo: Some("github.com/alice/retry".into()),
                paths: vec!["src".into()],
                intent: None,
                ..Default::default()
            },
            None,
        ),
    )
    .await;

    // Bob's intent is scored on alpha, against Alice's profile there. His
    // plan stays on bravo until Alice matches, then alpha fetches it.
    let (intent_id, n) = publish(
        &mut bob,
        draft(
            "bob",
            Recipient::Mesh,
            &retry_intent("Wrap send() with retries and exponential backoff."),
            None,
        ),
    )
    .await;
    assert_eq!(n, 1, "delivered to Alice on the other node");
    assert!(intent_id.as_str().ends_with("-bravo"), "{intent_id}");

    let got = inbox(&mut alice, "alice", 1_000, None).await;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].envelope.id, intent_id);
    assert_eq!(got[0].envelope.from.as_str(), "bea/bravo/bob");
    let intent: Intent = got[0].envelope.body_as().unwrap();
    assert_eq!(
        intent.plan.as_deref(),
        Some("Wrap send() with retries and exponential backoff.")
    );
    assert!(!intent.plan_withheld);
    assert!(
        got[0].reasons.iter().any(|r| r.contains("retry")),
        "{:?}",
        got[0].reasons
    );

    // Alice answers Bob by his short name; it reaches his session's home
    // queue as from her full id.
    let (finding_id, n) = publish(
        &mut alice,
        draft(
            "alice",
            Recipient::Participant(pid("bob")),
            &Finding {
                kind: FindingKind::Overlap,
                summary: "Alice's retry library already does this.".into(),
                recommendation: None,
                about: vec![intent_id.clone()],
                urgency: Urgency::Interrupt,
                refs: vec![],
            },
            Some(&intent_id),
        ),
    )
    .await;
    assert_eq!(n, 1);
    assert!(finding_id.as_str().ends_with("-alpha"));
    let replies = inbox(&mut bob, "bob", 1_000, Some(&intent_id)).await;
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].envelope.id, finding_id);
    assert_eq!(replies[0].envelope.from.as_str(), "sash/alpha/alice");
    assert_eq!(
        replies[0].envelope.to,
        Recipient::Participant(pid("bob")),
        "bob's own node knows him by his own id"
    );

    // Someone on neither node is still unknown.
    let r = alice
        .request(Request::Publish {
            draft: draft(
                "alice",
                Recipient::Participant(pid("nobody")),
                &Finding {
                    kind: FindingKind::Reuse,
                    summary: "x".into(),
                    recommendation: None,
                    about: vec![],
                    urgency: Urgency::Digest,
                    refs: vec![],
                },
                None,
            ),
        })
        .await
        .unwrap();
    assert!(is_error(&r, ErrorCode::NotJoined), "{r:?}");
    drop(bravo.node);
}

#[tokio::test]
async fn a_plan_stays_home_unless_someone_matches() {
    let mut o = org(&[("alpha", "sash"), ("bravo", "bea")]);
    let alpha = start(&mut o, "alpha", &[]).await;
    let bravo = start(&mut o, "bravo", &[&alpha.link_addr]).await;
    let mut carol = join_with(
        &alpha.local,
        "carol",
        Some("Dark mode for the iOS app"),
        None,
    )
    .await;
    let mut bob = join(&bravo.local, "bob").await;
    let mut dan = join_with(&bravo.local, "dan", None, Some(SharePlans::Full)).await;
    until_listed(&mut carol, "bea/bravo/bob", "bravo").await;
    until_listed(&mut carol, "bea/bravo/dan", "bravo").await;

    // Nobody on alpha matches: alpha keeps the intent without its plan.
    let (id, n) = publish(
        &mut bob,
        draft("bob", Recipient::Mesh, &retry_intent("Secret steps."), None),
    )
    .await;
    assert_eq!(n, 0);
    let kept = messages(&mut carol)
        .await
        .into_iter()
        .find(|e| e.id == id)
        .expect("alpha records the intent");
    let kept: Intent = kept.body_as().unwrap();
    assert_eq!(kept.plan, None);
    assert!(kept.plan_withheld);
    assert_eq!(kept.topics.len(), 2, "the interests travel");

    // Someone who shares plans in full sends them to every node.
    let (id, _) = publish(
        &mut dan,
        draft("dan", Recipient::Mesh, &retry_intent("Open steps."), None),
    )
    .await;
    let kept = messages(&mut carol)
        .await
        .into_iter()
        .find(|e| e.id == id)
        .unwrap();
    let kept: Intent = kept.body_as().unwrap();
    assert_eq!(kept.plan.as_deref(), Some("Open steps."));
    assert!(!kept.plan_withheld);
}

#[tokio::test]
async fn a_plan_never_leaves_when_the_sender_keeps_it() {
    let mut o = org(&[("alpha", "sash"), ("bravo", "bea")]);
    let alpha = start(&mut o, "alpha", &[]).await;
    let bravo = start(&mut o, "bravo", &[&alpha.link_addr]).await;
    let mut alice = join(&alpha.local, "alice").await;
    let mut bob = join_with(&bravo.local, "bob", None, Some(SharePlans::Never)).await;
    until_listed(&mut alice, "bea/bravo/bob", "bravo").await;
    publish(
        &mut alice,
        draft(
            "alice",
            Recipient::Mesh,
            &InFlight {
                summary: "Retry library with exponential backoff".into(),
                repo: Some("github.com/alice/retry".into()),
                paths: vec!["src".into()],
                intent: None,
                ..Default::default()
            },
            None,
        ),
    )
    .await;

    // Alice matches on the interests, as with on-match, but no plan is
    // fetched: Bob's node never lets it leave.
    let (id, n) = publish(
        &mut bob,
        draft("bob", Recipient::Mesh, &retry_intent("Secret steps."), None),
    )
    .await;
    assert_eq!(n, 1, "the interests still reach Alice");
    let got = inbox(&mut alice, "alice", 1_000, None).await;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].envelope.id, id);
    let intent: Intent = got[0].envelope.body_as().unwrap();
    assert_eq!(intent.plan, None);
    assert!(intent.plan_private);
    assert!(!intent.plan_withheld, "nothing to fetch");
    assert_eq!(intent.topics.len(), 2);

    // Bob's own node still has the plan.
    let mine = messages(&mut bob)
        .await
        .into_iter()
        .find(|e| e.id == id)
        .unwrap();
    let mine: Intent = mine.body_as().unwrap();
    assert_eq!(mine.plan.as_deref(), Some("Secret steps."));
}

#[tokio::test]
async fn an_org_node_connects_people_who_only_link_to_it() {
    let mut o = org(&[("org", "platform"), ("alpha", "sash"), ("bravo", "bea")]);
    let hub = start_as(&mut o, "org", &[], true).await;
    let alpha = start(&mut o, "alpha", &[&hub.link_addr]).await;
    let bravo = start(&mut o, "bravo", &[&hub.link_addr]).await;

    let mut alice = join_with(
        &alpha.local,
        "alice",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;
    let mut bob = join(&bravo.local, "bob").await;
    // Each learns of the other through the org node, on the right node.
    until_listed(&mut alice, "bea/bravo/bob", "bravo").await;
    until_listed(&mut bob, "sash/alpha/alice", "alpha").await;

    let (intent_id, n) = publish(
        &mut bob,
        draft(
            "bob",
            Recipient::Mesh,
            &retry_intent("Wrap send() with retries and exponential backoff."),
            None,
        ),
    )
    .await;
    assert_eq!(n, 1, "counted through the org node");
    let got = inbox(&mut alice, "alice", 1_000, None).await;
    assert_eq!(got.len(), 1);
    let intent: Intent = got[0].envelope.body_as().unwrap();
    assert!(
        intent.plan.is_some(),
        "the plan is fetched through the org node"
    );

    // An answer by short name goes back through the org node.
    let (_, n) = publish(
        &mut alice,
        draft(
            "alice",
            Recipient::Participant(pid("bob")),
            &Finding {
                kind: FindingKind::Reuse,
                summary: "Use retry-kit.".into(),
                recommendation: None,
                about: vec![intent_id.clone()],
                urgency: Urgency::Interrupt,
                refs: vec![],
            },
            Some(&intent_id),
        ),
    )
    .await;
    assert_eq!(n, 1);
    let replies = inbox(&mut bob, "bob", 1_000, Some(&intent_id)).await;
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].envelope.from.as_str(), "sash/alpha/alice");

    // The org node keeps no plan it did not need.
    let mut admin = Client::connect(&hub.local).await.unwrap();
    let on_hub = messages(&mut admin)
        .await
        .into_iter()
        .find(|e| e.id == intent_id)
        .unwrap();
    assert_eq!(on_hub.body_as::<Intent>().unwrap().plan, None);
}

/// An encrypted connection to a node's link listener, encrypted with
/// `key`, before any handshake.
async fn link_client(addr: &str, key: &NodeKey) -> Client<BoxStream> {
    noosphere_node::dial_encrypted(addr, key).await.unwrap().0
}

/// Links to `addr` as `node`, holding `key`. The answer to `link`.
async fn link_as(c: &mut Client<BoxStream>, node: &str, key: &NodeKey, to: &str) -> Response {
    let r = c
        .request(Request::Hello {
            node: node.into(),
            nonce: "n0nce".into(),
        })
        .await
        .unwrap();
    let Response::Challenge { nonce, .. } = r else {
        return r;
    };
    c.request(Request::Link {
        node: node.into(),
        addr: None,
        key: key.public(),
        proof: key.sign(&noosphere_node::identity::dial_message(&nonce, node, to)),
        changes: vec![],
        certs: vec![],
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn links_need_a_trusted_key_and_can_only_relay() {
    let mut o = org(&[("alpha", "sash"), ("other", "otto")]);
    let other_key = o.keys.remove("other").unwrap();
    let prime_key_public = o.trust.by_name("alpha").unwrap().0;
    let alpha = start(&mut o, "alpha", &[]).await;
    let mut alice = join(&alpha.local, "alice").await;

    // Nothing before hello and link.
    let mut c = link_client(&alpha.link_addr, &other_key).await;
    let r = c.request(Request::Participants).await.unwrap();
    assert!(is_error(&r, ErrorCode::Unauthorized), "{r:?}");

    // The challenge proves alpha holds its key.
    let mut c = link_client(&alpha.link_addr, &other_key).await;
    let r = c
        .request(Request::Hello {
            node: "other".into(),
            nonce: "abc".into(),
        })
        .await
        .unwrap();
    let Response::Challenge { key, proof, .. } = r else {
        panic!("{r:?}")
    };
    assert_eq!(key, prime_key_public);
    assert!(noosphere_node::identity::verify(
        &key,
        &noosphere_node::identity::accept_message("abc", "alpha", "other"),
        &proof
    ));

    // An untrusted key, or a trusted node's name with another key, gets
    // nowhere.
    let mallory = NodeKey::generate();
    for name in ["mallory", "other"] {
        let mut c = link_client(&alpha.link_addr, &mallory).await;
        let r = link_as(&mut c, name, &mallory, "alpha").await;
        assert!(is_error(&r, ErrorCode::Unauthorized), "{name}: {r:?}");
    }

    // Other's key and proof, over a connection encrypted to another key,
    // as if mallory passed on other's handshake: refused.
    let mut c = link_client(&alpha.link_addr, &mallory).await;
    let r = link_as(&mut c, "other", &other_key, "alpha").await;
    match &r {
        Response::Error {
            code: ErrorCode::Unauthorized,
            message,
        } => assert!(message.contains("not encrypted"), "{message}"),
        other => panic!("{other:?}"),
    }

    // Trusted: participants and relays, but no client requests.
    let mut c = link_client(&alpha.link_addr, &other_key).await;
    let r = link_as(&mut c, "other", &other_key, "alpha").await;
    assert_eq!(
        r,
        Response::Linked {
            node: "alpha".into()
        }
    );
    // Linked: requests go both ways now. Alpha asks too; this end lists
    // no one and has nothing to catch up.
    let (reader, writer) = c.into_parts();
    let c = TwoWay::start(
        reader,
        writer,
        Arc::new(|r| {
            Box::pin(async move {
                match r {
                    Request::Participants => Response::Participants { items: vec![] },
                    _ => Response::error(ErrorCode::NotFound, "nothing here"),
                }
            })
        }),
    );
    let r = c
        .request(Request::Inbox {
            participant: pid("alice"),
            wait_ms: 0,
            reply_to: None,
            seat: Seat::Session,
            peek: false,
        })
        .await
        .unwrap();
    assert!(is_error(&r, ErrorCode::Unauthorized), "{r:?}");
    let r = c.request(Request::Participants).await.unwrap();
    match r {
        Response::Participants { items } => {
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].id.as_str(), "sash/alpha/alice");
        }
        other => panic!("{other:?}"),
    }

    let envelope = |id: &str, from: &str, to: Recipient| Envelope {
        id: MessageId::new(id).unwrap(),
        from: pid(from),
        to,
        category: CategoryId::new("intent").unwrap(),
        concerns: vec![],
        in_reply_to: None,
        sent_at_ms: 1,
        body: serde_json::to_value(Intent {
            summary: "hello".into(),
            ..Default::default()
        })
        .unwrap(),
    };
    let relay = |e: &Envelope, origin: &str, signature: String| Request::Relay {
        envelope: e.clone(),
        origin: origin.into(),
        signature,
    };

    // Other cannot speak for alpha's participants, or for anyone else's,
    // even with its own signature; nor sign as another node.
    let spoof = envelope("1-0-other", "sash/alpha/alice", Recipient::Mesh);
    let r = c
        .request(relay(&spoof, "other", other_key.sign_envelope(&spoof)))
        .await
        .unwrap();
    assert!(is_error(&r, ErrorCode::Unauthorized), "{r:?}");
    let to_alice = envelope(
        "2-0-other",
        "otto/other/zed",
        Recipient::Participant(pid("sash/alpha/alice")),
    );
    let r = c
        .request(relay(
            &to_alice,
            "alpha",
            other_key.sign_envelope(&to_alice),
        ))
        .await
        .unwrap();
    assert!(is_error(&r, ErrorCode::Unauthorized), "{r:?}");
    let mut changed = to_alice.clone();
    changed.sent_at_ms = 2;
    let r = c
        .request(relay(&changed, "other", other_key.sign_envelope(&to_alice)))
        .await
        .unwrap();
    assert!(is_error(&r, ErrorCode::Unauthorized), "{r:?}");

    // Signed by its origin, an addressed relay is delivered once, however
    // often it arrives.
    for expected in [1, 0] {
        let r = c
            .request(relay(
                &to_alice,
                "other",
                other_key.sign_envelope(&to_alice),
            ))
            .await
            .unwrap();
        match r {
            Response::Relayed { delivered } => assert_eq!(delivered.len(), expected),
            other => panic!("{other:?}"),
        }
    }
    let got = inbox(&mut alice, "alice", 0, None).await;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].envelope.from.as_str(), "otto/other/zed");

    // The local socket takes no link requests.
    let r = alice
        .request(relay(&to_alice, "other", String::new()))
        .await
        .unwrap();
    assert!(is_error(&r, ErrorCode::Unauthorized), "{r:?}");
}

#[tokio::test]
async fn an_unreachable_peer_does_not_hold_up_publishing() {
    // A port nobody listens on.
    let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let dead_addr = dead.local_addr().unwrap().to_string();
    drop(dead);
    let mut o = org(&[("alpha", "sash")]);
    let alpha = start(&mut o, "alpha", &[&dead_addr]).await;
    let mut alice = join(&alpha.local, "alice").await;
    let started = std::time::Instant::now();
    let (_, n) = publish(
        &mut alice,
        draft(
            "alice",
            Recipient::Mesh,
            &Intent {
                summary: "Something".into(),
                repo: None,
                paths: vec![],
                plan: None,
                ..Default::default()
            },
            None,
        ),
    )
    .await;
    assert_eq!(n, 0);
    assert!(started.elapsed() < Duration::from_millis(500));
    assert_eq!(participants(&mut alice).await.len(), 1);
}

/// Reads `who`'s inbox until `n` items have arrived or `ms` have passed.
async fn inbox_until(c: &mut C, who: &str, n: usize, ms: u64) -> Vec<Delivered> {
    let mut got = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
    while got.len() < n && tokio::time::Instant::now() < deadline {
        got.extend(inbox(c, who, 200, None).await);
    }
    got
}

fn finding_for(intent: &MessageId, summary: &str) -> Finding {
    Finding {
        kind: FindingKind::Reuse,
        summary: summary.into(),
        recommendation: None,
        about: vec![intent.clone()],
        urgency: Urgency::Interrupt,
        refs: vec![],
    }
}

#[tokio::test]
async fn a_node_that_was_away_gets_what_it_missed() {
    let mut o = org(&[("org", "platform"), ("alpha", "sash"), ("bravo", "bea")]);
    let hub = start_as(&mut o, "org", &[], true).await;
    let bravo = start(&mut o, "bravo", &[&hub.link_addr]).await;
    let mut bob = join(&bravo.local, "bob").await;

    // Alpha is away: Bob publishes an intent, and a finding for Alice by
    // her full id, which the org node holds for her node.
    let (intent_id, n) = publish(
        &mut bob,
        draft(
            "bob",
            Recipient::Mesh,
            &retry_intent("Wrap send() with retries and exponential backoff."),
            None,
        ),
    )
    .await;
    assert_eq!(n, 0, "nobody else is here yet");
    let (_, n) = publish(
        &mut bob,
        draft(
            "bob",
            Recipient::Participant(pid("sash/alpha/alice")),
            &finding_for(&intent_id, "Is retry-kit ready for this?"),
            Some(&intent_id),
        ),
    )
    .await;
    assert_eq!(n, 0, "held, not delivered");
    // And one for Carol, who will join alpha only after it is back.
    publish(
        &mut bob,
        draft(
            "bob",
            Recipient::Participant(pid("sash/alpha/carol")),
            &finding_for(&intent_id, "Does payments dedupe retries?"),
            Some(&intent_id),
        ),
    )
    .await;
    // Someone on a node nobody trusts is still unknown.
    let r = bob
        .request(Request::Publish {
            draft: draft(
                "bob",
                Recipient::Participant(pid("eve/ghost/eve")),
                &finding_for(&intent_id, "Hello"),
                None,
            ),
        })
        .await
        .unwrap();
    assert!(is_error(&r, ErrorCode::NotJoined), "{r:?}");

    // Alpha comes back, with Alice joined, and links to the org node.
    let alpha = start(&mut o, "alpha", &[]).await;
    let mut alice = join_with(
        &alpha.local,
        "alice",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;
    alpha.node.link(&hub.link_addr);

    let got = inbox_until(&mut alice, "alice", 2, 3_000).await;
    assert_eq!(got.len(), 2, "{got:?}");
    let intent = got
        .iter()
        .find(|d| d.envelope.id == intent_id)
        .expect("the intent she missed");
    assert!(
        intent.envelope.body_as::<Intent>().unwrap().plan.is_some(),
        "its plan is fetched from bravo, which is up"
    );
    let finding = got.iter().find(|d| d.envelope.id != intent_id).unwrap();
    assert_eq!(finding.envelope.from.as_str(), "bea/bravo/bob");
    assert_eq!(finding.envelope.to, Recipient::Participant(pid("alice")));

    // Catching up again at every poll delivers nothing twice.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(inbox(&mut alice, "alice", 0, None).await.is_empty());

    // Carol's finding waited on alpha until she joined.
    let mut carol = join(&alpha.local, "carol").await;
    let got = inbox(&mut carol, "carol", 0, None).await;
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].envelope.from.as_str(), "bea/bravo/bob");
}

#[tokio::test]
async fn what_is_published_while_unlinked_goes_out_when_linked() {
    let mut o = org(&[("org", "platform"), ("alpha", "sash"), ("bravo", "bea")]);
    let hub = start_as(&mut o, "org", &[], true).await;
    let bravo = start(&mut o, "bravo", &[&hub.link_addr]).await;
    let mut bob = join_with(
        &bravo.local,
        "bob",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;

    // Alpha's link is down when Alice publishes.
    let alpha = start(&mut o, "alpha", &[]).await;
    let mut alice = join(&alpha.local, "alice").await;
    let (intent_id, n) = publish(
        &mut alice,
        draft(
            "alice",
            Recipient::Mesh,
            &retry_intent("Wrap send() with retries and exponential backoff."),
            None,
        ),
    )
    .await;
    assert_eq!(n, 0);

    // Once linked, the org node gets it from alpha and passes it on; the
    // plan is fetched from alpha through the org node.
    alpha.node.link(&hub.link_addr);
    let got = inbox_until(&mut bob, "bob", 1, 3_000).await;
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].envelope.id, intent_id);
    assert_eq!(got[0].envelope.from.as_str(), "sash/alpha/alice");
    assert!(got[0].envelope.body_as::<Intent>().unwrap().plan.is_some());
}

#[tokio::test]
async fn a_session_that_joins_after_catching_up_still_gets_what_matches() {
    let mut o = org(&[("org", "platform"), ("alpha", "sash"), ("bravo", "bea")]);
    let hub = start_as(&mut o, "org", &[], true).await;
    let bravo = start(&mut o, "bravo", &[&hub.link_addr]).await;
    let mut bob = join(&bravo.local, "bob").await;
    let (intent_id, _) = publish(
        &mut bob,
        draft(
            "bob",
            Recipient::Mesh,
            &retry_intent("Wrap send() with retries and exponential backoff."),
            None,
        ),
    )
    .await;

    // Alpha starts and catches up before anyone there has joined.
    let alpha = start(&mut o, "alpha", &[&hub.link_addr]).await;
    let mut admin = Client::connect(&alpha.local).await.unwrap();
    for _ in 0..60 {
        if messages(&mut admin).await.iter().any(|e| e.id == intent_id) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Alice's session joins later; the intent matches her, and its plan is
    // fetched from bravo.
    let mut alice = join_with(
        &alpha.local,
        "alice",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;
    let got = inbox_until(&mut alice, "alice", 1, 3_000).await;
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].envelope.id, intent_id);
    assert!(got[0].envelope.body_as::<Intent>().unwrap().plan.is_some());

    // Leaving and joining again does not deliver it a second time.
    let r = alice
        .request(Request::Leave {
            participant: pid("alice"),
        })
        .await
        .unwrap();
    assert!(matches!(r, Response::Left), "{r:?}");
    let mut alice = join_with(
        &alpha.local,
        "alice",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(inbox(&mut alice, "alice", 0, None).await.is_empty());
}

#[tokio::test]
async fn an_org_node_that_restarts_keeps_what_it_holds() {
    let dir = tempfile::tempdir().unwrap();
    let (key, log) = (
        dir.path().join("org-key"),
        dir.path().join("relay-log.jsonl"),
    );
    let files = Some(dir.path());
    let mut o = org(&[("org", "platform"), ("alpha", "sash"), ("bravo", "bea")]);
    key_from_file(&mut o, "org", &key);
    let hub = start_with(&mut o, "org", &[], true, files).await;
    let bravo = start(&mut o, "bravo", &[&hub.link_addr]).await;
    let mut bob = join(&bravo.local, "bob").await;

    // Alpha is away while Bob publishes.
    let (intent_id, _) = publish(
        &mut bob,
        draft(
            "bob",
            Recipient::Mesh,
            &retry_intent("Wrap send() with retries and exponential backoff."),
            None,
        ),
    )
    .await;
    publish(
        &mut bob,
        draft(
            "bob",
            Recipient::Participant(pid("sash/alpha/alice")),
            &finding_for(&intent_id, "Is retry-kit ready for this?"),
            Some(&intent_id),
        ),
    )
    .await;
    // Both are in the org node's file: a header and two lines.
    for _ in 0..100 {
        if std::fs::read_to_string(&log).unwrap().lines().count() == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 3);

    // The org node restarts, at a new address, from its file.
    hub.stop().await;
    o.keys
        .insert("org".into(), NodeKey::load_or_create(&key).unwrap());
    // Bravo is off now too: only the org node's file has Bob's messages.
    bravo.stop().await;
    let hub = start_with(&mut o, "org", &[], true, files).await;

    // Alpha comes back and links only to the restarted org node.
    let alpha = start(&mut o, "alpha", &[]).await;
    let mut alice = join_with(
        &alpha.local,
        "alice",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;
    alpha.node.link(&hub.link_addr);

    let got = inbox_until(&mut alice, "alice", 2, 3_000).await;
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got.iter().any(|d| d.envelope.id == intent_id));
    let finding = got.iter().find(|d| d.envelope.id != intent_id).unwrap();
    assert_eq!(finding.envelope.from.as_str(), "bea/bravo/bob");
}

/// Whether `c`'s node lists `who` at all.
async fn listed(c: &mut C, who: &str) -> bool {
    participants(c).await.iter().any(|p| p.id.as_str() == who)
}

#[tokio::test]
async fn two_org_nodes_connect_people_on_either() {
    let mut o = org(&[
        ("org-a", "platform"),
        ("org-b", "platform"),
        ("alpha", "sash"),
        ("bravo", "bea"),
    ]);
    let org_a = start_as(&mut o, "org-a", &[], true).await;
    let org_b = start_as(&mut o, "org-b", &[&org_a.link_addr], true).await;
    // Each person's node links to a different org node.
    let alpha = start(&mut o, "alpha", &[&org_a.link_addr]).await;
    let bravo = start(&mut o, "bravo", &[&org_b.link_addr]).await;

    let mut alice = join_with(
        &alpha.local,
        "alice",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;
    let mut bob = join(&bravo.local, "bob").await;
    until_listed(&mut alice, "bea/bravo/bob", "bravo").await;
    until_listed(&mut bob, "sash/alpha/alice", "alpha").await;

    let (intent_id, n) = publish(
        &mut bob,
        draft(
            "bob",
            Recipient::Mesh,
            &retry_intent("Wrap send() with retries and exponential backoff."),
            None,
        ),
    )
    .await;
    assert_eq!(n, 1, "counted through both org nodes");
    let got = inbox(&mut alice, "alice", 1_000, None).await;
    assert_eq!(got.len(), 1);
    let intent: Intent = got[0].envelope.body_as().unwrap();
    assert!(
        intent.plan.is_some(),
        "the plan is fetched through both org nodes"
    );

    let (_, n) = publish(
        &mut alice,
        draft(
            "alice",
            Recipient::Participant(pid("bob")),
            &finding_for(&intent_id, "Use retry-kit."),
            Some(&intent_id),
        ),
    )
    .await;
    assert_eq!(n, 1);
    let replies = inbox(&mut bob, "bob", 1_000, Some(&intent_id)).await;
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].envelope.from.as_str(), "sash/alpha/alice");

    // Nothing comes round again, through a relay or a catch-up.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(inbox(&mut alice, "alice", 0, None).await.is_empty());
    assert!(inbox(&mut bob, "bob", 0, None).await.is_empty());

    // When Bob leaves, the org nodes do not keep listing him to each other.
    let r = bob
        .request(Request::Leave {
            participant: pid("bob"),
        })
        .await
        .unwrap();
    assert!(matches!(r, Response::Left), "{r:?}");
    let mut gone = false;
    for _ in 0..100 {
        if !listed(&mut alice, "bea/bravo/bob").await {
            gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(gone, "Bob is still listed after leaving");
    for _ in 0..10 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!listed(&mut alice, "bea/bravo/bob").await, "Bob came back");
    }
    drop((org_b, bravo));
}

#[tokio::test]
async fn what_one_org_node_holds_reaches_a_machine_linked_to_the_other() {
    let mut o = org(&[
        ("org-a", "platform"),
        ("org-b", "platform"),
        ("alpha", "sash"),
        ("bravo", "bea"),
    ]);
    let org_a = start_as(&mut o, "org-a", &[], true).await;
    let org_b = start_as(&mut o, "org-b", &[&org_a.link_addr], true).await;
    let bravo = start(&mut o, "bravo", &[&org_b.link_addr]).await;
    let mut bob = join(&bravo.local, "bob").await;

    // Alpha is away while Bob publishes through org-b.
    let (intent_id, _) = publish(
        &mut bob,
        draft(
            "bob",
            Recipient::Mesh,
            &retry_intent("Wrap send() with retries and exponential backoff."),
            None,
        ),
    )
    .await;
    let (finding_id, _) = publish(
        &mut bob,
        draft(
            "bob",
            Recipient::Participant(pid("sash/alpha/alice")),
            &finding_for(&intent_id, "Is retry-kit ready for this?"),
            Some(&intent_id),
        ),
    )
    .await;
    // Org-a has both, from org-b.
    let mut admin = Client::connect(&org_a.local).await.unwrap();
    for _ in 0..100 {
        let ids: Vec<MessageId> = messages(&mut admin)
            .await
            .into_iter()
            .map(|e| e.id)
            .collect();
        if ids.contains(&intent_id) && ids.contains(&finding_id) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Alpha comes back and links only to org-a.
    let alpha = start(&mut o, "alpha", &[]).await;
    let mut alice = join_with(
        &alpha.local,
        "alice",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;
    alpha.node.link(&org_a.link_addr);

    let got = inbox_until(&mut alice, "alice", 2, 3_000).await;
    assert_eq!(got.len(), 2, "{got:?}");
    let intent = got.iter().find(|d| d.envelope.id == intent_id).unwrap();
    assert!(
        intent.envelope.body_as::<Intent>().unwrap().plan.is_some(),
        "the plan is fetched from bravo through both org nodes"
    );
    assert!(got.iter().any(|d| d.envelope.id == finding_id));
    drop(org_b);
}

#[tokio::test]
async fn a_node_that_links_in_is_listed_at_once() {
    let mut o = org(&[("org", "platform"), ("alpha", "sash")]);
    let hub = start_as(&mut o, "org", &[], true).await;
    // An address with nothing on it yet, as when alpha's node is down.
    let addr = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().to_string()
    };
    hub.node.link(&addr);
    // Dials at 0, 1 and 3 seconds fail; the next would be at 7.
    tokio::time::sleep(Duration::from_secs(4)).await;

    let alpha = start_on(&mut o, "alpha", &[&hub.link_addr], false, None, &addr).await;
    let _alice = join(&alpha.local, "alice").await;
    // The org node lists Alice over the link alpha opened, without
    // waiting out its own backoff.
    let mut admin = Client::connect(&hub.local).await.unwrap();
    let started = std::time::Instant::now();
    while !listed(&mut admin, "sash/alpha/alice").await {
        assert!(
            started.elapsed() < Duration::from_millis(1_500),
            "the org node waited out its backoff"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_node_that_restarts_delivers_only_what_was_not_collected() {
    let dir = tempfile::tempdir().unwrap();
    let key = dir.path().join("bravo-key");
    let mut o = org(&[("org", "platform"), ("alpha", "sash"), ("bravo", "bea")]);
    key_from_file(&mut o, "bravo", &key);
    let hub = start_as(&mut o, "org", &[], true).await;
    let alpha = start(&mut o, "alpha", &[&hub.link_addr]).await;
    let bravo = start_with(&mut o, "bravo", &[&hub.link_addr], false, Some(dir.path())).await;
    let mut alice = join(&alpha.local, "alice").await;
    let mut bob = join_with(
        &bravo.local,
        "bob",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;
    until_listed(&mut alice, "bea/bravo/bob", "bravo").await;

    // Bob collects the first intent; the second waits for him.
    let (first, _) = publish(
        &mut alice,
        draft(
            "alice",
            Recipient::Mesh,
            &retry_intent("Add retries to send()."),
            None,
        ),
    )
    .await;
    assert_eq!(inbox_until(&mut bob, "bob", 1, 2_000).await.len(), 1);
    let (second, _) = publish(
        &mut alice,
        draft(
            "alice",
            Recipient::Mesh,
            &retry_intent("Add backoff to fetch()."),
            None,
        ),
    )
    .await;
    for _ in 0..100 {
        let mut admin = Client::connect(&bravo.local).await.unwrap();
        if messages(&mut admin).await.iter().any(|e| e.id == second) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Bravo's node restarts, as if before its cursor was saved: the org
    // node offers both intents again.
    bravo.stop().await;
    std::fs::remove_file(dir.path().join("cursors.json")).unwrap();
    o.keys
        .insert("bravo".into(), NodeKey::load_or_create(&key).unwrap());
    let bravo = start_with(&mut o, "bravo", &[&hub.link_addr], false, Some(dir.path())).await;
    // Let it catch up before Bob joins again.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut bob = join_with(
        &bravo.local,
        "bob",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;
    let got = inbox_until(&mut bob, "bob", 1, 2_000).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut ids: Vec<MessageId> = got.into_iter().map(|d| d.envelope.id).collect();
    ids.extend(
        inbox(&mut bob, "bob", 0, None)
            .await
            .into_iter()
            .map(|d| d.envelope.id),
    );
    assert_eq!(
        ids,
        vec![second],
        "only what Bob had not collected; not {first}"
    );
}

async fn journal(c: &mut C, conversation: Option<&MessageId>) -> Vec<JournalEntry> {
    match c
        .request(Request::Journal {
            after: None,
            wait_ms: 0,
            conversation: conversation.cloned(),
            limit: None,
        })
        .await
        .unwrap()
    {
        Response::Journal { items, on, .. } => {
            assert!(on);
            items
        }
        other => panic!("{other:?}"),
    }
}

fn kinds(entries: &[JournalEntry]) -> Vec<String> {
    entries
        .iter()
        .map(|e| match e.data.get("direction").and_then(|d| d.as_str()) {
            Some(d) => format!("{} {d}", e.kind),
            None => e.kind.clone(),
        })
        .collect()
}

#[tokio::test]
async fn both_journals_follow_one_conversation_across_two_nodes() {
    let mut o = org(&[("alpha", "sash"), ("bravo", "bea")]);
    let alpha = start(&mut o, "alpha", &[]).await;
    let bravo = start(&mut o, "bravo", &[&alpha.link_addr]).await;
    let mut alice = join(&alpha.local, "alice").await;
    let carol = join(&alpha.local, "carol").await;
    let mut bob = join(&bravo.local, "bob").await;
    until_listed(&mut alice, "bea/bravo/bob", "bravo").await;
    until_listed(&mut bob, "sash/alpha/alice", "alpha").await;
    publish(
        &mut alice,
        draft(
            "alice",
            Recipient::Mesh,
            &InFlight {
                summary: "Retry library with exponential backoff".into(),
                repo: Some("github.com/alice/retry".into()),
                paths: vec!["src".into()],
                ..Default::default()
            },
            None,
        ),
    )
    .await;

    let (intent, n) = publish(
        &mut bob,
        draft("bob", Recipient::Mesh, &retry_intent("Wrap send()."), None),
    )
    .await;
    assert_eq!(n, 1);
    assert_eq!(inbox(&mut alice, "alice", 1_000, None).await.len(), 1);
    let finding = Finding {
        kind: FindingKind::Overlap,
        summary: "My retry library already does this.".into(),
        recommendation: None,
        about: vec![intent.clone()],
        urgency: Urgency::Interrupt,
        refs: vec![],
    };
    publish(
        &mut alice,
        draft(
            "alice",
            Recipient::Participant(pid("bea/bravo/bob")),
            &finding,
            Some(&intent),
        ),
    )
    .await;
    assert_eq!(inbox(&mut bob, "bob", 2_000, None).await.len(), 1);

    // On alpha: the intent came in, was checked against both of its
    // participants, its plan was fetched, Alice collected it and answered.
    let here = journal(&mut alice, Some(&intent)).await;
    let k = kinds(&here);
    assert!(k.contains(&"plan-fetched in".to_owned()), "{k:?}");
    assert!(k.contains(&"passed-on in".to_owned()), "{k:?}");
    assert!(k.contains(&"collected".to_owned()), "{k:?}");
    let checked = here.iter().find(|e| e.kind == "checked").expect("checked");
    let checks = checked.data["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 2, "{checks:?}");
    let outcome = |who: &str| {
        checks
            .iter()
            .find(|c| c["to"] == who)
            .map(|c| c["outcome"].as_str().unwrap().to_owned())
    };
    assert_eq!(outcome("alice").as_deref(), Some("delivered"));
    assert_eq!(outcome("carol").as_deref(), Some("below"));
    assert!(checks.iter().all(|c| c.get("threshold").is_some()));
    let answered = here
        .iter()
        .find(|e| e.kind == "published")
        .expect("alice's answer is in the same conversation");
    assert_eq!(answered.data["category"], "finding");
    assert_eq!(answered.data["in_reply_to"], intent.as_str());
    // No content: the plan and the finding's text are not in the journal.
    let text = serde_json::to_string(&here).unwrap();
    assert!(!text.contains("Wrap send") && !text.contains("already does"));

    // On bravo: published, the plan went on a match, passed on to alpha
    // and reached Alice; alpha fetched the plan; the finding came back.
    let there = journal(&mut bob, Some(&intent)).await;
    let k = kinds(&there);
    assert_eq!(k[0], "published", "{k:?}");
    assert_eq!(there[0].data["plan"], "on-match");
    let out = there
        .iter()
        .find(|e| e.kind == "passed-on" && e.data["direction"] == "out")
        .unwrap();
    assert_eq!(out.data["reached"][0], "sash/alpha/alice");
    assert!(k.contains(&"plan-fetched out".to_owned()), "{k:?}");
    assert!(
        there.iter().any(|e| e.kind == "passed-on"
            && e.data["direction"] == "in"
            && e.data["category"] == "finding"),
        "{k:?}"
    );

    // Both nodes noted the link; it belongs to no conversation.
    let all = journal(&mut bob, None).await;
    assert!(
        all.iter()
            .any(|e| e.kind == "link" && e.data["state"] == "linked" && e.conversation.is_none())
    );
    let _ = carol;
}

#[tokio::test]
async fn a_journal_read_waits_for_the_next_entry() {
    let mut o = org(&[("alpha", "sash")]);
    let alpha = start(&mut o, "alpha", &[]).await;
    let mut alice = join(&alpha.local, "alice").await;
    let mut reader = Client::connect(&alpha.local).await.unwrap();
    let next = match reader
        .request(Request::Journal {
            after: None,
            wait_ms: 0,
            conversation: None,
            limit: None,
        })
        .await
        .unwrap()
    {
        Response::Journal { next, .. } => next,
        other => panic!("{other:?}"),
    };
    let waiting = tokio::spawn(async move {
        reader
            .request(Request::Journal {
                after: Some(next),
                wait_ms: 5_000,
                conversation: None,
                limit: None,
            })
            .await
            .unwrap()
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    publish(
        &mut alice,
        draft("alice", Recipient::Mesh, &retry_intent("Steps."), None),
    )
    .await;
    match tokio::time::timeout(Duration::from_secs(2), waiting)
        .await
        .expect("woken by the publish")
        .unwrap()
    {
        Response::Journal { items, .. } => assert_eq!(items[0].kind, "published"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_client_note_lands_in_its_conversation_and_cannot_pose_as_the_node() {
    let mut o = org(&[("alpha", "sash")]);
    let alpha = start(&mut o, "alpha", &[]).await;
    let mut alice = join(&alpha.local, "alice").await;
    let (intent, _) = publish(
        &mut alice,
        draft("alice", Recipient::Mesh, &retry_intent("Steps."), None),
    )
    .await;
    let note = |kind: &str, data: serde_json::Value| Request::Note {
        participant: pid("alice"),
        kind: kind.into(),
        about: Some(intent.clone()),
        data,
    };
    let r = alice
        .request(note(
            "held",
            serde_json::json!({"window_s": 20, "ended": "timed-out", "by": "forged"}),
        ))
        .await
        .unwrap();
    assert!(matches!(r, Response::Noted { seq } if seq > 0), "{r:?}");
    let entries = journal(&mut alice, Some(&intent)).await;
    let held = entries.iter().find(|e| e.kind == "held").unwrap();
    assert_eq!(held.data["by"], "alice", "the node says who reported it");
    assert_eq!(held.data["ended"], "timed-out");

    for kind in ["checked", "published", "enroll", "revoke", "Not A Kind"] {
        let r = alice
            .request(note(kind, serde_json::json!({})))
            .await
            .unwrap();
        assert!(is_error(&r, ErrorCode::BadRequest), "{kind}: {r:?}");
    }
    let big = serde_json::json!({"x": "y".repeat(5_000)});
    assert!(is_error(
        &alice.request(note("held", big)).await.unwrap(),
        ErrorCode::BadRequest
    ));
    let stranger = Request::Note {
        participant: pid("mallory"),
        kind: "held".into(),
        about: None,
        data: serde_json::Value::Null,
    };
    assert!(is_error(
        &alice.request(stranger).await.unwrap(),
        ErrorCode::NotJoined
    ));
}

#[tokio::test]
async fn reports_reach_the_org_node_and_no_one_else() {
    let mut o = org(&[("org", "platform"), ("alpha", "sash"), ("bravo", "bea")]);
    let hub = start_as(&mut o, "org", &[], true).await;
    let alpha = start(&mut o, "alpha", &[&hub.link_addr]).await;
    let bravo = start(&mut o, "bravo", &[&hub.link_addr]).await;
    let mut alice = join_with(
        &alpha.local,
        "alice",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;
    let mut bob = join(&bravo.local, "bob").await;
    until_listed(&mut alice, "bea/bravo/bob", "bravo").await;
    until_listed(&mut bob, "sash/alpha/alice", "alpha").await;

    let (intent, n) = publish(
        &mut bob,
        draft(
            "bob",
            Recipient::Mesh,
            &retry_intent("Wrap send() with retries and exponential backoff."),
            None,
        ),
    )
    .await;
    assert_eq!(n, 1);
    assert_eq!(inbox(&mut alice, "alice", 1_000, None).await.len(), 1);
    publish(
        &mut alice,
        draft(
            "alice",
            Recipient::Participant(pid("bea/bravo/bob")),
            &finding_for(&intent, "Use mine."),
            Some(&intent),
        ),
    )
    .await;
    assert_eq!(inbox(&mut bob, "bob", 2_000, None).await.len(), 1);

    // A participant cannot send a report of its own.
    let r = bob
        .request(Request::Publish {
            draft: Draft {
                from: pid("bob"),
                to: Recipient::Mesh,
                category: CategoryId::new("report").unwrap(),
                concerns: vec![],
                in_reply_to: None,
                body: serde_json::json!({"plans": {"announced": 99}}),
            },
        })
        .await
        .unwrap();
    assert!(is_error(&r, ErrorCode::BadRequest), "{r:?}");

    bravo
        .node
        .report(noosphere_node::ReportLevel::Counts, 0)
        .await;
    let mut watch = Client::connect(&hub.local).await.unwrap();
    let mut got = vec![];
    for _ in 0..40 {
        got = journal(&mut watch, None)
            .await
            .into_iter()
            .filter(|e| e.kind == "reported")
            .collect();
        if !got.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(got.len(), 1, "the org node took one report");
    let r = &got[0].data;
    assert_eq!(r["node"], "bravo");
    assert_eq!(r["plans"]["announced"], 1);
    assert_eq!(r["plans"]["reached"], 1);
    assert_eq!(r["plans"]["answered"], 1);
    assert_eq!(r["findings"]["received"], 1);
    assert!(
        !serde_json::to_string(r).unwrap().contains(intent.as_str()),
        "counts carry no ids"
    );

    // Alpha is linked to the same org node and hears nothing of it.
    let here = journal(&mut alice, None).await;
    assert!(
        here.iter().all(|e| e.kind != "reported"),
        "{:?}",
        kinds(&here)
    );
    assert!(
        messages(&mut alice)
            .await
            .iter()
            .all(|m| m.category.as_str() != "report")
    );
}

#[tokio::test]
async fn a_restarted_node_keeps_who_had_joined_until_they_leave() {
    let dir = tempfile::tempdir().unwrap();
    let key = dir.path().join("bravo-key");
    let mut o = org(&[("org", "platform"), ("alpha", "sash"), ("bravo", "bea")]);
    key_from_file(&mut o, "bravo", &key);
    let hub = start_as(&mut o, "org", &[], true).await;
    let alpha = start(&mut o, "alpha", &[&hub.link_addr]).await;
    let bravo = start_with(&mut o, "bravo", &[&hub.link_addr], false, Some(dir.path())).await;
    let mut alice = join(&alpha.local, "alice").await;
    join_with(
        &bravo.local,
        "bob",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;
    until_listed(&mut alice, "bea/bravo/bob", "bravo").await;

    // Bravo's node restarts. Bob is on it again without joining: what
    // Alice publishes is held for him, and his inbox answers.
    bravo.stop().await;
    o.keys
        .insert("bravo".into(), NodeKey::load_or_create(&key).unwrap());
    let bravo = start_with(&mut o, "bravo", &[&hub.link_addr], false, Some(dir.path())).await;
    let mut admin = Client::connect(&bravo.local).await.unwrap();
    assert!(
        listed(&mut admin, "bob").await,
        "bob is back without joining"
    );
    let (id, _) = publish(
        &mut alice,
        draft(
            "alice",
            Recipient::Mesh,
            &retry_intent("Add retries."),
            None,
        ),
    )
    .await;
    let got = inbox_until(&mut admin, "bob", 1, 3_000).await;
    assert_eq!(got.len(), 1, "no NotJoined, and the intent arrived");
    assert_eq!(got[0].envelope.id, id);

    // Once Bob leaves, a restart does not bring him back.
    let r = admin
        .request(Request::Leave {
            participant: pid("bob"),
        })
        .await
        .unwrap();
    assert!(matches!(r, Response::Left), "{r:?}");
    bravo.stop().await;
    o.keys
        .insert("bravo".into(), NodeKey::load_or_create(&key).unwrap());
    let bravo = start_with(&mut o, "bravo", &[&hub.link_addr], false, Some(dir.path())).await;
    let mut admin = Client::connect(&bravo.local).await.unwrap();
    assert!(!listed(&mut admin, "bob").await);
}

#[tokio::test]
async fn a_refused_node_records_why_in_its_own_journal() {
    let mut o = org(&[("org", "platform"), ("stranger", "eve")]);
    // The org node's list leaves the stranger out; the stranger trusts the
    // org node.
    let everyone = o.trust.clone();
    let without: String = o
        .list
        .lines()
        .filter(|l| !l.ends_with(" stranger"))
        .map(|l| format!("{l}\n"))
        .collect();
    o.trust = Arc::new(TrustList::parse(&without, "test").unwrap());
    let hub = start_as(&mut o, "org", &[], true).await;
    o.trust = everyone;
    let stranger = start(&mut o, "stranger", &[&hub.link_addr]).await;

    let mut c = Client::connect(&stranger.local).await.unwrap();
    let mut refused = Vec::new();
    for _ in 0..100 {
        refused = journal(&mut c, None)
            .await
            .into_iter()
            .filter(|e| e.kind == "link" && e.data["state"] == "refused")
            .collect();
        if !refused.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert_eq!(refused[0].data["node"], "org");
    let reason = refused[0].data["reason"].as_str().unwrap();
    assert!(reason.contains("does not trust stranger"), "{reason}");

    // Retrying does not journal the same refusal again.
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    let again = journal(&mut c, None)
        .await
        .into_iter()
        .filter(|e| e.kind == "link" && e.data["state"] == "refused")
        .count();
    assert_eq!(again, 1);
}

/// The participant on an outbound-only node whose work overlaps Alice's.
async fn carol(lap: &Started) -> C {
    join_with(
        &lap.local,
        "carol",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await
}

#[tokio::test]
async fn a_node_that_cannot_be_reached_is_a_full_member() {
    let mut o = org(&[("org", "platform"), ("alpha", "sash"), ("lap", "lee")]);
    let hub = start_as(&mut o, "org", &[], true).await;
    let alpha = start(&mut o, "alpha", &[&hub.link_addr]).await;
    let lap = start_outbound(&mut o, "lap", &[&hub.link_addr]).await;
    let mut alice = join_with(
        &alpha.local,
        "alice",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;
    let mut carol = carol(&lap).await;

    // The org node lists Carol, over the link her node opened, and so
    // Alice's node lists her too.
    until_listed(&mut alice, "lee/lap/carol", "lap").await;
    until_listed(&mut carol, "sash/alpha/alice", "alpha").await;
    assert_eq!(hub.node.links().len(), 2);
    assert!(hub.node.links().iter().all(|(_, dialled)| !dialled));

    // Carol's intent reaches Alice, is counted, and Alice's node fetches
    // the plan from Carol's node through the org node.
    let (id, delivered) = publish(
        &mut carol,
        draft(
            "carol",
            Recipient::Mesh,
            &retry_intent("Wrap every call in a retry with jitter."),
            None,
        ),
    )
    .await;
    assert_eq!(delivered, 1, "Alice's delivery is counted");
    let got = inbox_until(&mut alice, "alice", 1, 3_000).await;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].envelope.id, id);
    let plan = got[0].envelope.body_as::<Intent>().unwrap().plan;
    assert_eq!(
        plan.as_deref(),
        Some("Wrap every call in a retry with jitter.")
    );

    // And the other way: the org node passes Alice's intent to Carol's
    // node at once, and counts it.
    let (id, delivered) = publish(
        &mut alice,
        draft(
            "alice",
            Recipient::Mesh,
            &retry_intent("Add retries."),
            None,
        ),
    )
    .await;
    assert_eq!(delivered, 1, "Carol's delivery is counted");
    let got = inbox_until(&mut carol, "carol", 1, 3_000).await;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].envelope.id, id);
}

#[tokio::test]
async fn what_a_node_that_cannot_be_reached_publishes_while_the_org_node_is_down_arrives_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut o = org(&[("org", "platform"), ("alpha", "sash"), ("lap", "lee")]);
    key_from_file(&mut o, "org", &dir.path().join("org-key"));
    let hub = start_as(&mut o, "org", &[], true).await;
    let addr = hub.link_addr.clone();
    let alpha = start(&mut o, "alpha", &[&addr]).await;
    let lap = start_outbound(&mut o, "lap", &[&addr]).await;
    let mut alice = join_with(
        &alpha.local,
        "alice",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;
    let mut carol = carol(&lap).await;
    until_listed(&mut alice, "lee/lap/carol", "lap").await;

    // The org node stops; Carol publishes meanwhile.
    hub.stop().await;
    let (id, delivered) = publish(
        &mut carol,
        draft(
            "carol",
            Recipient::Mesh,
            &retry_intent("Wrap every call in a retry with jitter."),
            None,
        ),
    )
    .await;
    assert_eq!(delivered, 0);

    // The org node comes back at the same address. Carol's node links
    // again, the org node catches up from it, and Alice gets the intent
    // once.
    o.keys.insert(
        "org".into(),
        NodeKey::load_or_create(&dir.path().join("org-key")).unwrap(),
    );
    let _hub = start_on(&mut o, "org", &[], true, None, &addr).await;
    let got = inbox_until(&mut alice, "alice", 1, 10_000).await;
    assert_eq!(got.len(), 1, "arrived after the org node came back");
    assert_eq!(got[0].envelope.id, id);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(inbox(&mut alice, "alice", 0, None).await.is_empty(), "once");
}

#[tokio::test]
async fn two_nodes_that_dial_each_other_keep_one_link() {
    let mut o = org(&[("ann", "ann"), ("ben", "ben")]);
    let ann = start(&mut o, "ann", &[]).await;
    let ben = start(&mut o, "ben", &[&ann.link_addr]).await;
    ann.node.link(&ben.link_addr);
    // Both keep the link the node whose name sorts first dialled.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let (x, y) = (ann.node.links(), ben.node.links());
        if x == [("ben".to_owned(), true)] && y == [("ann".to_owned(), false)] {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "ann has {x:?}, ben has {y:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // And stay that way.
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(ann.node.links(), [("ben".to_owned(), true)]);
    assert_eq!(ben.node.links(), [("ann".to_owned(), false)]);
}

/// Copies `r` to `w`, keeping a copy of every byte in `wire`.
async fn copy(
    mut r: tokio::net::tcp::OwnedReadHalf,
    mut w: tokio::net::tcp::OwnedWriteHalf,
    wire: Arc<std::sync::Mutex<Vec<u8>>>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut buf = vec![0u8; 8192];
    while let Ok(n) = r.read(&mut buf).await {
        if n == 0 {
            break;
        }
        wire.lock().unwrap().extend_from_slice(&buf[..n]);
        if w.write_all(&buf[..n]).await.is_err() {
            break;
        }
    }
}

#[tokio::test]
async fn nothing_on_a_link_can_be_read_on_the_wire() {
    use std::sync::Mutex;

    let mut o = org(&[("org", "platform"), ("alpha", "sash"), ("lap", "lee")]);
    let hub = start_as(&mut o, "org", &[], true).await;

    // A tap between Carol's node and the org node that keeps every byte.
    let tap = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tap_addr = tap.local_addr().unwrap().to_string();
    let wire: Arc<Mutex<Vec<u8>>> = Arc::default();
    {
        let wire = wire.clone();
        let to = hub.link_addr.clone();
        tokio::spawn(async move {
            while let Ok((inbound, _)) = tap.accept().await {
                let outbound = tokio::net::TcpStream::connect(&to).await.unwrap();
                let (ir, iw) = inbound.into_split();
                let (or, ow) = outbound.into_split();
                tokio::spawn(copy(ir, ow, wire.clone()));
                tokio::spawn(copy(or, iw, wire.clone()));
            }
        });
    }

    let alpha = start(&mut o, "alpha", &[&hub.link_addr]).await;
    let lap = start_outbound(&mut o, "lap", &[&tap_addr]).await;
    let mut alice = join_with(
        &alpha.local,
        "alice",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;
    let mut carol = join_with(
        &lap.local,
        "carol",
        Some("Retry library with exponential backoff"),
        Some(SharePlans::Full),
    )
    .await;
    until_listed(&mut alice, "lee/lap/carol", "lap").await;
    publish(
        &mut carol,
        draft(
            "carol",
            Recipient::Mesh,
            &retry_intent("Use the hush-hush backoff table."),
            None,
        ),
    )
    .await;
    let got = inbox_until(&mut alice, "alice", 1, 3_000).await;
    assert_eq!(got.len(), 1);

    let wire = wire.lock().unwrap().clone();
    assert!(wire.len() > 1_000, "the tap saw the link");
    let seen = |text: &str| wire.windows(text.len()).any(|w| w == text.as_bytes());
    for text in [
        "hush-hush",
        "Add a retry wrapper",
        "carol",
        "lee/lap",
        "hello",
        "nonce",
    ] {
        assert!(!seen(text), "{text:?} crossed the wire in clear");
    }
}

/// A node that reads its trust list from `trust` and reads it again every
/// 100 ms. Listens if `listen`.
async fn start_trusting(
    name: &str,
    key: NodeKey,
    trust: &std::path::Path,
    peers: &[&str],
    listen: bool,
) -> Started {
    start_trusting_with(name, key, trust, peers, listen, false, vec![]).await
}

/// As [`start_trusting`], as an org node if `hub`, and with the changes of
/// its own key `own`.
async fn start_trusting_with(
    name: &str,
    key: NodeKey,
    trust: &std::path::Path,
    peers: &[&str],
    listen: bool,
    hub: bool,
    own: Vec<noosphere_node::identity::KeyChange>,
) -> Started {
    let source = Arc::new(noosphere_node::TrustFile::open(trust).unwrap());
    let links = if listen {
        Some(TcpAcceptor::bind("127.0.0.1:0").await.unwrap())
    } else {
        None
    };
    let link_addr = links
        .as_ref()
        .map(|l| l.local_addr().unwrap().to_string())
        .unwrap_or_default();
    let node = Node::builder()
        .name(name)
        .person(name)
        .key(key)
        .trust(source)
        .hub(hub)
        .own_key_changes(own)
        .poll_every(Duration::from_millis(50))
        .build();
    node.watch_trust(Duration::from_millis(100));
    let (local, acceptor) = memory::pair();
    let mut tasks = vec![tokio::spawn(serve(node.clone(), acceptor)).abort_handle()];
    if let Some(links) = links {
        tasks.push(tokio::spawn(serve_links(node.clone(), links)).abort_handle());
    }
    for p in peers {
        node.link(p);
    }
    Started {
        node,
        local,
        link_addr,
        tasks,
    }
}

async fn until_links(node: &Node, want: usize) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while node.links().len() != want {
        assert!(
            tokio::time::Instant::now() < deadline,
            "{} has links {:?}, wanted {want}",
            node.name(),
            node.links()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_changed_trust_list_takes_effect_without_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (ann_key, ben_key) = (NodeKey::generate(), NodeKey::generate());
    let line = |k: &NodeKey, n: &str| format!("{} {n} {n}\n", k.public());
    let ann_trust = dir.path().join("ann-trust");
    let ben_trust = dir.path().join("ben-trust");
    std::fs::write(&ann_trust, line(&ann_key, "ann") + &line(&ben_key, "ben")).unwrap();
    std::fs::write(&ben_trust, line(&ann_key, "ann") + &line(&ben_key, "ben")).unwrap();
    let ann_public = ann_key.public();
    let ann = start_trusting("ann", ann_key, &ann_trust, &[], true).await;
    let ben = start_trusting("ben", ben_key, &ben_trust, &[&ann.link_addr], false).await;
    until_links(&ann.node, 1).await;

    // Ann takes Ben off her list: the open link closes, and Ben's node
    // cannot link again.
    std::fs::write(&ann_trust, format!("{ann_public} ann ann\n")).unwrap();
    until_links(&ann.node, 0).await;
    until_links(&ben.node, 0).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(ann.node.links().is_empty());

    // Ben gets a new key. Both lists get his new line; his node restarts
    // with it and links again, without Ann's node restarting.
    ben.stop().await;
    let new_key = NodeKey::generate();
    std::fs::write(
        &ann_trust,
        format!("{ann_public} ann ann\n") + &line(&new_key, "ben"),
    )
    .unwrap();
    std::fs::write(
        &ben_trust,
        format!("{ann_public} ann ann\n") + &line(&new_key, "ben"),
    )
    .unwrap();
    let ben = start_trusting("ben", new_key, &ben_trust, &[&ann.link_addr], false).await;
    until_links(&ann.node, 1).await;
    until_links(&ben.node, 1).await;

    // A broken edit changes nothing, and the node says why while it
    // lasts. A node name used twice is broken, even for two people.
    let good = std::fs::read_to_string(&ann_trust).unwrap();
    std::fs::write(
        &ann_trust,
        good.clone() + &line(&NodeKey::generate(), "ann"),
    )
    .unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(ann.node.links().len(), 1);
    let problem = trust_problem(&ann.node).await.expect("reported");
    assert!(
        problem
            .error
            .contains("node name ann is listed twice (first on line 1)"),
        "{}",
        problem.error
    );
    std::fs::write(&ann_trust, "half a line\n").unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(
        trust_problem(&ann.node)
            .await
            .unwrap()
            .error
            .contains("line 1")
    );
    std::fs::write(&ann_trust, good).unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(trust_problem(&ann.node).await, None);
    assert_eq!(ann.node.links().len(), 1);
}

async fn trust_problem(node: &Arc<Node>) -> Option<noosphere_transport::protocol::TrustProblem> {
    match node.handle(Request::Waiting).await {
        Response::Waiting { trust, .. } => trust,
        other => panic!("{other:?}"),
    }
}

/// The key `trust` (with the changes kept next to it) trusts for `node`.
fn trusted_key(trust: &std::path::Path, node: &str) -> Option<String> {
    noosphere_node::TrustFile::open(trust)
        .unwrap()
        .by_name(node)
        .map(|(k, _)| k)
}

#[tokio::test]
async fn a_new_key_signed_by_the_old_one_is_taken_across_the_org() {
    let dir = tempfile::tempdir().unwrap();
    let (org_key, ann_key) = (NodeKey::generate(), NodeKey::generate());
    // Ben's key is kept in a file, to try it again once it is replaced.
    let ben_file = dir.path().join("ben-key");
    let ben_key = NodeKey::load_or_create(&ben_file).unwrap();
    let list = format!(
        "{} platform org org\n{} ann ann\n{} ben ben\n",
        org_key.public(),
        ann_key.public(),
        ben_key.public()
    );
    let trust = |n: &str| {
        let path = dir.path().join(format!("{n}-trust"));
        std::fs::write(&path, &list).unwrap();
        path
    };
    let (org_trust, ann_trust, ben_trust) = (trust("org"), trust("ann"), trust("ben"));
    let (ben_new, change) = ben_key.rotate("ben", 1);
    let ben_new_public = ben_new.public();

    let hub = start_trusting_with("org", org_key, &org_trust, &[], true, true, vec![]).await;
    let ann = start_trusting("ann", ann_key, &ann_trust, &[&hub.link_addr], false).await;
    let ben = start_trusting("ben", ben_key, &ben_trust, &[&hub.link_addr], false).await;
    until_links(&hub.node, 2).await;

    // Ben replaces his key and restarts. No one edits a trust list.
    ben.stop().await;
    let ben = start_trusting_with(
        "ben",
        ben_new,
        &ben_trust,
        &[&hub.link_addr],
        false,
        false,
        vec![change],
    )
    .await;
    until_links(&ben.node, 1).await;
    assert_eq!(trusted_key(&org_trust, "ben"), Some(ben_new_public.clone()));
    // The org node passed the change on to Ann's node.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while trusted_key(&ann_trust, "ben").as_ref() != Some(&ben_new_public) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "ann never took ben's new key"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // The list itself is as the person wrote it.
    assert_eq!(std::fs::read_to_string(&ann_trust).unwrap(), list);

    // What Ben's node signs with the new key reaches Ann.
    let mut alice = join_with(
        &ann.local,
        "alice",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;
    let mut carol = join(&ben.local, "carol").await;
    until_listed(&mut alice, "ben/ben/carol", "ben").await;
    publish(
        &mut carol,
        draft(
            "carol",
            Recipient::Mesh,
            &retry_intent("Wrap send() with retries and exponential backoff."),
            None,
        ),
    )
    .await;
    assert_eq!(inbox_until(&mut alice, "alice", 1, 3_000).await.len(), 1);

    // The old key is refused from now on.
    let old = NodeKey::load_or_create(&ben_file).unwrap();
    let mut c = link_client(&hub.link_addr, &old).await;
    let r = link_as(&mut c, "ben", &old, "org").await;
    assert!(is_error(&r, ErrorCode::Unauthorized), "{r:?}");
}

#[tokio::test]
async fn a_refused_node_links_as_soon_as_it_is_trusted() {
    let dir = tempfile::tempdir().unwrap();
    let (ann_key, ben_key) = (NodeKey::generate(), NodeKey::generate());
    let line = |k: &NodeKey, n: &str| format!("{} {n} {n}\n", k.public());
    let ann_trust = dir.path().join("ann-trust");
    let ben_trust = dir.path().join("ben-trust");
    let both = line(&ann_key, "ann") + &line(&ben_key, "ben");
    std::fs::write(&ann_trust, line(&ann_key, "ann")).unwrap();
    std::fs::write(&ben_trust, &both).unwrap();
    let ann = start_trusting("ann", ann_key, &ann_trust, &[], true).await;
    let ben = start_trusting("ben", ben_key, &ben_trust, &[&ann.link_addr], false).await;
    // Refused at once, after 1 s and after 3 s: the next try is 4 s away.
    tokio::time::sleep(Duration::from_millis(3_500)).await;
    assert!(ben.node.links().is_empty());

    // Ann adds Ben. Her node tells his, which links at once.
    std::fs::write(&ann_trust, &both).unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_millis(1_500);
    while ben.node.links().is_empty() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "ben waited for its next retry"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A node that trusts whoever holds a certificate from the organisation's
/// signing key, listed in `issuers`, and shows its own certificate `cert`.
#[allow(clippy::too_many_arguments)]
async fn start_certified(
    name: &str,
    key: NodeKey,
    cert: noosphere_node::cert::NodeCert,
    issuers: &std::path::Path,
    dir: &std::path::Path,
    peers: &[&str],
    listen: bool,
    hub: bool,
) -> Started {
    let mut source = noosphere_node::cert::CertTrust::open(
        issuers,
        Some(dir.join(format!("{name}-certs.jsonl"))),
        None,
    )
    .unwrap();
    // An admin's revocations for this node to pass on, if there is a file.
    let revocations = dir.join(format!("{name}-revocations.jsonl"));
    if revocations.exists() {
        source = source.with_revocations_file(revocations);
    }
    let source = Arc::new(source);
    let links = if listen {
        Some(TcpAcceptor::bind("127.0.0.1:0").await.unwrap())
    } else {
        None
    };
    let link_addr = links
        .as_ref()
        .map(|l| l.local_addr().unwrap().to_string())
        .unwrap_or_default();
    let node = Node::builder()
        .name(name)
        .person(cert.subject.clone())
        .key(key)
        .trust(source)
        .own_cert(Some(cert))
        .hub(hub)
        .audit(
            noosphere_node::audit::Audit::open(&dir.join(format!("{name}-audit.jsonl"))).unwrap(),
        )
        .poll_every(Duration::from_millis(50))
        .build();
    node.watch_trust(Duration::from_millis(100));
    let (local, acceptor) = memory::pair();
    let mut tasks = vec![tokio::spawn(serve(node.clone(), acceptor)).abort_handle()];
    if let Some(links) = links {
        tasks.push(tokio::spawn(serve_links(node.clone(), links)).abort_handle());
    }
    for p in peers {
        node.link(p);
    }
    Started {
        node,
        local,
        link_addr,
        tasks,
    }
}

fn certify(
    org: &NodeKey,
    name: &str,
    key: &NodeKey,
    subject: &str,
    life_secs: u64,
    is_org: bool,
) -> noosphere_node::cert::NodeCert {
    let now = noosphere_node::cert::now_secs();
    noosphere_node::cert::issue(
        org,
        noosphere_node::cert::CertRequest {
            node: name.into(),
            key: key.public(),
            kind: noosphere_node::cert::CertKind::Person,
            subject: subject.into(),
            groups: vec![],
            org: is_org,
            issued: now,
            not_after: now + life_secs,
        },
    )
    .unwrap()
}

#[tokio::test]
async fn nodes_with_the_organisations_certificates_link_without_a_trust_list() {
    let dir = tempfile::tempdir().unwrap();
    let signing = NodeKey::generate();
    let issuers = dir.path().join("org-ca");
    std::fs::write(&issuers, format!("{} acme\n", signing.public())).unwrap();
    let (hub_key, ann_key, ben_key, eve_key) = (
        NodeKey::generate(),
        NodeKey::generate(),
        NodeKey::generate(),
        NodeKey::generate(),
    );
    let hub_cert = certify(&signing, "org", &hub_key, "platform", 3600, true);
    let ann_cert = certify(&signing, "ann", &ann_key, "ann", 3600, false);
    // Ben's certificate runs out in a few seconds.
    let ben_cert = certify(&signing, "ben", &ben_key, "ben", 6, false);
    // Eve's is signed by a key that is not the organisation's.
    let eve_cert = certify(&NodeKey::generate(), "eve", &eve_key, "eve", 3600, false);

    let d = dir.path();
    let hub = start_certified("org", hub_key, hub_cert, &issuers, d, &[], true, true).await;
    let ann = start_certified(
        "ann",
        ann_key,
        ann_cert,
        &issuers,
        d,
        &[&hub.link_addr],
        false,
        false,
    )
    .await;
    let ben = start_certified(
        "ben",
        ben_key,
        ben_cert,
        &issuers,
        d,
        &[&hub.link_addr],
        false,
        false,
    )
    .await;
    let eve = start_certified(
        "eve",
        eve_key,
        eve_cert,
        &issuers,
        d,
        &[&hub.link_addr],
        false,
        false,
    )
    .await;
    until_links(&hub.node, 2).await;
    until_links(&ann.node, 1).await;
    until_links(&ben.node, 1).await;

    // Ann's node learned Ben's certificate through the org node, and lists
    // his participant.
    let mut carol = join(&ben.local, "carol").await;
    let mut alice = join_with(
        &ann.local,
        "alice",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;
    until_listed(&mut alice, "ben/ben/carol", "ben").await;
    // What Ben's node signs is checked on Ann's against his certificate.
    publish(
        &mut carol,
        draft(
            "carol",
            Recipient::Mesh,
            &retry_intent("Wrap send() with retries and exponential backoff."),
            None,
        ),
    )
    .await;
    let got = inbox(&mut alice, "alice", 2_000, None).await;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].envelope.from.as_str(), "ben/ben/carol");

    // Eve never links: no one trusts the key that signed her certificate.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(eve.node.links().is_empty());
    assert_eq!(hub.node.links().len(), 2);

    // Ben's certificate expires: the org node closes his link, and he
    // cannot link again until he holds a new one.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while hub.node.links().len() != 1 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "ben's link stayed open"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(ben.node.links().is_empty());
    assert_eq!(ann.node.links().len(), 1);
}

#[tokio::test]
async fn a_revocation_on_the_org_node_closes_a_node_out_everywhere() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let signing = NodeKey::generate();
    let issuers = d.join("org-ca");
    std::fs::write(&issuers, format!("{} acme\n", signing.public())).unwrap();
    let (hub_key, ann_key, ben_key) = (
        NodeKey::generate(),
        NodeKey::generate(),
        NodeKey::generate(),
    );
    let hub_cert = certify(&signing, "org", &hub_key, "platform", 3600, true);
    let ann_cert = certify(&signing, "ann", &ann_key, "ann", 3600, false);
    let ben_cert = certify(&signing, "ben", &ben_key, "ben", 3600, false);
    let admin_file = d.join("org-revocations.jsonl");
    std::fs::write(&admin_file, "").unwrap();

    let hub = start_certified("org", hub_key, hub_cert, &issuers, d, &[], true, true).await;
    let ann = start_certified(
        "ann",
        ann_key,
        ann_cert,
        &issuers,
        d,
        &[&hub.link_addr],
        false,
        false,
    )
    .await;
    let ben = start_certified(
        "ben",
        ben_key,
        ben_cert,
        &issuers,
        d,
        &[&hub.link_addr],
        false,
        false,
    )
    .await;
    until_links(&hub.node, 2).await;
    until_links(&ann.node, 1).await;

    // Ben leaves the company: an admin revokes him on the org node.
    let r = noosphere_node::cert::revoke(
        &signing,
        Some("ben".into()),
        None,
        None,
        noosphere_node::cert::now_secs() + 1,
        "left",
    )
    .unwrap();
    std::fs::write(&admin_file, serde_json::to_string(&r).unwrap() + "\n").unwrap();
    until_links(&hub.node, 1).await;
    until_links(&ben.node, 0).await;

    // Ann's node took the revocation from the org node and keeps it.
    let ann_revoked = d.join("ann-certs.revoked.jsonl");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while noosphere_node::cert::read_revocations(&ann_revoked) != vec![r.clone()] {
        assert!(
            tokio::time::Instant::now() < deadline,
            "ann never took the revocation"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Ben stays out.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(ben.node.links().is_empty());
    assert_eq!(ann.node.links().len(), 1);
    // Both audit journals say who was revoked and where it came from,
    // once each.
    let revoked = |who: &str| -> Vec<serde_json::Value> {
        noosphere_node::audit::read(&d.join(format!("{who}-audit.jsonl")))
            .into_iter()
            .filter(|e| e["kind"] == "revoke")
            .collect()
    };
    let org = revoked("org");
    assert_eq!(org.len(), 1, "{org:?}");
    assert_eq!(org[0]["revoked"]["subject"], "ben");
    assert_eq!(org[0]["from"], "file");
    let ann = revoked("ann");
    assert_eq!(ann.len(), 1, "{ann:?}");
    assert_eq!(ann[0]["from"], "org");
}

/// An identity source that notes which node each certificate and key
/// change it is shown is for.
struct Counting {
    inner: Arc<dyn IdentitySource>,
    shown: std::sync::Mutex<Vec<String>>,
}

impl Counting {
    fn shown(&self) -> Vec<String> {
        self.shown.lock().unwrap().clone()
    }
}

impl IdentitySource for Counting {
    fn by_key(&self, key: &str) -> Option<noosphere_node::NodeIdentity> {
        self.inner.by_key(key)
    }
    fn by_name(&self, node: &str) -> Option<(String, noosphere_node::NodeIdentity)> {
        self.inner.by_name(node)
    }
    fn describe(&self) -> String {
        self.inner.describe()
    }
    fn key_changes(&self) -> Vec<noosphere_node::identity::KeyChange> {
        self.inner.key_changes()
    }
    fn take_key_change(
        &self,
        change: &noosphere_node::identity::KeyChange,
    ) -> noosphere_node::identity::KeyChangeOutcome {
        self.shown
            .lock()
            .unwrap()
            .push(format!("change {}", change.node));
        self.inner.take_key_change(change)
    }
    fn certificates(&self) -> Vec<noosphere_node::cert::NodeCert> {
        self.inner.certificates()
    }
    fn take_certificate(
        &self,
        cert: &noosphere_node::cert::NodeCert,
    ) -> noosphere_node::cert::CertOutcome {
        self.shown
            .lock()
            .unwrap()
            .push(format!("cert {}", cert.node));
        self.inner.take_certificate(cert)
    }
}

#[tokio::test]
async fn a_node_that_has_not_proved_its_key_is_shown_and_costs_little() {
    let dir = tempfile::tempdir().unwrap();
    let signing = NodeKey::generate();
    let issuers = dir.path().join("org-ca");
    std::fs::write(&issuers, format!("{} acme\n", signing.public())).unwrap();
    let (hub_key, ann_key, ben_key, cy_key) = (
        NodeKey::generate(),
        NodeKey::generate(),
        NodeKey::generate(),
        NodeKey::generate(),
    );
    let hub_cert = certify(&signing, "org", &hub_key, "platform", 3600, true);
    let ann_cert = certify(&signing, "ann", &ann_key, "ann", 3600, false);
    let ben_cert = certify(&signing, "ben", &ben_key, "ben", 3600, false);
    let cy_cert = certify(&signing, "cy", &cy_key, "cy", 3600, false);
    let source = Arc::new(Counting {
        inner: Arc::new(noosphere_node::cert::CertTrust::open(&issuers, None, None).unwrap()),
        shown: Default::default(),
    });
    let links = TcpAcceptor::bind("127.0.0.1:0").await.unwrap();
    let addr = links.local_addr().unwrap().to_string();
    let hub = Node::builder()
        .name("org")
        .person("platform")
        .key(hub_key)
        .trust(source.clone() as Arc<dyn IdentitySource>)
        .own_cert(Some(hub_cert.clone()))
        .hub(true)
        .build();
    let _serving = tokio::spawn(serve_links(hub.clone(), links));
    // The org node knows Ben's certificate: the roster it could hand out.
    source.take_certificate(&ben_cert);

    // Anyone gets the org node's own certificate in its challenge, and
    // nothing else.
    let mallory = NodeKey::generate();
    let mut c = link_client(&addr, &mallory).await;
    let r = c
        .request(Request::Hello {
            node: "mallory".into(),
            nonce: "n0nce".into(),
        })
        .await
        .unwrap();
    let Response::Challenge {
        nonce,
        certs,
        changes,
        ..
    } = r
    else {
        panic!("{r:?}")
    };
    assert_eq!(*certs, vec![hub_cert.clone()]);
    assert!(changes.iter().all(|c| c.node == "org"), "{changes:?}");

    // An untrusted key showing Ann's real certificate and a change of a key
    // no one knows: refused, and neither is even looked at.
    let (_, change) = NodeKey::generate().rotate("ghost", 1);
    source.shown.lock().unwrap().clear();
    let r = c
        .request(Request::Link {
            node: "mallory".into(),
            addr: None,
            key: mallory.public(),
            proof: mallory.sign(&noosphere_node::identity::dial_message(
                &nonce, "mallory", "org",
            )),
            changes: vec![change],
            certs: vec![ann_cert.clone(), ben_cert.clone()],
        })
        .await
        .unwrap();
    assert!(is_error(&r, ErrorCode::Unauthorized), "{r:?}");
    assert!(source.shown().is_empty(), "{:?}", source.shown());
    assert!(source.certificates().iter().all(|c| c.node != "ann"));

    // Ann, holding her key, links with her certificate and Cy's: her own
    // is taken to trust her, Cy's once she has proved her key.
    let mut c = link_client(&addr, &ann_key).await;
    let r = c
        .request(Request::Hello {
            node: "ann".into(),
            nonce: "n0nce".into(),
        })
        .await
        .unwrap();
    let Response::Challenge { nonce, .. } = r else {
        panic!("{r:?}")
    };
    let r = c
        .request(Request::Link {
            node: "ann".into(),
            addr: None,
            key: ann_key.public(),
            proof: ann_key.sign(&noosphere_node::identity::dial_message(
                &nonce, "ann", "org",
            )),
            changes: vec![],
            certs: vec![cy_cert.clone(), ann_cert.clone()],
        })
        .await
        .unwrap();
    assert_eq!(r, Response::Linked { node: "org".into() });
    assert_eq!(source.shown(), vec!["cert ann", "cert cy"]);
    assert!(source.certificates().iter().any(|c| c.node == "cy"));
}

#[tokio::test]
async fn a_link_connection_must_link_in_time_and_few_may_wait() {
    let mut o = org(&[("alpha", "sash"), ("bravo", "bea")]);
    let bravo_key = o.keys.remove("bravo").unwrap();
    let node = Node::builder()
        .name("alpha")
        .person("sash")
        .key(o.keys.remove("alpha").unwrap())
        .trust(o.trust.clone())
        .poll_every(Duration::from_millis(50))
        .build();
    let links = TcpAcceptor::bind("127.0.0.1:0").await.unwrap();
    let addr = links.local_addr().unwrap().to_string();
    let limits = noosphere_node::LinkLimits {
        deadline: Duration::from_millis(1_500),
        idle: Duration::from_millis(1_000),
        unlinked: 2,
        ..Default::default()
    };
    let _serving = tokio::spawn(noosphere_node::serve_links_with(
        node.clone(),
        links,
        limits,
    ));

    // Encrypted, then silent: closed once the wait is up.
    let mut quiet = link_client(&addr, &bravo_key).await;
    tokio::time::sleep(Duration::from_millis(1_300)).await;
    assert!(quiet.request(Request::Ping).await.is_err(), "closed");

    // Two may wait at once; a third is closed before its handshake.
    let first = link_client(&addr, &bravo_key).await;
    let _second = link_client(&addr, &bravo_key).await;
    assert!(
        noosphere_node::dial_encrypted(&addr, &bravo_key)
            .await
            .is_err()
    );
    // One goes: there is room again, and a link that comes in time links.
    drop(first);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut c = link_client(&addr, &bravo_key).await;
    let r = link_as(&mut c, "bravo", &bravo_key, "alpha").await;
    assert_eq!(
        r,
        Response::Linked {
            node: "alpha".into()
        }
    );
    // Linked, it no longer counts as waiting.
    let _third = link_client(&addr, &bravo_key).await;
    // A linked connection has no such wait.
    let (reader, writer) = c.into_parts();
    let c = TwoWay::start(
        reader,
        writer,
        Arc::new(|r| {
            Box::pin(async move {
                match r {
                    Request::Participants => Response::Participants { items: vec![] },
                    _ => Response::error(ErrorCode::NotFound, "nothing here"),
                }
            })
        }),
    );
    tokio::time::sleep(Duration::from_millis(1_700)).await;
    let r = c.request(Request::Ping).await.unwrap();
    assert!(matches!(r, Response::Pong { .. }), "{r:?}");
}

#[tokio::test]
async fn nodes_whose_names_give_the_same_id_tag_are_told_apart() {
    // `ann.laptop` and `ann_laptop` end their message ids the same way.
    let mut o = org(&[("ann.laptop", "ann"), ("ann_laptop", "bea")]);
    let here = start(&mut o, "ann.laptop", &[]).await;
    let there = start(&mut o, "ann_laptop", &[&here.link_addr]).await;
    until_links(&here.node, 1).await;
    let mut bob = join(&there.local, "bob").await;
    let (intent_id, _) = publish(
        &mut bob,
        draft(
            "bob",
            Recipient::Mesh,
            &retry_intent("Wrap send() with retries and exponential backoff."),
            None,
        ),
    )
    .await;
    let mut admin = Client::connect(&here.local).await.unwrap();
    for _ in 0..60 {
        if messages(&mut admin).await.iter().any(|e| e.id == intent_id) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Alice joins later: the intent from the other node is hers to see,
    // not taken for one published here, and its plan is fetched.
    let mut alice = join_with(
        &here.local,
        "alice",
        Some("Retry library with exponential backoff"),
        None,
    )
    .await;
    let got = inbox_until(&mut alice, "alice", 1, 3_000).await;
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].envelope.id, intent_id);
    assert_eq!(got[0].envelope.from.as_str(), "bea/ann_laptop/bob");
    assert!(got[0].envelope.body_as::<Intent>().unwrap().plan.is_some());
}

/// An org node holding, for Carol on charlie, a finding from alpha, one
/// from bravo, and one more from alpha; and charlie, which trusts bravo
/// only as `bravo_line` says, starting to catch up from the org node. Its
/// cursors are kept in `dir`.
async fn catch_up_with(
    dir: &std::path::Path,
    bravo_line: Option<String>,
) -> (Started, Started, C, std::path::PathBuf) {
    catch_up_at(dir, bravo_line, None).await
}

/// [`catch_up_with`], with charlie on `clock` if given.
async fn catch_up_at(
    dir: &std::path::Path,
    bravo_line: Option<String>,
    clock: Option<Arc<dyn noosphere_node::Clock>>,
) -> (Started, Started, C, std::path::PathBuf) {
    let charlie_key = NodeKey::generate();
    let mut o = org(&[("org", "platform"), ("alpha", "sash"), ("bravo", "bea")]);
    o.list
        .push_str(&format!("{} carl charlie\n", charlie_key.public()));
    o.trust = Arc::new(TrustList::parse(&o.list, "test").unwrap());
    let trust_file = dir.join("charlie-trust");
    let mut lines: String = o
        .list
        .lines()
        .filter(|l| !l.ends_with(" bravo"))
        .map(|l| format!("{l}\n"))
        .collect();
    if let Some(l) = bravo_line {
        lines.push_str(&l);
    }
    std::fs::write(&trust_file, lines).unwrap();

    let hub = start_as(&mut o, "org", &[], true).await;
    let alpha = start(&mut o, "alpha", &[&hub.link_addr]).await;
    let bravo = start(&mut o, "bravo", &[&hub.link_addr]).await;
    until_links(&hub.node, 2).await;
    let mut ann = join(&alpha.local, "ann").await;
    let mut bob = join(&bravo.local, "bob").await;
    let about = MessageId::new("1-0-elsewhere").unwrap();
    let carol = Recipient::Participant(pid("carl/charlie/carol"));
    for (who, n) in [("ann", 1), ("bob", 2), ("ann", 3)] {
        let c = if who == "ann" { &mut ann } else { &mut bob };
        publish(
            c,
            draft(
                who,
                carol.clone(),
                &finding_for(&about, &format!("{n}")),
                None,
            ),
        )
        .await;
    }

    let mut builder = Node::builder()
        .name("charlie")
        .person("carl")
        .key(charlie_key)
        .trust(Arc::new(
            noosphere_node::TrustFile::open(&trust_file).unwrap(),
        ))
        .cursor_file(dir.join("cursors.json"))
        .poll_every(Duration::from_millis(50));
    if let Some(clock) = clock {
        builder = builder.clock(clock);
    }
    let node = builder.build();
    node.watch_trust(Duration::from_millis(100));
    let (local, acceptor) = memory::pair();
    let tasks = vec![tokio::spawn(serve(node.clone(), acceptor)).abort_handle()];
    let c = join(&local, "carol").await;
    node.link(&hub.link_addr);
    let charlie = Started {
        node,
        local,
        link_addr: String::new(),
        tasks,
    };
    (hub, charlie, c, trust_file)
}

/// The cursors a node saved, by node; none without the file.
fn saved_cursors(path: &std::path::Path) -> serde_json::Map<String, serde_json::Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

async fn waiting(node: &Arc<Node>) -> Vec<noosphere_transport::protocol::WaitingItem> {
    match node.handle(Request::Waiting).await {
        Response::Waiting { items, .. } => items,
        other => panic!("{other:?}"),
    }
}

fn of_kind<'a>(entries: &'a [JournalEntry], kind: &str) -> Vec<&'a JournalEntry> {
    entries.iter().filter(|e| e.kind == kind).collect()
}

fn summaries(got: &[Delivered]) -> Vec<String> {
    let mut s: Vec<String> = got
        .iter()
        .map(|d| d.envelope.body_as::<Finding>().unwrap().summary)
        .collect();
    s.sort();
    s
}

#[tokio::test]
async fn a_catch_up_waits_for_what_it_cannot_take_yet() {
    let dir = tempfile::tempdir().unwrap();
    let (_hub, _charlie, mut carol, trust_file) = catch_up_with(dir.path(), None).await;
    let cursors = dir.path().join("cursors.json");

    // Bravo is not trusted on charlie yet: the rest arrives, and the
    // cursor stays before bravo's finding.
    let got = inbox_until(&mut carol, "carol", 2, 3_000).await;
    assert_eq!(summaries(&got), vec!["1", "3"]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(inbox(&mut carol, "carol", 0, None).await.is_empty());
    assert!(
        saved_cursors(&cursors).is_empty(),
        "the cursor did not move past it"
    );
    // Charlie says what waits, and why, once in its journal, and does not
    // write a `caught-up` entry at every poll.
    let w = waiting(&_charlie.node).await;
    assert_eq!(w.len(), 1, "{w:?}");
    assert_eq!((w[0].origin.as_str(), w[0].via.as_str()), ("bravo", "org"));
    assert_eq!(w[0].from.as_str(), "bea/bravo/bob");
    assert!(w[0].untrusted);
    assert_eq!(w[0].drop_at_ms - w[0].since_ms, 600_000);
    let entries = journal(&mut carol, None).await;
    let noted = of_kind(&entries, "waiting");
    assert_eq!(noted.len(), 1, "{noted:?}");
    assert_eq!(noted[0].data["origin"], "bravo");
    assert!(noted[0].conversation.is_some());
    let caught = of_kind(&entries, "caught-up");
    assert!(
        (1..=3).contains(&caught.len()),
        "one entry per change, not per poll: {caught:?}"
    );

    // Charlie comes to trust bravo: its finding arrives at the next poll,
    // once, and the cursor moves on.
    let bravo_line = _hub
        .node
        .identity_source()
        .unwrap()
        .by_name("bravo")
        .map(|(k, _)| format!("{k} bea bravo\n"))
        .unwrap();
    let mut text = std::fs::read_to_string(&trust_file).unwrap();
    text.push_str(&bravo_line);
    std::fs::write(&trust_file, text).unwrap();
    let got = inbox_until(&mut carol, "carol", 1, 3_000).await;
    assert_eq!(summaries(&got), vec!["2"]);
    assert!(saved_cursors(&cursors).contains_key("org"));
    assert!(waiting(&_charlie.node).await.is_empty());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(inbox(&mut carol, "carol", 0, None).await.is_empty());
}

struct ManualClock(std::sync::atomic::AtomicU64);

impl noosphere_node::Clock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[tokio::test]
async fn what_waits_too_long_is_dropped_and_journalled() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(ManualClock(
        (std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64)
            .into(),
    ));
    let (_hub, charlie, mut carol, _) = catch_up_at(dir.path(), None, Some(clock.clone())).await;
    inbox_until(&mut carol, "carol", 2, 3_000).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while waiting(&charlie.node).await.is_empty() {
        assert!(tokio::time::Instant::now() < deadline, "nothing waits");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    clock
        .0
        .fetch_add(11 * 60_000, std::sync::atomic::Ordering::SeqCst);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let entries = journal(&mut carol, None).await;
        if let [given] = of_kind(&entries, "gave-up")[..] {
            assert_eq!(given.data["origin"], "bravo");
            assert_eq!(given.data["untrusted"], true);
            assert!(given.conversation.is_some());
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "never gave up");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(waiting(&charlie.node).await.is_empty());
}

#[tokio::test]
async fn a_catch_up_moves_past_what_can_never_be_taken() {
    let dir = tempfile::tempdir().unwrap();
    // Charlie trusts another key as bravo's: bravo's signature never
    // checks out there.
    let wrong = format!("{} bea bravo\n", NodeKey::generate().public());
    let (_hub, _charlie, mut carol, _) = catch_up_with(dir.path(), Some(wrong)).await;
    let cursors = dir.path().join("cursors.json");
    let got = inbox_until(&mut carol, "carol", 2, 3_000).await;
    assert_eq!(summaries(&got), vec!["1", "3"]);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while !saved_cursors(&cursors).contains_key("org") {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the cursor moved on"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A local acceptor whose first `accept` fails as when the process is out
/// of file descriptors.
struct OutOfFiles {
    inner: memory::MemoryAcceptor,
    failed: bool,
}

impl noosphere_transport::Acceptor for OutOfFiles {
    type Stream = DuplexStream;

    async fn accept(&mut self) -> std::io::Result<DuplexStream> {
        if !self.failed {
            self.failed = true;
            return Err(std::io::Error::from_raw_os_error(24));
        }
        self.inner.accept().await
    }
}

#[tokio::test]
async fn a_failed_accept_does_not_stop_a_listener() {
    use noosphere_transport::Dialer;
    let mut o = org(&[("alpha", "sash"), ("bravo", "bea")]);
    let bravo_key = o.keys.remove("bravo").unwrap();
    let node = Node::builder()
        .name("alpha")
        .person("sash")
        .key(o.keys.remove("alpha").unwrap())
        .trust(o.trust.clone())
        .build();
    let (local, acceptor) = memory::pair();
    let served = tokio::spawn(serve(
        node.clone(),
        OutOfFiles {
            inner: acceptor,
            failed: false,
        },
    ));
    let (links, link_acceptor) = memory::pair();
    let _links = tokio::spawn(serve_links(
        node.clone(),
        OutOfFiles {
            inner: link_acceptor,
            failed: false,
        },
    ));

    let mut c = Client::connect(&local).await.unwrap();
    let r = c.request(Request::Ping).await.unwrap();
    assert!(matches!(r, Response::Pong { .. }), "{r:?}");

    let stream = links.dial().await.unwrap();
    let enc = noosphere_transport::noise::dial(stream, &bravo_key.link_key())
        .await
        .unwrap();
    let mut l = Client::new(Box::new(enc.stream) as BoxStream);
    let r = l
        .request(Request::Hello {
            node: "bravo".into(),
            nonce: "n0nce".into(),
        })
        .await
        .unwrap();
    assert!(matches!(r, Response::Challenge { .. }), "{r:?}");

    // A listener that is gone for good still ends.
    drop(c);
    drop(local);
    let r = tokio::time::timeout(Duration::from_secs(2), served)
        .await
        .expect("serve ended")
        .unwrap();
    assert!(r.is_err());
}

#[tokio::test]
async fn a_participant_id_too_long_to_name_elsewhere_cannot_join() {
    let mut o = org(&[("alpha", "sash")]);
    let alpha = start(&mut o, "alpha", &[]).await;
    // Elsewhere it is `sash/alpha/` and the id: at most 128 characters.
    let fits = "a".repeat(128 - "sash/alpha/".len());
    join(&alpha.local, &fits).await;
    let mut c = Client::connect(&alpha.local).await.unwrap();
    let r = c
        .request(Request::Join {
            participant: pid(&format!("{fits}b")),
            presence: Presence {
                name: "long".into(),
                purpose: None,
                repos: vec![],
                uses: vec![],
                owner: None,
                harness: None,
            },
            layers: Layers::new(),
        })
        .await
        .unwrap();
    match r {
        Response::Error {
            code: ErrorCode::BadRequest,
            message,
        } => assert!(message.contains("too long"), "{message}"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn an_org_node_keeps_only_what_a_report_has() {
    let mut o = org(&[("org", "platform"), ("alpha", "sash")]);
    let alpha_key = o.keys.remove("alpha").unwrap();
    let hub = start_as(&mut o, "org", &[], true).await;
    let mut c = link_client(&hub.link_addr, &alpha_key).await;
    let r = link_as(&mut c, "alpha", &alpha_key, "org").await;
    assert!(matches!(r, Response::Linked { .. }), "{r:?}");
    let (reader, writer) = c.into_parts();
    let c = TwoWay::start(
        reader,
        writer,
        Arc::new(|r| {
            Box::pin(async move {
                match r {
                    Request::Participants => Response::Participants { items: vec![] },
                    _ => Response::error(ErrorCode::NotFound, "nothing here"),
                }
            })
        }),
    );
    let report = |n: u64, body: serde_json::Value| {
        let e = Envelope {
            id: MessageId::new(format!("{n}-0-alpha")).unwrap(),
            from: pid("sash/alpha/node"),
            to: Recipient::Mesh,
            category: CategoryId::new("report").unwrap(),
            concerns: vec![],
            in_reply_to: None,
            sent_at_ms: n,
            body,
        };
        Request::Relay {
            signature: alpha_key.sign_envelope(&e),
            envelope: e,
            origin: "alpha".into(),
        }
    };

    // Too big, or lines per plan at the counts level: refused.
    let big = serde_json::json!({"level": "counts", "padding": "x".repeat(600 * 1024)});
    let r = c.request(report(1, big)).await.unwrap();
    assert!(is_error(&r, ErrorCode::BadRequest), "{r:?}");
    let leaky = serde_json::json!({"level": "counts", "conversations": [{"id": "p1"}]});
    let r = c.request(report(2, leaky)).await.unwrap();
    assert!(is_error(&r, ErrorCode::BadRequest), "{r:?}");

    // A field a report does not have is not kept in the journal.
    let odd = serde_json::json!({"level": "counts", "plans": {"announced": 2}, "notes": "hello"});
    let r = c.request(report(3, odd)).await.unwrap();
    assert!(matches!(r, Response::Relayed { .. }), "{r:?}");
    let mut watch = Client::connect(&hub.local).await.unwrap();
    let got: Vec<JournalEntry> = journal(&mut watch, None)
        .await
        .into_iter()
        .filter(|e| e.kind == "reported")
        .collect();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].data["plans"]["announced"], 2);
    assert_eq!(got[0].data["node"], "alpha");
    assert!(got[0].data.get("notes").is_none(), "{:?}", got[0].data);
}
