//! Browser process management, persistent sessions, and `DevTools` discovery.

use crate::cdp::{CdpSession, WebSocketClient};
use local_common::{
    json::{self, JsonValue},
    paths::tool_data_dir,
};
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

/// How long a launch may take to print its `DevTools` endpoint. A cold first
/// start on a CI runner has gone past 15s.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(30);

/// Exit status after `SIGINT`, `SIGTERM` or `SIGHUP`, as fanout's.
const EXIT_INTERRUPTED: i32 = 130;

/// How long a persistent profile gets to reach the disk before a kill.
const SAVE_GRACE: Duration = Duration::from_secs(5);

/// Name prefix of a temporary profile; `<pid>-<launch>-<nanos>` follows.
const TEMP_PROFILE: &str = "belt-webdriver-";

/// File that marks a profile as made by belt to be thrown away. The name alone
/// does not: `--user-data-dir` may name a folder to keep the same way.
const TEMP_MARKER: &str = "belt-temp-profile";

/// A browser this process started.
#[derive(Debug)]
struct Local {
    child: Child,
    user_data_dir: PathBuf,
    is_persistent: bool,
}

impl Local {
    /// End the browser, and remove its profile when that is temporary.
    fn close(&mut self, grace: Duration) {
        if self.is_persistent {
            local_common::process::terminate_gracefully(&mut self.child, grace);
        } else {
            local_common::process::kill_tree(&mut self.child);
            remove_profile(&self.user_data_dir);
        }
    }
}

/// Browsers this process has running, for [`close_on_signal`]. A launch holds
/// the lock from before the spawn, so a signal never misses a browser.
static LIVE: Mutex<Vec<Arc<Mutex<Local>>>> = Mutex::new(Vec::new());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// On `SIGINT`, `SIGTERM` or `SIGHUP`, close every browser this process
/// started and exit 130. A signal runs no `Drop`, and the browsers' own
/// process groups keep the terminal's signals from them. For the binary: a
/// program that embeds this crate has its own handling.
pub fn close_on_signal() {
    // Fails only if a handler is already installed, which keeps working.
    let _ = ctrlc::set_handler(|| {
        // Never unlocked: `Drop` waits here, so the main thread cannot exit
        // with another status first.
        let live = lock(&LIVE);
        for local in live.iter() {
            lock(local).close(SAVE_GRACE);
        }
        std::process::exit(EXIT_INTERRUPTED);
    });
}

/// Remove a temporary profile. Retried, because the browser's helpers can
/// still write there for a moment after it ends.
fn remove_profile(dir: &Path) {
    for _ in 0..40 {
        match fs::remove_dir_all(dir) {
            Err(e)
                if !matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
                ) =>
            {
                thread::sleep(Duration::from_millis(25));
            }
            _ => return,
        }
    }
}

/// The belt process that made the temporary profile `name`.
#[cfg(unix)]
fn profile_owner(name: &str) -> Option<u32> {
    let mut parts = name.strip_prefix(TEMP_PROFILE)?.split('-');
    let pid = parts.next()?.parse().ok()?;
    let rest: Vec<&str> = parts.collect();
    let numeric = |p: &&str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    (rest.len() == 2 && rest.iter().all(numeric)).then_some(pid)
}

/// The browser that runs on the profile `dir`, from `(pid, command line)`
/// rows. Its helpers carry the flag too, but also a `--type=`.
#[cfg(unix)]
fn browser_on(dir: &str, procs: &[(u32, String)]) -> Option<u32> {
    let flag = format!(" --user-data-dir={dir}");
    procs
        .iter()
        .find(|(_, cmd)| {
            !cmd.contains(" --type=")
                && cmd
                    .split_once(&flag)
                    .is_some_and(|(_, rest)| rest.is_empty() || rest.starts_with(' '))
        })
        .map(|(pid, _)| *pid)
}

/// End the browsers, and remove the temporary profiles, of belt processes that
/// are gone: `SIGKILL` and a crash leave both behind. A reused PID only
/// postpones this, since its profile then looks owned.
#[cfg(unix)]
fn sweep_orphans() {
    let own = std::process::id();
    let Ok(entries) = fs::read_dir(env::temp_dir()) else {
        return;
    };
    let profiles: Vec<(u32, PathBuf)> = entries
        .flatten()
        .filter_map(|e| Some((profile_owner(&e.file_name().to_string_lossy())?, e.path())))
        .filter(|(owner, _)| *owner != own)
        // Opened to write, so another user's profile does not count.
        .filter(|(_, dir)| {
            let marker = dir.join(TEMP_MARKER);
            fs::OpenOptions::new().append(true).open(marker).is_ok()
        })
        .collect();
    if profiles.is_empty() {
        return;
    }
    let Ok(ps) = Command::new("ps")
        .args(["-A", "-ww", "-o", "pid=", "-o", "args="])
        .output()
    else {
        return;
    };
    let procs: Vec<(u32, String)> = String::from_utf8_lossy(&ps.stdout)
        .lines()
        .filter_map(|l| {
            let (pid, cmd) = l.trim_start().split_once(' ')?;
            Some((pid.parse().ok()?, cmd.to_string()))
        })
        .collect();
    let running = |pid: u32| procs.iter().any(|(p, _)| *p == pid);
    // A `ps` that does not list this process cannot say that another is gone.
    if !running(own) {
        return;
    }
    for (_, dir) in profiles.iter().filter(|(owner, _)| !running(*owner)) {
        if let Some(pid) = browser_on(&dir.to_string_lossy(), &procs) {
            local_common::process::kill_group(pid);
            local_common::process::wait_group_gone(pid);
        }
        remove_profile(dir);
    }
}

#[derive(Debug)]
pub struct BrowserInstance {
    kind: Kind,
}

/// A browser belt launched and owns, or one it attached to with `--cdp`.
#[derive(Debug)]
enum Kind {
    Local(Arc<Mutex<Local>>),
    /// Never closed or killed: only the tab belt opened is closed.
    Remote {
        host: String,
        port: u16,
        query: String,
        opened_tab: Option<String>,
    },
}

/// Flags belt always passes. `--webgl` omits `--disable-gpu`.
fn base_args(headless: bool, webgl: bool) -> Vec<&'static str> {
    let mut args = Vec::new();
    if headless {
        args.push("--headless=new");
    }
    args.push("--remote-debugging-port=0");
    if !webgl {
        args.push("--disable-gpu");
    }
    args.extend([
        "--hide-scrollbars",
        "--mute-audio",
        "--no-first-run",
        "--no-default-browser-check",
    ]);
    args
}

/// A Chrome stderr line that means the GPU process died or was refused.
fn is_gpu_failure(line: &str) -> bool {
    line.contains("Exiting GPU process") || line.contains("gl_factory")
}

/// Keep a pre-DevTools stderr line for the launch error, and a GPU failure
/// for the later warning. A line is noted once; the post-DevTools reader
/// only sees what follows.
fn remember_launch_line(line: String, tail: &mut Vec<String>, notes: &mut Vec<String>) {
    if is_gpu_failure(&line) {
        notes.push(line.clone());
    }
    if tail.len() >= 10 {
        tail.remove(0);
    }
    tail.push(line);
}

impl BrowserInstance {
    pub fn launch(
        custom_browser: Option<&str>,
        headless: bool,
        user_data_dir: Option<PathBuf>,
        extra_args: &[String],
    ) -> Result<(Self, CdpSession), String> {
        Self::launch_with(custom_browser, headless, user_data_dir, extra_args, false)
    }

    pub fn launch_with(
        custom_browser: Option<&str>,
        headless: bool,
        user_data_dir: Option<PathBuf>,
        extra_args: &[String],
        webgl: bool,
    ) -> Result<(Self, CdpSession), String> {
        let browser_path = find_browser(custom_browser)?;

        #[cfg(unix)]
        {
            static SWEEP: std::sync::Once = std::sync::Once::new();
            SWEEP.call_once(sweep_orphans);
        }

        let mut live = lock(&LIVE);
        let (data_dir, is_persistent) = match user_data_dir {
            Some(dir) => {
                fs::create_dir_all(&dir).map_err(|e| {
                    format!("failed to create session directory {}: {e}", dir.display())
                })?;
                (dir, true)
            }
            None => {
                // The counter keeps concurrent launches in one process apart
                // where the clock is too coarse to.
                static LAUNCHES: AtomicUsize = AtomicUsize::new(0);
                let temp_dir = env::temp_dir().join(format!(
                    "{TEMP_PROFILE}{}-{}-{}",
                    std::process::id(),
                    LAUNCHES.fetch_add(1, Ordering::Relaxed),
                    SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_nanos())
                ));
                fs::create_dir_all(&temp_dir)
                    .and_then(|()| fs::write(temp_dir.join(TEMP_MARKER), ""))
                    .map_err(|e| format!("failed to create temp profile dir: {e}"))?;
                (temp_dir, false)
            }
        };

        let mut cmd = Command::new(&browser_path);
        for arg in base_args(headless, webgl) {
            cmd.arg(arg);
        }
        cmd.arg(format!("--user-data-dir={}", data_dir.display()));

        // Chrome's sandbox cannot start as root, and a container's default 64 MB
        // /dev/shm is too small for it — so a CI image needs both of these or the
        // browser dies before DevTools ever comes up.
        if running_as_root() {
            cmd.arg("--no-sandbox").arg("--disable-dev-shm-usage");
        }

        for arg in extra_args {
            cmd.arg(arg);
        }

        cmd.arg("about:blank")
            .stdout(Stdio::null())
            .stderr(Stdio::piped());

        // Chrome forks renderer/GPU helper subprocesses; put it in its own
        // process group so Drop can sweep away the whole tree, not just the
        // top-level process.
        local_common::process::own_process_group(&mut cmd);

        let mut child = cmd.spawn().map_err(|e| {
            format!(
                "failed to launch browser at {}: {e}",
                browser_path.display()
            )
        })?;

        let stderr = child.stderr.take();
        let local = Arc::new(Mutex::new(Local {
            child,
            user_data_dir: data_dir,
            is_persistent,
        }));
        live.push(Arc::clone(&local));
        drop(live);
        // From here a failed setup closes the browser by dropping this.
        let instance = Self {
            kind: Kind::Local(local),
        };

        let session = (|| -> Result<CdpSession, String> {
            let stderr = stderr.ok_or("failed to capture browser stderr")?;
            let (tx, rx) = mpsc::channel::<Result<String, String>>();
            // Shared, so a timeout can still say what the browser printed.
            let tail = Arc::new(Mutex::new(Vec::<String>::new()));
            let reader_tail = Arc::clone(&tail);
            let gpu_notes = Arc::new(Mutex::new(Vec::<String>::new()));
            let reader_notes = Arc::clone(&gpu_notes);

            // Read stderr in background to capture DevTools listening port,
            // then keep draining so the stderr pipe stays open for the child's lifetime.
            thread::spawn(move || {
                let reader = BufReader::new(stderr);
                let mut lines = reader.lines();
                let tail = reader_tail;
                let notes = reader_notes;
                let mut found = false;

                for line in lines.by_ref().map_while(Result::ok) {
                    if let Some(pos) = line.find("DevTools listening on ws://") {
                        let rest = &line[pos + "DevTools listening on ws://".len()..];
                        let _ = tx.send(Ok(rest.to_string()));
                        found = true;
                        break;
                    }
                    let mut tail = tail.lock().unwrap_or_else(PoisonError::into_inner);
                    let mut notes = notes.lock().unwrap_or_else(PoisonError::into_inner);
                    remember_launch_line(line, &mut tail, &mut notes);
                }

                if found {
                    for line in lines.map_while(Result::ok) {
                        if is_gpu_failure(&line) {
                            notes
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .push(line);
                        }
                    }
                } else {
                    let tail = tail.lock().unwrap_or_else(PoisonError::into_inner);
                    let detail = if tail.is_empty() {
                        "browser exited before DevTools endpoint was ready".to_string()
                    } else {
                        format!(
                            "browser exited before DevTools endpoint was ready: {}",
                            tail.join(" | ")
                        )
                    };
                    let _ = tx.send(Err(detail));
                }
            });

            let ws_endpoint = rx.recv_timeout(LAUNCH_TIMEOUT).map_err(|_| {
                let tail = tail.lock().unwrap_or_else(PoisonError::into_inner);
                let mut msg = format!(
                    "timed out after {}s waiting for browser DevTools endpoint",
                    LAUNCH_TIMEOUT.as_secs()
                );
                if !tail.is_empty() {
                    msg.push_str(&format!(": {}", tail.join(" | ")));
                }
                msg
            })??;

            // Format is e.g. "127.0.0.1:54321/devtools/browser/uuid"
            let parts: Vec<&str> = ws_endpoint.splitn(2, '/').collect();
            let addr = parts[0];
            let port: u16 = addr
                .split(':')
                .nth(1)
                .and_then(|p| p.parse().ok())
                .ok_or_else(|| format!("invalid DevTools address '{addr}'"))?;

            let page_ws_path = open_page(port)?;
            let ws_client = WebSocketClient::connect("127.0.0.1", port, &page_ws_path)?;
            let mut session = CdpSession::new(ws_client);
            session.watch_gpu(gpu_notes);
            session.enable_domains()?;
            Ok(session)
        })()?;
        Ok((instance, session))
    }
}

impl BrowserInstance {
    /// Drive a running browser at a `DevTools` endpoint (`--cdp`): a
    /// `ws://` or `http://` URL. A `/devtools/page/…` path drives that page;
    /// any other opens a new tab. The URL's `?query` (a token) is kept on
    /// every `DevTools` request.
    pub fn attach(url: &str) -> Result<(Self, CdpSession), String> {
        let (host, port, path, query) = parse_cdp_url(url)?;
        let (page, opened_tab) = if path.starts_with("/devtools/page/") {
            (path, None)
        } else {
            // Newer Chrome wants PUT, older GET.
            let new = format!("/json/new{query}");
            let target = http_request(&host, port, "PUT", &new)
                .ok()
                .and_then(|b| json::parse(&b).ok())
                .filter(|t| page_path(t).is_some())
                .or_else(|| {
                    let b = http_request(&host, port, "GET", &new).ok()?;
                    json::parse(&b).ok()
                })
                .ok_or_else(|| format!("--cdp: could not open a tab at {host}:{port}"))?;
            let page = page_path(&target)
                .ok_or_else(|| format!("--cdp: {host}:{port} did not return a page target"))?;
            let id = target
                .get("id")
                .and_then(JsonValue::as_str)
                .map(str::to_string);
            (page, id)
        };
        let mut instance = Self {
            kind: Kind::Remote {
                host: host.clone(),
                port,
                query: query.clone(),
                opened_tab,
            },
        };
        let connected = WebSocketClient::connect(&host, port, &format!("{page}{query}"))
            .map_err(|e| format!("--cdp: {e}"))
            .and_then(|ws| {
                let mut session = CdpSession::new(ws);
                session.enable_domains().map(|()| session)
            });
        match connected {
            Ok(session) => Ok((instance, session)),
            Err(e) => {
                instance.release();
                Err(e)
            }
        }
    }

    /// Close the tab `attach` opened, if any.
    fn release(&mut self) {
        if let Kind::Remote {
            host,
            port,
            query,
            opened_tab: tab @ Some(_),
        } = &mut self.kind
        {
            if let Some(id) = tab.take() {
                let _ = http_request(host, *port, "GET", &format!("/json/close/{id}{query}"));
            }
        }
    }

    /// Shut the browser down cleanly so a persistent profile survives.
    ///
    /// Chrome writes cookies and localStorage to disk on exit; killing it
    /// outright loses everything the run just authenticated. Ephemeral profiles
    /// are thrown away anyway, so they skip the wait. An attached browser is
    /// left running; only the tab belt opened is closed.
    pub fn shutdown(&mut self, session: &mut CdpSession) {
        match &mut self.kind {
            Kind::Remote { .. } => self.release(),
            Kind::Local(local) => {
                if !lock(local).is_persistent {
                    return;
                }
                let _ = session.close_browser();
                let deadline = Instant::now() + SAVE_GRACE;
                while matches!(lock(local).child.try_wait(), Ok(None)) && Instant::now() < deadline
                {
                    thread::sleep(Duration::from_millis(25));
                }
            }
        }
    }
}

impl Drop for BrowserInstance {
    fn drop(&mut self) {
        if let Kind::Local(local) = &self.kind {
            // Out of `LIVE` only once closed: a signal in between must wait
            // for this close, not exit past it.
            lock(local).close(Duration::ZERO);
            lock(&LIVE).retain(|l| !Arc::ptr_eq(l, local));
        }
    }
}

/// `(host, port, path, ?query)` of a `--cdp` URL. `wss://` is refused:
/// belt has no TLS.
fn parse_cdp_url(url: &str) -> Result<(String, u16, String, String), String> {
    let rest = url
        .strip_prefix("ws://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or_else(|| {
            if url.starts_with("wss://") || url.starts_with("https://") {
                format!("--cdp: '{url}' needs TLS, which belt does not speak; use ws://, through a local TLS proxy if need be")
            } else {
                format!("--cdp: '{url}' is not a ws:// or http:// DevTools URL")
            }
        })?;
    let (authority, tail) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let (path, query) = tail.split_at(tail.find('?').unwrap_or(tail.len()));
    let (host, port) = match authority.strip_prefix('[') {
        // `[v6]` or `[v6]:port`
        Some(v6) => v6
            .split_once(']')
            .map(|(h, p)| (h, p.strip_prefix(':')))
            .ok_or_else(|| format!("--cdp: bad IPv6 host in '{url}'"))?,
        None => match authority.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        },
    };
    let port = match port {
        Some(p) => p
            .parse()
            .map_err(|_| format!("--cdp: bad port in '{url}'"))?,
        None => 80,
    };
    if host.is_empty() {
        return Err(format!("--cdp: no host in '{url}'"));
    }
    Ok((host.to_string(), port, path.to_string(), query.to_string()))
}

/// Whether this process is root, which is the signature of a CI container.
///
/// Read from the owner of `/proc/self` rather than a `geteuid` binding, since
/// this crate carries no dependencies. Non-Linux systems have no `/proc` and
/// report `false` — where the sandbox flags are not needed anyway.
fn running_as_root() -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0)
    }
    #[cfg(not(unix))]
    {
        false
    }
}

pub fn resolve_session_path(session_name: &str) -> Result<PathBuf, String> {
    let sanitized: String = session_name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();

    if sanitized.is_empty() {
        return Err("session name cannot be empty".to_string());
    }

    let base = tool_data_dir("webdriver")
        .ok_or_else(|| "failed to resolve user data directory".to_string())?;

    Ok(base.join("sessions").join(sanitized))
}

/// A saved session profile, as `--list-sessions` shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    /// When a run last used the profile: the marker's mtime, else the newest
    /// file Chrome keeps at its top (profiles from before the marker existed).
    pub last_used: Option<SystemTime>,
    /// `scheme://host[:port]` of the last http(s) page a run left it on.
    pub origin: Option<String>,
    /// Chrome holds the profile right now (its `SingletonLock` is there).
    pub in_use: bool,
}

/// File a run writes in its session profile: the last origin it loaded. Its
/// mtime is the session's last use.
const SESSION_MARKER: &str = "belt-session";

/// Every saved session, most recently used first.
pub fn list_sessions() -> Result<Vec<SessionInfo>, String> {
    let base = tool_data_dir("webdriver")
        .ok_or_else(|| "failed to resolve user data directory".to_string())?;
    let sessions_dir = base.join("sessions");

    if !sessions_dir.exists() {
        return Ok(Vec::new());
    }

    let entries = fs::read_dir(&sessions_dir)
        .map_err(|e| format!("failed to read sessions directory: {e}"))?;
    let mut list: Vec<SessionInfo> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|ft| ft.is_dir()))
        .map(|e| session_info(e.file_name().to_string_lossy().to_string(), e.path()))
        .collect();
    sort_by_use(&mut list);
    Ok(list)
}

fn session_info(name: String, path: PathBuf) -> SessionInfo {
    let origin = fs::read_to_string(path.join(SESSION_MARKER))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    SessionInfo {
        size: dir_size(&path),
        last_used: last_used(&path),
        origin,
        in_use: fs::symlink_metadata(path.join("SingletonLock")).is_ok(),
        name,
        path,
    }
}

/// Newest first; a profile with no time at all goes last, then by name.
fn sort_by_use(list: &mut [SessionInfo]) {
    list.sort_by(|a, b| {
        b.last_used
            .cmp(&a.last_used)
            .then_with(|| a.name.cmp(&b.name))
    });
}

fn last_used(dir: &Path) -> Option<SystemTime> {
    let mtime = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
    if let Some(t) = mtime(&dir.join(SESSION_MARKER)) {
        return Some(t);
    }
    // Chrome rewrites these on every start.
    [
        dir.to_path_buf(),
        dir.join("Local State"),
        dir.join("Default"),
    ]
    .iter()
    .filter_map(|p| mtime(p))
    .max()
}

/// Record that a run used the session profile at `dir`: touch the marker,
/// and keep `origin` when the run ended on an http(s) page (else the last one).
pub fn mark_session_used(dir: &Path, origin: Option<&str>) {
    if !dir.is_dir() {
        return;
    }
    let path = dir.join(SESSION_MARKER);
    let keep = fs::read_to_string(&path).unwrap_or_default();
    let _ = fs::write(&path, origin.unwrap_or_else(|| keep.trim()));
}

/// Sessions last used before `cutoff`. One a browser holds is still listed,
/// with `in_use` set, so the caller can say why it stays.
pub fn stale_sessions(cutoff: SystemTime) -> Result<Vec<SessionInfo>, String> {
    Ok(list_sessions()?
        .into_iter()
        .filter(|s| s.last_used.is_some_and(|t| t < cutoff))
        .collect())
}

pub fn clear_session(session_name: &str) -> Result<PathBuf, String> {
    let path = resolve_session_path(session_name)?;
    if path.exists() {
        fs::remove_dir_all(&path)
            .map_err(|e| format!("failed to remove session directory {}: {e}", path.display()))?;
    }
    Ok(path)
}

fn dir_size(path: &Path) -> u64 {
    let mut total = 0;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                total += dir_size(&entry.path());
            } else if let Ok(meta) = entry.metadata() {
                total += meta.len();
            }
        }
    }
    total
}

pub(crate) fn http_request(
    host: &str,
    port: u16,
    method: &str,
    path: &str,
) -> Result<String, String> {
    let mut stream = TcpStream::connect((host, port))
        .map_err(|e| format!("failed to connect to {host}:{port}: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .map_err(|e| e.to_string())?;

    let req = format!(
        "{method} {path} HTTP/1.1\r\n\
         Host: {host}:{port}\r\n\
         Content-Length: 0\r\n\
         Connection: close\r\n\
         \r\n"
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| e.to_string())?;
    stream.flush().map_err(|e| e.to_string())?;

    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    let mut content_length: Option<usize> = None;

    // Read header
    while buf.len() < 8192 {
        if stream.read_exact(&mut byte).is_err() {
            break;
        }
        buf.push(byte[0]);
        if buf.ends_with(b"\r\n\r\n") {
            let header_str = String::from_utf8_lossy(&buf);
            for line in header_str.lines() {
                if let Some(val) = line.to_lowercase().strip_prefix("content-length:") {
                    if let Ok(len) = val.trim().parse::<usize>() {
                        content_length = Some(len);
                    }
                }
            }
            break;
        }
    }

    if !buf.ends_with(b"\r\n\r\n") {
        return Err("incomplete or oversized HTTP response headers".to_string());
    }

    // Read body
    let mut body = Vec::new();
    if let Some(len) = content_length {
        body.resize(len, 0);
        stream
            .read_exact(&mut body)
            .map_err(|e| format!("failed to read HTTP body of {len} bytes: {e}"))?;
    } else {
        let mut rest = Vec::new();
        let _ = stream.read_to_end(&mut rest);
        body.extend_from_slice(&rest);
    }

    String::from_utf8(body).map_err(|e| format!("invalid UTF-8 in response body: {e}"))
}

/// The page this run drives: Chrome's own startup `about:blank` tab when it
/// is listed, so a run starts with one tab and `tab 2` is the opener of a
/// popup, else a fresh one. A restored profile tab is never taken over.
fn open_page(port: u16) -> Result<String, String> {
    let start = Instant::now();
    let timeout = Duration::from_secs(5);
    // Chrome lists its startup tab within a few polls of DevTools coming up.
    let reuse_for = Duration::from_millis(500);

    while start.elapsed() < timeout {
        if let Some(path) = listed_page(port, true) {
            return Ok(path);
        }
        if start.elapsed() >= reuse_for {
            if let Some(path) = http_request("127.0.0.1", port, "PUT", "/json/new")
                .ok()
                .and_then(|body| json::parse(&body).ok())
                .and_then(|val| page_path(&val))
            {
                return Ok(path);
            }
        }
        thread::sleep(Duration::from_millis(50));
    }

    // Last resort: any page Chrome lists.
    if let Some(path) = listed_page(port, false) {
        return Ok(path);
    }

    Err("failed to obtain page target WebSocket URL from browser".to_string())
}

/// The `DevTools` path of a target, when it is a page.
fn page_path(target: &JsonValue) -> Option<String> {
    let ws = target.get("webSocketDebuggerUrl")?.as_str()?;
    ws.find("/devtools/page/").map(|pos| ws[pos..].to_string())
}

/// The first page Chrome lists, or with `blank` its startup `about:blank`.
fn listed_page(port: u16, blank: bool) -> Option<String> {
    let body = http_request("127.0.0.1", port, "GET", "/json/list").ok()?;
    let list = json::parse(&body).ok()?;
    list.as_array()?.iter().find_map(|t| {
        let page = t.get("type").and_then(JsonValue::as_str) == Some("page");
        let fits = !blank || t.get("url").and_then(JsonValue::as_str) == Some("about:blank");
        (page && fits).then(|| page_path(t)).flatten()
    })
}

/// For tests that drive a real browser: `Ok(true)` when one is installed,
/// `Ok(false)` (skip, with a note) when not. Under CI (`CI` set, as GitHub
/// Actions does) a missing browser is an `Err`: a skip there would turn
/// every browser test into a silent pass.
#[doc(hidden)]
pub fn test_browser_available() -> Result<bool, String> {
    let ci = env::var("CI").is_ok_and(|v| !v.is_empty() && v != "false");
    match find_browser(None) {
        Ok(_) => Ok(true),
        Err(e) if ci => Err(format!("CI needs a browser for this test: {e}")),
        Err(_) => {
            eprintln!("skipped: no Chromium-family browser found");
            Ok(false)
        }
    }
}

pub fn find_browser(custom: Option<&str>) -> Result<PathBuf, String> {
    if let Some(c) = custom {
        let p = PathBuf::from(c);
        if p.exists() {
            return Ok(p);
        }
        return Err(format!("specified browser binary does not exist: {c}"));
    }

    if let Ok(env_bin) = env::var("CHROME_BIN").or_else(|_| env::var("BROWSER_BIN")) {
        let p = PathBuf::from(env_bin);
        if p.exists() {
            return Ok(p);
        }
    }

    let candidates = [
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
        "/usr/bin/google-chrome",
        "/usr/bin/google-chrome-stable",
        "/usr/bin/brave-browser",
        "/usr/bin/microsoft-edge",
        "/usr/bin/microsoft-edge-stable",
        "/snap/bin/chromium",
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe",
        r"C:\Program Files (x86)\BraveSoftware\Brave-Browser\Application\brave.exe",
    ];

    for path in candidates {
        let p = Path::new(path);
        if p.exists() {
            return Ok(p.to_path_buf());
        }
    }

    for pf_var in &["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
        if let Ok(pf) = env::var(pf_var) {
            let pf_dir = PathBuf::from(pf);
            for rel in &[
                r"Google\Chrome\Application\chrome.exe",
                r"Microsoft\Edge\Application\msedge.exe",
                r"BraveSoftware\Brave-Browser\Application\brave.exe",
            ] {
                let full = pf_dir.join(rel);
                if full.exists() {
                    return Ok(full);
                }
            }
        }
    }

    if let Ok(local_app_data) = env::var("LOCALAPPDATA") {
        let local_app_data_dir = PathBuf::from(local_app_data);
        for rel in &[
            r"Google\Chrome\Application\chrome.exe",
            r"Microsoft\Edge\Application\msedge.exe",
            r"BraveSoftware\Brave-Browser\Application\brave.exe",
        ] {
            let full = local_app_data_dir.join(rel);
            if full.exists() {
                return Ok(full);
            }
        }
    }

    // Check PATH
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            for bin_name in &[
                "chromium",
                "chromium-browser",
                "google-chrome",
                "google-chrome-stable",
                "brave-browser",
                "microsoft-edge",
                "microsoft-edge-stable",
                "chrome",
                "msedge",
                "brave",
            ] {
                let full = dir.join(bin_name);
                if full.is_file() {
                    return Ok(full);
                }
                let full_exe = dir.join(format!("{bin_name}.exe"));
                if full_exe.is_file() {
                    return Ok(full_exe);
                }
            }
        }
    }

    Err(
        "no Chromium-based browser found. Install Chromium, Google Chrome, Edge, or Brave, or set CHROME_BIN."
            .to_string(),
    )
}

#[cfg(test)]
mod launch_flags {
    use super::{base_args, is_gpu_failure, remember_launch_line};

    #[test]
    fn webgl_omits_disable_gpu() {
        assert!(base_args(true, false).contains(&"--disable-gpu"));
        let on = base_args(true, true);
        assert!(!on.contains(&"--disable-gpu"));
        assert!(on.contains(&"--headless=new"));
        assert!(!base_args(false, true).contains(&"--headless=new"));
    }

    #[test]
    fn gpu_failure_lines_are_the_process_exit_and_gl_factory() {
        assert!(is_gpu_failure(
            "ERROR:ui/gl/init/gl_factory.cc:110] Requested GL implementation"
        ));
        assert!(is_gpu_failure(
            "Exiting GPU process due to errors during initialization"
        ));
        assert!(!is_gpu_failure("DevTools listening on ws://127.0.0.1:9"));
    }

    #[test]
    fn a_gpu_line_before_devtools_is_kept_once() {
        let mut tail = Vec::new();
        let mut notes = Vec::new();
        remember_launch_line("ERROR gl_factory refused".into(), &mut tail, &mut notes);
        remember_launch_line("ordinary".into(), &mut tail, &mut notes);
        assert_eq!(notes, vec!["ERROR gl_factory refused".to_string()]);
        assert_eq!(tail.len(), 2);
        for _ in 0..12 {
            remember_launch_line("more".into(), &mut tail, &mut notes);
        }
        assert_eq!(tail.len(), 10);
        assert_eq!(notes.len(), 1);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn parse_cdp_url_splits_host_port_path_and_query() {
        let p = |u: &str| parse_cdp_url(u);
        assert_eq!(
            p("ws://10.0.0.5:9222/devtools/browser/abc?token=x").unwrap(),
            (
                "10.0.0.5".into(),
                9222,
                "/devtools/browser/abc".into(),
                "?token=x".into()
            )
        );
        assert_eq!(
            p("ws://chrome:3000?token=t").unwrap(),
            ("chrome".into(), 3000, String::new(), "?token=t".into())
        );
        assert_eq!(
            p("http://[::1]:9222/devtools/page/1").unwrap(),
            ("::1".into(), 9222, "/devtools/page/1".into(), String::new())
        );
        assert_eq!(p("ws://[::1]/").unwrap().1, 80);
        assert!(p("wss://host/").unwrap_err().contains("needs TLS"));
        assert!(p("ws://host:nope/").unwrap_err().contains("bad port"));
        assert!(p("localhost:9222").is_err());
        assert!(p("ws://:9222/").is_err());
    }
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn profile_owner_reads_only_belts_own_names() {
        assert_eq!(profile_owner("belt-webdriver-42-0-1796779873401"), Some(42));
        for other in [
            "belt-webdriver-42",
            "belt-webdriver-x-0-1",
            "belt-webdriver-42-0-notes",
            "belt-webdriver-42-0-1-2",
            "webdriver-42-0-1",
        ] {
            assert_eq!(profile_owner(other), None, "{other}");
        }
    }

    #[test]
    fn browser_on_skips_helpers_and_longer_paths() {
        let rows = [
            (1, "chrome --type=gpu-process --user-data-dir=/t/p-1 --x"),
            (2, "chrome --user-data-dir=/t/p-12 about:blank"),
            (4, "worker --label=--user-data-dir=/t/p-1 next"),
            (
                3,
                "chrome --headless=new --user-data-dir=/t/p-1 about:blank",
            ),
        ]
        .map(|(pid, cmd)| (pid, cmd.to_string()));
        assert_eq!(browser_on("/t/p-1", &rows), Some(3));
        assert_eq!(browser_on("/t/p", &rows), None);
    }

    #[test]
    fn launch_failure_reaps_the_browser_process() {
        let tmp = env::temp_dir().join(format!("webdriver-launch-cleanup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let pid_file = tmp.join("browser.pid");
        let browser = tmp.join("fake-browser");
        fs::write(
            &browser,
            format!(
                "#!/bin/sh\necho $$ > '{}'\necho 'DevTools listening on ws://invalid' >&2\nsleep 30\n",
                pid_file.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&browser, fs::Permissions::from_mode(0o755)).unwrap();

        let result = BrowserInstance::launch(Some(browser.to_str().unwrap()), true, None, &[]);
        assert!(result.is_err());

        let pid = fs::read_to_string(&pid_file).unwrap();
        let status = Command::new("kill")
            .args(["-0", pid.trim()])
            .status()
            .unwrap();
        assert!(!status.success(), "failed launch left its browser running");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn dir_size_skips_symlinks_and_avoids_loops() {
        let tmp = env::temp_dir().join(format!("webdriver-dir-size-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let sub = tmp.join("Default");
        fs::create_dir_all(&sub).unwrap();

        fs::write(sub.join("Preferences"), b"1234567890").unwrap();
        // Self-referential directory symlink loop + dangling SingletonLock symlink
        symlink(&tmp, sub.join("loop")).unwrap();
        symlink("hostname-99999", tmp.join("SingletonLock")).unwrap();

        assert_eq!(dir_size(&tmp), 10);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn the_marker_keeps_the_last_origin_and_dates_the_session() {
        let tmp = env::temp_dir().join(format!("webdriver-marker-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        // No profile yet: nothing is created.
        mark_session_used(&tmp, Some("http://a.test"));
        assert!(!tmp.exists());

        fs::create_dir_all(&tmp).unwrap();
        let info = session_info("app".into(), tmp.clone());
        assert_eq!(info.origin, None);
        assert!(info.last_used.is_some(), "falls back to the folder's mtime");

        mark_session_used(&tmp, Some("http://localhost:3000"));
        // A run that ends on about:blank keeps the origin it had.
        mark_session_used(&tmp, None);
        let info = session_info("app".into(), tmp.clone());
        assert_eq!(info.origin.as_deref(), Some("http://localhost:3000"));
        assert_eq!(
            info.last_used,
            fs::metadata(tmp.join(SESSION_MARKER))
                .and_then(|m| m.modified())
                .ok()
        );
        assert!(!info.in_use);
        symlink("host-1", tmp.join("SingletonLock")).unwrap();
        assert!(session_info("app".into(), tmp.clone()).in_use);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn sessions_sort_newest_first() {
        let at = |s: u64| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(s));
        let info = |name: &str, last_used| SessionInfo {
            name: name.into(),
            path: PathBuf::new(),
            size: 0,
            last_used,
            origin: None,
            in_use: false,
        };
        let mut list = vec![
            info("old", at(1)),
            info("none", None),
            info("new", at(9)),
            info("b", at(1)),
        ];
        sort_by_use(&mut list);
        let names: Vec<_> = list.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["new", "b", "old", "none"]);
    }
}
