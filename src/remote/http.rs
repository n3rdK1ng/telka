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

    /// Whether the client asked for this device by address or by one of the names in `hosts`. A
    /// web page that points a name of its own at the TV to reach it through the browser is refused
    /// this way.
    pub fn names_this_device(&self, hosts: &[String]) -> bool {
        let name = host_name(self.header("host").unwrap_or_default());
        name.eq_ignore_ascii_case("localhost")
            || name.trim_matches(['[', ']']).parse::<IpAddr>().is_ok()
            || (!name.is_empty() && hosts.iter().any(|host| name.eq_ignore_ascii_case(host)))
    }

    /// Whether the browser is on HTTPS, which only a reverse proxy can add.
    pub fn is_https(&self) -> bool {
        self.header("x-forwarded-proto")
            .is_some_and(|proto| proto.eq_ignore_ascii_case("https"))
    }

    /// False for a request that a page from elsewhere makes the browser send. The page itself is on
    /// HTTPS when a reverse proxy adds that.
    pub fn same_origin(&self) -> bool {
        let host = self.header("host").unwrap_or_default();
        self.header("origin")
            .is_none_or(|origin| without_scheme(origin) == Some(host))
    }
}

fn without_scheme(url: &str) -> Option<&str> {
    url.strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
}

/// Removes the port.
fn host_name(host: &str) -> &str {
    match host.rsplit_once(':') {
        // A bare IPv6 address has colons, but no port.
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    }
}

/// The name in a URL such as `http://telka.local:8080/`.
pub fn url_host(url: &str) -> Option<&str> {
    let host = without_scheme(url)?.split('/').next()?;
    Some(host_name(host)).filter(|name| !name.is_empty())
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
            "GET /api/icon?package=org.t&v=1 HTTP/1.1\r\nHost: 10.0.0.2:8080\r\nCOOKIE: a=1; telka=xyz",
        )
        .unwrap();
        assert_eq!(request.path, "/api/icon");
        assert_eq!(request.query("package"), Some("org.t"));
        assert_eq!(request.query("pack"), None);
        assert_eq!(request.cookie("telka"), Some("xyz"));
        assert_eq!(request.cookie("telk"), None);
        assert_eq!(Request::parse("nonsense"), None);
    }

    #[test]
    fn only_answers_to_addresses_and_configured_names() {
        let hosts = ["telka.local".to_owned(), "tv.lan".to_owned()];
        for host in [
            "192.168.0.5:8080",
            "192.168.0.5",
            "[fe80::1]:8080",
            "[fe80::1]",
            "localhost:1",
            "telka.local",
            "Telka.local:8080",
            "tv.lan:80",
        ] {
            assert!(with_host(host).names_this_device(&hosts), "{host}");
        }
        for host in [
            "",
            ":8080",
            "evil.com",
            "evil.com:8080",
            "192.168.0.5.evil.com",
            "other.local",
            "telka.local.evil.com",
            "x.telka.local",
            "telka.local@evil.com",
        ] {
            assert!(!with_host(host).names_this_device(&hosts), "{host}");
        }
        assert!(!with_host("telka.local").names_this_device(&[]));
        assert!(!with_host("").names_this_device(&[String::new()]));
    }

    #[test]
    fn finds_the_name_in_an_address() {
        assert_eq!(url_host("http://telka.local:8080"), Some("telka.local"));
        assert_eq!(url_host("https://tv.lan/"), Some("tv.lan"));
        assert_eq!(url_host("tv.lan"), None);
        assert_eq!(url_host("http://"), None);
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
        assert!(with("https://10.0.0.2:8080").same_origin());
        assert!(!with("http://10.0.0.2").same_origin());
        assert!(!with("http://telka.local").same_origin());
        assert!(!with("https://evil.com").same_origin());
        assert!(!with("null").same_origin());
    }
}
