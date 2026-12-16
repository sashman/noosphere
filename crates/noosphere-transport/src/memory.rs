//! An in-process transport, for tests and for running a node and its
//! clients in one process.

use std::io;

use tokio::io::DuplexStream;
use tokio::sync::mpsc;

use crate::{Acceptor, Dialer};

/// Buffer size of each in-memory connection, per direction.
const PIPE_BYTES: usize = 64 * 1024;

/// The client side of an in-memory transport. Cheap to clone.
#[derive(Debug, Clone)]
pub struct MemoryDialer {
    tx: mpsc::Sender<DuplexStream>,
}

/// The node side of an in-memory transport.
#[derive(Debug)]
pub struct MemoryAcceptor {
    rx: mpsc::Receiver<DuplexStream>,
}

/// Creates a connected dialer and acceptor.
pub fn pair() -> (MemoryDialer, MemoryAcceptor) {
    let (tx, rx) = mpsc::channel(64);
    (MemoryDialer { tx }, MemoryAcceptor { rx })
}

impl Dialer for MemoryDialer {
    type Stream = DuplexStream;

    async fn dial(&self) -> io::Result<DuplexStream> {
        let (client, server) = tokio::io::duplex(PIPE_BYTES);
        self.tx.send(server).await.map_err(|_| {
            io::Error::new(io::ErrorKind::ConnectionRefused, "no node is listening")
        })?;
        Ok(client)
    }
}

impl Acceptor for MemoryAcceptor {
    type Stream = DuplexStream;

    async fn accept(&mut self) -> io::Result<DuplexStream> {
        self.rx
            .recv()
            .await
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "every dialer was dropped"))
    }
}
