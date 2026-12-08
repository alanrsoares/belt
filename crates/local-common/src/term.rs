//! Terminal-aware output helpers, ANSI styling, and TUI primitives.
//!
//! Colour auto-disables when the stream is not a TTY or when `NO_COLOR` is set,
//! so piping and redirection stay clean. Tools honour an explicit `--no-color`
//! flag by passing `force_off = true` to [`color_enabled_for`].

use std::io::{self, IsTerminal, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// Standard 7-color ANSI 24-bit RGB palette used across CLI tools.
pub const PALETTE: &[&str] = &[
    "\x1b[38;2;34;211;238m",  // Cyan
    "\x1b[38;2;244;114;182m", // Pink
    "\x1b[38;2;96;165;250m",  // Blue
    "\x1b[38;2;250;204;21m",  // Yellow
    "\x1b[38;2;74;222;128m",  // Green
    "\x1b[38;2;45;212;191m",  // Teal
    "\x1b[38;2;192;132;252m", // Purple
];

/// Braille animation spinner frames.
pub const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

static CACHED_COLS: AtomicUsize = AtomicUsize::new(0);
static CACHED_ROWS: AtomicUsize = AtomicUsize::new(0);

/// Whether `stream` (e.g. `&mut stdout()`) is an interactive terminal.
pub fn is_terminal(stream: &impl IsTerminal) -> bool {
    stream.is_terminal()
}

/// Pure colour decision, factored out so it can be unit-tested without a real
/// TTY: emit colour only when not force-disabled, not suppressed by `NO_COLOR`,
/// and the stream is a terminal.
pub fn color_decision(force_off: bool, no_color_set: bool, stream_is_tty: bool) -> bool {
    (!force_off) && (!no_color_set) && stream_is_tty
}

/// Whether colour should be emitted to `stream`.
///
/// Thin, env-aware wrapper over [`color_decision`]: reads `NO_COLOR` from the
/// environment and probes `stream` for TTY-ness.
pub fn color_enabled_for(stream: &impl IsTerminal, force_off: bool) -> bool {
    color_decision(
        force_off,
        std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()),
        stream.is_terminal(),
    )
}

/// `stty size` as `(rows, cols)`, read from the controlling terminal.
fn stty_size() -> Option<(usize, usize)> {
    #[cfg(unix)]
    {
        let mut cmd = std::process::Command::new("stty");
        cmd.arg("size");
        if let Ok(tty) = std::fs::File::open("/dev/tty") {
            cmd.stdin(tty);
        }
        let output = cmd.output().ok().filter(|o| o.status.success())?;
        let s = std::str::from_utf8(&output.stdout).ok()?;
        let mut parts = s.split_whitespace().map(|p| p.parse::<usize>().ok());
        match (parts.next()?, parts.next()?, parts.next()) {
            (Some(rows), Some(cols), None) if rows > 0 && cols > 0 => Some((rows, cols)),
            _ => None,
        }
    }
    #[cfg(not(unix))]
    {
        None
    }
}

fn env_size(var: &str) -> Option<usize> {
    std::env::var(var)
        .ok()?
        .parse::<usize>()
        .ok()
        .filter(|&n| n > 0)
}

fn query_terminal_columns() -> usize {
    env_size("COLUMNS")
        .or_else(|| stty_size().map(|(_, cols)| cols))
        .unwrap_or(80)
}

fn query_terminal_rows() -> usize {
    env_size("LINES")
        .or_else(|| stty_size().map(|(rows, _)| rows))
        .unwrap_or(24)
}

/// Get cached terminal height in rows (defaults to 24 if undetermined).
pub fn terminal_rows() -> usize {
    let rows = CACHED_ROWS.load(Ordering::Relaxed);
    if rows > 0 {
        rows
    } else {
        let queried = query_terminal_rows();
        CACHED_ROWS.store(queried, Ordering::Relaxed);
        queried
    }
}

/// Get cached terminal width in columns (defaults to 80 if undetermined).
pub fn terminal_columns() -> usize {
    let cols = CACHED_COLS.load(Ordering::Relaxed);
    if cols > 0 {
        cols
    } else {
        let queried = query_terminal_columns();
        CACHED_COLS.store(queried, Ordering::Relaxed);
        queried
    }
}

/// Strip ANSI escape sequences from a string to measure printable width.
///
/// Handles both CSI sequences (`ESC [ ... <final byte>`, e.g. SGR colour
/// codes) and OSC sequences (`ESC ] ... BEL` or `ESC ] ... ESC \`, e.g.
/// [`Colour::link`] hyperlinks) — the latter's payload (a URL) can't be
/// assumed free of the letters a naive scan would stop on.
pub fn strip_ansi(s: &str) -> String {
    #[derive(PartialEq)]
    enum State {
        Normal,
        Escape,
        Csi,
        Osc,
        OscEscape,
    }

    let mut out = String::with_capacity(s.len());
    let mut state = State::Normal;
    for c in s.chars() {
        state = match state {
            State::Normal if c == '\x1b' => State::Escape,
            State::Normal => {
                out.push(c);
                State::Normal
            }
            State::Escape => match c {
                '[' => State::Csi,
                ']' => State::Osc,
                _ => State::Normal, // unrecognized single-char escape
            },
            State::Csi if ('\x40'..='\x7e').contains(&c) => State::Normal,
            State::Csi => State::Csi,
            State::Osc if c == '\x07' => State::Normal,
            State::Osc if c == '\x1b' => State::OscEscape,
            State::OscEscape if c == '\\' => State::Normal,
            State::Osc | State::OscEscape => State::Osc,
        };
    }
    out
}

/// Measure visible character width of string after stripping ANSI codes.
pub fn visible_width(s: &str) -> usize {
    strip_ansi(s).chars().count()
}

/// Render a horizontal progress meter bar (`▰` filled, `▱` empty).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "ratio is clamped to 0..=1, so the product is in 0..=width"
)]
pub fn draw_meter(ratio: f64, width: usize, color: &str, reset: &str, gray: &str) -> String {
    let clamped = ratio.clamp(0.0, 1.0);
    let filled = ((clamped * (width as f64)).round() as usize).min(width);
    let empty = width.saturating_sub(filled);

    format!(
        "{}{}{}{}{}{}",
        color,
        "▰".repeat(filled),
        reset,
        gray,
        "▱".repeat(empty),
        reset
    )
}

/// Format duration into human-readable compact string (`120ms`, `1.45s`).
pub fn format_duration(d: Duration) -> String {
    let ms = d.as_millis();
    if ms < 1000 {
        format!("{ms}ms")
    } else {
        format!("{:.2}s", d.as_secs_f64())
    }
}

/// Format byte size into human-readable units (`B`, `KB`, `MB`, `GB`).
pub fn format_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;

    if bytes >= GB {
        format!("{:.2} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.0} KB", bytes as f64 / KB as f64)
    } else {
        format!("{bytes} B")
    }
}

/// RAII guard that hides cursor on creation and restores it on drop.
#[derive(Debug)]
pub struct CursorGuard {
    active: bool,
}

impl CursorGuard {
    pub fn new(active: bool) -> Self {
        if active {
            let mut out = io::stdout();
            let _ = write!(out, "\x1b[?25l");
            let _ = out.flush();
        }
        Self { active }
    }
}

impl Drop for CursorGuard {
    fn drop(&mut self) {
        if self.active {
            let mut out = io::stdout();
            let _ = write!(out, "\x1b[?25h");
            let _ = out.flush();
        }
    }
}

/// Wraps text with classic ANSI SGR codes, no-opping to plain text when
/// disabled. Each public method takes anything that can be [`AsRef`]-ed to a
/// string literal or `String`, so both `"ok"` and `format!(...)` work.
#[derive(Debug, Clone, Copy)]
pub struct Colour {
    enabled: bool,
}

impl Colour {
    /// Build a colour handle. `enabled == false` returns text unchanged.
    pub const fn new(enabled: bool) -> Self {
        Self { enabled }
    }

    fn wrap(&self, code: &str, text: &str) -> String {
        if !self.enabled {
            return text.to_string();
        }
        format!("\x1b[{code}m{text}\x1b[0m")
    }

    /// Bold text.
    pub fn bold(&self, text: impl AsRef<str>) -> String {
        self.wrap("1", text.as_ref())
    }

    /// Dim text.
    pub fn dim(&self, text: impl AsRef<str>) -> String {
        self.wrap("2", text.as_ref())
    }

    /// Gray text.
    pub fn gray(&self, text: impl AsRef<str>) -> String {
        self.wrap("90", text.as_ref())
    }

    /// Red text — typical for errors.
    pub fn red(&self, text: impl AsRef<str>) -> String {
        self.wrap("31", text.as_ref())
    }

    /// Green text — typical for success.
    pub fn green(&self, text: impl AsRef<str>) -> String {
        self.wrap("32", text.as_ref())
    }

    /// Yellow text — typical for warnings.
    pub fn yellow(&self, text: impl AsRef<str>) -> String {
        self.wrap("33", text.as_ref())
    }

    /// Cyan text — typical for emphasis / info.
    pub fn cyan(&self, text: impl AsRef<str>) -> String {
        self.wrap("36", text.as_ref())
    }

    /// OSC 8 terminal hyperlink: cmd/ctrl-click on supporting terminals
    /// (iTerm2, `WezTerm`, kitty, Ghostty, VS Code's integrated terminal, …)
    /// opens `url` directly. No-ops to plain `text` when disabled, so piping
    /// or a dumb terminal never sees raw escape codes.
    pub fn link(&self, text: impl AsRef<str>, url: impl AsRef<str>) -> String {
        let text = text.as_ref();
        if !self.enabled {
            return text.to_string();
        }
        format!("\x1b]8;;{}\x1b\\{text}\x1b]8;;\x1b\\", url.as_ref())
    }
}

/// Returns whether `path` begins with a Windows drive root (e.g. `C:\` or `D:/`).
///
/// Kept explicit so cross-platform unit tests running on Unix hosts can format
/// Windows paths without the host OS rejecting drive letters as relative.
fn has_windows_drive_prefix(path: &std::path::Path) -> bool {
    let s = path.to_string_lossy();
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

/// Build a `file://` URI for `path`, percent-encoding bytes that are unsafe
/// inside a URI (spaces, non-ASCII, …). Relative paths are resolved against
/// the current working directory; the target need not exist yet, so this is
/// safe to call before a file has been written.
pub fn file_uri(path: &std::path::Path) -> String {
    let abs = if path.is_absolute() || has_windows_drive_prefix(path) {
        path.to_path_buf()
    } else {
        std::env::current_dir().map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(path))
    };

    let path_str = abs.to_string_lossy();
    let mut uri = String::from("file://");
    if !path_str.starts_with('/') {
        uri.push('/');
    }

    for byte in path_str.bytes() {
        match byte {
            b'\\' => uri.push('/'),
            b':' => uri.push(':'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                uri.push(byte as char);
            }
            _ => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    uri
}

fn parse_bool_env(val: &str) -> Option<bool> {
    match val.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Pure `NerdFont` detection decision, factored out for unit testing.
///
/// Precedence:
/// 1. Explicit `BELT_NERDFONT` / `NERDFONT` override.
/// 2. Disabled when not a TTY, `TERM=dumb`, or `CI` is set.
/// 3. Enabled for terminals with built-in `NerdFont` symbol fallback (`WezTerm`,
///    `kitty`, `Ghostty`) or prompts that require `NerdFont` (`Oh My Posh`,
///    `Powerlevel9k/10k`).
pub fn nerdfont_decision(
    explicit_override: Option<bool>,
    stream_is_tty: bool,
    term: Option<&str>,
    ci: bool,
    term_program: Option<&str>,
    has_builtin_nf_env: bool,
) -> bool {
    if let Some(force) = explicit_override {
        return force;
    }
    if !stream_is_tty || ci || term == Some("dumb") {
        return false;
    }
    if has_builtin_nf_env {
        return true;
    }
    if matches!(
        term_program.map(str::to_ascii_lowercase).as_deref(),
        Some("wezterm" | "ghostty" | "kitty")
    ) {
        return true;
    }
    matches!(term, Some("xterm-kitty"))
}

/// Whether `NerdFont` PUA glyphs should be emitted to `stream`.
pub fn nerdfont_enabled_for(stream: &impl IsTerminal) -> bool {
    let explicit = std::env::var("BELT_NERDFONT")
        .ok()
        .and_then(|v| parse_bool_env(&v))
        .or_else(|| {
            std::env::var("NERDFONT")
                .ok()
                .and_then(|v| parse_bool_env(&v))
        });
    let term = std::env::var("TERM").ok();
    let ci = std::env::var_os("CI").is_some_and(|v| !v.is_empty());
    let term_program = std::env::var("TERM_PROGRAM").ok();
    let has_builtin_nf_env = [
        "WEZTERM_EXECUTABLE",
        "KITTY_WINDOW_ID",
        "GHOSTTY_RESOURCES_DIR",
        "POSH_THEME",
        "POWERLEVEL9K_MODE",
    ]
    .iter()
    .any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()));

    nerdfont_decision(
        explicit,
        stream.is_terminal(),
        term.as_deref(),
        ci,
        term_program.as_deref(),
        has_builtin_nf_env,
    )
}

/// Terminal glyph set that upgrades cleanly to `NerdFont` icons when available
/// and falls back to crisp standard Unicode everywhere else.
#[derive(Debug, Clone, Copy)]
pub struct Glyphs {
    pub nerdfont: bool,
}

impl Glyphs {
    pub const fn new(nerdfont: bool) -> Self {
        Self { nerdfont }
    }

    pub fn for_stream(stream: &impl IsTerminal) -> Self {
        Self::new(nerdfont_enabled_for(stream))
    }

    pub const fn ok(&self) -> &'static str {
        if self.nerdfont {
            "\u{f00c}" // nf-fa-check
        } else {
            "✓"
        }
    }

    pub const fn err(&self) -> &'static str {
        if self.nerdfont {
            "\u{f00d}" // nf-fa-times
        } else {
            "✕"
        }
    }

    pub const fn warn(&self) -> &'static str {
        if self.nerdfont {
            "\u{f071}" // nf-fa-warning
        } else {
            "⚠"
        }
    }

    pub const fn pending(&self) -> &'static str {
        if self.nerdfont {
            "\u{f017}" // nf-fa-clock_o
        } else {
            "◌"
        }
    }

    pub const fn cancel(&self) -> &'static str {
        if self.nerdfont {
            "\u{f05e}" // nf-fa-ban
        } else {
            "⊘"
        }
    }

    pub const fn timeout(&self) -> &'static str {
        if self.nerdfont {
            "\u{f254}" // nf-fa-hourglass_end
        } else {
            "⏱"
        }
    }

    pub const fn comment(&self) -> &'static str {
        if self.nerdfont {
            "\u{f075}" // nf-fa-comment
        } else {
            "💬"
        }
    }

    pub const fn pr_open(&self) -> &'static str {
        if self.nerdfont {
            "\u{f407}" // nf-oct-git_pull_request
        } else {
            "●"
        }
    }

    pub const fn pr_draft(&self) -> &'static str {
        if self.nerdfont {
            "\u{f407}" // nf-oct-git_pull_request
        } else {
            "◐"
        }
    }

    pub const fn pr_merged(&self) -> &'static str {
        if self.nerdfont {
            "\u{f419}" // nf-oct-git_merge
        } else {
            "◆"
        }
    }

    pub const fn pr_closed(&self) -> &'static str {
        if self.nerdfont {
            "\u{f4dc}" // nf-oct-git_pull_request_closed
        } else {
            "✕"
        }
    }

    pub const fn branch(&self) -> &'static str {
        if self.nerdfont {
            "\u{f418} " // nf-oct-git_branch
        } else {
            ""
        }
    }

    pub const fn commit(&self) -> &'static str {
        if self.nerdfont {
            "\u{f417}" // nf-oct-git_commit
        } else {
            "•"
        }
    }

    pub const fn file(&self) -> &'static str {
        if self.nerdfont {
            "\u{f15b} " // nf-fa-file
        } else {
            ""
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_colour_returns_text_verbatim() {
        let c = Colour::new(false);
        assert_eq!(c.red("err"), "err");
        assert_eq!(c.bold("txt"), "txt");
        assert!(!c.green("ok").contains('\x1b'));
        assert_eq!(c.cyan(String::from("hi")), "hi");
    }

    #[test]
    fn enabled_colour_wraps_with_sgr_reset() {
        let c = Colour::new(true);
        assert_eq!(c.red("err"), "\x1b[31merr\x1b[0m");
        assert_eq!(c.bold("txt"), "\x1b[1mtxt\x1b[0m");
        assert_eq!(c.cyan("hi"), "\x1b[36mhi\x1b[0m");
        assert_eq!(c.red(String::from("boom")), "\x1b[31mboom\x1b[0m");
    }

    #[test]
    fn color_decision_matrix() {
        assert!(!color_decision(true, false, true));
        assert!(!color_decision(false, true, true));
        assert!(!color_decision(false, false, false));
        assert!(color_decision(false, false, true));
    }

    #[test]
    fn test_duration_format() {
        assert_eq!(format_duration(Duration::from_millis(150)), "150ms");
        assert_eq!(format_duration(Duration::from_millis(1500)), "1.50s");
        assert_eq!(format_duration(Duration::from_millis(16280)), "16.28s");
    }

    #[test]
    fn test_strip_ansi() {
        let s = "\x1b[31mhello\x1b[0m world";
        assert_eq!(strip_ansi(s), "hello world");
        assert_eq!(visible_width(s), 11);
    }

    #[test]
    fn strip_ansi_handles_osc_hyperlinks() {
        // The URL payload deliberately contains letters (m, K, H, J, F) the
        // old naive CSI-only scanner would have mistaken for a terminator.
        let s = "\x1b]8;;file:///tmp/masterKHJFile.png\x1b\\click me\x1b]8;;\x1b\\ done";
        assert_eq!(strip_ansi(s), "click me done");
    }

    #[test]
    fn disabled_colour_link_returns_text_verbatim() {
        let c = Colour::new(false);
        assert_eq!(c.link("out.png", "file:///tmp/out.png"), "out.png");
    }

    #[test]
    fn enabled_colour_link_wraps_with_osc8() {
        let c = Colour::new(true);
        assert_eq!(
            c.link("out.png", "file:///tmp/out.png"),
            "\x1b]8;;file:///tmp/out.png\x1b\\out.png\x1b]8;;\x1b\\"
        );
    }

    // `/tmp/…` has no drive on Windows, so it is not absolute there; the
    // Windows form is covered by `file_uri_formats_windows_style_paths`.
    #[cfg(not(windows))]
    #[test]
    fn file_uri_resolves_absolute_paths_and_encodes_spaces() {
        assert_eq!(
            file_uri(std::path::Path::new("/tmp/my dir/out.png")),
            "file:///tmp/my%20dir/out.png"
        );
    }

    #[test]
    fn file_uri_resolves_relative_paths_against_cwd() {
        let cwd = std::env::current_dir().unwrap();
        let expected = format!("{}/out.png", file_uri(&cwd));
        assert_eq!(file_uri(std::path::Path::new("out.png")), expected);
    }

    #[test]
    fn file_uri_formats_windows_style_paths() {
        assert_eq!(
            file_uri(std::path::Path::new(r"C:\my dir\out.png")),
            "file:///C:/my%20dir/out.png"
        );
    }

    #[test]
    fn nerdfont_decision_matrix() {
        assert!(nerdfont_decision(
            Some(true),
            false,
            Some("dumb"),
            true,
            None,
            false
        ));
        assert!(!nerdfont_decision(
            Some(false),
            true,
            None,
            false,
            Some("WezTerm"),
            true
        ));
        assert!(!nerdfont_decision(
            None,
            false,
            None,
            false,
            Some("WezTerm"),
            true
        ));
        assert!(!nerdfont_decision(
            None,
            true,
            None,
            true,
            Some("WezTerm"),
            true
        ));
        assert!(!nerdfont_decision(
            None,
            true,
            Some("dumb"),
            false,
            Some("WezTerm"),
            true
        ));
        assert!(nerdfont_decision(
            None,
            true,
            None,
            false,
            Some("ghostty"),
            false
        ));
        assert!(nerdfont_decision(
            None,
            true,
            Some("xterm-kitty"),
            false,
            None,
            false
        ));
        assert!(nerdfont_decision(None, true, None, false, None, true));
        assert!(!nerdfont_decision(
            None,
            true,
            None,
            false,
            Some("Apple_Terminal"),
            false
        ));
    }

    #[test]
    fn glyphs_fallback_to_unicode_when_nerdfont_disabled() {
        let g = Glyphs::new(false);
        assert_eq!(g.ok(), "✓");
        assert_eq!(g.err(), "✕");
        assert_eq!(g.pr_open(), "●");
        assert_eq!(g.branch(), "");
    }

    #[test]
    fn draw_meter_renders_parallelogram_cells() {
        assert_eq!(draw_meter(0.0, 5, "", "", ""), "▱▱▱▱▱");
        assert_eq!(draw_meter(0.4, 5, "", "", ""), "▰▰▱▱▱");
        assert_eq!(draw_meter(1.0, 5, "", "", ""), "▰▰▰▰▰");
    }
}
