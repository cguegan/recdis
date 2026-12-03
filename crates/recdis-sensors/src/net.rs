//! NMEA 0183 over the network: lines from a UDP port (the usual way
//! multiplexers, the Recdis simulator and Signal K servers broadcast
//! NMEA) or from a TCP server (Signal K's NMEA 0183 output on port 10110,
//! many Wi-Fi gateways). Each input runs on its own thread and sends
//! the lines it reads down a channel; a TCP input reconnects when the
//! connection drops.

use std::io::{BufRead, BufReader};
use std::net::{TcpStream, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;

/// What an input sends: a line, or a change in its state for the status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputEvent {
    /// A line as received.
    Line(String),
    /// The input's state, in words.
    Status(String),
}

/// A running input. Dropping it (or [`Input::stop`]) ends the thread
/// within a second.
#[derive(Debug)]
pub struct Input {
    stop: Arc<AtomicBool>,
    /// What it reads from, for example `UDP port 10110`.
    pub name: String,
}

impl Input {
    /// Stops the input.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Listens for NMEA datagrams on a UDP port (all interfaces).
pub fn udp(port: u16, tx: Sender<InputEvent>) -> std::io::Result<Input> {
    let socket = UdpSocket::bind(("0.0.0.0", port))?;
    socket.set_read_timeout(Some(Duration::from_millis(500)))?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let name = format!("UDP port {port}");
    let _ = tx.send(InputEvent::Status(format!("Listening on {name}")));
    std::thread::spawn(move || {
        let mut buf = [0u8; 2048];
        while !flag.load(Ordering::Relaxed) {
            match socket.recv(&mut buf) {
                Ok(n) => {
                    // A datagram may hold several sentences.
                    for line in String::from_utf8_lossy(&buf[..n]).lines() {
                        if tx.send(InputEvent::Line(line.to_string())).is_err() {
                            return;
                        }
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(e) => {
                    let _ = tx.send(InputEvent::Status(format!("UDP: {e}")));
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        }
    });
    Ok(Input { stop, name })
}

/// Reads NMEA lines from a TCP server at `addr` (`host:port`),
/// reconnecting every few seconds while it is unreachable.
pub fn tcp(addr: &str, tx: Sender<InputEvent>) -> Input {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let name = format!("TCP {addr}");
    let addr = addr.to_string();
    std::thread::spawn(move || {
        while !flag.load(Ordering::Relaxed) {
            let stream = std::net::ToSocketAddrs::to_socket_addrs(&addr.as_str())
                .ok()
                .and_then(|mut a| a.next())
                .ok_or_else(|| std::io::Error::other("unknown host"))
                .and_then(|a| TcpStream::connect_timeout(&a, Duration::from_secs(3)));
            match stream {
                Ok(s) => {
                    let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
                    let _ = tx.send(InputEvent::Status(format!("Connected to {addr}")));
                    let mut reader = BufReader::new(s);
                    let mut line = String::new();
                    loop {
                        if flag.load(Ordering::Relaxed) {
                            return;
                        }
                        match reader.read_line(&mut line) {
                            Ok(0) => break,
                            Ok(_) => {
                                if tx.send(InputEvent::Line(line.clone())).is_err() {
                                    return;
                                }
                                line.clear();
                            }
                            Err(e)
                                if matches!(
                                    e.kind(),
                                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                                ) => {}
                            Err(_) => break,
                        }
                    }
                    let _ = tx.send(InputEvent::Status(format!("{addr}: connection closed")));
                }
                Err(e) => {
                    let _ = tx.send(InputEvent::Status(format!("{addr}: {e}")));
                }
            }
            for _ in 0..6 {
                if flag.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    });
    Input { stop, name }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::mpsc;

    #[test]
    fn reads_udp_datagrams() {
        let (tx, rx) = mpsc::channel();
        // Port 0 is not useful for a listener others send to; pick a
        // free one by binding first.
        let port = UdpSocket::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let input = udp(port, tx).unwrap();
        let out = UdpSocket::bind("127.0.0.1:0").unwrap();
        out.send_to(b"$A\r\n$B\r\n", ("127.0.0.1", port)).unwrap();
        let mut lines = Vec::new();
        while lines.len() < 2 {
            if let InputEvent::Line(l) = rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                lines.push(l);
            }
        }
        assert_eq!(lines, ["$A", "$B"]);
        input.stop();
    }

    #[test]
    fn reads_tcp_lines() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = server.local_addr().unwrap().to_string();
        let (tx, rx) = mpsc::channel();
        let _input = tcp(&addr, tx);
        let (mut s, _) = server.accept().unwrap();
        s.write_all(b"$GPHDT,1.0,T*00\r\n").unwrap();
        let line = loop {
            if let InputEvent::Line(l) = rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                break l;
            }
        };
        assert_eq!(line.trim_end(), "$GPHDT,1.0,T*00");
    }
}
