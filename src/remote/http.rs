//! Just enough HTTP/1.1 for one page: a request per connection, with small bodies.

use std::borrow::Cow;
use std::io::{Read, Write};
use std::net::{IpAddr, TcpStream};
use std::time::{Duration, Instant};

const MAX_HEAD: usize = 8 * 1024;
const MAX_BODY: usize = 16 * 1024;
/// For the whole request. Browsers also open connections in advance and send nothing.
const DEADLINE: Duration = Duration::from_secs(8);

#[derive(Debug, Default, PartialEq)]
pub struct Request {
    pub method: String,
    pub path: String,
    query: String,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    /// `None` if the client left, sent nothing in time, or sent something else than HTTP.
    pub fn read(stream: &mut TcpStream) -> Option<Self> {
        let deadline = Instant::now() + DEADLINE;
        let mut data = Vec::new();
        let head_end = loop {
            if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                break end;
            }
            if data.len() > MAX_HEAD {
                return None;
            }
            read_some(stream, &mut data, deadline)?;
        };
        let mut request = Self::parse(std::str::from_utf8(&data[..head_end]).ok()?)?;
        let length = match request.header("content-length") {
            Some(length) => length.parse().ok().filter(|&length| length <= MAX_BODY)?,
            None => 0,
        };
        let mut body = data.split_off(head_end + 4);
        while body.len() < length {
            read_some(stream, &mut body, deadline)?;
        }
        body.truncate(length);
        request.body = body;
        Some(request)
    }

    fn parse(head: &str) -> Option<Self> {
        let mut lines = head.split("\r\n");
        let mut first = lines.next()?.split(' ');
        let (method, target) = (first.next()?, first.next()?);
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let headers = lines.filter_map(|line| line.split_once(':'));
        Some(Self {
            method: method.into(),
            path: path.into(),
            query: query.into(),
            headers: headers
                .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().into()))
                .collect(),
            body: Vec::new(),
        })
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        let mut headers = self.headers.iter();
        headers
            .find(|(n, _)| n == name)
            .map(|(_, value)| value.as_str())
    }

    /// Values are not decoded: the only ones in use are package names and hashes.
    pub fn query(&self, name: &str) -> Option<&str> {
        let mut pairs = self.query.split('&').filter_map(|p| p.split_once('='));
        pairs.find(|(n, _)| *n == name).map(|(_, value)| value)
    }

    pub fn cookie(&self, name: &str) -> Option<&str> {
        let mut pairs = self.header("cookie")?.split(';');
        pairs.find_map(|pair| pair.trim().strip_prefix(name)?.strip_prefix('='))
    }

    /// Whether the client asked for this device by address. A web page that points a name of its
    /// own at the TV to reach it through the browser is refused this way.
    pub fn names_an_address(&self) -> bool {
        let host = self.header("host").unwrap_or_default();
        let name = host.rsplit_once(':').map_or(host, |(name, port)| {
            // A bare IPv6 address has colons, but no port.
            if port.bytes().all(|b| b.is_ascii_digit()) {
                name
            } else {
                host
            }
        });
        name == "localhost"
            || name.ends_with(".local")
            || name.trim_matches(['[', ']']).parse::<IpAddr>().is_ok()
    }

    /// False for a request that a page from elsewhere makes the browser send.
    pub fn same_origin(&self) -> bool {
        let host = self.header("host").unwrap_or_default();
        self.header("origin")
            .is_none_or(|origin| origin.strip_prefix("http://") == Some(host))
    }
}

fn read_some(stream: &mut TcpStream, data: &mut Vec<u8>, deadline: Instant) -> Option<()> {
    let left = deadline.checked_duration_since(Instant::now())?;
    stream
        .set_read_timeout(Some(left.max(Duration::from_millis(1))))
        .ok()?;
    let mut buffer = [0; 2048];
    let count = stream.read(&mut buffer).ok()?;
    data.extend_from_slice(&buffer[..count]);
    (count > 0).then_some(())
}

#[derive(Debug)]
pub struct Response {
    status: u16,
    content_type: &'static str,
    headers: Vec<(&'static str, String)>,
    pub body: Cow<'static, [u8]>,
}

impl Response {
    pub fn new(
        status: u16,
        content_type: &'static str,
        body: impl Into<Cow<'static, [u8]>>,
    ) -> Self {
        Self {
            status,
            content_type,
            headers: Vec::new(),
            body: body.into(),
        }
    }

    pub fn json(status: u16, value: &serde_json::Value) -> Self {
        Self::new(status, "application/json", value.to_string().into_bytes())
    }

    pub fn error(status: u16, message: &str) -> Self {
        Self::json(status, &serde_json::json!({ "error": message }))
    }

    pub fn with(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    pub fn write(&self, stream: &mut TcpStream) -> std::io::Result<()> {
        let reason = match self.status {
            200 => "OK",
            304 => "Not Modified",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            409 => "Conflict",
            429 => "Too Many Requests",
            501 => "Not Implemented",
            503 => "Service Unavailable",
            _ => "Error",
        };
        let mut head = format!(
            "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\n\
             Connection: close\r\nX-Content-Type-Options: nosniff\r\n",
            self.status,
            self.content_type,
            self.body.len()
        );
        for (name, value) in &self.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        if !self
            .headers
            .iter()
            .any(|(name, _)| *name == "Cache-Control")
        {
            head.push_str("Cache-Control: no-store\r\n");
        }
        head.push_str("\r\n");
        let mut message = head.into_bytes();
        message.extend_from_slice(&self.body);
        stream.write_all(&message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_host(host: &str) -> Request {
        Request::parse(&format!("GET / HTTP/1.1\r\nHost: {host}")).unwrap()
    }

    #[test]
    fn parses_a_request_head() {
        let request = Request::parse(
            "GET /api/icon?package=org.t&v=1 HTTP/1.1\r\nHost: 10.0.0.2:8080\r\nCOOKIE: a=1; hearth=xyz",
        )
        .unwrap();
        assert_eq!(request.path, "/api/icon");
        assert_eq!(request.query("package"), Some("org.t"));
        assert_eq!(request.query("pack"), None);
        assert_eq!(request.cookie("hearth"), Some("xyz"));
        assert_eq!(request.cookie("hear"), None);
        assert_eq!(Request::parse("nonsense"), None);
    }

    #[test]
    fn only_answers_to_addresses() {
        for host in [
            "192.168.0.5:8080",
            "192.168.0.5",
            "[fe80::1]:8080",
            "[fe80::1]",
            "localhost:1",
            "tv.local:8080",
        ] {
            assert!(with_host(host).names_an_address(), "{host}");
        }
        for host in ["", "evil.com", "evil.com:8080", "192.168.0.5.evil.com"] {
            assert!(!with_host(host).names_an_address(), "{host}");
        }
    }

    #[test]
    fn recognizes_foreign_origins() {
        let with = |origin: &str| {
            Request::parse(&format!(
                "POST / HTTP/1.1\r\nHost: 10.0.0.2:8080\r\nOrigin: {origin}"
            ))
            .unwrap()
        };
        assert!(with_host("10.0.0.2:8080").same_origin());
        assert!(with("http://10.0.0.2:8080").same_origin());
        assert!(!with("http://10.0.0.2").same_origin());
        assert!(!with("https://evil.com").same_origin());
        assert!(!with("null").same_origin());
    }
}
