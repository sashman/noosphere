//! End to end through the transport: the Alice and Bob scenario, with the
//! node and its clients in one process.

use std::time::{Duration, Instant};

use noosphere_core::config::{Layer, Layers, PartialConfig};
use noosphere_core::{
    Body, CategoryId, Finding, FindingKind, InFlight, Intent, MessageId, ParticipantId, Presence,
    Recipient, Urgency,
};
use noosphere_node::{Node, serve};
use noosphere_transport::memory::{self, MemoryDialer};
use noosphere_transport::protocol::{Delivered, Draft, ErrorCode, Seat};
use noosphere_transport::{Client, Request, Response};
use tokio::io::DuplexStream;

type C = Client<DuplexStream>;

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

async fn start() -> MemoryDialer {
    let (dialer, acceptor) = memory::pair();
    tokio::spawn(serve(Node::builder().build(), acceptor));
    dialer
}

async fn join(dialer: &MemoryDialer, who: &str, participate: bool) -> C {
    let mut c = Client::connect(dialer).await.unwrap();
    let layers = Layers::new().with(
        Layer::Instance,
        PartialConfig {
            participate: Some(participate),
            ..Default::default()
        },
    );
    let r = c
        .request(Request::Join {
            participant: pid(who),
            presence: Presence {
                name: format!("{who}'s session"),
                purpose: None,
                repos: vec![],
                uses: vec![],
                owner: None,
                harness: None,
            },
            layers,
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
    inbox_at(c, who, Seat::Session, wait_ms, reply_to).await
}

async fn inbox_at(
    c: &mut C,
    who: &str,
    seat: Seat,
    wait_ms: u64,
    reply_to: Option<&MessageId>,
) -> Vec<Delivered> {
    match c
        .request(Request::Inbox {
            participant: pid(who),
            wait_ms,
            reply_to: reply_to.cloned(),
            seat,
            peek: false,
        })
        .await
        .unwrap()
    {
        Response::Inbox { items } => items,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn alice_and_bob() {
    let dialer = start().await;
    let mut alice = join(&dialer, "alice", true).await;
    let mut bob = join(&dialer, "bob", true).await;
    let mut carol = join(&dialer, "carol", true).await;
    let mut dave = join(&dialer, "dave", false).await;

    // Alice's work is already in flight. Nobody else has published, so
    // nobody has a profile it could match.
    let (_, n) = publish(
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
    assert_eq!(n, 0);

    // Carol is doing something unrelated.
    publish(
        &mut carol,
        draft(
            "carol",
            Recipient::Mesh,
            &InFlight {
                summary: "Dark mode for the settings page".into(),
                repo: Some("github.com/carol/web".into()),
                paths: vec![],
                intent: None,
                ..Default::default()
            },
            None,
        ),
    )
    .await;
    assert!(inbox(&mut alice, "alice", 0, None).await.is_empty());

    // Bob plans a retry wrapper. It reaches Alice, not Carol, and not Dave,
    // who has joined without opting in.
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
                ..Default::default()
            },
            None,
        ),
    )
    .await;
    assert_eq!(n, 1);
    assert!(inbox(&mut carol, "carol", 0, None).await.is_empty());
    assert!(inbox(&mut dave, "dave", 0, None).await.is_empty());

    // Bob's session holds for replies while Alice's ambassador responds.
    let bob_dialer = dialer.clone();
    let intent_for_wait = intent_id.clone();
    let waiting = tokio::spawn(async move {
        let mut bob2 = Client::connect(&bob_dialer).await.unwrap();
        let started = Instant::now();
        let items = inbox(&mut bob2, "bob", 5_000, Some(&intent_for_wait)).await;
        (items, started.elapsed())
    });

    let got = inbox(&mut alice, "alice", 0, None).await;
    assert_eq!(got.len(), 1);
    let d = &got[0];
    assert_eq!(d.envelope.id, intent_id);
    assert!(d.score.unwrap() >= 0.25);
    assert!(
        d.reasons.iter().any(|r| r.contains("retry")),
        "{:?}",
        d.reasons
    );

    tokio::time::sleep(Duration::from_millis(100)).await;
    publish(
        &mut alice,
        draft(
            "alice",
            Recipient::Participant(pid("bob")),
            &Finding {
                kind: FindingKind::Overlap,
                summary: "Bob's planned wrapper duplicates Alice's in-flight library.".into(),
                recommendation: Some("Bob consumes Alice's.".into()),
                about: vec![intent_id.clone()],
                urgency: Urgency::Interrupt,
                refs: vec![],
            },
            Some(&intent_id),
        ),
    )
    .await;

    let (items, waited) = waiting.await.unwrap();
    assert_eq!(items.len(), 1);
    assert!(
        waited < Duration::from_secs(2),
        "returned on arrival, not at the deadline"
    );
    let f: Finding = items[0].envelope.body_as().unwrap();
    assert_eq!(f.kind, FindingKind::Overlap);

    // Inspection shows what happened.
    match bob.request(Request::Participants).await.unwrap() {
        Response::Participants { items } => assert_eq!(items.len(), 4),
        other => panic!("{other:?}"),
    }
    match bob
        .request(Request::Messages {
            category: Some(CategoryId::new("finding").unwrap()),
            limit: None,
        })
        .await
        .unwrap()
    {
        Response::Messages { items } => assert_eq!(items.len(), 1),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn reply_filter_leaves_other_messages_held() {
    let dialer = start().await;
    let mut a = join(&dialer, "a", true).await;
    let mut b = join(&dialer, "b", true).await;
    let ask = noosphere_core::Ask {
        question: "Who owns billing?".into(),
        context: None,
    };
    let (m1, _) = publish(
        &mut a,
        draft("a", Recipient::Participant(pid("b")), &ask, None),
    )
    .await;
    let (m2, _) = publish(
        &mut a,
        draft("a", Recipient::Participant(pid("b")), &ask, None),
    )
    .await;
    let reply = noosphere_core::Ask {
        question: "Me".into(),
        context: None,
    };
    publish(
        &mut b,
        draft("b", Recipient::Participant(pid("a")), &reply, Some(&m2)),
    )
    .await;
    publish(
        &mut b,
        draft("b", Recipient::Participant(pid("a")), &reply, Some(&m1)),
    )
    .await;

    let only_m1 = inbox(&mut a, "a", 0, Some(&m1)).await;
    assert_eq!(only_m1.len(), 1);
    assert_eq!(only_m1[0].envelope.in_reply_to.as_ref(), Some(&m1));
    let rest = inbox(&mut a, "a", 0, None).await;
    assert_eq!(rest.len(), 1);
    assert_eq!(rest[0].envelope.in_reply_to.as_ref(), Some(&m2));
}

#[tokio::test]
async fn waiting_with_nothing_arriving_times_out() {
    let dialer = start().await;
    let mut a = join(&dialer, "a", true).await;
    let started = Instant::now();
    assert!(inbox(&mut a, "a", 200, None).await.is_empty());
    assert!(started.elapsed() >= Duration::from_millis(190));
}

#[tokio::test]
async fn refusals_explain_themselves() {
    let dialer = start().await;
    let mut a = join(&dialer, "a", true).await;
    let mut off = join(&dialer, "off", false).await;
    let body = Intent {
        summary: "x".into(),
        repo: None,
        paths: vec![],
        plan: None,
        ..Default::default()
    };

    let err = |r: Response| match r {
        Response::Error { code, .. } => code,
        other => panic!("{other:?}"),
    };

    let r = off
        .request(Request::Publish {
            draft: draft("off", Recipient::Mesh, &body, None),
        })
        .await
        .unwrap();
    assert_eq!(err(r), ErrorCode::NotParticipating);

    let r = a
        .request(Request::Publish {
            draft: draft("ghost", Recipient::Mesh, &body, None),
        })
        .await
        .unwrap();
    assert_eq!(err(r), ErrorCode::NotJoined);

    let mut bad = draft("a", Recipient::Mesh, &body, None);
    bad.body = serde_json::json!({"no": "summary"});
    let r = a.request(Request::Publish { draft: bad }).await.unwrap();
    assert_eq!(err(r), ErrorCode::BadRequest);

    let r = a
        .request(Request::Publish {
            draft: draft("a", Recipient::Participant(pid("off")), &body, None),
        })
        .await
        .unwrap();
    assert_eq!(err(r), ErrorCode::NotParticipating);

    // Unknown categories are accepted and carried.
    let mut custom = draft("a", Recipient::Mesh, &body, None);
    custom.category = CategoryId::new("acme/review").unwrap();
    custom.body = serde_json::json!({"anything": true});
    let r = a.request(Request::Publish { draft: custom }).await.unwrap();
    assert!(matches!(r, Response::Published { .. }), "{r:?}");
}

#[tokio::test]
async fn hourly_budget_caps_checked_deliveries() {
    let (dialer, acceptor) = memory::pair();
    tokio::spawn(serve(
        Node::builder()
            .org_layer(PartialConfig {
                relevance_hourly_budget: Some(2),
                ..Default::default()
            })
            .build(),
        acceptor,
    ));
    let mut a = join(&dialer, "a", true).await;
    let mut b = join(&dialer, "b", true).await;
    let work = |s: &str| Intent {
        summary: s.into(),
        repo: Some("github.com/x/y".into()),
        paths: vec!["src/retry".into()],
        plan: None,
        ..Default::default()
    };
    publish(
        &mut a,
        draft("a", Recipient::Mesh, &work("Retry library"), None),
    )
    .await;
    let mut delivered = 0;
    for i in 0..4 {
        let (_, n) = publish(
            &mut b,
            draft(
                "b",
                Recipient::Mesh,
                &work(&format!("Retry tweak {i}")),
                None,
            ),
        )
        .await;
        delivered += n;
    }
    assert_eq!(delivered, 2);
    assert_eq!(inbox(&mut a, "a", 0, None).await.len(), 2);
}

struct ManualClock(std::sync::atomic::AtomicU64);

impl noosphere_node::Clock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// With a headless ambassador collecting, intents go to it and findings go
/// to the session; replies to the session's own intent reach the session
/// even though they are of a front-door category. When the ambassador goes
/// away, the session collects everything again.
#[tokio::test]
async fn ambassador_takes_the_front_door() {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    let clock = Arc::new(ManualClock(1_000_000.into()));
    let (dialer, acceptor) = memory::pair();
    tokio::spawn(serve(
        Node::builder().clock(clock.clone()).build(),
        acceptor,
    ));
    let mut alice = join(&dialer, "alice", true).await;
    let mut bob = join(&dialer, "bob", true).await;

    // Alice's ambassador starts collecting.
    assert!(
        inbox_at(&mut alice, "alice", Seat::Ambassador, 0, None)
            .await
            .is_empty()
    );

    let ask = noosphere_core::Ask {
        question: "Does retry-kit handle Retry-After?".into(),
        context: None,
    };
    let (ask_id, _) = publish(
        &mut bob,
        draft("bob", Recipient::Participant(pid("alice")), &ask, None),
    )
    .await;
    let finding = Finding {
        kind: FindingKind::Reuse,
        summary: "Use retry-kit".into(),
        recommendation: None,
        about: vec![],
        urgency: Urgency::Digest,
        refs: vec![],
    };
    publish(
        &mut bob,
        draft("bob", Recipient::Participant(pid("alice")), &finding, None),
    )
    .await;

    // The session sees the finding but not the ask; the ambassador the ask.
    let session = inbox(&mut alice, "alice", 0, None).await;
    assert_eq!(session.len(), 1);
    assert_eq!(session[0].envelope.category.as_str(), "finding");
    let front = inbox_at(&mut alice, "alice", Seat::Ambassador, 0, None).await;
    assert_eq!(front.len(), 1);
    assert_eq!(front[0].envelope.id, ask_id);

    // The node remembers who collected what: a read receipt nobody sent.
    let Response::Messages { items } = bob
        .request(Request::Messages {
            category: None,
            limit: None,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    let logged = items.iter().find(|l| l.envelope.id == ask_id).unwrap();
    assert_eq!(logged.collected.len(), 1);
    assert_eq!(logged.collected[0].by, pid("alice"));
    assert_eq!(logged.collected[0].seat, Seat::Ambassador);

    // The ambassador answers Bob, and leaves a note for its own human.
    let note = Finding {
        kind: FindingKind::Other("ambassador-note".into()),
        summary: "Bob asked about Retry-After; I said not yet.".into(),
        recommendation: None,
        about: vec![ask_id.clone()],
        urgency: Urgency::Digest,
        refs: vec![],
    };
    let (_, n) = publish(
        &mut alice,
        draft("alice", Recipient::Participant(pid("alice")), &note, None),
    )
    .await;
    assert_eq!(n, 1);
    let session = inbox(&mut alice, "alice", 0, None).await;
    assert_eq!(session[0].envelope.body["summary"], note.summary.as_str());

    // Alice publishes an intent from her session; Bob asks about it. The
    // ask is a reply to Alice's own message, so it goes to her session.
    let (intent_id, _) = publish(
        &mut alice,
        draft(
            "alice",
            Recipient::Mesh,
            &Intent {
                summary: "x".into(),
                repo: None,
                paths: vec![],
                plan: None,
                ..Default::default()
            },
            None,
        ),
    )
    .await;
    publish(
        &mut bob,
        draft(
            "bob",
            Recipient::Participant(pid("alice")),
            &ask,
            Some(&intent_id),
        ),
    )
    .await;
    let replies = inbox(&mut alice, "alice", 0, Some(&intent_id)).await;
    assert_eq!(replies.len(), 1);

    let info = |items: Vec<noosphere_transport::protocol::ParticipantInfo>| {
        items.into_iter().find(|p| p.id == pid("alice")).unwrap()
    };
    let Response::Participants { items } = bob.request(Request::Participants).await.unwrap() else {
        panic!()
    };
    assert!(info(items).ambassador);

    // The ambassador stops collecting. After the grace period, the session
    // collects front-door messages itself.
    publish(
        &mut bob,
        draft("bob", Recipient::Participant(pid("alice")), &ask, None),
    )
    .await;
    assert!(inbox(&mut alice, "alice", 0, None).await.is_empty());
    clock
        .0
        .fetch_add(noosphere_node::AMBASSADOR_GRACE_MS + 1, Ordering::SeqCst);
    assert_eq!(inbox(&mut alice, "alice", 0, None).await.len(), 1);
    let Response::Participants { items } = bob.request(Request::Participants).await.unwrap() else {
        panic!()
    };
    assert!(!info(items).ambassador);
}

/// Peeking waits for messages like collecting does, but leaves them held.
#[tokio::test]
async fn a_join_without_a_harness_keeps_the_one_declared() {
    let dialer = start().await;
    let mut c = Client::connect(&dialer).await.unwrap();
    let presence = |harness| Presence {
        name: "Carol's session".into(),
        purpose: None,
        repos: vec![],
        uses: vec![],
        owner: None,
        harness,
    };
    let join = |presence| Request::Join {
        participant: pid("carol"),
        presence,
        layers: Layers::new(),
    };
    let listed = |r: Response| match r {
        Response::Participants { items } => items[0].presence.harness.clone(),
        other => panic!("{other:?}"),
    };
    let oc = noosphere_core::Harness::builtin("opencode");
    c.request(join(presence(oc.clone()))).await.unwrap();
    // The ambassador or the CLI joins again, knowing no harness.
    c.request(join(presence(None))).await.unwrap();
    assert_eq!(listed(c.request(Request::Participants).await.unwrap()), oc);
    // A session in another harness replaces it.
    let cc = noosphere_core::Harness::builtin("claude-code");
    c.request(join(presence(cc.clone()))).await.unwrap();
    assert_eq!(listed(c.request(Request::Participants).await.unwrap()), cc);
}

#[tokio::test]
async fn peek_leaves_messages_held() {
    let dialer = start().await;
    let mut alice = join(&dialer, "alice", true).await;
    let mut bob = join(&dialer, "bob", true).await;
    let peek = |wait_ms| Request::Inbox {
        participant: pid("alice"),
        wait_ms,
        reply_to: None,
        seat: Seat::Session,
        peek: true,
    };
    let Response::Inbox { items } = alice.request(peek(0)).await.unwrap() else {
        panic!()
    };
    assert!(items.is_empty());

    let finding = Finding {
        kind: FindingKind::Reuse,
        summary: "Use retry-kit".into(),
        recommendation: None,
        about: vec![],
        urgency: Urgency::Digest,
        refs: vec![],
    };
    let send = async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        publish(
            &mut bob,
            draft("bob", Recipient::Participant(pid("alice")), &finding, None),
        )
        .await
    };
    let (peeked, _) = tokio::join!(alice.request(peek(2_000)), send);
    let Response::Inbox { items } = peeked.unwrap() else {
        panic!()
    };
    assert_eq!(items.len(), 1);
    // Still there to collect.
    assert_eq!(inbox(&mut alice, "alice", 0, None).await.len(), 1);
    assert!(inbox(&mut alice, "alice", 0, None).await.is_empty());
}

#[tokio::test]
async fn a_closed_wait_collects_nothing() {
    let dialer = start().await;
    let alice = join(&dialer, "alice", true).await;
    let mut bob = join(&dialer, "bob", true).await;

    // Alice's watcher starts a long wait, then is stopped before anything arrives.
    let waiting = tokio::spawn(async move {
        let mut alice = alice;
        inbox(&mut alice, "alice", 10_000, None).await
    });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    waiting.abort();
    let _ = waiting.await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    let ask = noosphere_core::Ask {
        question: "Does retry-kit handle Retry-After?".into(),
        context: None,
    };
    publish(
        &mut bob,
        draft("bob", Recipient::Participant(pid("alice")), &ask, None),
    )
    .await;

    // The stopped wait took nothing: the next one gets the ask.
    let mut again = Client::connect(&dialer).await.unwrap();
    let items = inbox(&mut again, "alice", 1_000, None).await;
    assert_eq!(items.len(), 1, "{items:?}");
}

/// What a factory was seen doing feeds the relevance check: an intent that
/// touches it reaches the factory, though it never announced anything. The
/// observation itself reaches nobody, and stops counting after a day.
#[tokio::test]
async fn observed_work_feeds_the_relevance_check() {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    let clock = Arc::new(ManualClock(1_000_000.into()));
    let (dialer, acceptor) = memory::pair();
    tokio::spawn(serve(
        Node::builder().clock(clock.clone()).build(),
        acceptor,
    ));
    let mut fac = join(&dialer, "fac", true).await;
    let mut bob = join(&dialer, "bob", true).await;
    let intent = |summary: &str| Intent {
        summary: summary.into(),
        repo: Some("github.com/acme/payments".into()),
        paths: vec!["src/refunds/api.rs".into()],
        ..Default::default()
    };

    // Before anything is observed, fac says nothing that matches.
    let (_, n) = publish(
        &mut bob,
        draft("bob", Recipient::Mesh, &intent("Partial refunds"), None),
    )
    .await;
    assert_eq!(n, 0);

    let seen = InFlight {
        summary: "Observed: edited 3 files in src/refunds".into(),
        repo: Some("https://github.com/acme/payments.git".into()),
        paths: vec!["src/refunds".into()],
        ..Default::default()
    };
    let r = fac
        .request(Request::Observe {
            participant: pid("fac"),
            body: serde_json::to_value(&seen).unwrap(),
        })
        .await
        .unwrap();
    assert!(
        matches!(
            r,
            Response::Published {
                delivered_to: 0,
                ..
            }
        ),
        "{r:?}"
    );
    assert!(inbox(&mut bob, "bob", 0, None).await.is_empty());
    assert!(inbox(&mut fac, "fac", 0, None).await.is_empty());

    let (_, n) = publish(
        &mut bob,
        draft("bob", Recipient::Mesh, &intent("Refund reasons"), None),
    )
    .await;
    assert_eq!(n, 1);
    let got = inbox(&mut fac, "fac", 0, None).await;
    assert_eq!(got.len(), 1);
    assert!(
        got[0]
            .reasons
            .iter()
            .any(|r| r.starts_with("paths overlap")),
        "{:?}",
        got[0].reasons
    );

    // A day later the observation no longer counts.
    clock.0.fetch_add(24 * 3_600_000 + 1, Ordering::SeqCst);
    let (_, n) = publish(
        &mut bob,
        draft("bob", Recipient::Mesh, &intent("Refund webhooks"), None),
    )
    .await;
    assert_eq!(n, 0);

    // A body that is not an object is refused, and the node goes on.
    for body in [
        serde_json::json!("hello"),
        serde_json::json!([]),
        serde_json::json!(7),
    ] {
        let r = fac
            .request(Request::Observe {
                participant: pid("fac"),
                body: body.clone(),
            })
            .await
            .unwrap();
        assert!(
            matches!(
                r,
                Response::Error {
                    code: ErrorCode::BadRequest,
                    ..
                }
            ),
            "{body}: {r:?}"
        );
    }
    assert!(matches!(
        fac.request(Request::Ping).await.unwrap(),
        Response::Pong { .. }
    ));

    // Someone who has not joined cannot be observed.
    let r = fac
        .request(Request::Observe {
            participant: pid("nobody"),
            body: serde_json::to_value(&seen).unwrap(),
        })
        .await
        .unwrap();
    assert!(matches!(r, Response::Error { .. }), "{r:?}");
}

/// A withdrawal reaches those its intent reached, and nobody it would only
/// match now: here, fac was seen in the same folder after the first intent.
#[tokio::test]
async fn a_withdrawal_reaches_only_those_its_intent_reached() {
    let (dialer, acceptor) = memory::pair();
    tokio::spawn(serve(Node::builder().build(), acceptor));
    let mut fac = join(&dialer, "fac", true).await;
    let mut bob = join(&dialer, "bob", true).await;
    let intent = |summary: &str| Intent {
        summary: summary.into(),
        repo: Some("github.com/acme/payments".into()),
        paths: vec!["src/refunds/api.rs".into()],
        ..Default::default()
    };
    let withdrawal = |of: &MessageId, summary: &str| {
        let mut body = intent(summary);
        body.progress = Some(noosphere_core::work::Progress::Withdrawn);
        body.refs.push(noosphere_core::work::NativeRef {
            kind: "noosphere/intent".into(),
            id: of.to_string(),
            url: None,
        });
        body
    };
    let (before, n) = publish(
        &mut bob,
        draft("bob", Recipient::Mesh, &intent("Partial refunds"), None),
    )
    .await;
    assert_eq!(n, 0);
    let seen = InFlight {
        summary: "Observed: edited src/refunds".into(),
        repo: Some("github.com/acme/payments".into()),
        paths: vec!["src/refunds".into()],
        ..Default::default()
    };
    fac.request(Request::Observe {
        participant: pid("fac"),
        body: serde_json::to_value(&seen).unwrap(),
    })
    .await
    .unwrap();
    let (after, n) = publish(
        &mut bob,
        draft("bob", Recipient::Mesh, &intent("Refund reasons"), None),
    )
    .await;
    assert_eq!(n, 1);

    // Withdrawn before it is collected: still queued, so it is told.
    let (_, n) = publish(
        &mut bob,
        draft(
            "bob",
            Recipient::Mesh,
            &withdrawal(&after, "Refund reasons"),
            None,
        ),
    )
    .await;
    assert_eq!(n, 1);
    let got = inbox(&mut fac, "fac", 0, None).await;
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(
        got[1].reasons[0].starts_with("withdraws intent"),
        "{:?}",
        got[1].reasons
    );

    // The first intent never reached fac, so neither does its withdrawal.
    let (_, n) = publish(
        &mut bob,
        draft(
            "bob",
            Recipient::Mesh,
            &withdrawal(&before, "Partial refunds"),
            None,
        ),
    )
    .await;
    assert_eq!(n, 0);
    assert!(inbox(&mut fac, "fac", 0, None).await.is_empty());
}

/// `messages-for` picks a participant's messages before counting, so other
/// traffic on a busy node cannot push them out of the window.
#[tokio::test]
async fn messages_for_a_participant_are_chosen_before_the_limit() {
    let dialer = start().await;
    let mut a = join(&dialer, "a", true).await;
    let mut b = join(&dialer, "b", true).await;
    let intent = |s: &str| Intent {
        summary: s.into(),
        ..Default::default()
    };
    let (mine, _) = publish(&mut a, draft("a", Recipient::Mesh, &intent("Mine"), None)).await;
    for i in 0..5 {
        publish(
            &mut b,
            draft("b", Recipient::Mesh, &intent(&format!("Other {i}")), None),
        )
        .await;
    }
    let category = Some(CategoryId::new("intent").unwrap());
    let ids = |r: Response| match r {
        Response::Messages { items } => {
            items.into_iter().map(|l| l.envelope.id).collect::<Vec<_>>()
        }
        other => panic!("{other:?}"),
    };
    // The newest overall are b's.
    let newest = ids(a
        .request(Request::Messages {
            category: category.clone(),
            limit: Some(3),
        })
        .await
        .unwrap());
    assert!(!newest.contains(&mine));
    let for_a = ids(a
        .request(Request::MessagesFor {
            participant: pid("a"),
            category,
            limit: Some(3),
        })
        .await
        .unwrap());
    assert_eq!(for_a, vec![mine]);
}
