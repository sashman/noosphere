//! Encrypted links: a Noise handshake, then every byte of the connection
//! encrypted.
//!
//! Nodes encrypt their links with `Noise_XX_25519_ChaChaPoly_BLAKE2s`. Each
//! side brings a static X25519 key (a node derives it from its Ed25519 node
//! key) and learns the other's from the handshake; the caller checks that
//! key against its trust list. After the handshake, the connection is a
//! plain byte stream again, so the framing and protocol above it do not
//! change.
//!
//! Before the handshake the dialer sends one plain line, [`PREAMBLE`]. A
//! node of an older version answers it with a JSON error line, so the
//! dialer can say what is wrong instead of waiting. An acceptor that gets a
//! JSON request instead of the preamble, from an older node, answers with a
//! JSON error in the old protocol and closes.

use std::io;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream};

use crate::protocol::{ErrorCode, Response, ResponseFrame};

/// The Noise protocol every link uses.
pub const PATTERN: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";

/// The plain line a dialer sends before the handshake.
pub const PREAMBLE: &str =
    "{\"v\":1,\"op\":\"noise\",\"pattern\":\"Noise_XX_25519_ChaChaPoly_BLAKE2s\"}\n";

/// Largest Noise message, and the plaintext one can carry.
const MAX_MESSAGE: usize = 65535;
const MAX_PLAIN: usize = MAX_MESSAGE - 16;
/// Longest plain line read before the handshake.
const MAX_LINE: usize = 4096;

/// A static X25519 key pair for the handshake.
#[derive(Clone)]
pub struct StaticKey {
    pub private: [u8; 32],
}

/// The connection after a handshake: an ordinary byte stream, and the
/// static key the other side proved it holds.
pub struct Encrypted {
    pub stream: DuplexStream,
    pub remote_static: [u8; 32],
}

#[derive(Debug, thiserror::Error)]
pub enum NoiseError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("handshake failed: {0}")]
    Handshake(String),
    #[error("{0}")]
    OlderPeer(String),
    /// An older node sent a plain request; `node` is the name in it.
    #[error("the peer is an older noosphere that does not encrypt links")]
    PlainPeer { node: Option<String> },
}

fn params() -> snow::params::NoiseParams {
    PATTERN.parse().expect("a valid Noise pattern")
}

fn handshake_err(e: impl std::fmt::Display) -> NoiseError {
    NoiseError::Handshake(e.to_string())
}

async fn write_message<W: AsyncWrite + Unpin>(w: &mut W, msg: &[u8]) -> io::Result<()> {
    let len = u16::try_from(msg.len()).map_err(|_| io::Error::other("noise message too long"))?;
    let mut out = Vec::with_capacity(2 + msg.len());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(msg);
    w.write_all(&out).await?;
    w.flush().await
}

/// Reads one length-prefixed message. `Ok(None)` at a clean end of stream.
async fn read_message<R: AsyncRead + Unpin>(
    r: &mut R,
    buf: &mut Vec<u8>,
) -> io::Result<Option<()>> {
    let mut len = [0u8; 2];
    match r.read_exact(&mut len).await {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    buf.resize(u16::from_be_bytes(len) as usize, 0);
    r.read_exact(buf).await?;
    Ok(Some(()))
}

/// Reads the rest of a line whose first bytes are already in `line`.
async fn read_line<R: AsyncRead + Unpin>(r: &mut R, line: &mut Vec<u8>) -> io::Result<()> {
    let mut b = [0u8; 1];
    while !line.ends_with(b"\n") && line.len() < MAX_LINE {
        if r.read(&mut b).await? == 0 {
            break;
        }
        line.push(b[0]);
    }
    Ok(())
}

/// The message of an error line from an older node, if it is one.
fn error_line(line: &[u8]) -> String {
    serde_json::from_slice::<serde_json::Value>(line)
        .ok()
        .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(str::to_owned))
        .unwrap_or_else(|| String::from_utf8_lossy(line).trim().to_owned())
}

/// Opens an encrypted connection over `stream`, as the node that dialled.
pub async fn dial<S>(stream: S, key: &StaticKey) -> Result<Encrypted, NoiseError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    dial_inner(stream, key).await.map_err(|e| match e {
        // Something closed the connection: the node stopped mid-handshake,
        // or what answers at the address is not a node (a tunnel whose far
        // end is down, say).
        NoiseError::Io(io)
            if matches!(
                io.kind(),
                io::ErrorKind::UnexpectedEof
                    | io::ErrorKind::BrokenPipe
                    | io::ErrorKind::ConnectionReset
            ) =>
        {
            NoiseError::Handshake(
                "the connection closed before the encryption handshake finished \
             (the node may be down behind a tunnel or proxy)"
                    .into(),
            )
        }
        e => e,
    })
}

async fn dial_inner<S>(mut stream: S, key: &StaticKey) -> Result<Encrypted, NoiseError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let mut hs = snow::Builder::new(params())
        .local_private_key(&key.private)
        .map_err(handshake_err)?
        .build_initiator()
        .map_err(handshake_err)?;
    stream.write_all(PREAMBLE.as_bytes()).await?;
    let mut msg = vec![0u8; MAX_MESSAGE];
    let n = hs.write_message(&[], &mut msg).map_err(handshake_err)?;
    write_message(&mut stream, &msg[..n]).await?;

    // The answer: a Noise message, or a JSON line from an older node.
    let mut first = [0u8; 1];
    stream.read_exact(&mut first).await?;
    if first[0] == b'{' {
        let mut line = first.to_vec();
        read_line(&mut stream, &mut line).await?;
        return Err(NoiseError::OlderPeer(format!(
            "the peer runs an older noosphere without encrypted links (it said: {})",
            error_line(&line)
        )));
    }
    let mut second = [0u8; 1];
    stream.read_exact(&mut second).await?;
    let mut buf = vec![0u8; u16::from_be_bytes([first[0], second[0]]) as usize];
    stream.read_exact(&mut buf).await?;
    let mut payload = vec![0u8; MAX_MESSAGE];
    hs.read_message(&buf, &mut payload).map_err(handshake_err)?;
    let n = hs.write_message(&[], &mut msg).map_err(handshake_err)?;
    write_message(&mut stream, &msg[..n]).await?;
    finish(stream, hs)
}

/// Accepts an encrypted connection over `stream`. An older node's plain
/// request gets a plain error and the connection closes.
pub async fn accept<S>(mut stream: S, key: &StaticKey) -> Result<Encrypted, NoiseError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let mut line = Vec::new();
    read_line(&mut stream, &mut line).await?;
    if line != PREAMBLE.as_bytes() {
        if line.starts_with(b"{") {
            let frame = ResponseFrame {
                v: 0,
                response: Response::error(
                    ErrorCode::UnsupportedVersion,
                    "this node runs noosphere 0.2 or newer, which links only encrypted; \
                     upgrade this node to link to it",
                ),
            };
            let mut out = serde_json::to_vec(&frame).expect("frames serialise");
            out.push(b'\n');
            let _ = stream.write_all(&out).await;
            let _ = stream.shutdown().await;
            let node = serde_json::from_slice::<serde_json::Value>(&line)
                .ok()
                .and_then(|v| v.get("node").and_then(|n| n.as_str()).map(str::to_owned));
            return Err(NoiseError::PlainPeer { node });
        }
        return Err(NoiseError::Handshake("no Noise preamble".into()));
    }
    let mut hs = snow::Builder::new(params())
        .local_private_key(&key.private)
        .map_err(handshake_err)?
        .build_responder()
        .map_err(handshake_err)?;
    let mut buf = Vec::new();
    let mut payload = vec![0u8; MAX_MESSAGE];
    let mut msg = vec![0u8; MAX_MESSAGE];
    read_message(&mut stream, &mut buf)
        .await?
        .ok_or_else(|| handshake_err("closed during the handshake"))?;
    hs.read_message(&buf, &mut payload).map_err(handshake_err)?;
    let n = hs.write_message(&[], &mut msg).map_err(handshake_err)?;
    write_message(&mut stream, &msg[..n]).await?;
    read_message(&mut stream, &mut buf)
        .await?
        .ok_or_else(|| handshake_err("closed during the handshake"))?;
    hs.read_message(&buf, &mut payload).map_err(handshake_err)?;
    finish(stream, hs)
}

/// Starts the two tasks that encrypt and decrypt, and hands back the plain
/// end. Dropping it closes the connection.
fn finish<S>(stream: S, hs: snow::HandshakeState) -> Result<Encrypted, NoiseError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let remote_static: [u8; 32] = hs
        .get_remote_static()
        .and_then(|k| k.try_into().ok())
        .ok_or_else(|| handshake_err("no remote static key"))?;
    let transport = std::sync::Arc::new(hs.into_stateless_transport_mode().map_err(handshake_err)?);
    let (plain, inner) = tokio::io::duplex(2 * MAX_MESSAGE);
    let (mut inner_r, mut inner_w) = tokio::io::split(inner);
    let (mut net_r, mut net_w) = tokio::io::split(stream);

    // Network to plain: decrypt each message in order.
    let t = transport.clone();
    let reader = tokio::spawn(async move {
        let mut buf = Vec::new();
        let mut out = vec![0u8; MAX_MESSAGE];
        let mut nonce = 0u64;
        while let Ok(Some(())) = read_message(&mut net_r, &mut buf).await {
            // A message that does not decrypt ends the connection.
            let Ok(n) = t.read_message(nonce, &buf, &mut out) else {
                break;
            };
            nonce += 1;
            if inner_w.write_all(&out[..n]).await.is_err() {
                break;
            }
        }
        let _ = inner_w.shutdown().await;
    });
    // Plain to network: encrypt what is written, in messages.
    tokio::spawn(async move {
        let mut chunk = vec![0u8; MAX_PLAIN];
        let mut out = vec![0u8; MAX_MESSAGE];
        let mut nonce = 0u64;
        loop {
            let n = match inner_r.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let Ok(m) = transport.write_message(nonce, &chunk[..n], &mut out) else {
                break;
            };
            nonce += 1;
            if write_message(&mut net_w, &out[..m]).await.is_err() {
                break;
            }
        }
        let _ = net_w.shutdown().await;
        reader.abort();
    });
    Ok(Encrypted {
        stream: plain,
        remote_static,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> StaticKey {
        let kp = snow::Builder::new(params()).generate_keypair().unwrap();
        StaticKey {
            private: kp.private.as_slice().try_into().unwrap(),
        }
    }

    #[tokio::test]
    async fn both_sides_learn_each_others_key_and_bytes_cross_encrypted() {
        let (a, b) = tokio::io::duplex(1 << 20);
        let (ka, kb) = (key(), key());
        let (da, db) = (ka.clone(), kb.clone());
        let acc = tokio::spawn(async move { accept(b, &db).await.unwrap() });
        let mut dialled = dial(a, &da).await.unwrap();
        let mut accepted = acc.await.unwrap();
        assert_ne!(dialled.remote_static, accepted.remote_static);
        // Big enough to need several Noise messages.
        let big = vec![7u8; 200_000];
        dialled.stream.write_all(&big).await.unwrap();
        dialled.stream.write_all(b"\nend\n").await.unwrap();
        let mut got = vec![0u8; big.len() + 5];
        accepted.stream.read_exact(&mut got).await.unwrap();
        assert_eq!(&got[..big.len()], &big[..]);
        accepted.stream.write_all(b"back").await.unwrap();
        let mut back = [0u8; 4];
        dialled.stream.read_exact(&mut back).await.unwrap();
        assert_eq!(&back, b"back");
        drop(dialled);
        let mut rest = Vec::new();
        accepted.stream.read_to_end(&mut rest).await.unwrap();
        assert!(rest.is_empty(), "closing one end closes the other");
    }

    #[tokio::test]
    async fn a_connection_closed_mid_handshake_says_so() {
        // As a tunnel does when its far end is down: it takes the
        // connection, then closes it.
        let (a, mut b) = tokio::io::duplex(1 << 16);
        tokio::spawn(async move {
            let mut buf = [0u8; 64];
            let _ = b.read(&mut buf).await;
        });
        match dial(a, &key()).await {
            Err(NoiseError::Handshake(m)) => assert!(m.contains("closed before"), "{m}"),
            Err(e) => panic!("{e}"),
            Ok(_) => panic!("linked"),
        }
    }

    #[tokio::test]
    async fn a_plain_hello_gets_a_plain_error() {
        let (mut a, b) = tokio::io::duplex(1 << 16);
        let k = key();
        let acc = tokio::spawn(async move { accept(b, &k).await });
        a.write_all(b"{\"v\":0,\"op\":\"hello\",\"node\":\"old\",\"nonce\":\"x\"}\n")
            .await
            .unwrap();
        let mut line = String::new();
        let mut r = tokio::io::BufReader::new(a);
        tokio::io::AsyncBufReadExt::read_line(&mut r, &mut line)
            .await
            .unwrap();
        let frame: ResponseFrame = serde_json::from_str(&line).unwrap();
        assert_eq!(frame.v, 0);
        assert!(matches!(
            frame.response,
            Response::Error {
                code: ErrorCode::UnsupportedVersion,
                ..
            }
        ));
        assert!(matches!(
            acc.await.unwrap(),
            Err(NoiseError::PlainPeer { node: Some(n) }) if n == "old"
        ));
    }

    #[tokio::test]
    async fn an_older_acceptor_is_named_as_such() {
        let (a, mut b) = tokio::io::duplex(1 << 16);
        // An older node answers the preamble with a JSON error.
        tokio::spawn(async move {
            let mut buf = [0u8; 512];
            let _ = b.read(&mut buf).await;
            b.write_all(b"{\"v\":0,\"result\":\"error\",\"code\":\"bad-request\",\"message\":\"unknown op noise\"}\n")
                .await
                .unwrap();
            let _ = b.read(&mut buf).await;
        });
        match dial(a, &key()).await {
            Err(NoiseError::OlderPeer(m)) => assert!(m.contains("unknown op noise"), "{m}"),
            Err(e) => panic!("{e}"),
            Ok(_) => panic!("linked"),
        }
    }
}
