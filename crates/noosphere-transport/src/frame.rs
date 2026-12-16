//! Newline-delimited JSON framing, shared by every transport.

use serde::{Serialize, de::DeserializeOwned};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

use crate::TransportError;

/// Largest frame accepted, in bytes. A plan text is the biggest thing an
/// envelope normally carries; this leaves plenty of room.
pub const MAX_FRAME: usize = 4 * 1024 * 1024;

/// Reads one frame into `buf`. Returns `Ok(false)` on a clean end of stream.
pub(crate) async fn read_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    buf: &mut Vec<u8>,
) -> Result<bool, TransportError> {
    buf.clear();
    loop {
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
