//! Two linked nodes, as on two machines: real TCP between the nodes, and
//! each participant on its own node's local transport.

use std::sync::Arc;
use std::time::Duration;

use noosphere_core::config::{Layer, Layers, PartialConfig};
use noosphere_core::{
    Body, CategoryId, Envelope, Finding, FindingKind, InFlight, Intent, MessageId, ParticipantId,
    Presence, Recipient, Urgency,
};
use noosphere_node::{Node, serve, serve_links};
use noosphere_transport::memory::{self, MemoryDialer};
use noosphere_transport::protocol::{Delivered, Draft, ErrorCode, ParticipantInfo, Seat};
use noosphere_transport::tcp::{TcpAcceptor, TcpDialer};
use noosphere_transport::{Client, Request, Response};
use tokio::io::DuplexStream;

type C = Client<DuplexStream>;
const KEY: &str = "a-shared-key-for-tests";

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
}

/// A node with a local transport and a link listener on localhost.
async fn start(name: &str, peers: &[&str]) -> Started {
    let links = TcpAcceptor::bind("127.0.0.1:0").await.unwrap();
    let link_addr = links.local_addr().unwrap().to_string();
    let node = Node::builder()
        .name(name)
        .link_key(KEY)
        .advertise(link_addr.clone())
        .poll_every(Duration::from_millis(50))
        .build();
    let (local, acceptor) = memory::pair();
    tokio::spawn(serve(node.clone(), acceptor));
    tokio::spawn(serve_links(node.clone(), links));
    for p in peers {
        node.link(p);
    }
    Started {
        node,
        local,
        link_addr,
    }
}

async fn join(dialer: &MemoryDialer, who: &str) -> C {
    let mut c = Client::connect(dialer).await.unwrap();
    let r = c
        .request(Request::Join {
            participant: pid(who),
            presence: Presence {
                name: format!("{who}'s session"),
                purpose: None,
                repos: vec![],
                uses: vec![],
                owner: None,
            },
            layers: Layers::new().with(
                Layer::Instance,
                PartialConfig {
                    participate: Some(true),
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

#[tokio::test]
async fn an_overlap_is_caught_across_two_nodes() {
    // Only beauty is told about prime; prime links back on its own.
    let prime = start("prime", &[]).await;
    let beauty = start("beauty", &[&prime.link_addr]).await;

    let mut alice = join(&prime.local, "alice").await;
    let mut bob = join(&beauty.local, "bob").await;
    until_listed(&mut alice, "bob", "beauty").await;
    until_listed(&mut bob, "alice", "prime").await;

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
            },
            None,
        ),
    )
    .await;

    // Bob's intent is scored on prime, against Alice's profile there.
    let (intent_id, n) = publish(
        &mut bob,
        draft(
            "bob",
            Recipient::Mesh,
            &Intent {
                summary: "Add a retry wrapper to the HTTP client".into(),
                repo: Some("github.com/bob/api".into()),
                paths: vec!["src/http".into()],
                plan: Some("Wrap send() with retries and exponential backoff.".into()),
            },
            None,
        ),
    )
    .await;
    assert_eq!(n, 1, "delivered to Alice on the other node");
    assert!(intent_id.as_str().ends_with("-beauty"), "{intent_id}");

    let got = inbox(&mut alice, "alice", 1_000, None).await;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].envelope.id, intent_id);
    assert!(
        got[0].reasons.iter().any(|r| r.contains("retry")),
        "{:?}",
        got[0].reasons
    );

    // Alice answers Bob by name; it reaches his session's home queue.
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
            },
            Some(&intent_id),
        ),
    )
    .await;
    assert_eq!(n, 1);
    assert!(finding_id.as_str().ends_with("-prime"));
    let replies = inbox(&mut bob, "bob", 1_000, Some(&intent_id)).await;
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].envelope.id, finding_id);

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
                },
                None,
            ),
        })
        .await
        .unwrap();
    assert!(
        matches!(
            r,
            Response::Error {
                code: ErrorCode::NotJoined,
                ..
            }
        ),
        "{r:?}"
    );
    drop(beauty.node);
}

async fn link_client(addr: &str) -> Client<tokio::net::TcpStream> {
    use noosphere_transport::Dialer;
    Client::new(TcpDialer::new(addr).dial().await.unwrap())
}

#[tokio::test]
async fn links_need_the_key_and_can_only_relay() {
    let prime = start("prime", &[]).await;
    let mut alice = join(&prime.local, "alice").await;

    // Nothing before the key, and a wrong key gets nowhere.
    let mut c = link_client(&prime.link_addr).await;
    let r = c.request(Request::Participants).await.unwrap();
    assert!(
        matches!(
            r,
            Response::Error {
                code: ErrorCode::Unauthorized,
                ..
            }
        ),
        "{r:?}"
    );
    let mut c = link_client(&prime.link_addr).await;
    let r = c
        .request(Request::Link {
            node: "mallory".into(),
            addr: None,
            key: "not-the-key-at-all".into(),
        })
        .await
        .unwrap();
    assert!(
        matches!(
            r,
            Response::Error {
                code: ErrorCode::Unauthorized,
                ..
            }
        ),
        "{r:?}"
    );

    // With the key: participants and relays, but no client requests, and
    // no speaking for prime's own participants.
    let mut c = link_client(&prime.link_addr).await;
    let r = c
        .request(Request::Link {
            node: "other".into(),
            addr: None,
            key: KEY.into(),
        })
        .await
        .unwrap();
    assert_eq!(
        r,
        Response::Linked {
            node: "prime".into()
        }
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
    assert!(
        matches!(
            r,
            Response::Error {
                code: ErrorCode::Unauthorized,
                ..
            }
        ),
        "{r:?}"
    );
    let spoof = Envelope {
        id: MessageId::new("1-0-other").unwrap(),
        from: pid("alice"),
        to: Recipient::Mesh,
        category: CategoryId::new("intent").unwrap(),
        concerns: vec![],
        in_reply_to: None,
        sent_at_ms: 1,
        body: serde_json::to_value(Intent {
            summary: "x".into(),
            repo: None,
            paths: vec![],
            plan: None,
        })
        .unwrap(),
    };
    let r = c.request(Request::Relay { envelope: spoof }).await.unwrap();
    assert!(
        matches!(
            r,
            Response::Error {
                code: ErrorCode::Unauthorized,
                ..
            }
        ),
        "{r:?}"
    );

    // An addressed relay is delivered once, however often it arrives.
    let to_alice = Envelope {
        id: MessageId::new("2-0-other").unwrap(),
        from: pid("zed"),
        to: Recipient::Participant(pid("alice")),
        category: CategoryId::new("intent").unwrap(),
        concerns: vec![],
        in_reply_to: None,
        sent_at_ms: 2,
        body: serde_json::to_value(Intent {
            summary: "hello".into(),
            repo: None,
            paths: vec![],
            plan: None,
        })
        .unwrap(),
    };
    for expected in [1, 0] {
        let r = c
            .request(Request::Relay {
                envelope: to_alice.clone(),
            })
            .await
            .unwrap();
        match r {
            Response::Relayed { delivered } => assert_eq!(delivered.len(), expected),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(inbox(&mut alice, "alice", 0, None).await.len(), 1);

    // The local socket takes no link requests.
    let r = alice
        .request(Request::Relay { envelope: to_alice })
        .await
        .unwrap();
    assert!(
        matches!(
            r,
            Response::Error {
                code: ErrorCode::Unauthorized,
                ..
            }
        ),
        "{r:?}"
    );
}

#[tokio::test]
async fn an_unreachable_peer_does_not_hold_up_publishing() {
    // A port nobody listens on.
    let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let dead_addr = dead.local_addr().unwrap().to_string();
    drop(dead);
    let prime = start("prime", &[&dead_addr]).await;
    let mut alice = join(&prime.local, "alice").await;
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
            },
            None,
        ),
    )
    .await;
    assert_eq!(n, 0);
    assert!(started.elapsed() < Duration::from_millis(500));
    assert_eq!(participants(&mut alice).await.len(), 1);
}
