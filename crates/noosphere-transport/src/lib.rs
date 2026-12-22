//! How a participant or tool reaches a node.
//!
//! Every transport carries the same thing: newline-delimited JSON frames
//! over a byte stream. A transport only has to say how a client gets a
//! stream to the node ([`Dialer`]) and how the node accepts one
//! ([`Acceptor`]). The framing, the protocol and the request and response
//! handling are shared, so a new transport (a socket, a Noise-encrypted
//! link, a cluster service) is a few dozen lines.

pub mod lock;
pub mod memory;
pub mod noise;
pub mod private;
pub mod protocol;
pub mod tcp;
pub mod two_way;
pub mod unix;

mod frame;

use std::future::Future;
use std::io;

use tokio::io::{AsyncRead, AsyncWrite, BufReader, ReadHalf, WriteHalf};

pub use frame::MAX_FRAME;
pub use protocol::{PROTOCOL_VERSION, Request, RequestFrame, Response, ResponseFrame};

/// A byte stream a transport can carry frames over.
pub trait Stream: AsyncRead + AsyncWrite + Unpin + Send + 'static {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + 'static> Stream for T {}

/// A stream of any transport, for code that picks the transport at run time.
pub type BoxStream = Box<dyn Stream>;

/// Opens connections to a node.
pub trait Dialer: Send + Sync {
    type Stream: Stream;
    fn dial(&self) -> impl Future<Output = io::Result<Self::Stream>> + Send;
}

/// Accepts connections at a node.
pub trait Acceptor: Send {
    type Stream: Stream;
    fn accept(&mut self) -> impl Future<Output = io::Result<Self::Stream>> + Send;
}

/// What a listener should do after `accept` failed with `e`: `Some(wait)`
/// to wait that long and accept again, when the error concerns one
/// connection (the peer reset it before it was taken) or is a passing
/// shortage (out of file descriptors or memory); `None` when the listener
/// itself is gone.
pub fn accept_retry(e: &io::Error) -> Option<std::time::Duration> {
    use io::ErrorKind::*;
    use std::time::Duration;
    // Out of file descriptors (EMFILE, ENFILE) or buffers: wait for some
    // to be freed, rather than spin.
    const SHORTAGE: &[i32] = &[
        23,
        24,
        #[cfg(target_os = "linux")]
        105,
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd"))]
        55,
    ];
    if e.raw_os_error().is_some_and(|c| SHORTAGE.contains(&c)) || e.kind() == OutOfMemory {
        return Some(Duration::from_millis(200));
    }
    // Per connection: the peer went before it was taken, or the network
    // said no for that one. Linux reports pending network errors on the
    // new socket through accept (EPROTO among them).
    #[cfg(target_os = "linux")]
    if e.raw_os_error() == Some(71) {
        return Some(Duration::ZERO);
    }
    match e.kind() {
        ConnectionAborted | ConnectionReset | ConnectionRefused | Interrupted | WouldBlock
        | TimedOut | PermissionDenied | NetworkDown | NetworkUnreachable | HostUnreachable => {
            Some(Duration::ZERO)
        }
        _ => None,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("frame is not valid JSON for this protocol: {0}")]
    Decode(#[from] serde_json::Error),
    #[error("frame is larger than {max} bytes")]
    TooLarge { max: usize },
    #[error("connection closed in the middle of a frame")]
    Truncated,
    #[error("connection closed before a response arrived")]
    Closed,
    #[error("peer speaks protocol version {got}; this build speaks {PROTOCOL_VERSION}")]
    Version { got: u32 },
}

/// The client end of a connection: sends a request, waits for its response.
pub struct Client<S: Stream> {
    reader: BufReader<ReadHalf<S>>,
    writer: WriteHalf<S>,
    buf: Vec<u8>,
}

impl<S: Stream> Client<S> {
    pub fn new(stream: S) -> Self {
        let (r, w) = tokio::io::split(stream);
        Self {
            reader: BufReader::new(r),
            writer: w,
            buf: Vec::new(),
        }
    }

    /// The connection's two halves, with anything already read, to carry
    /// on with after a handshake.
    pub fn into_parts(self) -> (BufReader<ReadHalf<S>>, WriteHalf<S>) {
        (self.reader, self.writer)
    }

    pub async fn connect<D: Dialer<Stream = S>>(dialer: &D) -> Result<Self, TransportError> {
        Ok(Self::new(dialer.dial().await?))
    }

    /// Sends one request and returns the node's response. An error response
    /// from the node is a successful call returning [`Response::Error`].
    pub async fn request(&mut self, request: Request) -> Result<Response, TransportError> {
        let frame = RequestFrame {
            v: PROTOCOL_VERSION,
            request,
        };
        frame::write(&mut self.writer, &frame).await?;
        let reply: ResponseFrame = frame::read(&mut self.reader, &mut self.buf)
            .await?
            .ok_or(TransportError::Closed)?;
        if reply.v != PROTOCOL_VERSION {
            return Err(TransportError::Version { got: reply.v });
        }
        Ok(reply.response)
    }

    /// Waits for a response the node sends without being asked, such as a
    /// note that a refused link may now be taken. `Ok(None)` when the node
    /// closes the connection instead.
    pub async fn unasked(&mut self) -> Result<Option<Response>, TransportError> {
        let Some(reply) = frame::read::<_, ResponseFrame>(&mut self.reader, &mut self.buf).await?
        else {
            return Ok(None);
        };
        if reply.v != PROTOCOL_VERSION {
            return Err(TransportError::Version { got: reply.v });
        }
        Ok(Some(reply.response))
    }
}

/// The node end of a connection.
pub struct ServerConn<S: Stream> {
    reader: BufReader<ReadHalf<S>>,
    writer: WriteHalf<S>,
    buf: Vec<u8>,
}

impl<S: Stream> ServerConn<S> {
    pub fn new(stream: S) -> Self {
        let (r, w) = tokio::io::split(stream);
        Self {
            reader: BufReader::new(r),
            writer: w,
            buf: Vec::new(),
        }
    }

    /// The connection's two halves, with anything already read, to carry
    /// on with after a handshake.
    pub fn into_parts(self) -> (BufReader<ReadHalf<S>>, WriteHalf<S>) {
        (self.reader, self.writer)
    }

    /// Waits for the next request. `Ok(None)` means the client closed the
    /// connection. A frame that does not parse, or is for another protocol
    /// version, is an error, but the connection stays usable: the node can
    /// answer with an error response and read the next frame.
    pub async fn recv(&mut self) -> Result<Option<Request>, TransportError> {
        let Some(frame) = frame::read::<_, RequestFrame>(&mut self.reader, &mut self.buf).await?
        else {
            return Ok(None);
        };
        if frame.v != PROTOCOL_VERSION {
            return Err(TransportError::Version { got: frame.v });
        }
        Ok(Some(frame.request))
    }

    pub async fn send(&mut self, response: Response) -> Result<(), TransportError> {
        frame::write(
            &mut self.writer,
            &ResponseFrame {
                v: PROTOCOL_VERSION,
                response,
            },
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::protocol::ErrorCode;
    use super::*;
    use tokio::io::AsyncWriteExt;

    /// Answers every request with a pong, and malformed frames with an error.
    async fn echo_node<A: Acceptor>(mut acceptor: A) {
        while let Ok(stream) = acceptor.accept().await {
            tokio::spawn(async move {
                let mut conn = ServerConn::new(stream);
                loop {
                    let reply = match conn.recv().await {
                        Ok(Some(Request::Ping)) => Response::Pong {
                            version: PROTOCOL_VERSION,
                            release: None,
                        },
                        Ok(Some(_)) => Response::Left,
                        Ok(None) => return,
                        Err(TransportError::Decode(e)) => {
                            Response::error(ErrorCode::BadRequest, e.to_string())
                        }
                        Err(TransportError::Version { got }) => {
                            Response::error(ErrorCode::UnsupportedVersion, format!("version {got}"))
                        }
                        Err(_) => return,
                    };
                    if conn.send(reply).await.is_err() {
                        return;
                    }
                }
            });
        }
    }

    async fn exercise<D: Dialer>(dialer: D) {
        let mut a = Client::connect(&dialer).await.unwrap();
        let mut b = Client::connect(&dialer).await.unwrap();
        for _ in 0..3 {
            assert_eq!(
                a.request(Request::Ping).await.unwrap(),
                Response::Pong {
                    version: PROTOCOL_VERSION,
                    release: None
                }
            );
            assert_eq!(
                b.request(Request::Participants).await.unwrap(),
                Response::Left
            );
        }
    }

    #[tokio::test]
    async fn memory_transport_round_trips() {
        let (dialer, acceptor) = memory::pair();
        tokio::spawn(echo_node(acceptor));
        exercise(dialer).await;
    }

    #[tokio::test]
    async fn unix_transport_round_trips_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("node.sock");
        let acceptor = unix::UnixAcceptor::bind(&path).await.unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions();
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
            0o600
        );

        let err = unix::UnixAcceptor::bind(&path).await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AddrInUse);

        let node = tokio::spawn(echo_node(acceptor));
        exercise(unix::UnixDialer::new(&path)).await;
        node.abort();
        let _ = node.await;
        assert!(!path.exists(), "socket file removed when the node stops");
    }

    #[tokio::test]
    async fn stale_socket_file_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("node.sock");
        let first = std::os::unix::net::UnixListener::bind(&path).unwrap();
        drop(first); // file remains, nobody listening
        assert!(path.exists());
        let _acceptor = unix::UnixAcceptor::bind(&path).await.unwrap();
    }

    #[tokio::test]
    async fn bad_frames_get_an_error_and_the_connection_survives() {
        let (dialer, acceptor) = memory::pair();
        tokio::spawn(echo_node(acceptor));
        let mut raw = dialer.dial().await.unwrap();
        raw.write_all(b"not json\n").await.unwrap();
        raw.write_all(b"{\"v\":7,\"op\":\"ping\"}\n").await.unwrap();
        let mut client = Client::new(raw);
        // The two error replies are waiting; read them as raw frames first.
        let mut buf = Vec::new();
        let e1: ResponseFrame = frame::read(&mut client.reader, &mut buf)
            .await
            .unwrap()
            .unwrap();
        let e2: ResponseFrame = frame::read(&mut client.reader, &mut buf)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(
            e1.response,
            Response::Error {
                code: ErrorCode::BadRequest,
                ..
            }
        ));
        assert!(matches!(
            e2.response,
            Response::Error {
                code: ErrorCode::UnsupportedVersion,
                ..
            }
        ));
        assert_eq!(
            client.request(Request::Ping).await.unwrap(),
            Response::Pong {
                version: PROTOCOL_VERSION,
                release: None
            }
        );
    }

    #[tokio::test]
    async fn dialing_with_no_node_fails_cleanly() {
        let (dialer, acceptor) = memory::pair();
        drop(acceptor);
        assert!(Client::connect(&dialer).await.is_err());
        let dir = tempfile::tempdir().unwrap();
        let unix = unix::UnixDialer::new(dir.path().join("none.sock"));
        assert!(Client::connect(&unix).await.is_err());
    }

    #[test]
    fn an_accept_that_fails_for_one_connection_is_retried() {
        use io::{Error, ErrorKind};
        // Out of file descriptors: wait, then go on.
        assert!(accept_retry(&Error::from_raw_os_error(24)).is_some_and(|w| !w.is_zero()));
        assert!(accept_retry(&Error::from_raw_os_error(23)).is_some_and(|w| !w.is_zero()));
        // The peer went before it was taken: go on at once.
        assert_eq!(
            accept_retry(&Error::from(ErrorKind::ConnectionAborted)),
            Some(std::time::Duration::ZERO)
        );
        // The listener is gone.
        assert_eq!(accept_retry(&Error::from(ErrorKind::BrokenPipe)), None);
        assert_eq!(accept_retry(&Error::from(ErrorKind::InvalidInput)), None);
    }
}
