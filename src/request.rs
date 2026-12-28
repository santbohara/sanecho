use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::payload::Format;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    #[default]
    Tcp,
    Udp,
    Tls,
}

impl fmt::Display for Protocol {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Protocol::Tcp => "TCP",
            Protocol::Udp => "UDP",
            Protocol::Tls => "TLS",
        })
    }
}

/// What the form holds, exactly as typed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Request {
    pub protocol: Protocol,
    pub host: String,
    pub port: String,
    pub payload: String,
    pub format: Format,
    pub wait_ms: String,
    pub verify_certificate: bool,
}

impl Default for Request {
    fn default() -> Self {
        Request {
            protocol: Protocol::Tcp,
            host: String::new(),
            port: String::new(),
            payload: String::new(),
            format: Format::Ascii,
            wait_ms: "3000".into(),
            verify_certificate: true,
        }
    }
}

/// A request that has been checked and can be sent.
#[derive(Clone, Debug)]
pub struct Prepared {
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub payload: Vec<u8>,
    pub wait: Duration,
    pub verify_certificate: bool,
}

impl Request {
    pub fn target(&self) -> String {
        let host = self.host.trim();
        if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]:{}", self.port.trim())
        } else {
            format!("{host}:{}", self.port.trim())
        }
    }

    pub fn prepare(&self) -> Result<Prepared, String> {
        let host = self.host.trim().trim_matches(['[', ']']);
        if host.is_empty() {
            return Err("Enter a host name or address".into());
        }
        let port = match self.port.trim().parse() {
            Ok(0) | Err(_) => return Err("Enter a port from 1 to 65535".into()),
            Ok(port) => port,
        };
        let wait = match self.wait_ms.trim().parse() {
            Ok(ms @ 0..=60_000) => Duration::from_millis(ms),
            _ => return Err("Enter a waiting time from 0 to 60000 ms".into()),
        };
        Ok(Prepared {
            protocol: self.protocol,
            host: host.into(),
            port,
            payload: self.format.decode(&self.payload)?,
            wait,
            verify_certificate: self.verify_certificate,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(host: &str, port: &str) -> Request {
        Request {
            host: host.into(),
            port: port.into(),
            ..Request::default()
        }
    }

    #[test]
    fn host_and_port_are_checked() {
        for (host, port) in [
            ("", "80"),
            ("a", ""),
            ("a", "0"),
            ("a", "65536"),
            ("a", "x"),
        ] {
            assert!(request(host, port).prepare().is_err(), "{host}:{port}");
        }
        assert_eq!(request(" a ", " 80 ").prepare().unwrap().port, 80);
    }

    #[test]
    fn a_wrong_waiting_time_is_not_ignored() {
        for wait_ms in ["", "x", "-1", "60001"] {
            let request = Request {
                wait_ms: wait_ms.into(),
                ..request("a", "80")
            };
            assert!(request.prepare().is_err(), "{wait_ms}");
        }
    }

    #[test]
    fn ipv6_addresses_work_with_and_without_brackets() {
        for host in ["::1", "[::1]"] {
            let request = request(host, "80");
            assert_eq!(request.target(), "[::1]:80");
            assert_eq!(request.prepare().unwrap().host, "::1");
        }
    }

    #[test]
    fn certificates_are_checked_unless_turned_off() {
        assert!(Request::default().verify_certificate);
        let old_file: Request = serde_json::from_str("{}").unwrap();
        assert!(old_file.verify_certificate);
    }
}
