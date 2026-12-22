//! The work-queue interface: Pattern 2 in DESIGN.md, "Integration patterns
//! for other factories".
//!
//! A factory that keeps its work in a queue or tracker (OpenRig, Beads,
//! Claude Code agent-team tasks, a Linear or Jira project) joins through an
//! adapter that implements [`WorkQueue`]. The adapter knows its factory:
//! what its events mean, how it groups work, how to hold an item and how to
//! leave a note on one. [`process`] holds what every such adapter shares:
//! raise each new piece of work once, then hold it or only annotate it, as
//! the participant's config says.
//!
//! Nothing here assumes tickets, branches or a fixed order of steps; the
//! adapter turns its factory's events into [`WorkEvent`]s.
//!
//! Three factories sit behind it: OpenRig (`openrig`), Beads (`beads`) and
//! Claude Code's task tools (`claude_tasks`). Putting the second and third
//! here showed what the first had made look general. OpenRig's block runs
//! out by itself; Beads' does not, so [`WorkQueue::backstop`] lets the
//! driver end it. Both give their ambassador work as items in the queue, so
//! the mesh reaches the factory the same way ([`WorkQueue::tell`]). Claude
//! Code has neither: the session that creates a task is its own ambassador,
//! and its only gate refuses a task as it is created, so there a hold is a
//! refusal that asks the session to announce the work and try again.

use std::collections::BTreeMap;

use noosphere_core::{NativeRef, WorkEvent};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What happens to a new piece of work while the mesh is asked about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OnNewWork {
    /// Park the work with the factory's own block until whoever speaks for
    /// the factory has asked the mesh, or the hold runs out. For a factory
    /// whose owner has opted in, such as their own OpenRig rig.
    #[default]
    Hold,
    /// Leave the work running and add a note to it. For a queue other people
    /// share, such as a team's tracker, where holding changes their workflow.
    Annotate,
}

/// What an adapter makes of one of its factory's events.
#[derive(Debug, Clone, PartialEq)]
pub enum Seen {
    /// Not work for the mesh: the adapter's own items, a human's, another
    /// factory's, or an event that changes nothing.
    Nothing,
    /// A step inside work the factory already has that names no piece of
    /// work of its own, such as a handoff between two agents. Says why.
    Inside(String),
    /// A piece of work.
    Work(Box<WorkEvent>),
    /// Someone released held work in the factory itself, such as a button
    /// on GitHub's check run: the driver need not end that hold. Says who.
    Released { handle: String, why: String },
}

/// One factory's queue, as the mesh needs it.
#[allow(async_fn_in_trait)]
pub trait WorkQueue {
    /// The system's name, which namespaces its events and items:
    /// `openrig`, `beads`, `linear`.
    fn system(&self) -> &str;

    /// For a queue that is polled rather than followed: its events since
    /// the last call, as the factory gives them. A queue with an event feed
    /// leaves this empty and passes each event to [`process`] as it comes.
    async fn ready(&self) -> Result<Vec<Value>, String> {
        Ok(Vec::new())
    }

    /// Called once the driver has dealt with an event from
    /// [`ready`](Self::ready): read it, and raised it if it was new work.
    /// An event that failed is not passed here, so a polled queue can give
    /// it again on its next call rather than lose it.
    async fn handled(&self, native: &Value) {
        let _ = native;
    }

    /// Reads one of the factory's events.
    async fn read(&self, native: &Value) -> Result<Seen, String>;

    /// Asks whoever speaks for the factory (its ambassador) to tell the mesh
    /// about this work. Returns a handle for that request: closing it is
    /// what releases held work.
    async fn announce(&self, work: &WorkEvent, on_new: OnNewWork) -> Result<String, String>;

    /// Parks the work with the factory's own block until `handle` is done.
    async fn hold(&self, work: &WorkEvent, handle: &str) -> Result<(), String>;

    /// Adds a note to the work without changing its state.
    async fn annotate(&self, work: &WorkEvent, note: &str) -> Result<(), String>;

    /// Closes the request `handle`, which releases work held on it.
    async fn release(&self, handle: &str, resolution: &str) -> Result<(), String>;

    /// How long held work may stay held before the driver releases it
    /// itself: for a factory whose block has no time limit of its own.
    /// `None` when the factory ends the hold by itself, as OpenRig does.
    fn backstop(&self) -> Option<std::time::Duration> {
        None
    }

    /// Gives whoever speaks for the factory a message from the mesh, as the
    /// factory hands out work, so it wakes. Returns the factory's id for it.
    /// `about` is the handle of the work the message answers, when it
    /// answers what [`announce`](Self::announce) raised. `body` says what
    /// to do with it; the adapter may add how, in its factory's terms.
    async fn tell(&self, about: Option<&str>, summary: &str, body: &str) -> Result<String, String> {
        let _ = (about, summary, body);
        Err(format!(
            "{} has no way to hand the ambassador a message",
            self.system()
        ))
    }

    /// Whether the adapter itself is the only reader of the participant's
    /// messages, as for a hosted factory with no ambassador of its own: the
    /// driver then collects each message as it hands it over, rather than
    /// leaving it for an ambassador to collect.
    fn collects(&self) -> bool {
        false
    }
}

/// What [`process`] did with one event.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Ignored,
    /// A step inside existing work, observed.
    Inside(String),
    /// A hold ended in the factory itself.
    Released {
        handle: String,
        why: String,
    },
    /// More of work already raised, under `handle`.
    More {
        key: String,
        handle: String,
    },
    /// New work, raised under `handle`. `kept` is how it was treated, and
    /// `failed` says why holding or annotating did not happen, if it did not:
    /// the work then runs, and the ambassador still has the request.
    Raised {
        key: String,
        handle: String,
        kept: OnNewWork,
        failed: Option<String>,
    },
}

/// Reads one event and raises it if it starts work the mesh has not heard
/// of. `known` maps each piece of work already raised to its handle; the
/// caller records a new one from [`Outcome::Raised`].
pub async fn process<Q: WorkQueue>(
    q: &Q,
    on_new: OnNewWork,
    known: &BTreeMap<String, String>,
    native: &Value,
) -> Result<Outcome, String> {
    let work = match q.read(native).await? {
        Seen::Nothing => return Ok(Outcome::Ignored),
        Seen::Inside(why) => return Ok(Outcome::Inside(why)),
        Seen::Released { handle, why } => return Ok(Outcome::Released { handle, why }),
        Seen::Work(w) => *w,
    };
    if let Some(handle) = known.get(&work.key) {
        return Ok(Outcome::More {
            key: work.key,
            handle: handle.clone(),
        });
    }
    let handle = q.announce(&work, on_new).await?;
    let kept = match on_new {
        OnNewWork::Hold => q.hold(&work, &handle).await,
        OnNewWork::Annotate => {
            q.annotate(
                &work,
                &format!(
                    "Noosphere: the mesh is being told about this work ({handle}). \
                     Findings that come back will be added here; nothing is held."
                ),
            )
            .await
        }
    };
    Ok(Outcome::Raised {
        key: work.key,
        handle,
        kept: on_new,
        failed: kept.err(),
    })
}

/// The first reference of a kind, such as the factory's own id for the item.
pub fn ref_of<'a>(work: &'a WorkEvent, kind: &str) -> Option<&'a NativeRef> {
    work.refs.iter().find(|r| r.kind == kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use noosphere_core::{Progress, Scope};
    use serde_json::json;
    use std::sync::Mutex;

    /// A queue of the simplest kind: items with an id, an optional group
    /// and a summary, polled. Standing in for Beads or a tracker, to keep
    /// what is OpenRig's out of the interface.
    #[derive(Default)]
    struct Fake {
        calls: Mutex<Vec<String>>,
        pending: Mutex<Vec<Value>>,
        hold_fails: bool,
    }

    impl WorkQueue for Fake {
        fn system(&self) -> &str {
            "fake"
        }

        async fn ready(&self) -> Result<Vec<Value>, String> {
            Ok(std::mem::take(&mut *self.pending.lock().unwrap()))
        }

        async fn read(&self, e: &Value) -> Result<Seen, String> {
            let id = e["id"].as_str().ok_or("no id")?;
            if e["by"] == "noosphere" {
                return Ok(Seen::Nothing);
            }
            if e["handoff"] == true {
                return Ok(Seen::Inside(format!("{id} hands work on")));
            }
            let key = e["group"].as_str().unwrap_or(id);
            Ok(Seen::Work(Box::new(WorkEvent {
                key: format!("fake:{key}"),
                scope: Scope {
                    summary: e["summary"].as_str().unwrap_or_default().into(),
                    ..Default::default()
                },
                progress: e["state"]
                    .as_str()
                    .map(|s| serde_json::from_value(Value::String(s.into())).unwrap()),
                native: Some("fake/item.created".into()),
                refs: vec![NativeRef::new("fake/item", id)],
                owner: None,
                source: None,
                detail: None,
            })))
        }

        async fn announce(&self, w: &WorkEvent, on: OnNewWork) -> Result<String, String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("announce {} {on:?}", w.key));
            Ok(format!("req-{}", w.key))
        }

        async fn hold(&self, w: &WorkEvent, handle: &str) -> Result<(), String> {
            let id = &ref_of(w, "fake/item").unwrap().id;
            self.calls
                .lock()
                .unwrap()
                .push(format!("hold {id} on {handle}"));
            if self.hold_fails {
                Err("the queue refused".into())
            } else {
                Ok(())
            }
        }

        async fn annotate(&self, w: &WorkEvent, _note: &str) -> Result<(), String> {
            let id = &ref_of(w, "fake/item").unwrap().id;
            self.calls.lock().unwrap().push(format!("note {id}"));
            Ok(())
        }

        async fn release(&self, handle: &str, _: &str) -> Result<(), String> {
            self.calls.lock().unwrap().push(format!("release {handle}"));
            Ok(())
        }
    }

    async fn run(q: &Fake, on: OnNewWork, events: &[Value]) -> Vec<Outcome> {
        let mut known = BTreeMap::new();
        let mut out = Vec::new();
        for e in events {
            let o = process(q, on, &known, e).await.unwrap();
            if let Outcome::Raised { key, handle, .. } = &o {
                known.insert(key.clone(), handle.clone());
            }
            out.push(o);
        }
        out
    }

    #[tokio::test]
    async fn new_work_is_raised_once_and_held() {
        let q = Fake::default();
        let out = run(
            &q,
            OnNewWork::Hold,
            &[
                json!({"id": "1", "group": "g", "summary": "add retries"}),
                json!({"id": "2", "group": "g", "summary": "test retries"}),
                json!({"id": "3", "handoff": true}),
                json!({"id": "4", "by": "noosphere"}),
            ],
        )
        .await;
        assert!(matches!(&out[0], Outcome::Raised { key, failed: None, .. } if key == "fake:g"));
        assert_eq!(
            out[1],
            Outcome::More {
                key: "fake:g".into(),
                handle: "req-fake:g".into()
            }
        );
        assert!(matches!(out[2], Outcome::Inside(_)));
        assert_eq!(out[3], Outcome::Ignored);
        assert_eq!(
            *q.calls.lock().unwrap(),
            ["announce fake:g Hold", "hold 1 on req-fake:g"]
        );
    }

    #[tokio::test]
    async fn a_shared_queue_is_annotated_not_held() {
        let q = Fake::default();
        run(
            &q,
            OnNewWork::Annotate,
            &[json!({"id": "7", "summary": "x"})],
        )
        .await;
        assert_eq!(
            *q.calls.lock().unwrap(),
            ["announce fake:7 Annotate", "note 7"]
        );
    }

    #[tokio::test]
    async fn a_refused_hold_still_raises_the_work() {
        let q = Fake {
            hold_fails: true,
            ..Default::default()
        };
        let out = run(&q, OnNewWork::Hold, &[json!({"id": "1", "summary": "x"})]).await;
        assert!(matches!(
            &out[0],
            Outcome::Raised { failed: Some(why), .. } if why == "the queue refused"
        ));
    }

    #[tokio::test]
    async fn polled_queues_and_any_progress_word() {
        let q = Fake::default();
        q.pending.lock().unwrap().extend([
            json!({"id": "1", "summary": "a", "state": "proposed"}),
            json!({"id": "2", "summary": "b", "state": "awaiting-design"}),
            json!({"id": "3", "summary": "c"}),
        ]);
        let events = q.ready().await.unwrap();
        let mut seen = Vec::new();
        for e in &events {
            if let Seen::Work(w) = q.read(e).await.unwrap() {
                seen.push(w.progress);
            }
        }
        assert_eq!(
            seen,
            [
                Some(Progress::Proposed),
                Some(Progress::Other("awaiting-design".into())),
                None
            ]
        );
        assert!(q.ready().await.unwrap().is_empty());
    }
}
