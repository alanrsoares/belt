//! The page's network traffic: a request log (`requests`, `har`) built from
//! CDP `Network.*` events, and canned responses (`mock`) for `Fetch`.

use local_common::base64;
use local_common::json::JsonValue;
use std::collections::HashMap;
use std::net::{IpAddr, ToSocketAddrs};
use std::path::Path;

/// Requests kept per run. Past this the log stops growing, so a page that
/// polls forever cannot use up memory.
const LOG_CAP: usize = 10_000;

/// One request and, once it lands, its response.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Request {
    pub method: String,
    pub url: String,
    /// Chrome's resource type, e.g. `Document`, `Fetch`, `Image`.
    pub kind: String,
    /// Seconds since the Unix epoch, for HAR's `startedDateTime`.
    pub wall: f64,
    /// Chrome's monotonic clock, in seconds; only differences mean anything.
    pub start: f64,
    pub end: Option<f64>,
    pub request_headers: Vec<(String, String)>,
    pub status: Option<i64>,
    pub status_text: String,
    pub mime: String,
    pub protocol: String,
    pub response_headers: Vec<(String, String)>,
    /// Bytes on the wire.
    pub size: Option<f64>,
    pub failed: Option<String>,
    pub mocked: bool,
}

#[derive(Debug, Default)]
pub struct NetLog {
    entries: Vec<Request>,
    /// Chrome's request id -> its latest entry. A redirect reuses the id.
    open: HashMap<String, usize>,
}

impl NetLog {
    pub fn entries(&self) -> &[Request] {
        &self.entries
    }

    /// Feed one CDP event; anything but `Network.*` is ignored.
    pub fn on_event(&mut self, method: &str, params: Option<&JsonValue>) {
        let Some(p) = params else { return };
        let Some(id) = p.get("requestId").and_then(JsonValue::as_str) else {
            return;
        };
        let num = |v: &JsonValue, k: &str| v.get(k).and_then(JsonValue::as_f64);
        match method {
            "Network.requestWillBeSent" => {
                // A redirect: the previous hop ends with the redirect response.
                if let (Some(&i), Some(r)) = (self.open.get(id), p.get("redirectResponse")) {
                    self.entries[i].respond(r);
                    self.entries[i].end = num(p, "timestamp");
                }
                if self.entries.len() >= LOG_CAP {
                    self.open.remove(id);
                    return;
                }
                let req = p.get("request");
                let text = |k: &str| {
                    req.and_then(|r| r.get(k))
                        .and_then(JsonValue::as_str)
                        .unwrap_or_default()
                        .to_string()
                };
                self.open.insert(id.to_string(), self.entries.len());
                self.entries.push(Request {
                    method: text("method"),
                    url: text("url"),
                    kind: p
                        .get("type")
                        .and_then(JsonValue::as_str)
                        .unwrap_or("Other")
                        .to_string(),
                    wall: num(p, "wallTime").unwrap_or_default(),
                    start: num(p, "timestamp").unwrap_or_default(),
                    request_headers: headers(req.and_then(|r| r.get("headers"))),
                    ..Request::default()
                });
            }
            "Network.responseReceived" => {
                if let (Some(&i), Some(r)) = (self.open.get(id), p.get("response")) {
                    self.entries[i].respond(r);
                }
            }
            "Network.loadingFinished" => {
                if let Some(i) = self.open.remove(id) {
                    self.entries[i].end = num(p, "timestamp");
                    self.entries[i].size = num(p, "encodedDataLength");
                }
            }
            "Network.loadingFailed" => {
                if let Some(i) = self.open.remove(id) {
                    let e = &mut self.entries[i];
                    e.end = num(p, "timestamp");
                    e.failed = Some(
                        p.get("errorText")
                            .and_then(JsonValue::as_str)
                            .unwrap_or("failed")
                            .to_string(),
                    );
                }
            }
            _ => {}
        }
    }

    /// Flag the request a mock answered, by its `Network` id.
    pub fn mark_mocked(&mut self, network_id: &str) {
        if let Some(&i) = self.open.get(network_id) {
            self.entries[i].mocked = true;
        }
    }

    /// One line per request whose URL contains `filter`, oldest first.
    pub fn render(&self, filter: Option<&str>) -> String {
        let lines: Vec<String> = self
            .entries
            .iter()
            .filter(|r| filter.is_none_or(|f| r.url.contains(f)))
            .map(Request::line)
            .collect();
        if lines.is_empty() {
            return match filter {
                Some(f) => format!("no requests matching '{f}'"),
                None => "no requests".to_string(),
            };
        }
        lines.join("\n")
    }

    /// The log as a HAR 1.2 document (no bodies), written to `path`.
    pub fn write_har(&self, path: &str) -> Result<usize, String> {
        let entries = self.entries.iter().map(Request::har).collect();
        let doc = obj(vec![(
            "log",
            obj(vec![
                ("version", s("1.2")),
                (
                    "creator",
                    obj(vec![
                        ("name", s("belt-webdriver")),
                        ("version", s(env!("CARGO_PKG_VERSION"))),
                    ]),
                ),
                ("pages", JsonValue::Array(Vec::new())),
                ("entries", JsonValue::Array(entries)),
            ]),
        )]);
        if let Some(dir) = Path::new(path)
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
        {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("failed to create '{}': {e}", dir.display()))?;
        }
        std::fs::write(path, doc.to_json_string())
            .map_err(|e| format!("failed to write '{path}': {e}"))?;
        Ok(self.entries.len())
    }
}

impl Request {
    fn respond(&mut self, r: &JsonValue) {
        let text = |k: &str| {
            r.get(k)
                .and_then(JsonValue::as_str)
                .unwrap_or_default()
                .to_string()
        };
        self.status = r.get("status").and_then(JsonValue::as_i64);
        self.status_text = text("statusText");
        self.mime = text("mimeType");
        self.protocol = text("protocol");
        self.response_headers = headers(r.get("headers"));
    }

    fn ms(&self) -> Option<f64> {
        self.end.map(|end| ((end - self.start) * 1000.0).max(0.0))
    }

    fn line(&self) -> String {
        let status = match (&self.failed, self.status) {
            (Some(_), _) => "ERR".to_string(),
            (None, Some(s)) => s.to_string(),
            (None, None) => "...".to_string(),
        };
        let mut notes = vec![self.kind.to_lowercase()];
        if let Some(e) = &self.failed {
            notes.push(e.clone());
        }
        if let Some(b) = self.size {
            notes.push(format!("{:.1} KB", b / 1024.0));
        }
        if let Some(ms) = self.ms() {
            notes.push(format!("{ms:.0} ms"));
        }
        if self.mocked {
            notes.push("mocked".to_string());
        }
        format!(
            "{status} {} {} ({})",
            self.method,
            self.url,
            notes.join(", ")
        )
    }

    fn har(&self) -> JsonValue {
        let pairs = |hs: &[(String, String)]| {
            JsonValue::Array(
                hs.iter()
                    .map(|(k, v)| obj(vec![("name", s(k)), ("value", s(v))]))
                    .collect(),
            )
        };
        let query = self.url.split_once('?').map_or(Vec::new(), |(_, q)| {
            q.split('#')
                .next()
                .unwrap_or_default()
                .split('&')
                .filter(|kv| !kv.is_empty())
                .map(|kv| {
                    let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                    obj(vec![("name", s(k)), ("value", s(v))])
                })
                .collect()
        });
        let http = if self.protocol.is_empty() {
            "HTTP/1.1".to_string()
        } else {
            self.protocol.to_uppercase()
        };
        let n = JsonValue::Number;
        let total = self.ms().unwrap_or(0.0);
        let location = self
            .response_headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("location"))
            .map_or("", |(_, v)| v.as_str());
        let mut entry = vec![
            ("startedDateTime", s(&iso8601(self.wall))),
            ("time", n(total)),
            (
                "request",
                obj(vec![
                    ("method", s(&self.method)),
                    ("url", s(&self.url)),
                    ("httpVersion", s(&http)),
                    ("cookies", JsonValue::Array(Vec::new())),
                    ("headers", pairs(&self.request_headers)),
                    ("queryString", JsonValue::Array(query)),
                    ("headersSize", n(-1.0)),
                    ("bodySize", n(-1.0)),
                ]),
            ),
            (
                "response",
                obj(vec![
                    #[expect(
                        clippy::cast_precision_loss,
                        reason = "an HTTP status is three digits"
                    )]
                    ("status", n(self.status.unwrap_or(0) as f64)),
                    ("statusText", s(&self.status_text)),
                    ("httpVersion", s(&http)),
                    ("cookies", JsonValue::Array(Vec::new())),
                    ("headers", pairs(&self.response_headers)),
                    (
                        "content",
                        obj(vec![
                            ("size", n(self.size.unwrap_or(-1.0))),
                            ("mimeType", s(&self.mime)),
                        ]),
                    ),
                    ("redirectURL", s(location)),
                    ("headersSize", n(-1.0)),
                    ("bodySize", n(self.size.unwrap_or(-1.0))),
                ]),
            ),
            ("cache", obj(Vec::new())),
            (
                "timings",
                obj(vec![
                    ("send", n(0.0)),
                    ("wait", n(total)),
                    ("receive", n(0.0)),
                ]),
            ),
        ];
        if let Some(e) = &self.failed {
            entry.push(("_error", s(e)));
        }
        obj(entry)
    }
}

/// A canned answer for requests whose URL matches `pattern`.
#[derive(Debug, Clone, PartialEq)]
pub struct Mock {
    /// Chrome's `Fetch` URL pattern: `*` is any run, `?` one character.
    pub pattern: String,
    pub action: MockAction,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MockAction {
    Fulfill {
        status: u16,
        body: MockBody,
        content_type: Option<String>,
    },
    /// Fail the request as a network error.
    Abort,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MockBody {
    Text(String),
    /// Read when the mock is installed, so a missing file fails at once.
    File(String),
}

impl Mock {
    /// The `Fetch` command and params that answer paused request `id`.
    pub fn answer(&self, id: &str, body: &[u8]) -> (&'static str, JsonValue) {
        let id = ("requestId", s(id));
        match &self.action {
            MockAction::Abort => (
                "Fetch.failRequest",
                obj(vec![id, ("errorReason", s("Failed"))]),
            ),
            MockAction::Fulfill {
                status,
                content_type,
                ..
            } => {
                let header = |k: &str, v: &str| obj(vec![("name", s(k)), ("value", s(v))]);
                // A test double for any origin: without these the browser
                // blocks a cross-origin `fetch` from reading the answer.
                let mut headers = vec![
                    header("Access-Control-Allow-Origin", "*"),
                    header("Access-Control-Allow-Headers", "*"),
                    header("Access-Control-Allow-Methods", "*"),
                ];
                if let Some(t) = content_type {
                    headers.push(header("Content-Type", t));
                }
                (
                    "Fetch.fulfillRequest",
                    obj(vec![
                        id,
                        ("responseCode", JsonValue::Number(f64::from(*status))),
                        ("responseHeaders", JsonValue::Array(headers)),
                        ("body", s(&base64::encode(body))),
                    ]),
                )
            }
        }
    }
}

/// The body bytes a mock answers with, and its content type when the
/// script named none: from a file's extension, else JSON-looking text.
pub fn mock_body(body: &MockBody) -> Result<(Vec<u8>, &'static str), String> {
    match body {
        MockBody::Text(t) => {
            let json = t.trim_start().starts_with(['{', '[']);
            Ok((
                t.clone().into_bytes(),
                if json {
                    "application/json"
                } else {
                    "text/plain"
                },
            ))
        }
        MockBody::File(path) => {
            let bytes = std::fs::read(path).map_err(|e| format!("mock file '{path}': {e}"))?;
            let ext = Path::new(path)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let mime = match ext.as_str() {
                "json" => "application/json",
                "html" | "htm" => "text/html",
                "js" | "mjs" => "text/javascript",
                "css" => "text/css",
                "svg" => "image/svg+xml",
                "png" => "image/png",
                "jpg" | "jpeg" => "image/jpeg",
                "gif" => "image/gif",
                "webp" => "image/webp",
                "txt" => "text/plain",
                _ => "application/octet-stream",
            };
            Ok((bytes, mime))
        }
    }
}

/// Chrome's `Fetch` pattern match: `*` is any run, `?` one character, `\`
/// escapes the next one, and the pattern spans the whole URL.
pub fn glob_match(pattern: &str, url: &str) -> bool {
    let (p, u): (Vec<char>, Vec<char>) = (pattern.chars().collect(), url.chars().collect());
    // Iterative wildcard match with one backtrack point for the last `*`.
    let (mut pi, mut ui) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ui < u.len() {
        match p.get(pi) {
            Some('*') => {
                star = Some((pi, ui));
                pi += 1;
                continue;
            }
            Some('?') => {
                pi += 1;
                ui += 1;
                continue;
            }
            Some('\\') if p.get(pi + 1) == Some(&u[ui]) => {
                pi += 2;
                ui += 1;
                continue;
            }
            Some(c) if *c != '\\' && *c == u[ui] => {
                pi += 1;
                ui += 1;
                continue;
            }
            _ => {}
        }
        match star {
            Some((sp, su)) => {
                pi = sp + 1;
                ui = su + 1;
                star = Some((sp, su + 1));
            }
            None => return false,
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

/// Seconds since the Unix epoch as `2024-05-01T12:00:00.000Z`.
pub fn iso8601(epoch_secs: f64) -> String {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "milliseconds since 1970 fit an i64 for any real date"
    )]
    let ms = (epoch_secs * 1000.0).round() as i64;
    let (days, rem) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3_600_000,
        rem / 60_000 % 60,
        rem / 1000 % 60,
        rem % 1000
    )
}

fn headers(v: Option<&JsonValue>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> =
        v.and_then(JsonValue::as_object).map_or_else(Vec::new, |m| {
            m.iter()
                .map(|(k, v)| {
                    let v = v
                        .as_str()
                        .map_or_else(|| v.to_json_string(), str::to_string);
                    (k.clone(), v)
                })
                .collect()
        });
    out.sort();
    out
}

fn s(v: &str) -> JsonValue {
    JsonValue::String(v.to_string())
}

fn obj(pairs: Vec<(&str, JsonValue)>) -> JsonValue {
    JsonValue::Object(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

/// For `--deny-private`: the host of an http(s) or ws(s) `url` and the
/// first private address it resolves to, if any. A host that does not
/// resolve passes: the browser cannot reach it either.
pub fn private_address(url: &str) -> Option<(String, IpAddr)> {
    let (scheme, rest) = url.split_once("://")?;
    let default_port = match scheme.to_ascii_lowercase().as_str() {
        "http" | "ws" => 80,
        "https" | "wss" => 443,
        _ => return None,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let (host, port) = match host_port.strip_prefix('[') {
        // `[v6]:port`
        Some(v6) => {
            let (host, after) = v6.split_once(']')?;
            (host, after.strip_prefix(':'))
        }
        None => match host_port.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (host_port, None),
        },
    };
    let port = port.and_then(|p| p.parse().ok()).unwrap_or(default_port);
    let addrs: Vec<IpAddr> = match host.parse::<IpAddr>() {
        Ok(ip) => vec![ip],
        Err(_) => (host, port)
            .to_socket_addrs()
            .map_or_default(|a| a.map(|s| s.ip()).collect()),
    };
    addrs
        .into_iter()
        .find(|ip| is_private(*ip))
        .map(|ip| (host.to_string(), ip))
}

/// Loopback, RFC 1918, link-local (cloud metadata), CGNAT, unspecified,
/// and their IPv6 counterparts, IPv4-mapped included.
fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || a == 0
                || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_private(IpAddr::V4(v4)),
            None => {
                let first = v6.segments()[0];
                v6.is_loopback()
                    || v6.is_unspecified()
                    || (first & 0xfe00) == 0xfc00 // unique local
                    || (first & 0xffc0) == 0xfe80 // link-local
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use local_common::json;

    fn event(log: &mut NetLog, method: &str, params: &str) {
        log.on_event(method, Some(&json::parse(params).unwrap()));
    }

    #[test]
    fn glob_matches_like_chrome_fetch_patterns() {
        assert!(glob_match(
            "*/api/users*",
            "https://x.test/api/users?page=2"
        ));
        assert!(glob_match("https://x.test/a?c", "https://x.test/abc"));
        assert!(!glob_match("*/api/users", "https://x.test/api/users/1"));
        assert!(glob_match(r"*/a\*b", "https://x.test/a*b"));
        assert!(!glob_match(r"*/a\*b", "https://x.test/aXb"));
        assert!(glob_match("*", ""));
        assert!(glob_match("*a*b*c*", "xxaxxbxxcxx"));
        assert!(!glob_match("*a*b*c", "xxaxxbxxcxx"));
    }

    #[test]
    fn iso8601_formats_utc() {
        assert_eq!(iso8601(0.0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso8601(1_700_000_000.25), "2023-11-14T22:13:20.250Z");
        assert_eq!(iso8601(951_782_400.0), "2000-02-29T00:00:00.000Z");
    }

    #[test]
    fn log_follows_a_redirect_and_a_failure() {
        let mut log = NetLog::default();
        event(
            &mut log,
            "Network.requestWillBeSent",
            r#"{"requestId":"1","type":"Document","timestamp":10,"wallTime":1700000000,
            "request":{"method":"GET","url":"http://a.test/old","headers":{"Accept":"*/*"}}}"#,
        );
        event(
            &mut log,
            "Network.requestWillBeSent",
            r#"{"requestId":"1","type":"Document","timestamp":10.1,"wallTime":1700000000.1,
            "request":{"method":"GET","url":"http://a.test/new","headers":{}},
            "redirectResponse":{"status":301,"statusText":"Moved","mimeType":"","protocol":"http/1.1","headers":{"Location":"/new"}}}"#,
        );
        event(
            &mut log,
            "Network.responseReceived",
            r#"{"requestId":"1","response":{"status":200,"statusText":"OK","mimeType":"text/html","protocol":"h2","headers":{}}}"#,
        );
        event(
            &mut log,
            "Network.loadingFinished",
            r#"{"requestId":"1","timestamp":10.35,"encodedDataLength":2048}"#,
        );
        event(
            &mut log,
            "Network.requestWillBeSent",
            r#"{"requestId":"2","type":"Fetch","timestamp":11,"wallTime":1700000001,
            "request":{"method":"POST","url":"http://a.test/api","headers":{}}}"#,
        );
        event(
            &mut log,
            "Network.loadingFailed",
            r#"{"requestId":"2","timestamp":11.01,"errorText":"net::ERR_FAILED"}"#,
        );

        assert_eq!(
            log.render(None),
            "301 GET http://a.test/old (document, 100 ms)\n\
             200 GET http://a.test/new (document, 2.0 KB, 250 ms)\n\
             ERR POST http://a.test/api (fetch, net::ERR_FAILED, 10 ms)"
        );
        assert_eq!(log.render(Some("api")).lines().count(), 1);
        assert_eq!(log.render(Some("nope")), "no requests matching 'nope'");

        let har = log.entries()[0].har();
        assert_eq!(
            har.get("response")
                .and_then(|r| r.get("redirectURL"))
                .and_then(JsonValue::as_str),
            Some("/new")
        );
        assert_eq!(
            har.get("startedDateTime").and_then(JsonValue::as_str),
            Some("2023-11-14T22:13:20.000Z")
        );
    }

    #[test]
    fn private_address_finds_internal_targets() {
        let hit = |u: &str| private_address(u).map(|(h, ip)| format!("{h} {ip}"));
        assert_eq!(
            hit("http://127.0.0.1:8080/x").as_deref(),
            Some("127.0.0.1 127.0.0.1")
        );
        assert_eq!(
            hit("http://169.254.169.254/latest/meta-data").as_deref(),
            Some("169.254.169.254 169.254.169.254")
        );
        assert_eq!(
            hit("https://u:p@10.1.2.3/").as_deref(),
            Some("10.1.2.3 10.1.2.3")
        );
        assert_eq!(hit("http://[::1]:3000/").as_deref(), Some("::1 ::1"));
        assert_eq!(
            hit("http://[::ffff:192.168.0.1]/").as_deref(),
            Some("::ffff:192.168.0.1 ::ffff:192.168.0.1")
        );
        assert!(hit("http://localhost/").is_some_and(|h| h.starts_with("localhost ")));
        for public in [
            "https://8.8.8.8/",
            "http://[2606:4700::1111]/",
            "http://172.32.0.1/",
            "data:text/html,hi",
            "about:blank",
            "http://no-such-host.invalid/",
        ] {
            assert_eq!(hit(public), None, "{public}");
        }
        for private in ["100.64.0.1", "172.31.255.255", "0.0.0.0", "192.168.1.1"] {
            assert!(hit(&format!("http://{private}/")).is_some(), "{private}");
        }
        for private in ["fd00:ec2::254", "fe80::1"] {
            assert!(hit(&format!("http://[{private}]/")).is_some(), "{private}");
        }
    }

    #[test]
    fn mock_answers_with_cors_and_a_guessed_type() {
        let (body, mime) = mock_body(&MockBody::Text(r#" {"ok":true}"#.into())).unwrap();
        assert_eq!(mime, "application/json");
        let mock = Mock {
            pattern: "*".into(),
            action: MockAction::Fulfill {
                status: 201,
                body: MockBody::Text(String::new()),
                content_type: Some(mime.into()),
            },
        };
        let (method, params) = mock.answer("r1", &body);
        assert_eq!(method, "Fetch.fulfillRequest");
        assert_eq!(
            params.get("responseCode").and_then(JsonValue::as_i64),
            Some(201)
        );
        assert_eq!(
            base64::decode(params.get("body").and_then(JsonValue::as_str).unwrap()).unwrap(),
            body
        );
        let names: Vec<&str> = params
            .get("responseHeaders")
            .and_then(JsonValue::as_array)
            .unwrap()
            .iter()
            .filter_map(|h| h.get("name").and_then(JsonValue::as_str))
            .collect();
        assert!(names.contains(&"Access-Control-Allow-Origin"));
        assert!(names.contains(&"Content-Type"));
        assert!(mock_body(&MockBody::File("no/such.json".into())).is_err());
    }
}
