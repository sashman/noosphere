//! TCP transport, for links between nodes on different machines.
//!
//! Only node-to-node links use it. Sessions, hooks and tools always talk to
//! the node on their own machine over the Unix socket, so a TCP listener
//! answers link requests and nothing else. Every link is encrypted first
//! (see [`crate::noise`]), and answers nothing until the peer has proved it
//! holds a trusted key (see `Request::Link`).

use std::io;
use std::net::SocketAddr;

use tokio::net::{TcpListener, TcpStream, ToSocketAddrs};

use crate::{Acceptor, Dialer};

#[derive(Debug, Clone)]
pub struct TcpDialer {
    addr: String,
}

impl TcpDialer {
    /// `addr` is `host:port`; the host may be a name, resolved on each dial.
    pub fn new(addr: impl Into<String>) -> Self {
        Self { addr: addr.into() }
    }

    pub fn addr(&self) -> &str {
        &self.addr
    }
}

impl Dialer for TcpDialer {
    type Stream = TcpStream;

    async fn dial(&self) -> io::Result<TcpStream> {
        let s = TcpStream::connect(&self.addr).await?;
        s.set_nodelay(true)?;
        Ok(s)
    }
}

#[derive(Debug)]
pub struct TcpAcceptor {
    listener: TcpListener,
}

impl TcpAcceptor {
    pub async fn bind(addr: impl ToSocketAddrs) -> io::Result<Self> {
        Ok(Self {
            listener: TcpListener::bind(addr).await?,
        })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }
}

impl Acceptor for TcpAcceptor {
    type Stream = TcpStream;

    async fn accept(&mut self) -> io::Result<TcpStream> {
        let (s, _) = self.listener.accept().await?;
        // Best effort: a peer that reset the connection already makes this
        // fail on some systems, and that must not stop the listener.
        if let Err(e) = s.set_nodelay(true) {
            tracing::debug!(error = %e, "could not turn off Nagle on an accepted connection");
        }
        Ok(s)
    }
}
