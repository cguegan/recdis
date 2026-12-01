//! Where the sentences go: standard output, UDP datagrams, TCP clients.

use std::io::{self, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};

/// A place to send sentences.
pub enum Sink {
    /// Standard output.
    Stdout,
    /// One datagram per sentence to an address (unicast or broadcast).
    Udp(UdpSocket, SocketAddr),
    /// A server that sends every sentence to each connected client.
    Tcp(TcpListener, Vec<TcpStream>),
}

impl Sink {
    /// UDP to `addr`, for example `127.0.0.1:10110` or `255.255.255.255:10110`.
    pub fn udp(addr: &str) -> io::Result<Self> {
        let to: SocketAddr = addr
            .parse()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, format!("{addr}: {e}")))?;
        let bind = if to.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
        let socket = UdpSocket::bind(bind)?;
        socket.set_broadcast(true)?;
        Ok(Self::Udp(socket, to))
    }

    /// A TCP server listening on `addr`, for example `0.0.0.0:10110`.
    pub fn tcp(addr: &str) -> io::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        Ok(Self::Tcp(listener, Vec::new()))
    }

    /// The local address of a TCP server.
    pub fn local_addr(&self) -> Option<SocketAddr> {
        match self {
            Self::Tcp(l, _) => l.local_addr().ok(),
            _ => None,
        }
    }

    /// Sends one tick's sentences. A TCP client that has gone is dropped.
    pub fn send(&mut self, lines: &[String]) -> io::Result<()> {
        match self {
            Self::Stdout => {
                let mut out = io::stdout().lock();
                for l in lines {
                    out.write_all(l.as_bytes())?;
                }
                out.flush()
            }
            Self::Udp(socket, to) => {
                for l in lines {
                    socket.send_to(l.as_bytes(), *to)?;
                }
                Ok(())
            }
            Self::Tcp(listener, clients) => {
                while let Ok((stream, _)) = listener.accept() {
                    stream.set_nodelay(true).ok();
                    clients.push(stream);
                }
                let batch = lines.concat();
                clients.retain_mut(|c| c.write_all(batch.as_bytes()).is_ok());
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::time::Duration;

    #[test]
    fn udp_delivers_datagrams() {
        let rx = UdpSocket::bind("127.0.0.1:0").expect("bind");
        rx.set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        let mut sink = Sink::udp(&rx.local_addr().expect("addr").to_string()).expect("udp");
        sink.send(&["$GPHDT,1.0,T*00\r\n".into()]).expect("send");
        let mut buf = [0u8; 100];
        let n = rx.recv(&mut buf).expect("datagram");
        assert_eq!(&buf[..n], b"$GPHDT,1.0,T*00\r\n");
    }

    #[test]
    fn tcp_serves_clients() {
        let mut sink = Sink::tcp("127.0.0.1:0").expect("tcp");
        let client = TcpStream::connect(sink.local_addr().expect("addr")).expect("connect");
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        let mut reader = BufReader::new(client);
        let mut line = String::new();
        for _ in 0..50 {
            sink.send(&["$GPHDT,2.0,T*00\r\n".into()]).expect("send");
            if let Sink::Tcp(_, c) = &sink
                && !c.is_empty()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        reader.read_line(&mut line).expect("line");
        assert_eq!(line, "$GPHDT,2.0,T*00\r\n");
    }
}
