//! Newline-delimited JSON framing, shared by every transport.

use serde::{Serialize, de::DeserializeOwned};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

use crate::TransportError;

/// Largest frame accepted, in bytes. A plan text is the biggest thing an
/// envelope normally carries; this leaves plenty of room.
pub const MAX_FRAME: usize = 4 * 1024 * 1024;

/// Reads one frame into `buf`. Returns `Ok(false)` on a clean end of stream.
///
/// Cancel-safe, so it can race other work in a `select!`, as long as the
/// same `buf` is passed to the next call: the bytes of a frame read so far
/// stay in `buf`, and the next call carries on from them. A whole frame is
/// kept with its newline, which is how the next call knows to start afresh.
pub(crate) async fn read_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    buf: &mut Vec<u8>,
) -> Result<bool, TransportError> {
    if buf.last() == Some(&b'\n') {
        buf.clear();
    }
    loop {
        // The only await. `fill_buf` takes nothing from the reader, and
        // everything after it, up to the next turn, runs without yielding.
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return if buf.is_empty() {
                Ok(false)
            } else {
                Err(TransportError::Truncated)
            };
        }
        let (chunk, done) = match available.iter().position(|b| *b == b'\n') {
            Some(i) => (&available[..i], Some(i + 1)),
            None => (available, None),
        };
        if buf.len() + chunk.len() > MAX_FRAME {
            return Err(TransportError::TooLarge { max: MAX_FRAME });
        }
        buf.extend_from_slice(chunk);
        let used = done.unwrap_or(chunk.len());
        reader.consume(used);
        if done.is_some() {
            buf.push(b'\n');
            return Ok(true);
        }
    }
}

pub(crate) async fn read<R, T>(
    reader: &mut R,
    buf: &mut Vec<u8>,
) -> Result<Option<T>, TransportError>
where
    R: AsyncBufRead + Unpin,
    T: DeserializeOwned,
{
    if !read_line(reader, buf).await? {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(buf)?))
}

pub(crate) async fn write<W, T>(writer: &mut W, value: &T) -> Result<(), TransportError>
where
    W: AsyncWrite + Unpin,
    T: Serialize,
{
    let mut bytes = serde_json::to_vec(value)?;
    if bytes.len() > MAX_FRAME {
        return Err(TransportError::TooLarge { max: MAX_FRAME });
    }
    bytes.push(b'\n');
    writer.write_all(&bytes).await?;
    writer.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::BufReader;

    #[tokio::test]
    async fn splits_lines_across_reads() {
        let data: &[u8] = b"{\"a\":1}\n{\"a\":2}\n";
        let mut r = BufReader::with_capacity(3, data);
        let mut buf = Vec::new();
        let a: Option<serde_json::Value> = read(&mut r, &mut buf).await.unwrap();
        let b: Option<serde_json::Value> = read(&mut r, &mut buf).await.unwrap();
        let c: Option<serde_json::Value> = read(&mut r, &mut buf).await.unwrap();
        assert_eq!(a.unwrap()["a"], 1);
        assert_eq!(b.unwrap()["a"], 2);
        assert!(c.is_none());
    }

    /// A read dropped part way through a frame, as a `select!` does when
    /// another branch wins, loses nothing: the next read finishes the frame.
    #[tokio::test]
    async fn a_read_cancelled_mid_frame_loses_nothing() {
        use std::time::Duration;
        use tokio::io::AsyncWriteExt;
        let (mut tx, rx) = tokio::io::duplex(1 << 10);
        let big = serde_json::json!({"plan": "p".repeat(64 * 1024)});
        let bytes = {
            let mut b = serde_json::to_vec(&big).unwrap();
            b.push(b'\n');
            b.extend_from_slice(b"{\"a\":2}\n");
            b
        };
        tokio::spawn(async move {
            for chunk in bytes.chunks(4096) {
                tx.write_all(chunk).await.unwrap();
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        });
        let mut r = BufReader::with_capacity(8 * 1024, rx);
        let mut buf = Vec::new();
        let mut cancelled = 0;
        let first: serde_json::Value = loop {
            tokio::select! {
                got = read(&mut r, &mut buf) => break got.unwrap().unwrap(),
                () = tokio::time::sleep(Duration::from_millis(1)) => cancelled += 1,
            }
        };
        assert!(cancelled > 0, "the read was never cut off");
        assert_eq!(first, big);
        let second: serde_json::Value = read(&mut r, &mut buf).await.unwrap().unwrap();
        assert_eq!(second["a"], 2);
    }

    #[tokio::test]
    async fn rejects_truncated_and_oversized() {
        let mut buf = Vec::new();
        let mut r = BufReader::new(&b"{\"a\":1"[..]);
        assert!(matches!(
            read_line(&mut r, &mut buf).await,
            Err(TransportError::Truncated)
        ));
        let big = vec![b'x'; MAX_FRAME + 1];
        let mut r = BufReader::new(&big[..]);
        assert!(matches!(
            read_line(&mut r, &mut buf).await,
            Err(TransportError::TooLarge { .. })
        ));
    }
}
