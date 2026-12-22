//! A link connection after its handshake: either node can send a request
//! over it, whichever node opened it.
//!
//! Each request carries an id that the node picks, and each response names
//! the id it answers, so requests in both directions share the connection
//! and answers may come in any order. Requests that arrive are handled
//! side by side.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncWriteExt, BufReader, ReadHalf, WriteHalf};
use tokio::sync::{oneshot, watch};

use crate::{BoxStream, PROTOCOL_VERSION, Request, Response, TransportError, frame};

/// One frame on a linked connection: a request, or the response to one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkFrame {
    pub v: u32,
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<Request>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response: Option<Response>,
}

/// Answers the requests the other node sends.
pub type Handler =
    Arc<dyn Fn(Request) -> Pin<Box<dyn Future<Output = Response> + Send>> + Send + Sync>;

type Pending = std::sync::Mutex<HashMap<u64, oneshot::Sender<Response>>>;

/// A linked connection.
pub struct TwoWay {
    writer: Arc<tokio::sync::Mutex<WriteHalf<BoxStream>>>,
    pending: Arc<Pending>,
    next: AtomicU64,
    closed: watch::Receiver<bool>,
    reader: tokio::task::AbortHandle,
}

impl TwoWay {
    /// Starts carrying requests both ways over a connection whose
    /// handshake is done. `reader` may hold bytes already read.
    pub fn start(
        reader: BufReader<ReadHalf<BoxStream>>,
        writer: WriteHalf<BoxStream>,
        handler: Handler,
    ) -> Arc<Self> {
        let writer = Arc::new(tokio::sync::Mutex::new(writer));
        let pending: Arc<Pending> = Arc::default();
        let (closed_tx, closed) = watch::channel(false);
        let task = tokio::spawn(read_loop(
            reader,
            writer.clone(),
            pending.clone(),
            handler,
            closed_tx,
        ));
        Arc::new(Self {
            writer,
            pending,
            next: AtomicU64::new(1),
            closed,
            reader: task.abort_handle(),
        })
    }

    /// Sends a request and waits for its response.
    pub async fn request(&self, request: Request) -> Result<Response, TransportError> {
        if self.is_closed() {
            return Err(TransportError::Closed);
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        lock(&self.pending).insert(id, tx);
        let sent = write(
            &self.writer,
            &LinkFrame {
                v: PROTOCOL_VERSION,
                id,
                request: Some(request),
                response: None,
            },
        )
        .await;
        if let Err(e) = sent {
            lock(&self.pending).remove(&id);
            return Err(e);
        }
        // Dropped unanswered when the connection closes.
        let answer = rx.await.map_err(|_| TransportError::Closed);
        lock(&self.pending).remove(&id);
        answer
    }

    pub fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }

    /// Waits until the connection closes, from either end.
    pub async fn closed(&self) {
        let mut rx = self.closed.clone();
        let _ = rx.wait_for(|c| *c).await;
    }

    /// Closes the connection: the other node sees it end.
    pub async fn close(&self) {
        self.reader.abort();
        lock(&self.pending).clear();
        let _ = self.writer.lock().await.shutdown().await;
    }
}

impl Drop for TwoWay {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

fn lock(p: &Pending) -> std::sync::MutexGuard<'_, HashMap<u64, oneshot::Sender<Response>>> {
    p.lock().unwrap_or_else(|e| e.into_inner())
}

async fn write(
    writer: &tokio::sync::Mutex<WriteHalf<BoxStream>>,
    frame: &LinkFrame,
) -> Result<(), TransportError> {
    frame::write(&mut *writer.lock().await, frame).await
}

async fn read_loop(
    mut reader: BufReader<ReadHalf<BoxStream>>,
    writer: Arc<tokio::sync::Mutex<WriteHalf<BoxStream>>>,
    pending: Arc<Pending>,
    handler: Handler,
    closed: watch::Sender<bool>,
) {
    // Requests being answered stop when this task does.
    let mut answering = tokio::task::JoinSet::new();
    let mut buf = Vec::new();
    loop {
        let frame: LinkFrame = tokio::select! {
            r = frame::read(&mut reader, &mut buf) => match r {
                Ok(Some(f)) => f,
                Ok(None) => break,
                Err(TransportError::Decode(e)) => {
                    tracing::debug!(error = %e, "unreadable link frame; closing");
                    break;
                }
                Err(e) => {
                    tracing::debug!(error = %e, "link connection dropped");
                    break;
                }
            },
            Some(_) = answering.join_next(), if !answering.is_empty() => continue,
        };
        if frame.v != PROTOCOL_VERSION {
            tracing::debug!(
                got = frame.v,
                "link frame for another protocol version; closing"
            );
            break;
        }
        match (frame.request, frame.response) {
            (Some(request), None) => {
                let handler = handler.clone();
                let writer = writer.clone();
                let id = frame.id;
                answering.spawn(async move {
                    let response = handler(request).await;
                    let _ = write(
                        &writer,
                        &LinkFrame {
                            v: PROTOCOL_VERSION,
                            id,
                            request: None,
                            response: Some(response),
                        },
                    )
                    .await;
                });
            }
            (None, Some(response)) => {
                if let Some(tx) = lock(&pending).remove(&frame.id) {
                    let _ = tx.send(response);
                }
            }
            _ => {
                tracing::debug!("link frame is neither a request nor a response; closing");
                break;
            }
        }
    }
    lock(&pending).clear();
    let _ = closed.send(true);
    let _ = writer.lock().await.shutdown().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::ErrorCode;
    use std::time::Duration;

    fn pair(a_handler: Handler, b_handler: Handler) -> (Arc<TwoWay>, Arc<TwoWay>) {
        let (a, b) = tokio::io::duplex(1 << 16);
        let (ar, aw) = tokio::io::split(Box::new(a) as BoxStream);
        let (br, bw) = tokio::io::split(Box::new(b) as BoxStream);
        (
            TwoWay::start(BufReader::new(ar), aw, a_handler),
            TwoWay::start(BufReader::new(br), bw, b_handler),
        )
    }

    fn answers(version: u32) -> Handler {
        Arc::new(move |r| {
            Box::pin(async move {
                match r {
                    Request::Ping => Response::Pong {
                        version,
                        release: None,
                    },
                    // Slow, to show answers can overtake each other.
                    Request::Participants => {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        Response::Left
                    }
                    _ => Response::error(ErrorCode::BadRequest, "no"),
                }
            })
        })
    }

    #[tokio::test]
    async fn both_ends_ask_and_answers_can_come_out_of_order() {
        let (a, b) = pair(answers(1), answers(2));
        let slow = {
            let a = a.clone();
            tokio::spawn(async move { a.request(Request::Participants).await.unwrap() })
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(
            a.request(Request::Ping).await.unwrap(),
            Response::Pong {
                version: 2,
                release: None
            }
        );
        assert_eq!(
            b.request(Request::Ping).await.unwrap(),
            Response::Pong {
                version: 1,
                release: None
            }
        );
        assert!(!slow.is_finished(), "the quick answer came first");
        assert_eq!(slow.await.unwrap(), Response::Left);
    }

    #[tokio::test]
    async fn closing_one_end_ends_the_other_and_fails_its_waiting_requests() {
        let (a, b) = pair(answers(1), answers(2));
        let waiting = {
            let b = b.clone();
            tokio::spawn(async move { b.request(Request::Participants).await })
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        a.close().await;
        tokio::time::timeout(Duration::from_secs(2), b.closed())
            .await
            .expect("the other end sees the close");
        assert!(b.is_closed());
        assert!(waiting.await.unwrap().is_err());
        assert!(b.request(Request::Ping).await.is_err());
    }
}
