//! Zero-dependency Chrome `DevTools` Protocol (CDP) WebSocket client.

use crate::dsl::{reading_ms, CookieOp, Edge, Emulation, Entrance, HeaderOp, StorageOp};
use crate::locator;
use crate::network::{self, Mock, MockAction, NetLog};
use crate::record::{now_secs, Finished, Recorder, Take};
use local_common::{
    base64,
    json::{self, JsonValue},
};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug)]
pub struct WebSocketClient {
    stream: TcpStream,
    /// The `DevTools` port and page path, so a session can find other tabs.
    port: u16,
    path: String,
}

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

        let mut client = Self {
            stream,
            port,
            path: path.to_string(),
        };
        client.handshake(host, port, path)?;
        Ok(client)
    }

    fn handshake(&mut self, host: &str, port: u16, path: &str) -> Result<(), String> {
        let request = format!(
            "GET {path} HTTP/1.1\r\n\
             Host: {host}:{port}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\
             \r\n"
        );

        self.stream
            .write_all(request.as_bytes())
            .map_err(|e| format!("failed to send websocket handshake: {e}"))?;
        self.stream
            .flush()
            .map_err(|e| format!("failed to flush handshake: {e}"))?;

        // Read headers until \r\n\r\n
        let mut header_buf = Vec::new();
        let mut byte = [0u8; 1];

        while header_buf.len() < 8192 {
            self.stream
                .read_exact(&mut byte)
                .map_err(|e| format!("failed to read handshake response: {e}"))?;
            header_buf.push(byte[0]);

            if header_buf.ends_with(b"\r\n\r\n") {
                break;
            }
        }

        if !header_buf.ends_with(b"\r\n\r\n") {
            return Err("websocket handshake headers exceeded 8192 bytes".to_string());
        }

        let resp_str = String::from_utf8_lossy(&header_buf);
        if !resp_str.starts_with("HTTP/1.1 101") && !resp_str.starts_with("HTTP/1.0 101") {
            return Err(format!("invalid websocket handshake response: {resp_str}"));
        }

        Ok(())
    }

    pub fn send_text(&mut self, text: &str) -> Result<(), String> {
        let payload = text.as_bytes();
        let mut frame = Vec::with_capacity(payload.len() + 14);

        // Byte 0: FIN (0x80) | Text Opcode (0x01)
        frame.push(0x81);

        // Mask bit is required from client to server (0x80)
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

        // 4-byte mask key
        let mask = [0x12, 0x34, 0x56, 0x78];
        frame.extend_from_slice(&mask);

        // Masked payload
        for (i, &b) in payload.iter().enumerate() {
            frame.push(b ^ mask[i % 4]);
        }

        self.stream
            .write_all(&frame)
            .map_err(|e| format!("failed to send websocket frame: {e}"))?;
        self.stream
            .flush()
            .map_err(|e| format!("failed to flush websocket frame: {e}"))?;

        Ok(())
    }

    pub fn read_text(&mut self) -> Result<String, String> {
        const MAX_FRAME_LEN: usize = 256 * 1024 * 1024;
        let mut full_payload = Vec::new();

        loop {
            let mut header = [0u8; 2];
            self.stream
                .read_exact(&mut header)
                .map_err(|e| format!("failed to read websocket frame header: {e}"))?;

            let fin = (header[0] & 0x80) != 0;
            let opcode = header[0] & 0x0f;
            let masked = (header[1] & 0x80) != 0;
            let len_code = header[1] & 0x7f;

            let len: usize = if len_code <= 125 {
                len_code as usize
            } else if len_code == 126 {
                let mut b = [0u8; 2];
                self.stream
                    .read_exact(&mut b)
                    .map_err(|e| format!("failed to read 16-bit length: {e}"))?;
                u16::from_be_bytes(b) as usize
            } else {
                let mut b = [0u8; 8];
                self.stream
                    .read_exact(&mut b)
                    .map_err(|e| format!("failed to read 64-bit length: {e}"))?;
                usize::try_from(u64::from_be_bytes(b))
                    .map_err(|_| "websocket frame length overflows usize".to_string())?
            };

            if len > MAX_FRAME_LEN {
                return Err(format!(
                    "websocket frame length {len} exceeds maximum allowed ({MAX_FRAME_LEN} bytes)"
                ));
            }

            let mask_key = if masked {
                let mut m = [0u8; 4];
                self.stream
                    .read_exact(&mut m)
                    .map_err(|e| format!("failed to read mask key: {e}"))?;
                Some(m)
            } else {
                None
            };

            let mut payload = vec![0u8; len];
            self.stream
                .read_exact(&mut payload)
                .map_err(|e| format!("failed to read frame payload of {len} bytes: {e}"))?;

            if let Some(mask) = mask_key {
                for (i, b) in payload.iter_mut().enumerate() {
                    *b ^= mask[i % 4];
                }
            }

            match opcode {
                // Continuation or text frame
                0x0 | 0x1 => {
                    full_payload.extend_from_slice(&payload);
                }
                // Close frame
                0x8 => {
                    return Err("websocket connection closed by peer".to_string());
                }
                // Ping frame -> send Pong
                0x9 => {
                    let pong_payload = &payload[..payload.len().min(125)];
                    let mut pong = Vec::with_capacity(pong_payload.len() + 6);
                    pong.push(0x8A); // FIN | Pong
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "the pong payload is capped at 125 bytes"
                    )]
                    pong.push(0x80 | (pong_payload.len() as u8));
                    let pmask = [0x00, 0x00, 0x00, 0x00];
                    pong.extend_from_slice(&pmask);
                    pong.extend_from_slice(pong_payload);
                    let _ = self.stream.write_all(&pong);
                    let _ = self.stream.flush();
                    continue;
                }
                // Pong frame -> ignore
                0xA => continue,
                other => {
                    return Err(format!("unsupported websocket opcode 0x{other:02X}"));
                }
            }

            if fin {
                break;
            }
        }

        String::from_utf8(full_payload).map_err(|e| format!("invalid UTF-8 in message: {e}"))
    }
}

/// A console message or uncaught exception captured from the page.
#[derive(Debug, Clone, PartialEq)]
pub struct ConsoleEntry {
    pub level: String,
    pub text: String,
}

impl ConsoleEntry {
    pub fn is_error(&self) -> bool {
        matches!(self.level.as_str(), "error" | "warning" | "exception")
    }
}

/// A JS execution context, one per frame. Tracked so commands can be aimed at
/// an iframe instead of always hitting the top frame.
#[derive(Debug, Clone)]
struct ExecutionContext {
    id: i64,
    frame_id: String,
}

/// What a locator lookup waits for before it hands back the element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Need {
    /// Present in the DOM, hidden or not (`upload`, `expect-text`).
    Present,
    /// Present and visible.
    Visible,
    /// Visible and enabled, as Playwright's actionability checks: not
    /// `:disabled` (which covers a disabled `<fieldset>`), and neither it nor
    /// an ancestor `aria-disabled="true"`. A label is judged by its control.
    Enabled,
}

/// `[visible, accessible name, disabled]` for `this`, in one round trip.
const PROBE_JS: &str = r#"function() {
    const wd = window.__wd;
    let el = this instanceof HTMLLabelElement && this.control ? this.control : this;
    const disabled = !!el && ((typeof el.matches === 'function' && el.matches(':disabled'))
        || !!(el.closest && el.closest('[aria-disabled="true"]')));
    if (wd) return [wd.visible(this), wd.label(this, true), disabled];
    if (!this || !this.getClientRects().length) return [false, '', disabled];
    const s = getComputedStyle(this);
    return [s.visibility !== 'hidden' && s.display !== 'none' && parseFloat(s.opacity) > 0, '', disabled];
}"#;

/// One interactive node from the accessibility tree, addressable as `ref=eN`.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotNode {
    pub reference: String,
    pub role: String,
    pub name: String,
    pub backend_node_id: i64,
}

/// AX nodes in reading order: iterative pre-order DFS from each root, children
/// in `childIds` order. Chrome returns a flat list in no useful order, so the
/// node cap would otherwise hide arbitrary nodes. An ignored node still passes
/// its children on, and a visited set guards against malformed cycles.
fn ax_reading_order(nodes: &[JsonValue]) -> Vec<&JsonValue> {
    let id_of = |n: &JsonValue| n.get("nodeId").and_then(|i| i.as_str()).map(str::to_string);
    let index: HashMap<String, usize> = nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| id_of(n).map(|id| (id, i)))
        .collect();
    let is_root = |n: &JsonValue| {
        n.get("parentId")
            .and_then(|p| p.as_str())
            .is_none_or(|p| !index.contains_key(p))
    };
    // Reverse so popping from the stack yields roots and children in order.
    let mut stack: Vec<usize> = (0..nodes.len())
        .rev()
        .filter(|&i| is_root(&nodes[i]))
        .collect();
    let mut seen = vec![false; nodes.len()];
    let mut out = Vec::with_capacity(nodes.len());
    while let Some(i) = stack.pop() {
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        out.push(&nodes[i]);
        if let Some(kids) = nodes[i].get("childIds").and_then(|c| c.as_array()) {
            stack.extend(
                kids.iter()
                    .rev()
                    .filter_map(|k| k.as_str().and_then(|k| index.get(k)).copied()),
            );
        }
    }
    // Nodes unreachable from any root (broken links) go last rather than vanish.
    out.extend((0..nodes.len()).filter(|&i| !seen[i]).map(|i| &nodes[i]));
    out
}

/// Start of the error for a `ref=` not in the map. Only `snapshot` and `find`
/// add refs, so waiting cannot fix it: retry loops fail at once on it.
const UNKNOWN_REF: &str = "unknown reference";

/// Longest page text `text` returns, in UTF-16 units.
const TEXT_LIMIT: usize = 20_000;

#[derive(Debug)]
pub struct CdpSession {
    ws: WebSocketClient,
    next_id: u64,
    default_timeout_ms: u64,
    console: Vec<ConsoleEntry>,
    contexts: Vec<ExecutionContext>,
    /// Frame the next command targets; `None` means the top frame.
    target_frame: Option<String>,
    /// Last `snapshot` result, keyed by the `eN` reference handed to the agent.
    refs: HashMap<String, i64>,
    /// DOM node -> its `eN`, so a node keeps its ref across snapshots of one document.
    ref_of: HashMap<i64, String>,
    next_ref: usize,
    /// Dialogs auto-accepted since the last `take_dialogs`, for the agent to see.
    dialogs: Vec<String>,
    /// Answer for later dialogs: accept (with optional prompt text) or dismiss.
    /// Requests started and not yet finished, by id.
    inflight: HashMap<String, Instant>,
    dialog_accept: bool,
    dialog_text: Option<String>,
    /// Active `record`, plus the id of its injected cursor script.
    recording: Option<Recording>,
    /// Last mouse position, so a recorded move can glide from it.
    mouse: Option<(f64, f64)>,
    /// Left button is held (`mouse_down` until `mouse_up`).
    pressed: bool,
    /// Current caption, so a navigation can show it again.
    caption: Option<ShownCaption>,
    /// Chrome GPU-process lines captured after launch. `console` reads them.
    gpu_notes: Arc<Mutex<Vec<String>>>,
    /// Page scale. `1` means `body` has no camera transform.
    camera: f64,
    /// Viewport point the camera scales about; `None` is the centre.
    zoom_origin: Option<(f64, f64)>,
    /// A scene entrance waiting for the next `goto` or `reload`.
    scene: Option<ArmedScene>,
    /// Scenes already played. The first one fades up from black.
    scenes_shown: u32,
    /// `storage` changes, as JavaScript, for the next `goto` or `reload`.
    pending_storage: Vec<String>,
    /// `header set` values, sent with every request in this and later tabs.
    headers: Vec<(String, String)>,
    /// Sources from the `init-script` verb, added again in each later tab.
    init_scripts: Vec<String>,
    /// The next travelling scene opens a take on a black screen: it skips
    /// its fade to black, which the join draws as a bridge.
    take_open: bool,
    /// Last `viewport`, and every `emulate` since launch, so a take can put
    /// back the state the steps before it left.
    viewport: Option<(u32, u32)>,
    emulations: Vec<Emulation>,
    /// A `role=` locator that resolved to an element whose name differs from
    /// the queried one: the step prints it so a wrong target is visible.
    hit_note: Option<String>,
    /// CSS media features set by `emulate`; Chrome replaces them all per call.
    media: Vec<(String, String)>,
    /// Every request since launch, for `requests` and `har`.
    net: NetLog,
    /// `mock` answers with the body bytes each sends; the last match wins.
    mocks: Vec<(Mock, Vec<u8>)>,
}

/// Viewport and emulation to put back before each take.
#[derive(Debug, Clone, PartialEq)]
pub struct Baseline {
    viewport: Option<(u32, u32)>,
    emulations: Vec<Emulation>,
}

impl Baseline {
    /// The baseline after a script sets `viewport` and `emulations`, without
    /// a browser to hold them.
    pub fn new(viewport: Option<(u32, u32)>, emulations: Vec<Emulation>) -> Self {
        Self {
            viewport,
            emulations,
        }
    }
}

/// Queued storage changes installed for the next document: the init
/// script's id, and the mark the document sets once it has run them.
struct Seed {
    id: String,
    mark: String,
}

/// An armed `scene` verb.
#[derive(Debug)]
struct ArmedScene {
    title: String,
    entrance: Entrance,
    edge: Edge,
    over_ms: u64,
}

/// Fake pointer for recordings: headless Chrome draws none. It follows real
/// (CDP-dispatched) mouse events, so nothing else needs to drive it.
/// Overlay host on `documentElement`, so a zoom transform on `body` does not
/// scale the cursor, the caption, or a highlight.
const HUD_JS: &str = r"const wdHud = () => {
  let h = document.getElementById('__wd_hud');
  if (!h) {
    h = document.createElement('div');
    h.id = '__wd_hud';
    h.dataset.wdOverlay = '';
    h.setAttribute('aria-hidden', 'true');
    h.style.cssText = 'all:initial;position:fixed;inset:0;pointer-events:none;z-index:2147483646';
    document.documentElement.appendChild(h);
  }
  return h;
};";

const CURSOR_JS: &str = r"(() => {
  const wdHud = () => {
    let h = document.getElementById('__wd_hud');
    if (!h) {
      h = document.createElement('div');
      h.id = '__wd_hud';
      h.dataset.wdOverlay = '';
      h.setAttribute('aria-hidden', 'true');
      h.style.cssText = 'all:initial;position:fixed;inset:0;pointer-events:none;z-index:2147483646';
      document.documentElement.appendChild(h);
    }
    return h;
  };
  if (window.__wdCursor) { window.__wdCursor.off = false; return; }
  const d = document.createElement('div');
  window.__wdCursor = d;
  d.dataset.wdOverlay = '';
  d.style.cssText = 'all:initial;box-sizing:content-box;position:fixed;left:-50px;top:-50px;width:18px;height:18px;margin:-9px 0 0 -9px;border-radius:50%;background:rgba(0,0,0,.35);border:2px solid #fff;box-shadow:0 0 0 1px rgba(0,0,0,.5);pointer-events:none;z-index:2147483647;transition:transform .1s';
  const at = (e) => {
    if (d.off) return;
    if (!d.isConnected) wdHud().appendChild(d);
    d.style.left = e.clientX + 'px'; d.style.top = e.clientY + 'px';
  };
  addEventListener('mousemove', at, true);
  addEventListener('mousedown', (e) => { at(e); d.style.transform = 'scale(.7)'; }, true);
  addEventListener('mouseup', () => { d.style.transform = ''; }, true);
})()";

/// Resolves after two animation frames, i.e. once the last change painted.
const TWO_FRAMES_JS: &str =
    "new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))";

/// Steps in a recorded mouse glide, and the pause between them.
const GLIDE_STEPS: u32 = 20;
const GLIDE_STEP_MS: u64 = 16;
/// Per-character delay when typing during a recording.
const TYPE_DELAY_MS: u64 = 45;
/// Pause before a recorded click, so the viewer sees the cursor land.
const PRESS_BEAT_MS: u64 = 120;
/// Pump time before `stopScreencast`, so the final repaint's frame arrives.
const STOP_SETTLE_MS: u64 = 100;
/// Screencast JPEG quality (0-100).
const JPEG_QUALITY: f64 = 85.0;
/// Characters of an element's text an `expect-text` failure quotes.
const TEXT_PREVIEW: usize = 120;
/// How long `check` waits for a clicked control to show its new state.
const CHECK_SETTLE_MS: u64 = 1_000;

/// Milliseconds to wait before sample `i` (1-based) so the waits sum to
/// `over_ms`. A duration shorter than `steps` still spends those milliseconds
/// on the earlier samples. Zero does not wait.
fn sample_wait(over_ms: u64, steps: u32, i: u32) -> u64 {
    let n = u64::from(steps.max(1));
    over_ms / n + u64::from(u64::from(i) <= over_ms % n)
}

/// A pointer target: an element's centre, or viewport coordinates.
#[derive(Clone, Copy, Debug)]
pub enum PointerAt<'a> {
    Locator(&'a str),
    Xy(f64, f64),
}

/// An active `record`: frames on disk plus the injected cursor script's id.
#[derive(Debug)]
struct Recording {
    recorder: Recorder,
    cursor_script: String,
}

/// A caption on screen. `until` is `None` when it stays until the next one.
#[derive(Clone, Debug)]
struct ShownCaption {
    text: String,
    until: Option<Instant>,
    top: bool,
}

impl CdpSession {
    pub fn new(ws: WebSocketClient) -> Self {
        Self {
            ws,
            next_id: 1,
            default_timeout_ms: 30_000,
            console: Vec::new(),
            contexts: Vec::new(),
            target_frame: None,
            refs: HashMap::new(),
            ref_of: HashMap::new(),
            next_ref: 1,
            dialogs: Vec::new(),
            inflight: HashMap::new(),
            dialog_accept: true,
            dialog_text: None,
            recording: None,
            mouse: None,
            pressed: false,
            caption: None,
            gpu_notes: Arc::new(Mutex::new(Vec::new())),
            camera: 1.0,
            zoom_origin: None,
            pending_storage: Vec::new(),
            headers: Vec::new(),
            init_scripts: Vec::new(),
            scene: None,
            scenes_shown: 0,
            media: Vec::new(),
            take_open: false,
            viewport: None,
            emulations: Vec::new(),
            hit_note: None,
            net: NetLog::default(),
            mocks: Vec::new(),
        }
    }

    pub fn set_dialog_policy(&mut self, accept: bool, text: Option<String>) {
        self.dialog_accept = accept;
        self.dialog_text = text;
    }

    /// Dialogs auto-accepted since the last call, as `kind "message"` notes.
    pub fn take_dialogs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.dialogs)
    }

    /// An open JS dialog freezes the page, and every CDP command behind it
    /// stalls. Accept it at once and keep a note; `prompt` takes its default.
    fn accept_dialog(&mut self, params: Option<&JsonValue>) -> Result<(), String> {
        let text = |key: &str| {
            params
                .and_then(|p| p.get(key))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        };
        let (kind, message) = (text("type"), text("message"));
        let mut shown: String = message.chars().take(120).collect();
        if message.chars().count() > 120 {
            shown.push('…');
        }
        let verdict = if self.dialog_accept {
            "accepted"
        } else {
            "dismissed"
        };
        self.dialogs.push(format!("{kind} {shown:?} ({verdict})"));

        let prompt = self
            .dialog_text
            .clone()
            .unwrap_or_else(|| text("defaultPrompt"));
        let reply = json::obj([
            ("accept", self.dialog_accept.into()),
            ("promptText", prompt.into()),
        ]);
        self.send_nowait("Page.handleJavaScriptDialog", reply)
    }

    /// Send a command from inside the read loop. The reply carries an id
    /// nobody waits for; `call` skips unknown ids.
    fn send_nowait(&mut self, method: &str, params: JsonValue) -> Result<(), String> {
        let id = self.next_id;
        self.next_id += 1;
        let req = json::obj([
            ("id", (id as f64).into()),
            ("method", method.into()),
            ("params", params),
        ]);
        self.ws.send_text(&req.to_json_string())
    }

    /// Save a screencast frame and ack it; Chrome sends no more until acked.
    fn take_frame(&mut self, params: Option<&JsonValue>) -> Result<(), String> {
        let Some(p) = params else { return Ok(()) };
        if let Some(session_id) = p.get("sessionId").cloned() {
            self.send_nowait(
                "Page.screencastFrameAck",
                json::obj([("sessionId", session_id)]),
            )?;
        }
        let Some(Recording { recorder, .. }) = self.recording.as_mut() else {
            return Ok(());
        };
        let data = p.get("data").and_then(|d| d.as_str());
        let ts = p
            .get("metadata")
            .and_then(|m| m.get("timestamp"))
            .and_then(JsonValue::as_f64);
        // A frame without pixels or a time cannot be placed; skip it.
        let (Some(data), Some(ts)) = (data, ts) else {
            return Ok(());
        };
        let jpeg = base64::decode(data).map_err(|e| format!("bad screencast frame: {e}"));
        recorder.add(ts, jpeg);
        Ok(())
    }

    pub fn start_recording(
        &mut self,
        path: &str,
        crf: Option<u8>,
        music: Option<&str>,
    ) -> Result<(), String> {
        if self.is_recording() {
            return Err("already recording; run 'record stop' first".to_string());
        }
        let mut recorder = Recorder::start(path)?;
        if let Some(m) = music {
            recorder.set_music(m)?;
        }
        self.record_with(recorder, crf)
    }

    /// Record a take into `dir`, for [`Self::stop_take`].
    pub fn start_take(&mut self, dir: PathBuf, out: &str) -> Result<(), String> {
        if self.is_recording() {
            return Err("already recording; run 'record stop' first".to_string());
        }
        self.record_with(Recorder::start_in(dir, out)?, None)
    }

    /// Wait until the take holds a frame, so its first frame is the screen
    /// as the take starts: the join draws the transition into it.
    pub fn await_frame(&mut self, timeout_ms: u64) -> Result<(), String> {
        let end = Instant::now() + Duration::from_millis(timeout_ms);
        while self
            .recording
            .as_ref()
            .is_some_and(|r| r.recorder.frame_count() == 0)
            && Instant::now() < end
        {
            self.idle(10)?;
        }
        match &self.recording {
            Some(r) if r.recorder.frame_count() == 0 => Err(format!(
                "no frame within {timeout_ms}ms, so the take has no opening screen"
            )),
            _ => Ok(()),
        }
    }

    /// End a take's recording and seal it, without encoding.
    pub fn stop_take(&mut self) -> Result<Take, String> {
        if let Some(r) = self.recording.as_mut() {
            r.recorder.end_drop(now_secs());
        }
        self.end_recording()
            .ok_or_else(|| "not recording".to_string())?
            .seal()
    }

    /// Drop a failed take's recording. Its frames stay for a look.
    pub fn abandon_take(&mut self) {
        let _ = self.end_recording();
    }

    /// Reset scene and caption state for take `first` or a later one, which
    /// opens on a black screen with no fade out (the join draws that).
    pub fn begin_take(&mut self, first: bool) -> Result<(), String> {
        self.scene = None;
        self.scenes_shown = u32::from(!first);
        self.take_open = !first;
        if self.caption.is_some() {
            self.caption("", 0, None, false)?;
        }
        Ok(())
    }

    /// Cover the page in black, for a take that opens with a fade or card.
    pub fn black_screen(&mut self) -> Result<(), String> {
        self.cover(1.0, None)
    }

    /// A chapter at this moment of the recording.
    pub fn chapter_now(&mut self, title: &str) {
        self.mark_chapter(title);
    }

    fn record_with(&mut self, mut recorder: Recorder, crf: Option<u8>) -> Result<(), String> {
        if let Some(crf) = crf {
            recorder.set_crf(crf);
        }
        // A caption already up belongs in the subtitles from the first frame.
        if let Some(shown) = &self.caption {
            let now = now_secs();
            let left = shown
                .until
                .map(|t| now + t.saturating_duration_since(Instant::now()).as_secs_f64());
            recorder.cue(now, &shown.text, left, None);
        }
        self.recording = Some(Recording {
            recorder,
            cursor_script: String::new(),
        });
        let started = (|| -> Result<(), String> {
            let id = self.add_init_script(CURSOR_JS)?;
            if let Some(r) = self.recording.as_mut() {
                r.cursor_script = id;
            }
            self.evaluate_top(CURSOR_JS)?;
            self.call(
                "Page.startScreencast",
                json::obj([("format", "jpeg".into()), ("quality", JPEG_QUALITY.into())]),
            )?;
            Ok(())
        })();
        if started.is_err() {
            if let Some(r) = self.end_recording() {
                r.discard();
            }
        }
        started
    }

    /// Wait `ms` while recording, with the video at 1x so the viewer gets
    /// the full time; then the earlier speed again. Without a recording, no-op.
    pub fn hold(&mut self, ms: u64) -> Result<(), String> {
        let Some(r) = self.recording.as_mut() else {
            return Ok(());
        };
        let speed = r.recorder.speed();
        r.recorder.set_speed_now(1.0);
        let waited = self.idle(ms);
        if let Some(r) = self.recording.as_mut() {
            r.recorder.set_speed_now(speed);
        }
        waited
    }

    /// Cut once the overlay just set has reached the screencast. The evaluate
    /// returns before the compositor paints, so cutting at once lets one frame
    /// of the bare new page through.
    fn cut_after_paint(&mut self, from: f64) -> Result<(), String> {
        let _ = self.evaluate_top(TWO_FRAMES_JS);
        self.idle(STOP_SETTLE_MS)?;
        self.cut_recording(from);
        Ok(())
    }

    /// Leave real time since `from` out of the video (see `Recorder::cut`).
    pub fn cut_recording(&mut self, from: f64) {
        if let Some(r) = self.recording.as_mut() {
            r.recorder.cut(from, now_secs());
        }
    }

    pub fn set_record_speed(&mut self, factor: f64) -> Result<(), String> {
        let r = self
            .recording
            .as_mut()
            .ok_or("not recording; start with 'record <path>'")?;
        let now = now_secs();
        r.recorder.end_drop(now);
        r.recorder.set_speed_now(factor);
        Ok(())
    }

    /// Omit the video from now until the next record step.
    pub fn drop_recording(&mut self) -> Result<(), String> {
        let r = self
            .recording
            .as_mut()
            .ok_or("not recording; start with 'record <path>'")?;
        r.recorder.begin_drop(now_secs());
        Ok(())
    }

    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    pub fn stop_recording(&mut self) -> Result<Finished, String> {
        if let Some(r) = self.recording.as_mut() {
            r.recorder.end_drop(now_secs());
        }
        self.end_recording()
            .ok_or_else(|| "not recording; start with 'record <path>'".to_string())?
            .finish()
    }

    /// Hand the session the GPU-failure log the browser thread fills.
    pub fn watch_gpu(&mut self, notes: Arc<Mutex<Vec<String>>>) {
        self.gpu_notes = notes;
    }

    /// GPU-process lines seen since the last take. Also kept for `console`.
    pub fn take_gpu_notes(&mut self) -> Vec<String> {
        let lines = std::mem::take(
            &mut *self
                .gpu_notes
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        for line in &lines {
            self.console.push(ConsoleEntry {
                level: "warning".to_string(),
                text: line.clone(),
            });
        }
        lines
    }

    /// Stop the screencast and remove the cursor. The recorder stays attached
    /// until `stopScreencast` returns, so frames still in the socket are kept.
    fn end_recording(&mut self) -> Option<Recorder> {
        self.recording.as_ref()?;
        // Frames trail paints; let the last step's repaint reach the socket.
        let _ = self.evaluate_top(TWO_FRAMES_JS);
        let _ = self.idle(STOP_SETTLE_MS);
        let _ = self.call("Page.stopScreencast", JsonValue::Object(HashMap::new()));
        let Recording {
            recorder,
            cursor_script,
        } = self.recording.take()?;
        if !cursor_script.is_empty() {
            let _ = self.call(
                "Page.removeScriptToEvaluateOnNewDocument",
                json::obj([("identifier", cursor_script.into())]),
            );
        }
        let _ = self.evaluate_top(
            "window.__wdCursor && (window.__wdCursor.off = true, window.__wdCursor.remove())",
        );
        Some(recorder)
    }

    /// Sleep that keeps reading the socket, so screencast frames keep flowing
    /// and get acked while the script waits.
    pub fn idle(&mut self, ms: u64) -> Result<(), String> {
        let end = Instant::now() + Duration::from_millis(ms);
        loop {
            // Frames need acks and mocked requests need answers while the
            // script waits; otherwise the page stalls until the next step.
            if self.is_recording() || !self.mocks.is_empty() {
                // A page mid-navigation has no context to evaluate in; the
                // next pump or step catches a real socket failure.
                let _ = self.drain_events();
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            std::thread::sleep(left.min(Duration::from_millis(20)));
        }
    }

    /// Show `text` as a caption; `ms == 0` keeps it up until the next caption.
    /// `top` places it at the top, otherwise the bottom. It lives in the page,
    /// so the screencast captures it. While recording it is also a subtitle
    /// cue, with `audio` as narration.
    pub fn caption(
        &mut self,
        text: &str,
        ms: u64,
        audio: Option<PathBuf>,
        top: bool,
    ) -> Result<(), String> {
        self.caption = (!text.is_empty()).then(|| ShownCaption {
            text: text.to_string(),
            until: (ms > 0).then(|| Instant::now() + Duration::from_millis(ms)),
            top,
        });
        if let Some(r) = self.recording.as_mut() {
            let now = now_secs();
            let until = (ms > 0).then(|| now + ms as f64 / 1000.0);
            r.recorder.cue(now, text, until, audio);
        }
        self.show_caption(text, ms, top)
    }

    /// Ring the element `spec` names for `ms`, drawn in the top frame.
    pub fn highlight(&mut self, spec: &str, ms: u64, timeout_ms: u64) -> Result<(), String> {
        let object_id = self.resolve(spec, timeout_ms)?;
        let quad = self.quad_of(&object_id);
        self.release(&object_id);
        let q = quad?;
        let (xs, ys) = ([q[0], q[2], q[4], q[6]], [q[1], q[3], q[5], q[7]]);
        let min = |v: [f64; 4]| v.iter().copied().fold(f64::INFINITY, f64::min);
        let max = |v: [f64; 4]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let (x, y) = (min(xs), min(ys));
        let (w, h) = (max(xs) - x, max(ys) - y);
        self.evaluate_top(&format!(
            "(() => {{\n{HUD_JS}\n\
  const r = document.createElement('div');\n\
  r.dataset.wdOverlay = '';\n\
  r.setAttribute('aria-hidden', 'true');\n\
  r.style.cssText = 'all:initial;box-sizing:content-box;position:fixed;left:{x}px;top:{y}px;width:{w}px;height:{h}px;margin:-6px;padding:3px;border:3px solid #ffb400;border-radius:8px;box-shadow:0 0 0 4px rgba(255,180,0,.3);pointer-events:none;z-index:1';\n\
  wdHud().appendChild(r);\n\
  setTimeout(() => r.remove(), {ms});\n\
}})()",
        ))?;
        Ok(())
    }

    /// Draw the caption overlay; `caption` keeps the state behind it.
    /// The place is written every time, so a later caption can move it.
    fn show_caption(&mut self, text: &str, ms: u64, top: bool) -> Result<(), String> {
        let text = JsonValue::String(text.to_string()).to_json_string();
        let anchor = if top {
            "top:6%;bottom:auto"
        } else {
            "bottom:6%;top:auto"
        };
        self.evaluate_top(&format!(
            "(() => {{\n{HUD_JS}\n\
  let c = document.getElementById('__wd_caption');\n\
  if (!c) {{\n\
    c = document.createElement('div');\n\
    c.id = '__wd_caption';\n\
    c.dataset.wdOverlay = '';\n\
    c.setAttribute('aria-hidden', 'true');\n\
    wdHud().appendChild(c);\n\
  }}\n\
  c.style.cssText = 'all:initial;box-sizing:content-box;position:fixed;left:50%;{anchor};transform:translateX(-50%);width:max-content;max-width:80vw;padding:.6em 1.1em;border-radius:.5em;background:rgba(0,0,0,.78);color:#fff;font:600 22px/1.35 system-ui,sans-serif;text-align:center;pointer-events:none;z-index:2';\n\
  c.textContent = {text};\n\
  c.style.display = c.textContent ? 'block' : 'none';\n\
  clearTimeout(window.__wdCaptionTimer);\n\
  if ({ms} > 0) window.__wdCaptionTimer = setTimeout(() => {{ c.style.display = 'none'; }}, {ms});\n\
}})()",
        ))?;
        Ok(())
    }

    /// Ease `spec` to the centre of every scrollport it sits in.
    pub fn scroll_to(&mut self, spec: &str, over_ms: u64, timeout_ms: u64) -> Result<(), String> {
        self.plan_scroll(spec, timeout_ms)?;
        self.ease(over_ms, CdpSession::apply_scroll)
    }

    /// Scroll `spec` into the centre, then ease the page scale. A zoom already
    /// in progress eases back to 1 first, so the scroll happens on the real page.
    pub fn zoom_to(
        &mut self,
        spec: &str,
        scale: f64,
        over_ms: u64,
        timeout_ms: u64,
    ) -> Result<(), String> {
        if !scale.is_finite() || !(1.0..=4.0).contains(&scale) {
            return Err("zoom scale must be from 1 to 4".to_string());
        }
        let down = self.camera > 1.0;
        let parts: u32 = if down { 3 } else { 2 };
        let mut phase = 1;
        if down {
            self.ease_scale(1.0, sample_wait(over_ms, parts, phase))?;
            phase += 1;
        }
        self.scroll_to(spec, sample_wait(over_ms, parts, phase), timeout_ms)?;
        phase += 1;
        // A target the scroll could not centre (a side panel that does not
        // scroll sideways) would leave the frame if scaled about the centre.
        let at = self.evaluate(
            "(() => { const e = document.__wdScroll && document.__wdScroll.el; \
              if (!e || !e.isConnected) return null; const r = e.getBoundingClientRect(); \
              return [r.left + r.width / 2, r.top + r.height / 2, innerWidth, innerHeight]; })()",
        )?;
        self.zoom_origin = match at
            .as_array()
            .map(|a| a.iter().filter_map(JsonValue::as_f64).collect::<Vec<_>>())
        {
            Some(v) if v.len() == 4 => Some((
                zoom_origin(v[0], v[2], scale),
                zoom_origin(v[1], v[3], scale),
            )),
            _ => None,
        };
        self.ease_scale(scale, sample_wait(over_ms, parts, phase))
    }

    /// Ease the page back to scale 1 and drop the transform.
    pub fn zoom_out(&mut self, over_ms: u64) -> Result<(), String> {
        self.ease_scale(1.0, over_ms)
    }

    /// Remember a scene entrance. The next `goto` or `reload` plays it across
    /// the load. A second `scene`, or any other step, plays it here.
    pub fn arm_scene(
        &mut self,
        title: String,
        entrance: Entrance,
        edge: Edge,
        over_ms: u64,
    ) -> Result<(), String> {
        if self.scene.is_some() {
            self.play_scene_here()?;
        }
        self.scene = Some(ArmedScene {
            title,
            entrance,
            edge,
            over_ms,
        });
        Ok(())
    }

    /// Play an armed scene on this page. No second picture, so a wipe, slide
    /// or dissolve dips through black. A no-op when nothing is armed.
    pub fn play_scene_here(&mut self) -> Result<(), String> {
        let Some(scene) = self.scene.take() else {
            return Ok(());
        };
        let entrance = self.coerce(scene.entrance, false);
        self.mark_chapter(&scene.title);
        match entrance {
            Entrance::Cut => Ok(()),
            Entrance::Card => self.play_card(&scene.title, scene.over_ms),
            _ => self.fade_here(scene.over_ms),
        }
    }

    /// Play `scene` across `nav`. The load is cut out of a recording.
    fn travel(
        &mut self,
        scene: &ArmedScene,
        nav: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        let entrance = self.coerce(scene.entrance, true);
        self.mark_chapter(&scene.title);
        let over = scene.over_ms;
        let take_open = std::mem::take(&mut self.take_open);
        match entrance {
            Entrance::Cut => {
                let from = now_secs();
                nav(self)?;
                self.cut_recording(from);
                Ok(())
            }
            Entrance::Fade => {
                let opening = self.scenes_shown == 1;
                if !opening && !take_open {
                    self.black_out(over / 2)?;
                }
                let from = now_secs();
                if let Err(e) = nav(self) {
                    let _ = self.clear_overlay();
                    return Err(e);
                }
                self.cover(1.0, None)?;
                self.cut_after_paint(from)?;
                self.black_in(if opening { over } else { over / 2 })
            }
            Entrance::Dissolve => {
                let png = self.capture_screenshot(false, None)?;
                let from = now_secs();
                nav(self)?;
                self.show_still(&png)?;
                self.cut_after_paint(from)?;
                self.fade_still(over)
            }
            Entrance::Wipe => {
                let png = self.capture_screenshot(false, None)?;
                let edge = scene.edge;
                let from = now_secs();
                nav(self)?;
                self.show_still(&png)?;
                self.cut_after_paint(from)?;
                self.wipe_still(edge, over)
            }
            Entrance::Slide => {
                let png = self.capture_screenshot(false, None)?;
                let edge = scene.edge;
                let from = now_secs();
                nav(self)?;
                self.show_still(&png)?;
                self.cut_after_paint(from)?;
                self.slide_still(edge, over)
            }
            Entrance::Card => {
                if !take_open {
                    self.black_out(over / 2)?;
                }
                let from = now_secs();
                if let Err(e) = nav(self) {
                    let _ = self.clear_overlay();
                    return Err(e);
                }
                self.cover(1.0, Some(&scene.title))?;
                self.cut_after_paint(from)?;
                self.hold_card(&scene.title, over)?;
                self.black_in(if over == 0 { 0 } else { over.min(400) })
            }
        }
    }

    /// The first scene, and any scene that stays on this page, has no outgoing
    /// picture: a wipe, slide or dissolve becomes a fade.
    fn coerce(&mut self, entrance: Entrance, crossed: bool) -> Entrance {
        let plain = self.scenes_shown == 0 || !crossed;
        self.scenes_shown += 1;
        if plain {
            match entrance {
                Entrance::Dissolve | Entrance::Wipe | Entrance::Slide => Entrance::Fade,
                other => other,
            }
        } else {
            entrance
        }
    }

    fn mark_chapter(&mut self, title: &str) {
        if let Some(r) = self.recording.as_mut() {
            r.recorder.chapter(now_secs(), title);
        }
    }

    fn ease_scale(&mut self, to: f64, over_ms: u64) -> Result<(), String> {
        let from = self.camera;
        self.ease(over_ms, |s, t| s.apply_scale(from + (to - from) * t))
    }

    /// `over_ms == 0` jumps to the end. Otherwise smoothstep, one screencast
    /// beat per step. The page's own smooth scroll is not involved.
    fn ease(
        &mut self,
        over_ms: u64,
        mut apply: impl FnMut(&mut Self, f64) -> Result<(), String>,
    ) -> Result<(), String> {
        let steps = if over_ms == 0 { 1 } else { GLIDE_STEPS };
        for i in 1..=steps {
            let t = f64::from(i) / f64::from(steps);
            let e = t * t * (3.0 - 2.0 * t);
            apply(self, e)?;
            if over_ms > 0 {
                let slice = sample_wait(over_ms, steps, i);
                if slice > 0 {
                    self.idle(slice)?;
                }
            }
        }
        Ok(())
    }

    fn plan_scroll(&mut self, spec: &str, timeout_ms: u64) -> Result<(), String> {
        let object_id = self.resolve(spec, timeout_ms)?;
        let planned = self.call_on(
            &object_id,
            r#"function() {
              const doc = this.ownerDocument;
              const scrolling = doc.scrollingElement || doc.documentElement;
              const ports = [];
              for (let n = this.parentElement; n; n = n.parentElement) {
                if (n === scrolling) { ports.push(n); continue; }
                const s = getComputedStyle(n);
                if (/(auto|scroll|overlay)/.test(s.overflowX + s.overflowY)) ports.push(n);
              }
              if (!ports.includes(scrolling)) ports.push(scrolling);
              const read = () => ports.map(n => [n.scrollLeft, n.scrollTop]);
              const start = read();
              this.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
              const end = read();
              ports.forEach((n, i) => n.scrollTo({ left: start[i][0], top: start[i][1], behavior: "instant" }));
              doc.__wdScroll = { ports, start, end, el: this };
            }"#,
        );
        self.release(&object_id);
        planned.map(|_| ())
    }

    fn apply_scroll(&mut self, t: f64) -> Result<(), String> {
        self.evaluate(&format!(
            "(() => {{ const s = document.__wdScroll; if (!s) return; \
              s.ports.forEach((n, i) => {{ if (!n.isConnected) return; \
                n.scrollTo({{ left: s.start[i][0] + (s.end[i][0] - s.start[i][0]) * {t}, \
                  top: s.start[i][1] + (s.end[i][1] - s.start[i][1]) * {t}, behavior: 'instant' }}); \
              }}); }})()"
        ))?;
        Ok(())
    }

    fn apply_scale(&mut self, scale: f64) -> Result<(), String> {
        self.camera = if (scale - 1.0).abs() < 0.000_1 {
            1.0
        } else {
            scale
        };
        let (ox, oy) = match self.zoom_origin {
            Some((x, y)) => (x.to_string(), y.to_string()),
            None => ("innerWidth / 2".to_string(), "innerHeight / 2".to_string()),
        };
        #[expect(clippy::float_cmp, reason = "`camera` snaps to exactly 1.0 above")]
        let css = if self.camera == 1.0 {
            "null".to_string()
        } else {
            JsonValue::String(format!("scale({scale})")).to_json_string()
        };
        self.evaluate(&format!(
            "(() => {{ const body = document.body; if (!body) return; \
              const names = ['transform', 'transform-origin', 'transition']; \
              const key = (name) => 'data-wd-' + name; \
              const pri = (name) => 'data-wd-' + name + '-pri'; \
              if ({css} == null) {{ \
                if (body.hasAttribute('data-wd-zoom')) {{ \
                  for (const name of names) {{ \
                    const v = body.getAttribute(key(name)) || ''; \
                    const p = body.getAttribute(pri(name)) || ''; \
                    if (v) body.style.setProperty(name, v, p); \
                    else body.style.removeProperty(name); \
                    body.removeAttribute(key(name)); \
                    body.removeAttribute(pri(name)); \
                  }} \
                  body.removeAttribute('data-wd-zoom'); \
                }} else {{ \
                  body.style.removeProperty('transform'); \
                  body.style.removeProperty('transform-origin'); \
                }} \
                return; \
              }} \
              if (!body.hasAttribute('data-wd-zoom')) {{ \
                for (const name of names) {{ \
                  body.setAttribute(key(name), body.style.getPropertyValue(name)); \
                  body.setAttribute(pri(name), body.style.getPropertyPriority(name)); \
                }} \
                body.setAttribute('data-wd-zoom', ''); \
              }} \
              const x = window.scrollX + {ox}; \
              const y = window.scrollY + {oy}; \
              body.style.transition = 'none'; \
              body.style.transformOrigin = x + 'px ' + y + 'px'; \
              body.style.transform = {css}; }})()"
        ))?;
        Ok(())
    }

    fn play_card(&mut self, title: &str, over_ms: u64) -> Result<(), String> {
        self.cover(1.0, Some(title))?;
        self.hold_card(title, over_ms)?;
        self.black_in(if over_ms == 0 { 0 } else { over_ms.min(400) })
    }

    fn hold_card(&mut self, title: &str, over_ms: u64) -> Result<(), String> {
        if over_ms == 0 {
            return Ok(());
        }
        let ms = reading_ms(title).max(over_ms);
        if self.is_recording() {
            self.hold(ms)
        } else {
            self.idle(ms)
        }
    }

    /// The first scene is already covered, then revealed over the whole
    /// duration. A later same-page scene dips through black.
    fn fade_here(&mut self, over_ms: u64) -> Result<(), String> {
        if self.scenes_shown == 1 {
            self.cover(1.0, None)?;
            self.black_in(over_ms)
        } else {
            self.black_out(over_ms / 2)?;
            self.black_in(over_ms / 2)
        }
    }

    fn black_out(&mut self, over_ms: u64) -> Result<(), String> {
        self.cover(0.0, None)?;
        self.ease(over_ms, |s, t| s.cover(t, None))
    }

    fn black_in(&mut self, over_ms: u64) -> Result<(), String> {
        self.ease(over_ms, |s, t| s.cover(1.0 - t, None))?;
        self.clear_overlay()
    }

    fn fade_still(&mut self, over_ms: u64) -> Result<(), String> {
        self.ease(over_ms, |s, t| s.overlay_opacity(1.0 - t))?;
        self.clear_overlay()
    }

    fn wipe_still(&mut self, edge: Edge, over_ms: u64) -> Result<(), String> {
        self.ease(over_ms, |s, t| s.overlay_clip(edge, t))?;
        self.clear_overlay()
    }

    fn slide_still(&mut self, edge: Edge, over_ms: u64) -> Result<(), String> {
        self.ease(over_ms, |s, t| s.overlay_shift(edge, t))?;
        self.clear_overlay()
    }

    fn show_still(&mut self, png: &[u8]) -> Result<(), String> {
        let src = JsonValue::String(format!("data:image/png;base64,{}", base64::encode(png)))
            .to_json_string();
        self.evaluate_top(&format!(
            "(() => {{ \
              let n = document.getElementById('__wd_scene'); \
              if (!n) {{ \
                n = document.createElement('div'); \
                n.id = '__wd_scene'; \
                n.dataset.wdOverlay = ''; \
                n.setAttribute('aria-hidden', 'true'); \
                document.documentElement.appendChild(n); \
              }} \
              n.style.cssText = 'all:initial;position:fixed;inset:0;z-index:2147483640;pointer-events:none;background:#000;opacity:1'; \
              n.replaceChildren(); \
              const img = document.createElement('img'); \
              img.dataset.wdOverlay = ''; \
              img.alt = ''; \
              img.src = {src}; \
              img.style.cssText = 'all:initial;position:absolute;inset:0;width:100%;height:100%;object-fit:fill'; \
              n.appendChild(img); \
            }})()"
        ))?;
        Ok(())
    }

    fn cover(&mut self, opacity: f64, title: Option<&str>) -> Result<(), String> {
        let title = match title {
            Some(t) => JsonValue::String(t.to_string()).to_json_string(),
            None => "null".to_string(),
        };
        self.evaluate_top(&format!(
            "(() => {{ \
              let n = document.getElementById('__wd_scene'); \
              if (!n) {{ \
                n = document.createElement('div'); \
                n.id = '__wd_scene'; \
                n.dataset.wdOverlay = ''; \
                n.setAttribute('aria-hidden', 'true'); \
                document.documentElement.appendChild(n); \
              }} \
              n.style.cssText = 'all:initial;position:fixed;inset:0;z-index:2147483640;pointer-events:none;background:#000;opacity:{opacity}'; \
              n.replaceChildren(); \
              if ({title} != null) {{ \
                const p = document.createElement('div'); \
                p.dataset.wdOverlay = ''; \
                p.textContent = {title}; \
                p.style.cssText = 'all:initial;box-sizing:content-box;position:absolute;left:50%;top:50%;transform:translate(-50%,-50%);color:#fff;font:600 48px/1.2 system-ui,sans-serif;text-align:center;width:max-content;max-width:70vw'; \
                n.appendChild(p); \
              }} \
            }})()"
        ))?;
        Ok(())
    }

    fn overlay_opacity(&mut self, opacity: f64) -> Result<(), String> {
        self.evaluate_top(&format!(
            "(() => {{ const n = document.getElementById('__wd_scene'); if (n) n.style.opacity = '{opacity}'; }})()"
        ))?;
        Ok(())
    }

    fn overlay_clip(&mut self, edge: Edge, t: f64) -> Result<(), String> {
        let p = t * 100.0;
        let clip = match edge {
            Edge::Left => format!("inset(0 {p}% 0 0)"),
            Edge::Right => format!("inset(0 0 0 {p}%)"),
            Edge::Up => format!("inset(0 0 {p}% 0)"),
            Edge::Down => format!("inset({p}% 0 0 0)"),
        };
        self.evaluate_top(&format!(
            "(() => {{ const n = document.getElementById('__wd_scene'); if (n) n.style.clipPath = '{clip}'; }})()"
        ))?;
        Ok(())
    }

    fn overlay_shift(&mut self, edge: Edge, t: f64) -> Result<(), String> {
        let p = t * 100.0;
        let shift = match edge {
            Edge::Left => format!("translateX(-{p}%)"),
            Edge::Right => format!("translateX({p}%)"),
            Edge::Up => format!("translateY(-{p}%)"),
            Edge::Down => format!("translateY({p}%)"),
        };
        self.evaluate_top(&format!(
            "(() => {{ const n = document.getElementById('__wd_scene'); if (n) n.style.transform = '{shift}'; }})()"
        ))?;
        Ok(())
    }

    fn clear_overlay(&mut self) -> Result<(), String> {
        self.evaluate_top(
            "(() => { const n = document.getElementById('__wd_scene'); if (n) n.remove(); })()",
        )?;
        Ok(())
    }

    /// Evaluate in the top frame whatever `frame` targets: overlays and the
    /// socket pump belong to the session, not to the frame a script drives.
    fn evaluate_top(&mut self, expression: &str) -> Result<JsonValue, String> {
        let saved = self.target_frame.take();
        let result = self.evaluate(expression);
        self.target_frame = saved;
        result
    }

    /// A navigation wipes page overlays: show the caption again with its
    /// remaining time, and while recording put the cursor back where it was.
    fn restore_overlays(&mut self) -> Result<(), String> {
        if let Some(shown) = self.caption.clone() {
            match shown.until.map(|t| {
                u64::try_from(t.saturating_duration_since(Instant::now()).as_millis())
                    .unwrap_or(u64::MAX)
            }) {
                // Expired: a 0 would mean "keep until replaced".
                Some(0) => self.caption = None,
                left => self.show_caption(&shown.text, left.unwrap_or(0), shown.top)?,
            }
        }
        if let (true, Some((x, y))) = (self.is_recording(), self.mouse) {
            self.dispatch_mouse("mouseMoved", x, y, 0.0)?;
        }
        Ok(())
    }

    pub fn set_default_timeout(&mut self, timeout_ms: u64) {
        self.default_timeout_ms = timeout_ms;
    }

    /// Console entries captured so far, oldest first.
    pub fn console_entries(&self) -> &[ConsoleEntry] {
        &self.console
    }

    pub fn clear_console(&mut self) {
        self.console.clear();
    }

    /// Pump the socket so events emitted since the last command land in the
    /// buffer. CDP delivers events before the reply to a later command, so a
    /// trivial round-trip is enough to drain them.
    pub fn drain_events(&mut self) -> Result<(), String> {
        self.evaluate_top("0")?;
        Ok(())
    }

    fn record_event(&mut self, val: &JsonValue) {
        let Some(method) = val.get("method").and_then(|m| m.as_str()) else {
            return;
        };
        let params = val.get("params");
        self.net.on_event(method, params);

        match method {
            "Runtime.executionContextCreated" => {
                let ctx = params.and_then(|p| p.get("context"));
                let id = ctx.and_then(|c| c.get("id")).and_then(JsonValue::as_i64);
                let frame_id = ctx
                    .and_then(|c| c.get("auxData"))
                    .and_then(|a| a.get("frameId"))
                    .and_then(|f| f.as_str());
                if let (Some(id), Some(frame_id)) = (id, frame_id) {
                    self.contexts.retain(|c| c.id != id);
                    self.contexts.push(ExecutionContext {
                        id,
                        frame_id: frame_id.to_string(),
                    });
                }
            }
            "Network.requestWillBeSent" => {
                if let Some(id) = params
                    .and_then(|p| p.get("requestId"))
                    .and_then(|i| i.as_str())
                {
                    self.inflight.insert(id.to_string(), Instant::now());
                }
            }
            "Network.loadingFinished" | "Network.loadingFailed" => {
                if let Some(id) = params
                    .and_then(|p| p.get("requestId"))
                    .and_then(|i| i.as_str())
                {
                    self.inflight.remove(id);
                }
            }
            "Runtime.executionContextDestroyed" => {
                if let Some(id) = params
                    .and_then(|p| p.get("executionContextId"))
                    .and_then(JsonValue::as_i64)
                {
                    self.contexts.retain(|c| c.id != id);
                }
            }
            "Runtime.executionContextsCleared" => {
                self.contexts.clear();
                // New document: old DOM node ids are dead, so restart the refs.
                self.refs.clear();
                self.ref_of.clear();
                self.next_ref = 1;
            }
            _ => {}
        }

        let entry = match method {
            "Runtime.consoleAPICalled" => {
                let level = params
                    .and_then(|p| p.get("type"))
                    .and_then(|t| t.as_str())
                    .unwrap_or("log")
                    .to_string();
                let text = params
                    .and_then(|p| p.get("args"))
                    .and_then(|a| a.as_array())
                    .map_or_default(|args| {
                        args.iter()
                            .map(describe_remote_object)
                            .collect::<Vec<_>>()
                            .join(" ")
                    });
                Some(ConsoleEntry { level, text })
            }
            "Runtime.exceptionThrown" => {
                let details = params.and_then(|p| p.get("exceptionDetails"));
                let text = details
                    .and_then(|d| d.get("exception"))
                    .map(describe_remote_object)
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        details
                            .and_then(|d| d.get("text"))
                            .and_then(|t| t.as_str())
                            .map(ToString::to_string)
                    })
                    .unwrap_or_else(|| "uncaught exception".to_string());
                Some(ConsoleEntry {
                    level: "exception".to_string(),
                    text,
                })
            }
            "Log.entryAdded" => {
                let entry = params.and_then(|p| p.get("entry"));
                let level = entry
                    .and_then(|e| e.get("level"))
                    .and_then(|l| l.as_str())
                    .unwrap_or("info")
                    .to_string();
                let text = entry
                    .and_then(|e| e.get("text"))
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                Some(ConsoleEntry { level, text })
            }
            _ => None,
        };

        if let Some(entry) = entry {
            if !entry.text.is_empty() {
                self.console.push(entry);
            }
        }
    }

    pub fn call(&mut self, method: &str, params: JsonValue) -> Result<JsonValue, String> {
        let req_id = self.next_id;
        self.next_id += 1;

        let req_json = json::obj([
            ("id", (req_id as f64).into()),
            ("method", method.into()),
            ("params", params),
        ])
        .to_json_string();
        self.ws.send_text(&req_json)?;

        // Wait for response matching req_id
        let start = Instant::now();
        let timeout = Duration::from_secs(60);

        loop {
            if start.elapsed() > timeout {
                return Err(format!("timeout waiting for CDP response to '{method}'"));
            }

            let msg = self.ws.read_text()?;
            let val = json::parse(&msg)?;
            self.record_event(&val);
            match val.get("method").and_then(|m| m.as_str()) {
                Some("Page.javascriptDialogOpening") => self.accept_dialog(val.get("params"))?,
                Some("Page.screencastFrame") => self.take_frame(val.get("params"))?,
                Some("Fetch.requestPaused") => self.answer_paused(val.get("params"))?,
                _ => {}
            }

            if let Some(id_val) = val.get("id") {
                if id_val.as_i64().and_then(|v| u64::try_from(v).ok()) == Some(req_id) {
                    if let Some(err) = val.get("error") {
                        let msg = err
                            .get("message")
                            .and_then(|m| m.as_str())
                            .unwrap_or("unknown CDP error");
                        return Err(format!("CDP {method} error: {msg}"));
                    }
                    if let Some(result) = val.get("result") {
                        return Ok(result.clone());
                    }
                    return Ok(JsonValue::Null);
                }
            }
        }
    }

    pub fn enable_domains(&mut self) -> Result<(), String> {
        self.call("Page.enable", JsonValue::Object(HashMap::new()))?;
        self.call("Runtime.enable", JsonValue::Object(HashMap::new()))?;
        self.call("DOM.enable", JsonValue::Object(HashMap::new()))?;
        self.call("Network.enable", JsonValue::Object(HashMap::new()))?;
        // Log domain surfaces network/security failures the page never logs itself.
        let _ = self.call("Log.enable", JsonValue::Object(HashMap::new()));
        let _ = self.call("Accessibility.enable", JsonValue::Object(HashMap::new()));
        Ok(())
    }

    pub fn navigate(&mut self, url: &str, timeout_ms: u64) -> Result<(), String> {
        if let Some(scene) = self.scene.take() {
            let url = url.to_string();
            return self.travel(&scene, move |s| s.navigate_raw(&url, timeout_ms));
        }
        self.navigate_raw(url, timeout_ms)
    }

    fn navigate_raw(&mut self, url: &str, timeout_ms: u64) -> Result<(), String> {
        let storage = self.arm_storage()?;
        let navigated = self.call("Page.navigate", json::obj([("url", url.into())]));
        if let Err(e) = navigated {
            self.disarm_storage(storage);
            return Err(e);
        }
        self.land(storage, timeout_ms);
        // The new document has no camera transform.
        self.camera = 1.0;
        self.zoom_origin = None;
        self.restore_overlays()
    }

    /// Poll `document.readyState` until the document is usable. Returns whether
    /// it got there; callers proceed regardless, matching prior behaviour.
    fn await_ready(&mut self, timeout_ms: u64) -> bool {
        let start = Instant::now();
        let timeout = Duration::from_millis(timeout_ms);

        while start.elapsed() < timeout {
            if let Ok(val) = self.evaluate("document.readyState") {
                if matches!(val.as_str(), Some("interactive" | "complete")) {
                    return true;
                }
            }
            let _ = self.idle(50);
        }

        false
    }

    pub fn set_viewport(&mut self, width: u32, height: u32) -> Result<(), String> {
        self.call(
            "Emulation.setDeviceMetricsOverride",
            json::obj([
                ("width", width.into()),
                ("height", height.into()),
                ("deviceScaleFactor", 1.0.into()),
                ("mobile", false.into()),
            ]),
        )?;
        self.viewport = Some((width, height));
        Ok(())
    }

    /// Basic accessibility findings, one `rule selector` per line; empty when clean.
    pub fn a11y(&mut self) -> Result<String, String> {
        let v = self.evaluate(include_str!("a11y.js"))?;
        Ok(v.as_str().unwrap_or_default().to_string())
    }

    /// Visible text of `selector`, else of `main`/`article`/body, blank runs
    /// collapsed and capped. Far cheaper than `get_html` for reading a page.
    pub fn page_text(&mut self, selector: Option<&str>) -> Result<String, String> {
        let pick = match selector {
            Some(sel) => format!(
                "window.__wd.find({})",
                JsonValue::String(sel.to_string()).to_json_string()
            ),
            None => "(document.querySelector('main, article, [role=main]') || document.body)"
                .to_string(),
        };
        let js = locator::with_prelude(&format!(
            "(()=>{{const e={pick};if(!e)return null;const t=e.innerText.replace(/[ \\t]+\\n/g,'\\n').replace(/\\n{{3,}}/g,'\\n\\n').trim();return t.length>{TEXT_LIMIT}?t.slice(0,{TEXT_LIMIT})+'\\n[truncated '+(t.length-{TEXT_LIMIT})+' chars]':t}})()"
        ));
        match self.evaluate(&js)?.as_str() {
            Some(t) => Ok(t.to_string()),
            None => Err(format!(
                "no element matches '{}'",
                selector.unwrap_or("body")
            )),
        }
    }

    pub fn evaluate(&mut self, expression: &str) -> Result<JsonValue, String> {
        self.evaluate_value(expression, false)
    }

    /// Evaluate a script's `eval` step in REPL mode, as the Chrome console
    /// does: a later step may declare the same top-level `const` or `let`.
    pub fn evaluate_step(&mut self, expression: &str) -> Result<JsonValue, String> {
        self.evaluate_value(expression, true)
    }

    fn evaluate_value(&mut self, expression: &str, repl: bool) -> Result<JsonValue, String> {
        let resp = self.raw_evaluate(expression, true, repl)?;
        Ok(resp
            .get("result")
            .and_then(|r| r.get("value"))
            .cloned()
            .unwrap_or(JsonValue::Null))
    }

    /// Evaluate and keep the result as a live JS handle, so actions operate on
    /// the element itself rather than re-running a selector for every step.
    fn evaluate_handle(&mut self, expression: &str) -> Result<Option<String>, String> {
        let resp = self.raw_evaluate(expression, false, false)?;
        Ok(resp
            .get("result")
            .and_then(|r| r.get("objectId"))
            .and_then(|o| o.as_str())
            .map(ToString::to_string))
    }

    fn raw_evaluate(
        &mut self,
        expression: &str,
        by_value: bool,
        repl: bool,
    ) -> Result<JsonValue, String> {
        let mut params = HashMap::new();
        params.insert(
            "expression".to_string(),
            JsonValue::String(expression.to_string()),
        );
        params.insert("returnByValue".to_string(), JsonValue::Bool(by_value));
        params.insert("awaitPromise".to_string(), JsonValue::Bool(true));
        if repl {
            params.insert("replMode".to_string(), JsonValue::Bool(true));
        }

        if let Some(context_id) = self.target_context_id()? {
            params.insert(
                "contextId".to_string(),
                JsonValue::Number(context_id as f64),
            );
        }

        let resp = self.call("Runtime.evaluate", JsonValue::Object(params))?;
        throw_if_exception(&resp)?;
        Ok(resp)
    }

    /// Call `function_declaration` with the element handle as `this`.
    /// `call_on`, returning the result as a handle (`None` for null).
    fn call_on_handle(
        &mut self,
        object_id: &str,
        function_declaration: &str,
    ) -> Result<Option<String>, String> {
        let params = json::obj([
            ("objectId", object_id.into()),
            ("functionDeclaration", function_declaration.into()),
        ]);
        let resp = self.call("Runtime.callFunctionOn", params)?;
        throw_if_exception(&resp)?;
        Ok(resp
            .get("result")
            .and_then(|r| r.get("objectId"))
            .and_then(|o| o.as_str())
            .map(ToString::to_string))
    }

    fn call_on(
        &mut self,
        object_id: &str,
        function_declaration: &str,
    ) -> Result<JsonValue, String> {
        let params = json::obj([
            ("objectId", object_id.into()),
            ("functionDeclaration", function_declaration.into()),
            ("returnByValue", true.into()),
            ("awaitPromise", true.into()),
        ]);
        let resp = self.call("Runtime.callFunctionOn", params)?;
        throw_if_exception(&resp)?;
        Ok(resp
            .get("result")
            .and_then(|r| r.get("value"))
            .cloned()
            .unwrap_or(JsonValue::Null))
    }

    fn release(&mut self, object_id: &str) {
        let _ = self.call(
            "Runtime.releaseObject",
            json::obj([("objectId", object_id.into())]),
        );
    }

    fn target_context_id(&self) -> Result<Option<i64>, String> {
        let Some(frame_id) = self.target_frame.clone() else {
            return Ok(None);
        };

        self.contexts
            .iter()
            .find(|c| c.frame_id == frame_id)
            .map(|c| Some(c.id))
            .ok_or_else(|| {
                "the targeted frame has no live execution context (it may have navigated away)"
                    .to_string()
            })
    }

    /// Resolve a locator to a live element handle, retrying until it is present
    /// and visible or `timeout_ms` runs out.
    ///
    /// Without this an action fails the instant it runs a step early, which is
    /// the common case on any app that renders asynchronously — the caller
    /// would otherwise have to hand-write a `wait-for` before every click.
    fn resolve(&mut self, spec: &str, timeout_ms: u64) -> Result<String, String> {
        self.resolve_with(spec, timeout_ms, Need::Visible)
    }

    /// `resolve` for a step that acts on the element: it also waits until the
    /// element is enabled, so a click on a button still disabled while data
    /// loads fails as `disabled` instead of printing `ok` and doing nothing.
    fn resolve_enabled(&mut self, spec: &str, timeout_ms: u64) -> Result<String, String> {
        self.resolve_with(spec, timeout_ms, Need::Enabled)
    }

    /// `resolve` with a chosen check: file inputs are usually hidden behind a
    /// styled button, so `upload` needs only presence.
    fn resolve_with(&mut self, spec: &str, timeout_ms: u64, need: Need) -> Result<String, String> {
        let start = Instant::now();
        let timeout = Duration::from_millis(timeout_ms);

        loop {
            let reason = match self.probe(spec, need) {
                Ok(Ok(object_id)) => return Ok(object_id),
                Err(reason) if reason.starts_with(UNKNOWN_REF) => return Err(reason),
                Ok(Err(reason)) | Err(reason) => reason,
            };
            if start.elapsed() >= timeout {
                // A miss is usually followed by `snapshot`; name the likely targets now.
                let hint = self.miss_hint(spec, &reason);
                return Err(format!("{reason} after {timeout_ms}ms{hint}"));
            }
            let _ = self.idle(50);
        }
    }

    /// One lookup of `spec`. `Ok(Err(reason))` means no element matched, or
    /// it matched but is hidden; `Err` means the lookup itself failed.
    fn probe(&mut self, spec: &str, need: Need) -> Result<Result<String, String>, String> {
        let need_visible = need != Need::Present;
        let candidate = match spec.strip_prefix("ref=") {
            Some(reference) => self.resolve_reference(reference)?,
            None => self.evaluate_handle(&locator::with_prelude(&format!(
                "window.__wd.find(\"{}\", {need_visible})",
                json::escape_str(spec)
            )))?,
        };
        let Some(object_id) = candidate else {
            return Ok(Err(format!("no element matched '{spec}'")));
        };
        self.hit_note = None;
        let want = role_locator_name(spec);
        if !need_visible && want.is_none() {
            return Ok(Ok(object_id));
        }
        // One round trip for every check: this runs on every retry.
        let probe = self.call_on(&object_id, PROBE_JS);
        let (visible, label, disabled) = match &probe {
            Ok(JsonValue::Array(v)) => (
                matches!(v.first(), Some(JsonValue::Bool(true))),
                v.get(1).and_then(JsonValue::as_str).unwrap_or(""),
                matches!(v.get(2), Some(JsonValue::Bool(true))),
            ),
            _ => (false, "", false),
        };
        let reason = if need_visible && !visible {
            "is not visible"
        } else if need == Need::Enabled && disabled {
            "is disabled"
        } else {
            if let Some((role, want)) = want {
                self.hit_note = hit_note(&role, &want, label);
            }
            return Ok(Ok(object_id));
        };
        self.release(&object_id);
        // A probe that failed says nothing about visibility.
        probe.map(|_| Err(format!("'{spec}' matched but {reason}")))
    }

    /// Take the hit note computed by the last successful locator lookup.
    /// `click`, `fill`, `check` and friends print it after the status word.
    pub fn take_hit_note(&mut self) -> Option<String> {
        self.hit_note.take()
    }

    /// What to add to a locator miss: no page at all, the viewport for a
    /// hidden match (a narrow window folds responsive layouts), or nodes
    /// with a similar name.
    fn miss_hint(&mut self, spec: &str, reason: &str) -> String {
        if self.current_url().is_ok_and(|u| u == "about:blank") {
            return "; no page loaded: give a URL or goto".to_string();
        }
        if reason.ends_with("is not visible") {
            let size = self.evaluate("innerWidth + 'x' + innerHeight").ok();
            return size
                .and_then(|v| v.as_str().map(|s| format!("; viewport {s}")))
                .unwrap_or_default();
        }
        if reason.starts_with("no element matched") {
            return self.near_misses(spec);
        }
        String::new()
    }

    /// `; did you mean …` with up to three snapshot nodes that share a word
    /// with the locator's text, or nothing when none do or the tree fails.
    fn near_misses(&mut self, spec: &str) -> String {
        let Ok(nodes) = self.snapshot(false, usize::MAX) else {
            return String::new();
        };
        let list = |picks: Vec<&SnapshotNode>| {
            picks
                .iter()
                .map(|n| format!("{} {} \"{}\"", n.reference, n.role, n.name))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let picks = suggest(spec, &nodes);
        if !picks.is_empty() {
            return format!("; did you mean {}", list(picks));
        }
        // No shared words (another locale, a renamed control): the role may still match.
        let same = same_role(spec, &nodes);
        if same.is_empty() {
            String::new()
        } else {
            format!("; same role: {}", list(same))
        }
    }

    fn resolve_reference(&mut self, reference: &str) -> Result<Option<String>, String> {
        let backend_node_id = *self.refs.get(reference).ok_or_else(|| {
            format!("{UNKNOWN_REF} '{reference}' — refs last only within one command, `--repl` or `--session`; run `snapshot` or `find` first, or use a `role=`/`text=` locator")
        })?;

        let mut params = HashMap::new();
        params.insert(
            "backendNodeId".to_string(),
            JsonValue::Number(backend_node_id as f64),
        );
        if let Some(context_id) = self.target_context_id()? {
            params.insert(
                "executionContextId".to_string(),
                JsonValue::Number(context_id as f64),
            );
        }

        let resp = self
            .call("DOM.resolveNode", JsonValue::Object(params))
            .map_err(|_| {
                format!("reference '{reference}' is stale — run `snapshot` to refresh references")
            })?;

        Ok(resp
            .get("object")
            .and_then(|o| o.get("objectId"))
            .and_then(|o| o.as_str())
            .map(ToString::to_string))
    }

    /// Scroll into view and return the element's centre in *main frame*
    /// coordinates.
    ///
    /// `Input.dispatchMouseEvent` is always main-frame relative, while
    /// `getBoundingClientRect()` is relative to the element's own frame — so
    /// inside an iframe the two disagree by the iframe's offset and clicks land
    /// somewhere else entirely. `DOM.getContentQuads` reports in the space the
    /// input events actually use.
    fn centre_of(&mut self, object_id: &str) -> Result<(f64, f64), String> {
        let q = self.quad_of(object_id)?;
        Ok((
            (q[0] + q[2] + q[4] + q[6]) / 4.0,
            (q[1] + q[3] + q[5] + q[7]) / 4.0,
        ))
    }

    /// Scroll into view and return the element's first content quad, as four
    /// `x, y` corners in main-frame coordinates (see `centre_of`).
    fn quad_of(&mut self, object_id: &str) -> Result<[f64; 8], String> {
        self.call_on(
            object_id,
            r#"function() { this.scrollIntoView({ block: "center", inline: "center", behavior: "instant" }); }"#,
        )?;

        let resp = self.call(
            "DOM.getContentQuads",
            json::obj([("objectId", object_id.into())]),
        )?;

        let quad = resp
            .get("quads")
            .and_then(|q| q.as_array())
            .and_then(|quads| quads.first())
            .and_then(|q| q.as_array())
            .filter(|points| points.len() >= 8)
            .ok_or_else(|| "element has no layout box to click".to_string())?;
        Ok(std::array::from_fn(|i| quad[i].as_f64().unwrap_or(0.0)))
    }

    /// Move to the element and click it. The glide and press beat can take
    /// ~0.5s while recording, so the press re-measures the element first.
    fn click_object(&mut self, object_id: &str) -> Result<(), String> {
        let (x, y) = self.centre_of(object_id)?;
        self.mouse_event("mouseMoved", x, y, 0.0)?;
        let (x, y) = if self.is_recording() {
            self.idle(PRESS_BEAT_MS)?;
            self.centre_of(object_id)?
        } else {
            (x, y)
        };
        self.mouse_event("mousePressed", x, y, 1.0)?;
        self.mouse_event("mouseReleased", x, y, 1.0)?;
        self.pressed = false;
        Ok(())
    }

    /// While recording, moves glide from the last position, so a viewer can
    /// follow the pointer.
    fn mouse_event(&mut self, kind: &str, x: f64, y: f64, clicks: f64) -> Result<(), String> {
        // Hover and the recording glide share this path. A button already
        // down has to stay down, or the page sees the press end early.
        let held = (kind == "mouseMoved" && self.pressed).then_some(1.0);
        if self.is_recording() && kind == "mouseMoved" {
            // The first move has no origin to glide from; it just lands.
            let (x0, y0) = self.mouse.unwrap_or((x, y));
            for i in 1..GLIDE_STEPS {
                let t = f64::from(i) / f64::from(GLIDE_STEPS);
                let e = t * t * (3.0 - 2.0 * t); // smoothstep
                self.dispatch_mouse_at(kind, x0 + (x - x0) * e, y0 + (y - y0) * e, 0.0, held)?;
                self.idle(GLIDE_STEP_MS)?;
            }
        }
        self.mouse = Some((x, y));
        match held {
            Some(buttons) => self.dispatch_mouse_at(kind, x, y, clicks, Some(buttons)),
            None => self.dispatch_mouse(kind, x, y, clicks),
        }
    }

    fn dispatch_mouse(&mut self, kind: &str, x: f64, y: f64, clicks: f64) -> Result<(), String> {
        self.dispatch_mouse_at(kind, x, y, clicks, None)
    }

    /// `buttons` set means the left button: the bitmask is the buttons still
    /// down after the event (1 while held, 0 on release). `None` keeps the
    /// click/hover path, which only names a button when `clicks` is set.
    fn dispatch_mouse_at(
        &mut self,
        kind: &str,
        x: f64,
        y: f64,
        clicks: f64,
        buttons: Option<f64>,
    ) -> Result<(), String> {
        let mut params = HashMap::new();
        params.insert("type".to_string(), JsonValue::String(kind.to_string()));
        params.insert("x".to_string(), JsonValue::Number(x));
        params.insert("y".to_string(), JsonValue::Number(y));
        if let Some(buttons) = buttons {
            params.insert("button".to_string(), JsonValue::String("left".to_string()));
            params.insert("buttons".to_string(), JsonValue::Number(buttons));
            if clicks > 0.0 {
                params.insert("clickCount".to_string(), JsonValue::Number(clicks));
            }
        } else if clicks > 0.0 {
            params.insert("button".to_string(), JsonValue::String("left".to_string()));
            params.insert("clickCount".to_string(), JsonValue::Number(clicks));
            params.insert("buttons".to_string(), JsonValue::Number(1.0));
        }
        self.call("Input.dispatchMouseEvent", JsonValue::Object(params))?;
        Ok(())
    }

    /// Wait until `spec` resolves to an element that is visible *and* painted.
    /// Two animation frames after the layout box appears rule out an `ok` that
    /// really means "matched unpainted SSR markup".
    pub fn wait_for(&mut self, spec: &str, timeout_ms: u64) -> Result<(), String> {
        let object_id = self.resolve(spec, timeout_ms)?;
        self.release(&object_id);
        self.evaluate(TWO_FRAMES_JS)?;
        Ok(())
    }

    /// Whether `spec` names a visible element right now, without waiting.
    /// A locator that cannot run (bad CSS, stale ref) is an error, not `false`.
    pub fn is_visible(&mut self, spec: &str) -> Result<bool, String> {
        match self.probe(spec, Need::Visible)? {
            Ok(object_id) => {
                self.release(&object_id);
                Ok(true)
            }
            Err(_) => Ok(false),
        }
    }

    /// Wait until the current URL contains `substring`.
    pub fn wait_for_url(&mut self, substring: &str, timeout_ms: u64) -> Result<String, String> {
        let start = Instant::now();
        let timeout = Duration::from_millis(timeout_ms);

        while start.elapsed() < timeout {
            if let Ok(url) = self.current_url() {
                if url.contains(substring) {
                    return Ok(url);
                }
            }
            let _ = self.idle(50);
        }

        Err(format!(
            "timed out waiting for URL containing '{substring}' after {timeout_ms}ms"
        ))
    }

    /// Wait until the DOM stops mutating for `quiet_ms` and no request is in
    /// flight. Generic "SPA settled" signal, preferable to a fixed sleep.
    pub fn wait_for_quiet(&mut self, quiet_ms: u64, timeout_ms: u64) -> Result<(), String> {
        // shortcut: a request open over 3 s counts as a long poll and is ignored, raise if
        // slow APIs settle too early.
        const LONG_POLL: Duration = Duration::from_secs(3);
        let start = Instant::now();
        loop {
            let left = timeout_ms
                .saturating_sub(u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX));
            let script = format!(
                r"new Promise((resolve) => {{
                let last = Date.now();
                const deadline = Date.now() + {left};
                const obs = new MutationObserver(() => {{ last = Date.now(); }});
                obs.observe(document.documentElement, {{
                    subtree: true, childList: true, attributes: true, characterData: true
                }});
                const iv = setInterval(() => {{
                    const settled = Date.now() - last >= {quiet_ms};
                    if (settled || Date.now() > deadline) {{
                        clearInterval(iv);
                        obs.disconnect();
                        resolve(settled);
                    }}
                }}, 50);
            }})"
            );
            if self.evaluate(&script)? != JsonValue::Bool(true) {
                return Err(format!(
                    "DOM never stayed quiet for {quiet_ms}ms within {timeout_ms}ms"
                ));
            }
            self.drain_events()?;
            let busy = self
                .inflight
                .values()
                .filter(|t| t.elapsed() < LONG_POLL)
                .count();
            if busy == 0 {
                return Ok(());
            }
            if u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX) >= timeout_ms {
                return Err(format!(
                    "{busy} requests still in flight after {timeout_ms}ms"
                ));
            }
        }
    }

    pub fn reload(&mut self, timeout_ms: u64) -> Result<String, String> {
        if let Some(scene) = self.scene.take() {
            self.travel(&scene, |s| s.reload_raw(timeout_ms))?;
            return self.current_url();
        }
        self.reload_raw(timeout_ms)?;
        self.current_url()
    }

    fn reload_raw(&mut self, timeout_ms: u64) -> Result<(), String> {
        let storage = self.arm_storage()?;
        let reloaded = self.call("Page.reload", JsonValue::Object(HashMap::new()));
        if let Err(e) = reloaded {
            self.disarm_storage(storage);
            return Err(e);
        }
        self.land(storage, timeout_ms);
        self.camera = 1.0;
        self.zoom_origin = None;
        self.restore_overlays()
    }

    pub fn current_url(&mut self) -> Result<String, String> {
        Ok(self
            .evaluate("location.href")?
            .as_str()
            .unwrap_or_default()
            .to_string())
    }

    pub fn title(&mut self) -> Result<String, String> {
        Ok(self
            .evaluate("document.title")?
            .as_str()
            .unwrap_or_default()
            .to_string())
    }

    /// Send a key chord such as `Enter`, `Escape` or `Meta+O` to the focused element.
    pub fn press(&mut self, chord: &str) -> Result<(), String> {
        let mut modifiers = 0u8;
        let mut key_part = chord;

        for part in chord.split('+') {
            match part.to_ascii_lowercase().as_str() {
                "alt" | "option" => modifiers |= 1,
                "ctrl" | "control" => modifiers |= 2,
                "meta" | "cmd" | "command" => modifiers |= 4,
                "shift" => modifiers |= 8,
                _ => key_part = part,
            }
        }

        let (key, code, vk, text) = key_descriptor(key_part)?;

        for event in ["keyDown", "keyUp"] {
            let mut params = HashMap::new();
            params.insert("type".to_string(), JsonValue::String(event.to_string()));
            params.insert("key".to_string(), JsonValue::String(key.clone()));
            params.insert("code".to_string(), JsonValue::String(code.clone()));
            params.insert("windowsVirtualKeyCode".to_string(), JsonValue::Number(vk));
            params.insert("nativeVirtualKeyCode".to_string(), JsonValue::Number(vk));
            params.insert(
                "modifiers".to_string(),
                JsonValue::Number(f64::from(modifiers)),
            );
            if event == "keyDown" && (modifiers & (1 | 2 | 4) == 0) {
                if let Some(ref t) = text {
                    params.insert("text".to_string(), JsonValue::String(t.clone()));
                }
            }
            self.call("Input.dispatchKeyEvent", JsonValue::Object(params))?;
        }

        Ok(())
    }

    /// Click via real mouse input, so `event.isTrusted` holds and libraries
    /// that listen for pointer events behave as they do for a person.
    pub fn click(&mut self, spec: &str, timeout_ms: u64) -> Result<(), String> {
        let object_id = self.resolve_enabled(spec, timeout_ms)?;
        let result = self.click_object(&object_id);
        self.release(&object_id);
        result
    }

    pub fn hover(&mut self, spec: &str, timeout_ms: u64) -> Result<(), String> {
        let object_id = self.resolve(spec, timeout_ms)?;
        let result = (|| -> Result<(), String> {
            let (x, y) = self.centre_of(&object_id)?;
            self.mouse_event("mouseMoved", x, y, 0.0)
        })();
        self.release(&object_id);
        result
    }

    /// Press the left button and hold it. A locator is the element's centre.
    pub fn mouse_down(&mut self, at: PointerAt<'_>, timeout_ms: u64) -> Result<(), String> {
        if self.pressed {
            return Err("mouse is already down; mouse-up before pressing again".to_string());
        }
        let (object_id, x, y) = match at {
            PointerAt::Xy(x, y) => (None, x, y),
            PointerAt::Locator(spec) => {
                let id = self.resolve(spec, timeout_ms)?;
                match self.centre_of(&id) {
                    Ok((x, y)) => (Some(id), x, y),
                    Err(e) => {
                        self.release(&id);
                        return Err(e);
                    }
                }
            }
        };
        let result = self.press_at(object_id.as_deref(), x, y);
        if let Some(id) = object_id {
            self.release(&id);
        }
        result
    }

    fn press_at(&mut self, object_id: Option<&str>, x: f64, y: f64) -> Result<(), String> {
        self.mouse_event("mouseMoved", x, y, 0.0)?;
        let (x, y) = if self.is_recording() {
            self.idle(PRESS_BEAT_MS)?;
            match object_id {
                Some(id) => self.centre_of(id)?,
                None => (x, y),
            }
        } else {
            (x, y)
        };
        self.dispatch_mouse_at("mousePressed", x, y, 1.0, Some(1.0))?;
        self.mouse = Some((x, y));
        self.pressed = true;
        Ok(())
    }

    /// Move to `x`, `y`. `steps` samples along the path, including the end
    /// (at least 1). `over_ms` is how long the move takes. Samples go out
    /// directly, so a recording glide is not added on top. While the button
    /// is down, each sample keeps it down.
    pub fn mouse_move(&mut self, x: f64, y: f64, steps: u32, over_ms: u64) -> Result<(), String> {
        let steps = if self.mouse.is_none() {
            1
        } else {
            steps.max(1)
        };
        let (x0, y0) = self.mouse.unwrap_or((x, y));
        for i in 1..=steps {
            let wait = sample_wait(over_ms, steps, i);
            if wait > 0 {
                self.idle(wait)?;
            }
            let t = f64::from(i) / f64::from(steps);
            let (px, py) = (x0 + (x - x0) * t, y0 + (y - y0) * t);
            if self.pressed {
                self.dispatch_mouse_at("mouseMoved", px, py, 0.0, Some(1.0))?;
            } else {
                self.dispatch_mouse("mouseMoved", px, py, 0.0)?;
            }
            self.mouse = Some((px, py));
        }
        Ok(())
    }

    /// Release the left button at the last position.
    pub fn mouse_up(&mut self) -> Result<(), String> {
        if !self.pressed {
            return Err("mouse is not down".to_string());
        }
        let (x, y) = self
            .mouse
            .ok_or_else(|| "mouse has no position".to_string())?;
        self.dispatch_mouse_at("mouseReleased", x, y, 1.0, Some(0.0))?;
        self.pressed = false;
        Ok(())
    }

    /// Press at `from`, move to `to`, release. A failed move still releases.
    pub fn drag(
        &mut self,
        from: PointerAt<'_>,
        to: PointerAt<'_>,
        steps: u32,
        over_ms: u64,
        timeout_ms: u64,
    ) -> Result<(), String> {
        self.mouse_down(from, timeout_ms)?;
        let moved = self
            .point_of(to, timeout_ms)
            .and_then(|(x, y)| self.mouse_move(x, y, steps, over_ms));
        let released = self.mouse_up();
        moved?;
        released
    }

    fn point_of(&mut self, at: PointerAt<'_>, timeout_ms: u64) -> Result<(f64, f64), String> {
        match at {
            PointerAt::Xy(x, y) => Ok((x, y)),
            PointerAt::Locator(spec) => {
                let id = self.resolve(spec, timeout_ms)?;
                let point = self.centre_of(&id);
                self.release(&id);
                point
            }
        }
    }

    /// Attach local files to the file input `spec` names: the input itself,
    /// one inside it, or its label's control. Several paths go in one change, as
    /// a multi-select in the OS picker would. Fires `input` and `change` once.
    pub fn upload(
        &mut self,
        spec: &str,
        paths: &[String],
        timeout_ms: u64,
    ) -> Result<String, String> {
        let mut files = Vec::with_capacity(paths.len());
        for path in paths {
            let file = std::fs::canonicalize(path)
                .map_err(|e| format!("cannot read upload file '{path}': {e}"))?;
            if !file.is_file() {
                return Err(format!("upload path '{path}' is not a file"));
            }
            files.push(file.display().to_string());
        }
        let found = self.resolve_with(spec, timeout_ms, Need::Present)?;
        let input = self.call_on_handle(
            &found,
            r"function() {
                const isFile = (e) => e && e.matches && e.matches('input[type=file]');
                return [this, this.querySelector && this.querySelector('input[type=file]'), this.control]
                    .find(isFile) || null;
            }",
        );
        self.release(&found);
        let input =
            input?.ok_or_else(|| format!("'{spec}' is not or does not contain a file input"))?;

        let params = json::obj([
            (
                "files",
                JsonValue::Array(files.iter().cloned().map(JsonValue::String).collect()),
            ),
            ("objectId", input.clone().into()),
        ]);
        let result = self.call("DOM.setFileInputFiles", params);
        self.release(&input);
        result.map(|_| files.join(" "))
    }

    /// Set a form field's value using real editing input.
    ///
    /// `Input.insertText` goes through the browser's own text pipeline, so a
    /// React controlled input sees the same events it would from a person —
    /// assigning `el.value` is swallowed by React's value tracker.
    pub fn type_text(
        &mut self,
        spec: &str,
        text: &str,
        clear: bool,
        timeout_ms: u64,
    ) -> Result<(), String> {
        let object_id = self.resolve_enabled(spec, timeout_ms)?;

        let result = (|| -> Result<(), String> {
            self.click_object(&object_id)?;

            self.call_on(
                &object_id,
                if clear {
                    r#"function() {
                        this.focus();
                        if (typeof this.select === "function") { this.select(); }
                        else if (this.isContentEditable) { document.execCommand("selectAll"); }
                    }"#
                } else {
                    r#"function() {
                        this.focus();
                        const end = (this.value || "").length;
                        if (typeof this.setSelectionRange === "function") {
                            try { this.setSelectionRange(end, end); } catch (_) {}
                        } else if (this.isContentEditable) {
                            // The click put the caret mid-text; `type` appends.
                            const sel = this.ownerDocument.getSelection();
                            sel.selectAllChildren(this);
                            sel.collapseToEnd();
                        }
                    }"#
                },
            )?;

            if clear && text.is_empty() {
                self.press("Backspace")?;
                return Ok(());
            }

            // Recording types one character at a time so the video shows it.
            let chunks: Vec<String> = if self.is_recording() {
                text.chars().map(String::from).collect()
            } else {
                vec![text.to_string()]
            };
            for chunk in chunks {
                self.call("Input.insertText", json::obj([("text", chunk.into())]))?;
                if self.is_recording() {
                    self.idle(TYPE_DELAY_MS)?;
                }
            }
            Ok(())
        })();

        self.release(&object_id);
        result
    }

    /// Queue a `localStorage` change for the next `goto` or `reload`.
    pub fn queue_storage(&mut self, op: &StorageOp) {
        let q = |s: &str| JsonValue::String(s.to_string()).to_json_string();
        self.pending_storage.push(match op {
            StorageOp::Set { key, value } => format!("localStorage.setItem({}, {});", q(key), q(value)),
            StorageOp::Clear { prefix: None } => "localStorage.clear();".to_string(),
            StorageOp::Clear { prefix: Some(p) } => format!(
                "Object.keys(localStorage).filter(k => k.startsWith({})).forEach(k => localStorage.removeItem(k));",
                q(p)
            ),
        });
    }

    /// Set or clear cookies. A cookie without a URL is for the current page;
    /// returns the URL it was set for.
    pub fn cookie(&mut self, op: &CookieOp) -> Result<String, String> {
        let CookieOp::Set { name, value, url } = op else {
            self.call("Network.clearBrowserCookies", json::obj([]))?;
            return Ok(String::new());
        };
        let url = match url {
            Some(url) => url.clone(),
            None => self.current_url()?,
        };
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(format!(
                "'cookie set' needs an http(s) URL: give one, or goto a page first (now on {url})"
            ));
        }
        let set = self.call(
            "Network.setCookie",
            json::obj([
                ("name", name.as_str().into()),
                ("value", value.as_str().into()),
                ("url", url.as_str().into()),
            ]),
        )?;
        // Chrome answers `success: false` for a cookie it will not store.
        if set.get("success").and_then(JsonValue::as_bool) == Some(false) {
            return Err(format!("the browser refused cookie '{name}' for {url}"));
        }
        Ok(url)
    }

    /// Change the extra headers sent with every later request.
    pub fn header(&mut self, op: &HeaderOp) -> Result<(), String> {
        match op {
            HeaderOp::Set { name, value } => {
                self.headers.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
                self.headers.push((name.clone(), value.clone()));
            }
            HeaderOp::Clear => self.headers.clear(),
        }
        self.apply_headers()
    }

    fn apply_headers(&mut self) -> Result<(), String> {
        let headers = self
            .headers
            .iter()
            .map(|(n, v)| (n.clone(), JsonValue::from(v.as_str())))
            .collect();
        self.call(
            "Network.setExtraHTTPHeaders",
            json::obj([("headers", JsonValue::Object(headers))]),
        )?;
        Ok(())
    }

    /// Add an `init-script` source: it runs in every new document from the
    /// next navigation on, in this tab and later ones.
    pub fn add_verb_init_script(&mut self, source: String) -> Result<(), String> {
        self.add_init_script(&source)?;
        self.init_scripts.push(source);
        Ok(())
    }

    /// Install the queued storage changes for the document about to load,
    /// top frame only, before its scripts. The queue stays until the
    /// navigation is sent, so a failed one keeps it for the next.
    fn arm_storage(&mut self) -> Result<Option<Seed>, String> {
        if self.pending_storage.is_empty() {
            return Ok(None);
        }
        // Unique per seed, even against a document an earlier run seeded.
        let mark = format!(
            "{:x}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let body = self.pending_storage.join(" ");
        let id = self.add_init_script(&format!(
            "if (window.top === window) {{ window.__wdSeed = '{mark}'; try {{ {body} }} catch (e) {{ console.error('storage: ' + e); }} }}"
        ))?;
        Ok(Some(Seed { id, mark }))
    }

    /// Wait for the document a navigation loads, then drop its storage seed.
    /// `readyState` alone can answer from the old document of a reload, so
    /// a seed waits until the new document says it ran it.
    fn land(&mut self, seed: Option<Seed>, timeout_ms: u64) {
        if let Some(seed) = &seed {
            self.pending_storage.clear();
            let start = Instant::now();
            let seeded = |s: &mut Self| {
                s.evaluate("window.__wdSeed")
                    .is_ok_and(|v| v.as_str() == Some(seed.mark.as_str()))
            };
            while start.elapsed() < Duration::from_millis(timeout_ms) && !seeded(self) {
                let _ = self.idle(50);
            }
        }
        self.await_ready(timeout_ms);
        self.disarm_storage(seed);
    }

    /// The changes apply once: a later navigation keeps what the page wrote.
    fn disarm_storage(&mut self, seed: Option<Seed>) {
        if let Some(Seed { id, .. }) = seed {
            let _ = self.call(
                "Page.removeScriptToEvaluateOnNewDocument",
                json::obj([("identifier", id.into())]),
            );
        }
    }

    /// Run `source` in every new document, before the page's own scripts.
    /// Returns the script's id.
    /// The request log, for `requests` and `har`.
    pub fn net_log(&self) -> &NetLog {
        &self.net
    }

    /// Answer requests matching `mock` from now on, in this tab and any
    /// later one. Returns the content type it sends.
    pub fn add_mock(&mut self, mock: Mock) -> Result<String, String> {
        let (body, mime) = match &mock.action {
            MockAction::Fulfill {
                body, content_type, ..
            } => {
                let (bytes, guessed) = network::mock_body(body)?;
                (
                    bytes,
                    content_type.clone().unwrap_or_else(|| guessed.to_string()),
                )
            }
            MockAction::Abort => (Vec::new(), String::new()),
        };
        let mock = match mock.action {
            MockAction::Fulfill { status, body, .. } => Mock {
                pattern: mock.pattern,
                action: MockAction::Fulfill {
                    status,
                    body,
                    content_type: Some(mime.clone()),
                },
            },
            MockAction::Abort => mock,
        };
        self.mocks.push((mock, body));
        self.apply_mocks()?;
        Ok(mime)
    }

    /// Drop every mock; requests reach the network again.
    pub fn clear_mocks(&mut self) -> Result<(), String> {
        self.mocks.clear();
        self.apply_mocks()
    }

    /// Tell Chrome which URLs to pause for us. Each call replaces the last.
    fn apply_mocks(&mut self) -> Result<(), String> {
        if self.mocks.is_empty() {
            self.call("Fetch.disable", JsonValue::Object(HashMap::new()))?;
            return Ok(());
        }
        let patterns = self
            .mocks
            .iter()
            .map(|(m, _)| json::obj([("urlPattern", m.pattern.clone().into())]))
            .collect();
        self.call(
            "Fetch.enable",
            json::obj([("patterns", JsonValue::Array(patterns))]),
        )?;
        Ok(())
    }

    /// A paused request: answer it from the newest matching mock. Chrome
    /// pauses only URLs a mock asked for, so a miss just continues.
    fn answer_paused(&mut self, params: Option<&JsonValue>) -> Result<(), String> {
        let Some(p) = params else { return Ok(()) };
        let id = p
            .get("requestId")
            .and_then(JsonValue::as_str)
            .unwrap_or_default()
            .to_string();
        let url = p
            .get("request")
            .and_then(|r| r.get("url"))
            .and_then(JsonValue::as_str)
            .unwrap_or_default();
        let hit = self
            .mocks
            .iter()
            .rev()
            .find(|(m, _)| network::glob_match(&m.pattern, url))
            .map(|(m, body)| m.answer(&id, body));
        match hit {
            Some((method, answer)) => {
                if let Some(nid) = p.get("networkId").and_then(JsonValue::as_str) {
                    self.net.mark_mocked(nid);
                }
                self.send_nowait(method, answer)
            }
            None => self.send_nowait(
                "Fetch.continueRequest",
                json::obj([("requestId", id.into())]),
            ),
        }
    }

    /// Page tabs as `(id, title, url, ws path)`, in Chrome's order: the most
    /// recently opened or focused first.
    fn page_targets(&self) -> Result<Vec<(String, String, String, String)>, String> {
        let body = crate::browser::http_request(self.ws.port, "GET", "/json/list")?;
        let list = json::parse(&body)?;
        let field = |t: &JsonValue, k: &str| {
            t.get(k)
                .and_then(JsonValue::as_str)
                .unwrap_or_default()
                .to_string()
        };
        Ok(list
            .as_array()
            .unwrap_or_default()
            .iter()
            .filter(|t| t.get("type").and_then(JsonValue::as_str) == Some("page"))
            .filter_map(|t| {
                let ws = field(t, "webSocketDebuggerUrl");
                let path = ws.find("/devtools/page/").map(|i| ws[i..].to_string())?;
                Some((field(t, "id"), field(t, "title"), field(t, "url"), path))
            })
            .collect())
    }

    /// One line per tab, `*` on the one this run drives.
    pub fn tabs(&self) -> Result<String, String> {
        Ok(self
            .page_targets()?
            .iter()
            .enumerate()
            .map(|(i, (_, title, url, path))| {
                let mark = if *path == self.ws.path { '*' } else { ' ' };
                format!("{mark} {} {title} — {url}", i + 1)
            })
            .collect::<Vec<_>>()
            .join("\n"))
    }

    /// Drive another tab: number `n` in `tabs`, or the first whose URL or
    /// title contains `pick`, waiting for a popup that is still opening.
    /// The new tab gets this run's viewport, emulation, init scripts and
    /// mocks. Returns its URL.
    pub fn switch_tab(
        &mut self,
        pick: &str,
        timeout_ms: u64,
        init_scripts: &[String],
    ) -> Result<String, String> {
        if self.is_recording() {
            return Err("a recording follows one tab: 'record stop' before 'tab'".to_string());
        }
        let index = pick.parse::<usize>().ok().filter(|n| *n > 0);
        let end = Instant::now() + Duration::from_millis(timeout_ms);
        let (id, url, path) = loop {
            let targets = self.page_targets()?;
            let found = match index {
                Some(n) => targets.get(n - 1),
                None => targets
                    .iter()
                    .find(|(_, title, url, _)| url.contains(pick) || title.contains(pick)),
            };
            if let Some((id, _, url, path)) = found {
                break (id.clone(), url.clone(), path.clone());
            }
            if Instant::now() >= end {
                let open: Vec<String> = targets.iter().map(|(_, _, u, _)| u.clone()).collect();
                return Err(format!(
                    "no tab matches '{pick}' within {timeout_ms}ms; open: {}",
                    open.join(", ")
                ));
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        if path == self.ws.path {
            return Ok(url);
        }
        // Bring it to the front: a hidden tab paints nothing.
        let _ = crate::browser::http_request(self.ws.port, "GET", &format!("/json/activate/{id}"));
        let base = self.baseline();
        self.ws = WebSocketClient::connect("127.0.0.1", self.ws.port, &path)?;
        // Everything below belonged to the old tab's document.
        self.contexts.clear();
        self.target_frame = None;
        self.refs.clear();
        self.ref_of.clear();
        self.next_ref = 1;
        self.inflight.clear();
        self.mouse = None;
        self.pressed = false;
        self.caption = None;
        self.camera = 1.0;
        self.zoom_origin = None;
        self.scene = None;
        self.media.clear();
        self.viewport = None;
        self.emulations.clear();
        self.enable_domains()?;
        self.restore(&base)?;
        for source in init_scripts.iter().chain(&self.init_scripts.clone()) {
            self.add_init_script(source)?;
        }
        if !self.headers.is_empty() {
            self.apply_headers()?;
        }
        if !self.mocks.is_empty() {
            self.apply_mocks()?;
        }
        // A popup is listed with its URL before its document leaves
        // about:blank; wait for the page the list promised.
        if url != "about:blank" {
            while self.current_url().is_ok_and(|now| now == "about:blank") && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        let left = end.saturating_duration_since(Instant::now()).as_millis();
        self.await_ready(u64::try_from(left).unwrap_or(timeout_ms));
        self.current_url()
    }

    pub fn add_init_script(&mut self, source: &str) -> Result<String, String> {
        Ok(self
            .call(
                "Page.addScriptToEvaluateOnNewDocument",
                json::obj([("source", source.into())]),
            )?
            .get("identifier")
            .and_then(|i| i.as_str())
            .unwrap_or_default()
            .to_string())
    }

    /// Retry `check` every 50ms until it passes or `timeout_ms` runs out; the
    /// error is the last failure's reason. A failed lookup (`Err`) is retried
    /// too, as in `resolve_with`: a frame that is navigating has no context yet.
    fn poll(
        &mut self,
        timeout_ms: u64,
        mut check: impl FnMut(&mut Self) -> Result<Result<(), String>, String>,
    ) -> Result<(), String> {
        let start = Instant::now();
        loop {
            let reason = match check(self) {
                Ok(Ok(())) => return Ok(()),
                Err(reason) if reason.starts_with(UNKNOWN_REF) => return Err(reason),
                Ok(Err(reason)) | Err(reason) => reason,
            };
            if start.elapsed() >= Duration::from_millis(timeout_ms) {
                return Err(format!("{reason} after {timeout_ms}ms"));
            }
            self.idle(50)?;
        }
    }

    /// Wait until `spec`'s visible text contains `want` (spaces collapsed).
    /// Wait until attribute `name` reads exactly `want`. A click can report
    /// `ok` while the app refuses it; `aria-expanded` and friends tell.
    pub fn expect_attr(
        &mut self,
        spec: &str,
        name: &str,
        want: &str,
        timeout_ms: u64,
    ) -> Result<(), String> {
        let read = format!(
            "function() {{ return this.getAttribute({}); }}",
            JsonValue::String(name.to_string()).to_json_string()
        );
        self.poll(timeout_ms, |s| {
            let object_id = match s.probe(spec, Need::Present)? {
                Ok(id) => id,
                Err(reason) => return Ok(Err(reason)),
            };
            let got = s.call_on(&object_id, &read);
            s.release(&object_id);
            match got? {
                JsonValue::String(v) if v == want => Ok(Ok(())),
                JsonValue::String(v) => {
                    Ok(Err(format!("'{spec}' has {name}=\"{v}\", not \"{want}\"")))
                }
                _ => Ok(Err(format!("'{spec}' has no {name} attribute"))),
            }
        })
    }

    pub fn expect_text(&mut self, spec: &str, want: &str, timeout_ms: u64) -> Result<(), String> {
        let collapse = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let want = collapse(want);
        // `contains("")` always passes, so an empty value would assert nothing.
        if want.is_empty() {
            return Err("expect-text needs non-empty text to look for".into());
        }
        self.poll(timeout_ms, |s| {
            let object_id = match s.probe(spec, Need::Visible)? {
                Ok(id) => id,
                Err(reason) => return Ok(Err(reason)),
            };
            let text = s.call_on(
                &object_id,
                "function() { return this.innerText || this.value || ''; }",
            );
            s.release(&object_id);
            let text = collapse(text?.as_str().unwrap_or_default());
            if text.contains(&want) {
                return Ok(Ok(()));
            }
            let shown: String = text.chars().take(TEXT_PREVIEW).collect();
            let more = if text.chars().count() > TEXT_PREVIEW {
                "…"
            } else {
                ""
            };
            Ok(Err(format!(
                "'{spec}' does not contain '{want}'; it reads '{shown}{more}'"
            )))
        })
    }

    /// Wait until exactly `count` visible elements match `spec`.
    pub fn expect_count(
        &mut self,
        spec: &str,
        count: usize,
        timeout_ms: u64,
    ) -> Result<(), String> {
        if spec.starts_with("ref=") {
            return Err("expect-count needs a locator that can match many; ref= names one".into());
        }
        let js = locator::with_prelude(&format!(
            "window.__wd.findAll(\"{}\", true).filter(window.__wd.visible).length",
            json::escape_str(spec)
        ));
        self.poll(timeout_ms, |s| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "an element count; `as` maps a NaN or negative count to 0"
            )]
            let found = s.evaluate(&js)?.as_f64().unwrap_or(0.0) as usize;
            Ok(if found == count {
                Ok(())
            } else {
                Err(format!(
                    "expected {count} visible matches of '{spec}', found {found}"
                ))
            })
        })
    }

    /// Choose the `<select>` option whose value or label is `want`, as a
    /// person would, firing `input` and `change`. Returns the option's label.
    /// The locator may name the select, its `<label>`, or an element that holds it.
    pub fn select_option(
        &mut self,
        spec: &str,
        want: &str,
        timeout_ms: u64,
    ) -> Result<String, String> {
        let object_id = self.resolve_enabled(spec, timeout_ms)?;
        let picked = self.call_on(
            &object_id,
            &format!(
                r"function() {{
                  const want = {};
                  const norm = (s) => String(s).replace(/\s+/g, ' ').trim();
                  const sel = this.tagName === 'SELECT' ? this : (this.control || this.querySelector('select'));
                  if (!sel || sel.tagName !== 'SELECT') return {{ error: 'is not a <select>, its label, or a box that holds one' }};
                  const opts = Array.from(sel.options);
                  const opt = opts.find((o) => o.value === want) || opts.find((o) => norm(o.label) === norm(want));
                  if (!opt) return {{ error: 'has no option ' + JSON.stringify(want) + '; it has: ' + opts.map((o) => norm(o.label)).join(', ') }};
                  // `:disabled` also covers a disabled <optgroup> or <fieldset>.
                  if (opt.matches(':disabled') || sel.matches(':disabled')) return {{ error: 'option ' + JSON.stringify(norm(opt.label)) + ' is disabled' }};
                  sel.focus();
                  // By index: two options may share a value.
                  sel.selectedIndex = opt.index;
                  sel.dispatchEvent(new Event('input', {{ bubbles: true }}));
                  sel.dispatchEvent(new Event('change', {{ bubbles: true }}));
                  return {{ label: norm(opt.label) }};
                }}",
                JsonValue::String(want.to_string()).to_json_string()
            ),
        );
        self.release(&object_id);
        let picked = picked?;
        match (picked.get("label"), picked.get("error")) {
            (Some(label), _) => Ok(label.as_str().unwrap_or_default().to_string()),
            (_, Some(e)) => Err(format!("'{spec}' {}", e.as_str().unwrap_or_default())),
            _ => Err(format!("'{spec}': select returned nothing")),
        }
    }

    /// Click a checkbox, radio or switch (or its label) unless it is already
    /// in the `on` state, then confirm the page took the click.
    pub fn set_checked(&mut self, spec: &str, on: bool, timeout_ms: u64) -> Result<(), String> {
        const STATE: &str = r"function() {
          const box = (e) => e && (e.matches('input[type=checkbox], input[type=radio]') || e.hasAttribute('aria-checked'));
          const el = [this, this.control, this.querySelector('input[type=checkbox], input[type=radio], [aria-checked]')].find(box);
          if (!el) return null;
          return el.tagName === 'INPUT' ? el.checked : el.getAttribute('aria-checked') === 'true';
        }";
        let object_id = self.resolve_enabled(spec, timeout_ms)?;
        let result = (|| {
            let before = self.call_on(&object_id, STATE)?;
            let Some(state) = before.as_bool() else {
                return Err(format!(
                    "'{spec}' is not a checkbox, radio or switch, or a label for one"
                ));
            };
            if state == on {
                return Ok(());
            }
            self.click_object(&object_id)?;
            // A custom switch may render its new state a beat later, or
            // replace its node: read the control the locator finds now.
            self.poll(CHECK_SETTLE_MS, |s| {
                let now = if spec.starts_with("ref=") {
                    None
                } else {
                    s.probe(spec, Need::Visible)?.ok()
                };
                let state = s.call_on(now.as_deref().unwrap_or(&object_id), STATE);
                if let Some(id) = &now {
                    s.release(id);
                }
                Ok(if state?.as_bool() == Some(on) {
                    Ok(())
                } else {
                    Err(format!("'{spec}' did not change state on click"))
                })
            })
        })();
        self.release(&object_id);
        result
    }

    /// Override what the page sees for the rest of the run.
    pub fn emulate(&mut self, emulation: &Emulation) -> Result<(), String> {
        self.apply_emulation(emulation)?;
        self.emulations.push(emulation.clone());
        Ok(())
    }

    /// The viewport and emulation now, for [`Self::restore`].
    pub fn baseline(&self) -> Baseline {
        Baseline {
            viewport: self.viewport,
            emulations: self.emulations.clone(),
        }
    }

    /// Put back the viewport and emulation of `base`, so a take sees the
    /// same browser whether it runs after other takes or alone.
    pub fn restore(&mut self, base: &Baseline) -> Result<(), String> {
        if self.viewport != base.viewport {
            match base.viewport {
                Some((w, h)) => self.set_viewport(w, h)?,
                None => {
                    self.call(
                        "Emulation.clearDeviceMetricsOverride",
                        JsonValue::Object(HashMap::new()),
                    )?;
                    self.viewport = None;
                }
            }
        }
        if self.emulations == base.emulations {
            return Ok(());
        }
        // Undo every override, then apply the baseline's in order.
        self.media.clear();
        self.call(
            "Emulation.setEmulatedMedia",
            json::obj([("features", JsonValue::Array(Vec::new()))]),
        )?;
        let empty = || JsonValue::Object(HashMap::new());
        if self
            .emulations
            .iter()
            .any(|e| matches!(e, Emulation::UserAgent(_)))
        {
            let ua = self
                .call("Browser.getVersion", empty())?
                .get("userAgent")
                .and_then(|u| u.as_str())
                .unwrap_or_default()
                .to_string();
            self.call(
                "Emulation.setUserAgentOverride",
                json::obj([("userAgent", ua.into())]),
            )?;
        }
        if self
            .emulations
            .iter()
            .any(|e| matches!(e, Emulation::Geolocation { .. }))
        {
            self.call("Emulation.clearGeolocationOverride", empty())?;
        }
        if self
            .emulations
            .iter()
            .any(|e| matches!(e, Emulation::Touch(_)))
        {
            self.apply_emulation(&Emulation::Touch(false))?;
        }
        for e in &base.emulations {
            self.apply_emulation(e)?;
        }
        self.emulations.clone_from(&base.emulations);
        Ok(())
    }

    fn apply_emulation(&mut self, emulation: &Emulation) -> Result<(), String> {
        match emulation {
            Emulation::Media { feature, value } => {
                self.media.retain(|(f, _)| f != feature);
                self.media.push((feature.clone(), value.clone()));
                let features = self
                    .media
                    .iter()
                    .map(|(f, v)| {
                        json::obj([("name", f.clone().into()), ("value", v.clone().into())])
                    })
                    .collect();
                self.call(
                    "Emulation.setEmulatedMedia",
                    json::obj([("features", JsonValue::Array(features))]),
                )?;
            }
            Emulation::UserAgent(ua) => {
                self.call(
                    "Emulation.setUserAgentOverride",
                    json::obj([("userAgent", ua.clone().into())]),
                )?;
            }
            Emulation::Geolocation {
                latitude,
                longitude,
            } => {
                // Without the grant, a headless page's request is denied.
                self.call(
                    "Browser.grantPermissions",
                    json::obj([("permissions", JsonValue::Array(vec!["geolocation".into()]))]),
                )?;
                self.call(
                    "Emulation.setGeolocationOverride",
                    json::obj([
                        ("latitude", (*latitude).into()),
                        ("longitude", (*longitude).into()),
                        ("accuracy", 10.0.into()),
                    ]),
                )?;
            }
            Emulation::Touch(on) => {
                self.call(
                    "Emulation.setTouchEmulationEnabled",
                    json::obj([
                        ("enabled", (*on).into()),
                        ("maxTouchPoints", (if *on { 5.0 } else { 1.0 }).into()),
                    ]),
                )?;
            }
        }
        Ok(())
    }

    pub fn capture_screenshot(
        &mut self,
        full_page: bool,
        selector: Option<&str>,
    ) -> Result<Vec<u8>, String> {
        let mut params = HashMap::new();
        params.insert("format".to_string(), JsonValue::String("png".to_string()));

        if let Some(sel) = selector {
            let object_id = self.resolve(sel, self.default_timeout_ms)?;
            let clip_val = self.call_on(
                &object_id,
                r#"function() {
                    this.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
                    const r = this.getBoundingClientRect();
                    return { x: r.left + window.scrollX, y: r.top + window.scrollY, width: r.width, height: r.height };
                }"#,
            );
            self.release(&object_id);
            let clip_val = clip_val?;

            let x = clip_val.get("x").and_then(JsonValue::as_f64).unwrap_or(0.0);
            let y = clip_val.get("y").and_then(JsonValue::as_f64).unwrap_or(0.0);
            let w = clip_val
                .get("width")
                .and_then(JsonValue::as_f64)
                .unwrap_or(100.0);
            let h = clip_val
                .get("height")
                .and_then(JsonValue::as_f64)
                .unwrap_or(100.0);

            let clip = json::obj([
                ("x", x.into()),
                ("y", y.into()),
                ("width", w.into()),
                ("height", h.into()),
                ("scale", 1.0.into()),
            ]);
            params.insert("clip".to_string(), clip);
        } else if full_page {
            params.insert("captureBeyondViewport".to_string(), JsonValue::Bool(true));
        }

        let resp = self.call("Page.captureScreenshot", JsonValue::Object(params))?;
        let data_b64 = resp
            .get("data")
            .and_then(|d| d.as_str())
            .ok_or_else(|| "missing 'data' in screenshot response".to_string())?;

        base64::decode(data_b64).map_err(|e| format!("failed to decode screenshot base64: {e}"))
    }

    pub fn print_to_pdf(&mut self) -> Result<Vec<u8>, String> {
        let resp = self.call(
            "Page.printToPDF",
            json::obj([("printBackground", true.into())]),
        )?;
        let data_b64 = resp
            .get("data")
            .and_then(|d| d.as_str())
            .ok_or_else(|| "missing 'data' in PDF response".to_string())?;

        base64::decode(data_b64).map_err(|e| format!("failed to decode PDF base64: {e}"))
    }

    pub fn get_html(&mut self) -> Result<String, String> {
        let val = self.evaluate("document.documentElement.outerHTML")?;
        val.as_str()
            .map(ToString::to_string)
            .ok_or_else(|| "failed to retrieve HTML string".to_string())
    }

    /// Snapshot the accessibility tree as `eN role "name"` lines.
    ///
    /// This is what lets an agent act without inventing selectors: every line
    /// carries a `ref=eN` handle that `click`/`fill`/`hover` accept, resolved
    /// through the DOM node the a11y tree points at. Chrome computes the names,
    /// so `aria-labelledby` and `<label for>` are honoured properly.
    pub fn snapshot(&mut self, all: bool, limit: usize) -> Result<Vec<SnapshotNode>, String> {
        let mut params = HashMap::new();
        // Scope the tree to the targeted frame, otherwise `frame` selects an
        // iframe and `snapshot` keeps describing the page around it.
        if let Some(ref frame_id) = self.target_frame {
            params.insert("frameId".to_string(), JsonValue::String(frame_id.clone()));
        }
        let resp = self.call("Accessibility.getFullAXTree", JsonValue::Object(params))?;
        let nodes: Vec<JsonValue> = resp
            .get("nodes")
            .and_then(|n| n.as_array())
            .map_or_default(<[JsonValue]>::to_vec);

        let mut out = Vec::new();

        for node in ax_reading_order(&nodes) {
            if node.get("ignored").and_then(JsonValue::as_bool) == Some(true) {
                continue;
            }
            let Some(backend_node_id) = node.get("backendDOMNodeId").and_then(JsonValue::as_i64)
            else {
                continue;
            };
            let role = node
                .get("role")
                .and_then(|r| r.get("value"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let name = node
                .get("name")
                .and_then(|n| n.get("value"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            if !all && !is_interesting_role(&role) {
                continue;
            }
            if role.is_empty() || (name.is_empty() && !all) {
                continue;
            }

            let next = &mut self.next_ref;
            let reference = self
                .ref_of
                .entry(backend_node_id)
                .or_insert_with(|| {
                    *next += 1;
                    format!("e{}", *next - 1)
                })
                .clone();
            self.refs.insert(reference.clone(), backend_node_id);
            out.push(SnapshotNode {
                reference,
                role,
                name,
                backend_node_id,
            });

            if out.len() >= limit {
                break;
            }
        }

        Ok(out)
    }

    /// Aim subsequent commands at a frame whose URL or name contains
    /// `substring`. Without this everything runs against the top frame, which
    /// makes an OAuth or payment iframe invisible to the driver.
    pub fn target_frame(&mut self, substring: Option<&str>) -> Result<String, String> {
        let Some(substring) = substring else {
            self.target_frame = None;
            return Ok("top".to_string());
        };

        let frames = self.frame_tree()?;
        let hit = frames
            .iter()
            .find(|(_, url, name)| url.contains(substring) || name.contains(substring))
            .ok_or_else(|| {
                let known: Vec<String> = frames
                    .iter()
                    .map(|(_, url, _)| truncate_middle(url, 60))
                    .collect();
                format!(
                    "no frame matching '{substring}' (frames: {})",
                    known.join(", ")
                )
            })?;

        self.target_frame = Some(hit.0.clone());
        // Surface the missing context now rather than on the next command.
        self.target_context_id()?;
        Ok(truncate_middle(&hit.1, 80))
    }

    fn frame_tree(&mut self) -> Result<Vec<(String, String, String)>, String> {
        let resp = self.call("Page.getFrameTree", JsonValue::Object(HashMap::new()))?;
        let mut out = Vec::new();
        if let Some(tree) = resp.get("frameTree") {
            collect_frames(tree, &mut out);
        }
        Ok(out)
    }

    pub fn close_browser(&mut self) -> Result<(), String> {
        let _ = self.call("Browser.close", JsonValue::Object(HashMap::new()));
        Ok(())
    }
}

/// Best-effort human rendering of a CDP `RemoteObject` for the console buffer.
fn describe_remote_object(obj: &JsonValue) -> String {
    if let Some(desc) = obj.get("description").and_then(|d| d.as_str()) {
        return desc.to_string();
    }
    match obj.get("value") {
        Some(JsonValue::String(s)) => s.clone(),
        Some(other) => other.to_json_string(),
        None => obj
            .get("type")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string(),
    }
}

/// Map a key name to the `(key, code, virtualKeyCode, text)` CDP needs.
fn key_descriptor(name: &str) -> Result<(String, String, f64, Option<String>), String> {
    let named = match name {
        "Enter" | "enter" | "Return" => Some(("Enter", "Enter", 13.0, Some("\r"))),
        "Tab" | "tab" => Some(("Tab", "Tab", 9.0, Some("\t"))),
        "Escape" | "escape" | "Esc" | "esc" => Some(("Escape", "Escape", 27.0, None)),
        "Backspace" | "backspace" => Some(("Backspace", "Backspace", 8.0, None)),
        "Delete" | "delete" => Some(("Delete", "Delete", 46.0, None)),
        "Space" | "space" => Some((" ", "Space", 32.0, Some(" "))),
        "ArrowUp" | "Up" => Some(("ArrowUp", "ArrowUp", 38.0, None)),
        "ArrowDown" | "Down" => Some(("ArrowDown", "ArrowDown", 40.0, None)),
        "ArrowLeft" | "Left" => Some(("ArrowLeft", "ArrowLeft", 37.0, None)),
        "ArrowRight" | "Right" => Some(("ArrowRight", "ArrowRight", 39.0, None)),
        "Home" | "home" => Some(("Home", "Home", 36.0, None)),
        "End" | "end" => Some(("End", "End", 35.0, None)),
        "PageUp" => Some(("PageUp", "PageUp", 33.0, None)),
        "PageDown" => Some(("PageDown", "PageDown", 34.0, None)),
        _ => None,
    };

    if let Some((key, code, vk, text)) = named {
        return Ok((
            key.to_string(),
            code.to_string(),
            vk,
            text.map(ToString::to_string),
        ));
    }

    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) => {
            let upper = ch.to_ascii_uppercase();
            let code = if ch.is_ascii_alphabetic() {
                format!("Key{upper}")
            } else if ch.is_ascii_digit() {
                format!("Digit{ch}")
            } else {
                String::new()
            };
            Ok((
                ch.to_string(),
                code,
                f64::from(upper as u32),
                Some(ch.to_string()),
            ))
        }
        _ => Err(format!("unknown key '{name}'")),
    }
}

fn throw_if_exception(resp: &JsonValue) -> Result<(), String> {
    if let Some(ex) = resp.get("exceptionDetails") {
        let desc = ex
            .get("exception")
            .and_then(|e| e.get("description"))
            .and_then(|d| d.as_str())
            .or_else(|| ex.get("text").and_then(|t| t.as_str()))
            .unwrap_or("JS evaluation threw an exception");
        return Err(format!("JS error: {desc}"));
    }
    Ok(())
}

/// Splits a locator on ` >> ` the way the page's `__wd.split` does: outside
/// CSS brackets, parentheses and quotes, and with `text=`/`role=` values
/// taken as plain text. A Rust-side reading must land on the same part the
/// page resolves.
fn locator_parts(spec: &str) -> Vec<&str> {
    let b = spec.as_bytes();
    let plain_at = |i: usize| {
        let s = spec[i..].trim_start();
        s.starts_with("text=") || s.starts_with("role=")
    };
    let mut parts = Vec::new();
    let (mut from, mut depth, mut quote, mut plain) = (0, 0usize, None, plain_at(0));
    let mut i = 0;
    while i < b.len() {
        let ch = b[i];
        if !plain {
            if let Some(q) = quote {
                if ch == b'\\' {
                    i += 1;
                } else if ch == q {
                    quote = None;
                }
                i += 1;
                continue;
            }
            match ch {
                b'"' | b'\'' => {
                    quote = Some(ch);
                    i += 1;
                    continue;
                }
                b'[' | b'(' => depth += 1,
                b']' | b')' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        let sep = depth == 0
            && i + 4 <= b.len()
            && b[i].is_ascii_whitespace()
            && &b[i + 1..i + 3] == b">>"
            && b[i + 3].is_ascii_whitespace();
        if sep {
            parts.push(&spec[from..i]);
            from = i + 4;
            i = from;
            depth = 0;
            quote = None;
            plain = plain_at(from);
            continue;
        }
        i += 1;
    }
    parts.push(&spec[from..]);
    parts
}

/// The last part of a chained locator, and its role if it is `role=`.
fn locator_tail(spec: &str) -> (&str, Option<String>) {
    let last = locator_parts(spec).pop().unwrap_or(spec).trim();
    let role = last.strip_prefix("role=").map(|r| {
        r.split_once(':')
            .map_or(r, |(r, _)| r)
            .trim()
            .to_lowercase()
    });
    (last, role)
}

/// The queried role and name for a `role=` locator, for the hit note:
/// `None` when the locator is not a `role=` form or queries no name. The
/// name is normalised as the page does: exact-match `=` and surrounding
/// quotes stripped, whitespace collapsed, lowercased.
fn role_locator_name(spec: &str) -> Option<(String, String)> {
    let (last, role) = locator_tail(spec);
    let (_, name) = last.strip_prefix("role=")?.split_once(':')?;
    let name = name.trim();
    let name = name.strip_prefix('=').unwrap_or(name).trim();
    let name = ['"', '\'']
        .iter()
        .find_map(|&q| name.strip_prefix(q)?.strip_suffix(q))
        .unwrap_or(name);
    let want = name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    // An empty query names nothing: there is nothing to differ from.
    (!want.is_empty()).then(|| (role.unwrap_or_default(), want))
}

/// `<role> "<Label>"` when the element's display label differs from the
/// queried name; the label keeps its case and never holds a field's value.
fn hit_note(role: &str, want: &str, label: &str) -> Option<String> {
    (!label.is_empty() && label.to_lowercase() != want).then(|| format!("{role} \"{label}\""))
}

/// Up to five snapshot nodes with the locator's role, in reading order.
fn same_role<'a>(spec: &str, nodes: &'a [SnapshotNode]) -> Vec<&'a SnapshotNode> {
    let (_, Some(role)) = locator_tail(spec) else {
        return Vec::new();
    };
    nodes.iter().filter(|n| n.role == role).take(5).collect()
}

/// Up to three nodes ranked by how many of the locator's words (3+ chars,
/// any case) their name shares as whole words, then by the locator's role.
/// Words come first: the wrong role with the right name is the usual miss
/// (a `combobox` taken for a `button`). Only the last `>>` part counts.
fn suggest<'a>(spec: &str, nodes: &'a [SnapshotNode]) -> Vec<&'a SnapshotNode> {
    let (last, role) = locator_tail(spec);
    let text = last
        .strip_prefix("text=")
        .or_else(|| {
            last.strip_prefix("role=")
                .map(|r| r.split_once(':').map_or(r, |(_, n)| n))
        })
        .or_else(|| last.strip_prefix("sel="))
        .unwrap_or(last)
        .to_lowercase();
    let words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .collect();
    let mut scored: Vec<((usize, bool), &SnapshotNode)> = nodes
        .iter()
        .filter_map(|n| {
            let name = n.name.to_lowercase();
            let name_words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).collect();
            let hits = words.iter().filter(|w| name_words.contains(w)).count();
            let same_role = role.as_deref() == Some(n.role.as_str());
            (hits > 0).then_some(((hits, same_role), n))
        })
        .collect();
    // Stable sort keeps reading order among equal scores.
    scored.sort_by_key(|a| std::cmp::Reverse(a.0));
    scored.into_iter().take(3).map(|(_, n)| n).collect()
}

/// Origin on one axis (viewport px) for scaling by `scale`, so the point at
/// `at` lands as near the middle of `len` as it can. Kept within the
/// viewport: any origin there keeps the scaled page over the whole frame.
fn zoom_origin(at: f64, len: f64, scale: f64) -> f64 {
    if scale <= 1.0 {
        return len / 2.0;
    }
    ((at * scale - len / 2.0) / (scale - 1.0)).clamp(0.0, len)
}

fn is_interesting_role(role: &str) -> bool {
    matches!(
        role,
        "button"
            | "link"
            | "textbox"
            | "searchbox"
            | "checkbox"
            | "radio"
            | "combobox"
            | "listbox"
            | "option"
            | "menuitem"
            | "menuitemcheckbox"
            | "menuitemradio"
            | "tab"
            | "switch"
            | "slider"
            | "spinbutton"
            | "heading"
            | "dialog"
            | "alert"
            | "alertdialog"
            | "status"
            | "img"
    )
}

fn collect_frames(tree: &JsonValue, out: &mut Vec<(String, String, String)>) {
    if let Some(frame) = tree.get("frame") {
        let id = frame
            .get("id")
            .and_then(|i| i.as_str())
            .unwrap_or("")
            .to_string();
        let url = frame
            .get("url")
            .and_then(|u| u.as_str())
            .unwrap_or("")
            .to_string();
        let name = frame
            .get("name")
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_string();
        if !id.is_empty() {
            out.push((id, url, name));
        }
    }

    if let Some(children) = tree.get("childFrames").and_then(|c| c.as_array()) {
        for child in children {
            collect_frames(child, out);
        }
    }
}

fn truncate_middle(s: &str, limit: usize) -> String {
    if s.chars().count() <= limit {
        return s.to_string();
    }
    let head: String = s.chars().take(limit / 2).collect();
    let tail: String = s
        .chars()
        .skip(s.chars().count().saturating_sub(limit / 2))
        .collect();
    format!("{head}…{tail}")
}

#[cfg(test)]
mod tests {
    use super::{hit_note, locator_parts, role_locator_name, sample_wait};

    #[test]
    fn locator_parts_split_like_the_page() {
        assert_eq!(
            locator_parts("role=dialog >> role=button:Go"),
            ["role=dialog", "role=button:Go"]
        );
        // `>>` without surrounding whitespace is part of a name.
        assert_eq!(locator_parts("role=button:A>>B"), ["role=button:A>>B"]);
        // Inside CSS quotes or brackets it is not a separator.
        assert_eq!(
            locator_parts(r#"sel=[aria-label="A >> B"]"#),
            [r#"sel=[aria-label="A >> B"]"#]
        );
        // An apostrophe in a plain `text=` value is not a quote.
        assert_eq!(
            locator_parts("text=Don't >> role=button"),
            ["text=Don't", "role=button"]
        );
    }

    #[test]
    fn role_locator_name_normalises_like_the_page() {
        let n = |s| role_locator_name(s);
        assert_eq!(
            n("role=Button:Publish"),
            Some(("button".into(), "publish".into()))
        );
        assert_eq!(
            n(r#"role=button:="Save   changes""#),
            Some(("button".into(), "save changes".into()))
        );
        assert_eq!(
            n("role=x >> role=button:A>>B"),
            Some(("button".into(), "a>>b".into()))
        );
        assert_eq!(n("role=button"), None);
        // An empty name queries nothing, so no note can print a field's value.
        assert_eq!(n("role=textbox:"), None);
        assert_eq!(n("text=Publish"), None);
    }

    #[test]
    fn hit_note_keeps_case_and_skips_equal_names() {
        assert_eq!(
            hit_note("button", "publish", "Show what Publishing holds").as_deref(),
            Some("button \"Show what Publishing holds\"")
        );
        assert_eq!(hit_note("button", "publish", "Publish"), None);
        assert_eq!(hit_note("textbox", "pass", ""), None);
    }

    #[test]
    fn sample_waits_sum_to_the_requested_duration() {
        let sum = |over, steps| {
            (1..=steps)
                .map(|i| sample_wait(over, steps, i))
                .sum::<u64>()
        };
        assert_eq!(sum(300, 500), 300);
        assert_eq!(sum(0, 500), 0);
        assert_eq!(sum(100, 3), 100);
        assert_eq!(sum(100, 2), 100);
        assert_eq!(sum(19, 20), 19);
        assert_eq!(sum(99, 20), 99);
        assert_eq!(sum(10, 1), 10);
        assert_eq!(sample_wait(300, 500, 1), 1);
        assert_eq!(sample_wait(300, 500, 300), 1);
        assert_eq!(sample_wait(300, 500, 301), 0);
    }

    #[test]
    fn zoom_origin_centres_the_target_without_leaving_the_frame() {
        // Centred target: scale about the centre.
        assert_eq!(zoom_origin(800.0, 1600.0, 2.0), 800.0);
        // Off-centre target that fits: it lands in the middle.
        let o = zoom_origin(600.0, 1600.0, 2.0);
        assert_eq!(o + (600.0 - o) * 2.0, 800.0);
        // #57: a side-panel target at x=1444 stays in frame at 1.6x.
        let o = zoom_origin(1444.0, 1600.0, 1.6);
        assert_eq!(o, 1600.0);
        let lands = o + (1444.0 - o) * 1.6;
        assert!((0.0..1600.0).contains(&lands), "{lands}");
    }

    #[test]
    fn suggest_ranks_by_shared_words() {
        let node = |r: &str, role: &str, name: &str| SnapshotNode {
            reference: r.into(),
            role: role.into(),
            name: name.into(),
            backend_node_id: 0,
        };
        let nodes = [
            node("e1", "link", "Home"),
            node("e2", "button", "Save draft"),
            node("e3", "button", "Save changes"),
        ];
        let refs = |spec| {
            suggest(spec, &nodes)
                .iter()
                .map(|n| n.reference.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(refs("role=button:Save changes now"), ["e3", "e2"]);
        // Same words, so the locator's role breaks the tie.
        assert_eq!(refs("role=link:save"), ["e2", "e3"]);
        // Whole words only: "all" is not a word of "Install".
        let install = [node("e6", "button", "Install")];
        assert!(suggest("role=button:Save all", &install).is_empty());
        let combo = [
            node("e4", "button", "Version"),
            node("e5", "combobox", "PRODUCT_VERSION: Not set"),
        ];
        let picks: Vec<_> = suggest("role=button:Preview with PRODUCT_VERSION", &combo)
            .iter()
            .map(|n| n.reference.clone())
            .collect();
        assert_eq!(picks, ["e5", "e4"]);
        assert_eq!(refs("dialog >> text=save"), ["e2", "e3"]);
        assert!(refs("#go").is_empty());
    }

    #[test]
    fn same_role_lists_nodes_when_no_word_is_shared() {
        let node = |r: &str, role: &str, name: &str| SnapshotNode {
            reference: r.into(),
            role: role.into(),
            name: name.into(),
            backend_node_id: 0,
        };
        let nodes = [
            node("e1", "link", "Home"),
            node("e2", "button", "Choose and order columns"),
            node("e3", "button", "Full width"),
        ];
        let spec = "role=button:Spalten auswählen und anordnen";
        assert!(suggest(spec, &nodes).is_empty());
        let refs: Vec<_> = same_role(spec, &nodes)
            .iter()
            .map(|n| n.reference.clone())
            .collect();
        assert_eq!(refs, ["e2", "e3"]);
        assert!(same_role("text=Spalten", &nodes).is_empty());
    }

    #[test]
    fn ax_reading_order_is_preorder_and_survives_bad_links() {
        let raw = r#"[
            {"nodeId":"b","parentId":"r","childIds":["d"]},
            {"nodeId":"r","childIds":["c","b"]},
            {"nodeId":"d","parentId":"b","childIds":["r"]},
            {"nodeId":"c","parentId":"r","childIds":["missing"]},
            {"nodeId":"orphan","parentId":"gone"}
        ]"#;
        let nodes = json::parse(raw).unwrap();
        let nodes = nodes.as_array().unwrap();
        let ids: Vec<&str> = ax_reading_order(nodes)
            .iter()
            .map(|n| n.get("nodeId").unwrap().as_str().unwrap())
            .collect();
        // Roots in list order: r, then orphan (its parent is not in the list).
        // Under r: c before b (childIds order), then d; the d->r cycle is cut.
        assert_eq!(ids, vec!["r", "c", "b", "d", "orphan"]);
    }

    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn handshake_rejects_oversized_headers_without_crlf_terminator() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut req = [0u8; 256];
            let _ = sock.read(&mut req);
            // Send 101 status line followed by >8192 bytes without \r\n\r\n
            let mut resp = b"HTTP/1.1 101 Switching Protocols\r\nX-Pad: ".to_vec();
            resp.resize(9000, b'a');
            let _ = sock.write_all(&resp);
        });

        let res = WebSocketClient::connect("127.0.0.1", port, "/devtools/page/1");
        assert!(res.is_err());
        let err = res.err().unwrap();
        assert!(
            err.contains("exceeded 8192 bytes"),
            "unexpected error: {err}"
        );
        server.join().unwrap();
    }

    #[test]
    fn read_text_replies_to_ping_with_capped_pong_and_returns_text_frame() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut req = [0u8; 512];
            let _ = sock.read(&mut req);
            sock.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
            )
            .unwrap();

            // Send a Ping frame with 130 bytes (16-bit length = 126)
            let ping_payload = vec![b'p'; 130];
            let mut ping_frame = vec![0x89, 126];
            ping_frame.extend_from_slice(&(130u16).to_be_bytes());
            ping_frame.extend_from_slice(&ping_payload);
            sock.write_all(&ping_frame).unwrap();

            // Read the client's Pong frame and verify header length matches payload bytes (125)
            let mut pong_hdr = [0u8; 2];
            sock.read_exact(&mut pong_hdr).unwrap();
            assert_eq!(pong_hdr[0], 0x8A);
            assert_eq!(pong_hdr[1] & 0x80, 0x80);
            let pong_len = (pong_hdr[1] & 0x7f) as usize;
            assert_eq!(pong_len, 125);
            let mut mask_and_body = vec![0u8; 4 + pong_len];
            sock.read_exact(&mut mask_and_body).unwrap();
            assert_eq!(&mask_and_body[4..], &vec![b'p'; 125][..]);

            // Now send a text frame "hello"
            let text_frame = [0x81, 5, b'h', b'e', b'l', b'l', b'o'];
            sock.write_all(&text_frame).unwrap();
        });

        let mut client = WebSocketClient::connect("127.0.0.1", port, "/devtools/page/1").unwrap();
        let msg = client.read_text().unwrap();
        assert_eq!(msg, "hello");
        server.join().unwrap();
    }

    #[test]
    fn read_text_rejects_oversized_64bit_frame_before_allocating() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut req = [0u8; 512];
            let _ = sock.read(&mut req);
            sock.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
            )
            .unwrap();

            // Send a header claiming 512 MiB payload
            let mut frame = vec![0x81, 127];
            frame.extend_from_slice(&((512u64 * 1024 * 1024).to_be_bytes()));
            sock.write_all(&frame).unwrap();
        });

        let mut client = WebSocketClient::connect("127.0.0.1", port, "/devtools/page/1").unwrap();
        let err = client.read_text().unwrap_err();
        assert!(err.contains("exceeds maximum allowed"), "got: {err}");
        server.join().unwrap();
    }
}
