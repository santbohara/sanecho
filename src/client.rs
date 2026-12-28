use std::io::{self, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

use crate::log::{Event, Reply};
use crate::request::{Prepared, Protocol};
use crate::tls;

const CONNECT_LIMIT: Duration = Duration::from_secs(10);
/// A response is complete once nothing more arrives for this long.
const QUIET: Duration = Duration::from_millis(250);
const MAX_RESPONSE: usize = 4 * 1024 * 1024;
const MAX_READING: Duration = Duration::from_secs(60);
const NOBODY_THERE: &str = "nothing is listening there";

/// Sends one request and waits for its response. Blocks until both are done.
pub fn send(request: &Prepared) -> Reply {
    let mut exchange = Exchange {
        request,
        started: Instant::now(),
        reply: Reply::default(),
    };
    let result = match request.protocol {
        Protocol::Tcp => exchange.tcp(),
        Protocol::Udp => exchange.udp(),
        Protocol::Tls => exchange.tls(),
    };
    if let Err(error) = result {
        exchange.event(error.clone());
        exchange.reply.error = Some(error);
    }
    if exchange.reply.received.is_empty() {
        exchange.reply.duration = exchange.started.elapsed();
    }
    exchange.reply
}

struct Exchange<'a> {
    request: &'a Prepared,
    started: Instant,
    reply: Reply,
}

impl Exchange<'_> {
    fn event(&mut self, text: impl Into<String>) {
        self.reply.events.push(Event {
            at: self.started.elapsed(),
            text: text.into(),
        });
    }

    fn tcp(&mut self) -> Result<(), String> {
        let mut stream = self.connect()?;
        self.write(&mut stream)?;
        let socket = stream.try_clone().map_err(|e| e.to_string())?;
        self.read(
            |limit| socket.set_read_timeout(Some(limit)),
            |buffer| stream.read(buffer),
        )
    }

    fn tls(&mut self) -> Result<(), String> {
        let mut socket = self.connect()?;
        let mut session = tls::connect(self.request, &mut socket, CONNECT_LIMIT)?;
        self.event(tls::describe(&session));
        if !self.request.verify_certificate {
            self.event("The certificate was not checked");
        }
        let mut stream = rustls::Stream::new(&mut session, &mut socket);
        self.write(&mut stream)?;
        let socket = stream.sock.try_clone().map_err(|e| e.to_string())?;
        self.read(
            |limit| socket.set_read_timeout(Some(limit)),
            |buffer| stream.read(buffer),
        )
    }

    fn udp(&mut self) -> Result<(), String> {
        let addresses = self.resolve()?;
        let mut last_error = String::new();
        for address in addresses {
            match self.udp_to(address) {
                Err(error) if error.ends_with(NOBODY_THERE) => {
                    self.event(format!("{address}: {NOBODY_THERE}"));
                    last_error = error;
                }
                result => return result,
            }
        }
        Err(last_error)
    }

    fn udp_to(&mut self, remote: SocketAddr) -> Result<(), String> {
        let any: SocketAddr = match remote {
            SocketAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
            SocketAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
        };
        let socket = UdpSocket::bind(any)
            .and_then(|socket| socket.connect(remote).map(|()| socket))
            .map_err(|e| format!("Could not open a UDP socket: {e}"))?;
        self.reply.local = socket.local_addr().ok();
        self.reply.remote = Some(remote);
        let sent = socket.send(&self.request.payload);
        self.sent(sent.map(|_| ()))?;
        self.read(
            |limit| socket.set_read_timeout(Some(limit)),
            |buffer| socket.recv(buffer),
        )
    }

    fn resolve(&mut self) -> Result<Vec<SocketAddr>, String> {
        let host = &self.request.host;
        let addresses: Vec<SocketAddr> = (host.as_str(), self.request.port)
            .to_socket_addrs()
            .map_err(|e| format!("Could not find {host}: {e}"))?
            .collect();
        if addresses.is_empty() {
            return Err(format!("{host} has no address"));
        }
        Ok(addresses)
    }

    fn connect(&mut self) -> Result<TcpStream, String> {
        let mut last_error = String::new();
        for address in self.resolve()? {
            match TcpStream::connect_timeout(&address, CONNECT_LIMIT) {
                Ok(stream) => {
                    self.reply.local = stream.local_addr().ok();
                    self.reply.remote = Some(address);
                    self.event(format!("Connected to {address}"));
                    let _ = stream.set_nodelay(true);
                    stream
                        .set_write_timeout(Some(CONNECT_LIMIT))
                        .map_err(|e| e.to_string())?;
                    return Ok(stream);
                }
                Err(error) => {
                    last_error = format!("Could not connect to {address}: {}", explain(&error));
                }
            }
        }
        Err(last_error)
    }

    fn write(&mut self, stream: &mut impl Write) -> Result<(), String> {
        let result = stream
            .write_all(&self.request.payload)
            .and_then(|()| stream.flush());
        self.sent(result)
    }

    fn sent(&mut self, result: io::Result<()>) -> Result<(), String> {
        result.map_err(|e| format!("Could not send: {}", explain(&e)))?;
        self.reply.bytes_sent = self.request.payload.len();
        self.event(format!("Sent {} bytes", self.reply.bytes_sent));
        Ok(())
    }

    fn read(
        &mut self,
        set_limit: impl Fn(Duration) -> io::Result<()>,
        mut read: impl FnMut(&mut [u8]) -> io::Result<usize>,
    ) -> Result<(), String> {
        let is_stream = self.request.protocol != Protocol::Udp;
        let reading_since = Instant::now();
        let mut limit = self.request.wait;
        let mut buffer = vec![0; 64 * 1024];

        while !limit.is_zero() {
            set_limit(limit).map_err(|e| e.to_string())?;
            match read(&mut buffer) {
                Ok(0) if is_stream => {
                    self.event("Closed by the other side");
                    break;
                }
                Ok(count) => {
                    let now = self.started.elapsed();
                    if self.reply.first_response.is_none() {
                        self.reply.first_response = Some(now);
                    }
                    self.reply.duration = now;
                    self.reply.received.extend_from_slice(&buffer[..count]);
                    self.event(format!("Received {count} bytes"));
                    limit = QUIET;
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::UnexpectedEof => {
                    self.event("Closed without ending TLS");
                    break;
                }
                Err(e) => return Err(format!("Could not receive: {}", explain(&e))),
            }
            if self.reply.received.len() >= MAX_RESPONSE || reading_since.elapsed() >= MAX_READING {
                self.event("Stopped reading: the response is too long");
                break;
            }
        }
        if self.reply.received.is_empty() {
            self.event("No response");
        }
        Ok(())
    }
}

fn explain(error: &io::Error) -> String {
    match error.kind() {
        ErrorKind::ConnectionRefused => NOBODY_THERE.into(),
        ErrorKind::TimedOut | ErrorKind::WouldBlock => "no answer in time".into(),
        ErrorKind::ConnectionReset => "the other side dropped the connection".into(),
        ErrorKind::NetworkUnreachable => "the network cannot be reached".into(),
        ErrorKind::HostUnreachable => "the host cannot be reached".into(),
        _ => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::thread;

    use super::*;

    fn request(protocol: Protocol, port: u16) -> Prepared {
        Prepared {
            protocol,
            host: "127.0.0.1".into(),
            port,
            payload: b"ping".into(),
            wait: Duration::from_millis(300),
            verify_certificate: true,
        }
    }

    fn read_ping(stream: &mut impl Read) {
        let mut buffer = [0; 4];
        stream.read_exact(&mut buffer).unwrap();
        assert_eq!(&buffer, b"ping");
    }

    /// Accepts one connection and hands it to `serve`.
    fn tcp_server(serve: impl FnOnce(TcpStream) + Send + 'static) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || serve(listener.accept().unwrap().0));
        port
    }

    fn tls_server() -> u16 {
        let key = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![key.cert.der().clone()],
                key.signing_key.serialize_der().try_into().unwrap(),
            )
            .unwrap();
        tcp_server(move |mut socket| {
            let mut session = rustls::ServerConnection::new(Arc::new(config)).unwrap();
            let mut stream = rustls::Stream::new(&mut session, &mut socket);
            let mut buffer = [0; 4];
            if stream.read_exact(&mut buffer).is_ok() {
                stream.write_all(b"secret pong").unwrap();
            }
        })
    }

    #[test]
    fn tcp_collects_a_response_sent_in_parts() {
        let port = tcp_server(|mut stream| {
            read_ping(&mut stream);
            stream.write_all(b"po").unwrap();
            thread::sleep(Duration::from_millis(60));
            stream.write_all(b"ng").unwrap();
        });
        let reply = send(&request(Protocol::Tcp, port));
        assert_eq!(reply.error, None);
        assert_eq!(reply.received, b"pong");
        assert_eq!(reply.bytes_sent, 4);
        assert!(reply.first_response.unwrap() < reply.duration);
        assert_eq!(reply.remote.unwrap().port(), port);
    }

    #[test]
    fn waiting_for_silence_is_not_counted_as_response_time() {
        let port = tcp_server(|mut stream| {
            read_ping(&mut stream);
            stream.write_all(b"pong").unwrap();
            thread::sleep(Duration::from_secs(1));
        });
        let reply = send(&request(Protocol::Tcp, port));
        assert_eq!(reply.received, b"pong");
        assert!(reply.duration < QUIET, "{:?}", reply.duration);
    }

    #[test]
    fn no_response_is_not_an_error() {
        let port = tcp_server(|mut stream| {
            read_ping(&mut stream);
            thread::sleep(Duration::from_secs(1));
        });
        let reply = send(&request(Protocol::Tcp, port));
        assert_eq!(reply.error, None);
        assert_eq!(reply.first_response, None);
        assert!(reply.duration >= Duration::from_millis(300));
    }

    #[test]
    fn a_refused_connection_says_so() {
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .unwrap()
            .port();
        let reply = send(&request(Protocol::Tcp, port));
        assert!(reply.error.unwrap().ends_with(NOBODY_THERE));
        assert_eq!(reply.bytes_sent, 0);
    }

    #[test]
    fn an_endless_response_is_cut_off() {
        let port = tcp_server(|mut stream| {
            read_ping(&mut stream);
            while stream.write_all(&[b'x'; 64 * 1024]).is_ok() {}
        });
        let reply = send(&request(Protocol::Tcp, port));
        assert!(reply.received.len() < MAX_RESPONSE + 64 * 1024);
        assert!(reply.events.last().unwrap().text.contains("too long"));
    }

    #[test]
    fn udp_gets_its_response() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        thread::spawn(move || {
            let mut buffer = [0; 16];
            let (count, from) = server.recv_from(&mut buffer).unwrap();
            assert_eq!(&buffer[..count], b"ping");
            server.send_to(b"pong", from).unwrap();
        });
        let reply = send(&request(Protocol::Udp, port));
        assert_eq!(reply.error, None);
        assert_eq!(reply.received, b"pong");
    }

    #[test]
    fn udp_tries_every_address_of_a_name() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        thread::spawn(move || {
            let (_, from) = server.recv_from(&mut [0; 16]).unwrap();
            server.send_to(b"pong", from).unwrap();
        });
        let mut request = request(Protocol::Udp, port);
        request.host = "localhost".into();
        assert_eq!(send(&request).received, b"pong");
    }

    #[test]
    fn an_untrusted_certificate_stops_the_request() {
        let reply = send(&request(Protocol::Tls, tls_server()));
        assert!(reply.error.unwrap().contains("not trusted"));
        assert_eq!(reply.bytes_sent, 0);
    }

    #[test]
    fn an_unchecked_certificate_is_noted_in_the_log() {
        let mut request = request(Protocol::Tls, tls_server());
        request.verify_certificate = false;
        let reply = send(&request);
        assert_eq!(reply.error, None);
        assert_eq!(reply.received, b"secret pong");
        let events: Vec<&str> = reply.events.iter().map(|e| e.text.as_str()).collect();
        assert!(events[1].starts_with("TLS 1.3"), "{events:?}");
        assert_eq!(events[2], "The certificate was not checked");
    }
}
