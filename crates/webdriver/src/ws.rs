//! Zero-dependency WebSocket client (RFC 6455) for CDP: text messages only,
//! over plain TCP.

use local_common::base64;
use std::hash::{BuildHasher, RandomState};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Largest message `read_text` accepts, summed over its fragments.
const MAX_MESSAGE_LEN: usize = 256 * 1024 * 1024;
/// Largest handshake response header block.
const MAX_HEADER_LEN: u64 = 8192;
/// RFC 6455 section 1.3: appended to the key before hashing.
const ACCEPT_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// A client over `S`: a `TcpStream` in use, an in-memory stream in tests.
#[derive(Debug)]
pub struct WebSocketClient<S = TcpStream> {
    /// Reads are buffered so a frame header costs no syscall; writes go
    /// straight to the inner stream.
    reader: BufReader<S>,
    /// The `DevTools` host, port and page path (with any `?query`), so a
    /// session can find other tabs.
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) path: String,
    /// Why the stream is out of step with the frames, after a failure
    /// mid-frame: every later read or send fails with it.
    broken: Option<String>,
}

/// How long a frame may take to finish once its first byte is in. Running out
/// mid-frame breaks the client, so this is generous rather than the caller's
/// deadline.
const MID_FRAME: Duration = Duration::from_secs(30);

impl WebSocketClient {
    pub fn connect(host: &str, port: u16, path: &str) -> Result<Self, String> {
        let stream = TcpStream::connect((host, port))
            .map_err(|e| format!("failed to connect to CDP at {host}:{port}: {e}"))?;

        stream
            .set_read_timeout(Some(Duration::from_secs(60)))
            .map_err(|e| format!("failed to set read timeout: {e}"))?;
        stream
            .set_write_timeout(Some(Duration::from_secs(60)))
            .map_err(|e| format!("failed to set write timeout: {e}"))?;
        // Each CDP request is one small frame: do not hold it back for Nagle.
        let _ = stream.set_nodelay(true);

        let mut client = Self {
            reader: BufReader::with_capacity(64 * 1024, stream),
            host: host.to_string(),
            port,
            path: path.to_string(),
            broken: None,
        };
        client.handshake(host, port, path)?;
        Ok(client)
    }

    fn set_read_timeout(&self, timeout: Duration) -> Result<(), String> {
        self.reader
            .get_ref()
            .set_read_timeout(Some(timeout.max(Duration::from_millis(1))))
            .map_err(|e| format!("failed to set read timeout: {e}"))
    }

    /// `read_text`, failing if no message starts within `wait`. Running out
    /// before a frame starts leaves the client usable; once one starts it gets
    /// [`MID_FRAME`] to finish.
    pub(crate) fn read_text_within(&mut self, wait: Duration) -> Result<String, String> {
        if let Some(why) = &self.broken {
            return Err(why.clone());
        }
        self.set_read_timeout(wait)?;
        match self.reader.fill_buf() {
            Ok([]) => {
                let why = "websocket connection closed".to_string();
                self.broken = Some(why.clone());
                return Err(why);
            }
            Ok(_) => {}
            Err(e) => return Err(format!("no websocket message within {wait:?}: {e}")),
        }
        self.set_read_timeout(MID_FRAME)?;
        self.read_text()
    }

    fn handshake(&mut self, host: &str, port: u16, path: &str) -> Result<(), String> {
        let mut nonce = [0u8; 16];
        nonce[..8].copy_from_slice(&random_u64().to_le_bytes());
        nonce[8..].copy_from_slice(&random_u64().to_le_bytes());
        let key = base64::encode(&nonce);
        let request = format!(
            "GET {path} HTTP/1.1\r\n\
             Host: {host}:{port}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: {key}\r\n\
             Sec-WebSocket-Version: 13\r\n\
             \r\n"
        );
        self.write_all(request.as_bytes())
            .map_err(|e| format!("failed to send websocket handshake: {e}"))?;

        // Read header lines up to the blank one. `take` bounds the whole
        // block, so a peer that never sends a newline cannot grow it.
        let mut header = Vec::new();
        let mut limited = (&mut self.reader).take(MAX_HEADER_LEN);
        while !header.ends_with(b"\r\n\r\n") {
            let read = limited
                .read_until(b'\n', &mut header)
                .map_err(|e| format!("failed to read handshake response: {e}"))?;
            if read == 0 {
                return Err(if header.len() as u64 >= MAX_HEADER_LEN {
                    format!("websocket handshake headers exceeded {MAX_HEADER_LEN} bytes")
                } else {
                    "connection closed during websocket handshake".to_string()
                });
            }
        }

        let text = String::from_utf8_lossy(&header);
        let mut lines = text.split("\r\n");
        let status = lines.next().unwrap_or_default();
        if status.split_whitespace().nth(1) != Some("101") {
            return Err(format!("invalid websocket handshake response: {status}"));
        }
        let header_value = |name: &str| {
            text.split("\r\n").skip(1).find_map(|line| {
                let (k, v) = line.split_once(':')?;
                k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
            })
        };
        if !header_value("upgrade").is_some_and(|v| v.eq_ignore_ascii_case("websocket")) {
            return Err(format!(
                "websocket handshake response lacks 'Upgrade: websocket': {status}"
            ));
        }
        if header_value("sec-websocket-accept") != Some(accept_key(&key).as_str()) {
            return Err("websocket handshake: wrong or missing Sec-WebSocket-Accept".to_string());
        }
        Ok(())
    }
}

impl<S> WebSocketClient<S> {
    /// The `?query` of the page path, e.g. a browserless `?token=…`, which
    /// every other `DevTools` path on this endpoint needs too.
    pub(crate) fn query(&self) -> &str {
        self.path.find('?').map_or("", |i| &self.path[i..])
    }
}

impl<S: Read + Write> WebSocketClient<S> {
    /// A client over a stream that has already done the handshake.
    #[cfg(test)]
    fn over(stream: S) -> Self {
        Self {
            reader: BufReader::new(stream),
            host: String::new(),
            port: 0,
            path: String::new(),
            broken: None,
        }
    }

    /// Run `f`, and break the client when it fails: a failed read or write
    /// may stop mid-frame, after which the stream is out of step.
    fn unless_broken<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        if let Some(why) = &self.broken {
            return Err(format!(
                "websocket unusable after an earlier failure: {why}"
            ));
        }
        f(self).inspect_err(|e| self.broken = Some(e.clone()))
    }

    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        let stream = self.reader.get_mut();
        stream.write_all(bytes)?;
        stream.flush()
    }

    /// Send one unfragmented frame, masked with a fresh key as RFC 6455
    /// requires of every client frame.
    fn send_frame(&mut self, opcode: u8, payload: &[u8]) -> Result<(), String> {
        let mut frame = Vec::with_capacity(payload.len() + 14);
        frame.push(0x80 | opcode); // FIN

        let len = payload.len();
        if len <= 125 {
            #[expect(clippy::cast_possible_truncation, reason = "len <= 125")]
            frame.push(0x80 | (len as u8));
        } else if len <= 65535 {
            frame.push(0x80 | 126);
            #[expect(clippy::cast_possible_truncation, reason = "len <= 65535")]
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(len as u64).to_be_bytes());
        }

        #[expect(clippy::cast_possible_truncation, reason = "any 32 random bits do")]
        let mask = (random_u64() as u32).to_be_bytes();
        frame.extend_from_slice(&mask);
        frame.extend(payload.iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m));

        self.write_all(&frame)
            .map_err(|e| format!("failed to send websocket frame: {e}"))
    }

    pub fn send_text(&mut self, text: &str) -> Result<(), String> {
        self.unless_broken(|ws| ws.send_frame(0x1, text.as_bytes()))
    }

    fn read_exact(&mut self, buf: &mut [u8], what: &str) -> Result<(), String> {
        self.reader
            .read_exact(buf)
            .map_err(|e| format!("failed to read {what}: {e}"))
    }

    /// Read the next text message, answering pings on the way. Fails on a
    /// close frame, a binary message, or any frame RFC 6455 forbids, and
    /// any failure leaves the client unusable.
    pub fn read_text(&mut self) -> Result<String, String> {
        self.unless_broken(Self::read_message)
    }

    fn read_message(&mut self) -> Result<String, String> {
        let mut message = Vec::new();
        // True between the first frame of a fragmented message and its last.
        let mut in_message = false;

        loop {
            let mut header = [0u8; 2];
            self.read_exact(&mut header, "websocket frame header")?;

            let fin = header[0] & 0x80 != 0;
            let opcode = header[0] & 0x0f;
            if header[0] & 0x70 != 0 {
                return Err("websocket frame sets reserved bits".to_string());
            }
            if header[1] & 0x80 != 0 {
                return Err("websocket frame from server is masked".to_string());
            }
            let len: usize = match header[1] & 0x7f {
                126 => {
                    let mut b = [0u8; 2];
                    self.read_exact(&mut b, "16-bit length")?;
                    u16::from_be_bytes(b).into()
                }
                127 => {
                    let mut b = [0u8; 8];
                    self.read_exact(&mut b, "64-bit length")?;
                    usize::try_from(u64::from_be_bytes(b))
                        .map_err(|_| "websocket frame length overflows usize".to_string())?
                }
                short => short.into(),
            };

            let control = opcode & 0x8 != 0;
            if control && (!fin || len > 125) {
                return Err(format!(
                    "invalid websocket control frame 0x{opcode:X}: fragmented or over 125 bytes"
                ));
            }
            if message.len().saturating_add(len) > MAX_MESSAGE_LEN {
                return Err(format!(
                    "websocket message length exceeds maximum allowed ({MAX_MESSAGE_LEN} bytes)"
                ));
            }

            if control {
                let mut payload = [0u8; 125];
                let payload = &mut payload[..len];
                self.read_exact(payload, "control frame payload")?;
                match opcode {
                    0x8 => return Err(self.answer_close(payload)),
                    0x9 => self.send_frame(0xA, payload)?,
                    0xA => {}
                    other => return Err(format!("unsupported websocket opcode 0x{other:02X}")),
                }
                continue;
            }

            match (opcode, in_message) {
                (0x0, true) | (0x1, false) => {}
                (0x0, false) => {
                    return Err("websocket continuation frame without a message".to_string())
                }
                (0x1, true) => {
                    return Err("websocket text frame inside a fragmented message".to_string())
                }
                (0x2, _) => return Err("websocket binary messages are not supported".to_string()),
                (other, _) => return Err(format!("unsupported websocket opcode 0x{other:02X}")),
            }
            // Grow with the bytes that arrive, so a header that claims a huge
            // length costs nothing until the peer actually sends it.
            let got = (&mut self.reader)
                .take(len as u64)
                .read_to_end(&mut message)
                .map_err(|e| format!("failed to read frame payload of {len} bytes: {e}"))?;
            if got < len {
                return Err(format!(
                    "failed to read frame payload of {len} bytes: connection closed after {got}"
                ));
            }

            if fin {
                return String::from_utf8(message)
                    .map_err(|e| format!("invalid UTF-8 in message: {e}"));
            }
            in_message = true;
        }
    }

    /// Echo the peer's close frame, as RFC 6455 asks, and describe it.
    fn answer_close(&mut self, payload: &[u8]) -> String {
        let echo = payload.get(..2).unwrap_or_default();
        let _ = self.send_frame(0x8, echo);
        match payload {
            [hi, lo, reason @ ..] => format!(
                "websocket connection closed by peer (code {}{}{})",
                u16::from_be_bytes([*hi, *lo]),
                if reason.is_empty() { "" } else { ": " },
                String::from_utf8_lossy(reason)
            ),
            _ => "websocket connection closed by peer".to_string(),
        }
    }
}

/// 64 unpredictable bits from std's per-process random `SipHash` keys, so
/// handshake keys and frame masks differ every time. Not for cryptography.
fn random_u64() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    RandomState::new().hash_one(COUNTER.fetch_add(1, Ordering::Relaxed))
}

/// The `Sec-WebSocket-Accept` a server must send back for `key`.
pub(crate) fn accept_key(key: &str) -> String {
    base64::encode(&sha1(format!("{key}{ACCEPT_GUID}").as_bytes()))
}

/// SHA-1 (FIPS 180-4), needed only to check the handshake. Not for security.
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64).wrapping_mul(8)).to_be_bytes());

    for block in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (hv, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *hv = hv.wrapping_add(v);
        }
    }

    let mut out = [0u8; 20];
    for (chunk, v) in out.as_chunks_mut::<4>().0.iter_mut().zip(h) {
        *chunk = v.to_be_bytes();
    }
    out
}

/// Server side of the handshake for mock CDP servers in tests: read the
/// request and answer it with a valid 101.
#[cfg(test)]
pub(crate) fn accept_handshake(sock: &mut TcpStream) {
    let mut req = Vec::new();
    let mut byte = [0u8; 1];
    while !req.ends_with(b"\r\n\r\n") && sock.read_exact(&mut byte).is_ok() {
        req.push(byte[0]);
    }
    let req = String::from_utf8_lossy(&req);
    let key = req
        .lines()
        .find_map(|l| l.strip_prefix("Sec-WebSocket-Key: "))
        .unwrap_or_default();
    let resp = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
        accept_key(key.trim())
    );
    let _ = sock.write_all(resp.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    /// A client connected to a mock server that runs `serve` after the handshake.
    fn connect_to(serve: impl FnOnce(TcpStream) + Send + 'static) -> WebSocketClient {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            accept_handshake(&mut sock);
            serve(sock);
        });
        WebSocketClient::connect("127.0.0.1", port, "/devtools/page/1").unwrap()
    }

    /// The error `read_text` gives when the server sends `bytes`.
    fn read_error(bytes: &'static [u8]) -> String {
        let mut client = connect_to(move |mut sock| {
            sock.write_all(bytes).unwrap();
            thread::sleep(Duration::from_millis(200));
        });
        client.read_text().unwrap_err()
    }

    /// Read one masked client frame: `(header byte 0, unmasked payload)`.
    fn read_client_frame(sock: &mut TcpStream) -> (u8, Vec<u8>) {
        let mut hdr = [0u8; 2];
        sock.read_exact(&mut hdr).unwrap();
        assert_eq!(hdr[1] & 0x80, 0x80, "client frames must be masked");
        let len = usize::from(hdr[1] & 0x7f);
        assert!(len <= 125, "test frames are short");
        let mut mask = [0u8; 4];
        sock.read_exact(&mut mask).unwrap();
        let mut body = vec![0u8; len];
        sock.read_exact(&mut body).unwrap();
        body.iter_mut()
            .zip(mask.iter().cycle())
            .for_each(|(b, m)| *b ^= m);
        (hdr[0], body)
    }

    #[test]
    fn sha1_and_accept_match_published_vectors() {
        let hex: String = sha1(b"abc").iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "a9993e364706816aba3e25717850c26c9cd0d89d");
        // RFC 6455 section 1.3.
        assert_eq!(
            accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn handshake_rejects_wrong_accept_and_oversized_headers() {
        for (resp, want) in [
            (
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: nope\r\n\r\n".to_vec(),
                "Sec-WebSocket-Accept",
            ),
            (b"HTTP/1.1 200 OK\r\n\r\n".to_vec(), "invalid websocket handshake"),
            (
                {
                    let mut r = b"HTTP/1.1 101 Switching Protocols\r\nX-Pad: ".to_vec();
                    r.resize(9000, b'a');
                    r
                },
                "exceeded 8192 bytes",
            ),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = thread::spawn(move || {
                let (mut sock, _) = listener.accept().unwrap();
                let mut req = [0u8; 512];
                let _ = sock.read(&mut req);
                let _ = sock.write_all(&resp);
            });
            let err = WebSocketClient::connect("127.0.0.1", port, "/p").unwrap_err();
            assert!(err.contains(want), "want {want:?}, got: {err}");
            server.join().unwrap();
        }
    }

    #[test]
    fn answers_ping_and_joins_fragments_around_it() {
        let mut client = connect_to(|mut sock| {
            sock.write_all(&[0x01, 3, b'h', b'e', b'l']).unwrap(); // text, not FIN
            sock.write_all(&[0x89, 2, b'p', b'q']).unwrap(); // ping between fragments
            assert_eq!(read_client_frame(&mut sock), (0x8A, b"pq".to_vec()));
            sock.write_all(&[0x80, 2, b'l', b'o']).unwrap(); // continuation, FIN
        });
        assert_eq!(client.read_text().unwrap(), "hello");
    }

    #[test]
    fn masks_differ_between_frames() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            accept_handshake(&mut sock);
            let mut masks = Vec::new();
            for _ in 0..2 {
                let mut frame = [0u8; 2 + 4 + 1];
                sock.read_exact(&mut frame).unwrap();
                masks.push(frame[2..6].to_vec());
            }
            masks
        });
        let mut client = WebSocketClient::connect("127.0.0.1", port, "/p").unwrap();
        client.send_text("a").unwrap();
        client.send_text("a").unwrap();
        let masks = server.join().unwrap();
        assert_ne!(masks[0], masks[1]);
    }

    #[test]
    fn close_frame_is_echoed_and_reported() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            accept_handshake(&mut sock);
            sock.write_all(&[0x88, 6, 0x03, 0xE8, b'b', b'y', b'e', b'!'])
                .unwrap();
            read_client_frame(&mut sock)
        });
        let mut client = WebSocketClient::connect("127.0.0.1", port, "/p").unwrap();
        let err = client.read_text().unwrap_err();
        assert!(err.contains("code 1000: bye!"), "{err}");
        assert_eq!(server.join().unwrap(), (0x88, vec![0x03, 0xE8]));
    }

    #[test]
    fn rejects_frames_rfc_6455_forbids() {
        for (bytes, want) in [
            (&[0xC1, 1, b'x'][..], "reserved bits"),
            (&[0x81, 0x81, 0, 0, 0, 0, b'x'][..], "masked"),
            (&[0x09, 0][..], "control frame"),
            (&[0x89, 126, 0, 126][..], "control frame"),
            (&[0x80, 1, b'x'][..], "continuation frame without"),
            (&[0x01, 1, b'x', 0x81, 1, b'y'][..], "inside a fragmented"),
            (&[0x82, 1, 0][..], "binary"),
            (&[0x83, 0][..], "unsupported websocket opcode 0x03"),
            (&[0x81, 2, 0xC3, 0x28][..], "invalid UTF-8"),
            // Claims 200 MiB, sends 3 bytes: fails without allocating 200 MiB.
            (
                &[0x81, 127, 0, 0, 0, 0, 0x0C, 0x80, 0, 0, b'a', b'b', b'c'][..],
                "connection closed after 3",
            ),
            (
                &[0x81, 127, 0, 0, 0, 0, 0x20, 0, 0, 0][..],
                "exceeds maximum allowed",
            ),
        ] {
            let err = read_error(bytes);
            assert!(
                err.contains(want),
                "{bytes:02X?}: want {want:?}, got: {err}"
            );
        }
    }

    /// Server bytes in, client bytes discarded.
    #[derive(Debug)]
    struct Replay(std::io::Cursor<Vec<u8>>);

    impl Read for Replay {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(buf)
        }
    }

    impl Write for Replay {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_failure_mid_frame_breaks_the_client() {
        // A frame cut short, then a valid one the stream can no longer be
        // trusted to line up with.
        let input = [&[0x81, 5, b'a', b'b'][..], &[0x81, 2, b'o', b'k']].concat();
        let mut client = WebSocketClient::over(Replay(std::io::Cursor::new(input)));
        assert!(client.read_text().is_err());
        for later in [
            client.read_text(),
            client.send_text("x").map(|()| String::new()),
        ] {
            assert!(later.unwrap_err().contains("unusable"));
        }
    }

    #[test]
    fn a_wait_that_ends_before_a_frame_leaves_the_client_usable() {
        let mut client = connect_to(|mut sock| {
            thread::sleep(Duration::from_millis(300));
            sock.write_all(&[0x81, 2, b'o', b'k']).unwrap();
            thread::sleep(Duration::from_millis(500));
        });
        let err = client
            .read_text_within(Duration::from_millis(50))
            .unwrap_err();
        assert!(err.contains("no websocket message within"), "{err}");
        assert_eq!(
            client.read_text_within(Duration::from_secs(5)).unwrap(),
            "ok"
        );
    }

    /// Stable-toolchain fuzzing of the frame reader: mutate valid frame
    /// streams and check that reading them never panics and always ends.
    #[test]
    fn mutated_frames_never_panic() {
        let seeds: [&[u8]; 6] = [
            &[0x81, 5, b'h', b'e', b'l', b'l', b'o'],
            &[0x01, 2, b'h', b'e', 0x89, 1, b'p', 0x80, 1, b'y'],
            &[0x88, 4, 0x03, 0xE8, b'o', b'k'],
            &[0x81, 126, 0, 3, b'a', b'b', b'c', 0x8A, 0],
            &[0x81, 127, 0, 0, 0, 0, 0, 0, 0, 2, 0xC3, 0xA9],
            &[0x81, 127, 0, 0, 0, 0, 0x0F, 0xFF, 0xFF, 0xFF],
        ];
        // xorshift64*: a fixed seed keeps a failure reproducible.
        let mut state: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next = move |n: usize| {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            usize::try_from(state.wrapping_mul(0x2545_F491_4F6C_DD1D) % (n as u64 + 1)).unwrap()
        };

        for i in 0..20_000 {
            let mut input = seeds[i % seeds.len()].to_vec();
            for _ in 0..=next(3) {
                let at = next(input.len());
                match next(3) {
                    0 if at < input.len() => input[at] = u8::try_from(next(255)).unwrap(),
                    1 => input.insert(at, u8::try_from(next(255)).unwrap()),
                    _ => input.truncate(at),
                }
            }
            let mut client = WebSocketClient::over(Replay(std::io::Cursor::new(input)));
            // Every successful read consumes at least one frame header.
            for _ in 0..64 {
                if client.read_text().is_err() {
                    break;
                }
            }
        }
    }
}
