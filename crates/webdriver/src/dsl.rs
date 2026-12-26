//! DSL grammar and step representation for browser automation.

use crate::network::{Mock, MockAction, MockBody};
use std::path::{Path, PathBuf};

/// A `storage` step.
#[derive(Debug, Clone, PartialEq)]
pub enum StorageOp {
    Set {
        key: String,
        value: String,
    },
    /// Every key, or those that start with `prefix`.
    Clear {
        prefix: Option<String>,
    },
}

/// A `cookie` step.
#[derive(Debug, Clone, PartialEq)]
pub enum CookieOp {
    /// For `url`, or the current page's when `None`.
    Set {
        name: String,
        value: String,
        url: Option<String>,
    },
    /// Every cookie in the browser.
    Clear,
}

/// A `header` step.
#[derive(Debug, Clone, PartialEq)]
pub enum HeaderOp {
    Set { name: String, value: String },
    Clear,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Goto(String),
    Viewport(Viewport),
    WaitFor {
        selector: String,
        timeout_ms: u64,
    },
    Wait {
        duration_ms: u64,
    },
    Click {
        selector: String,
    },
    Type {
        selector: String,
        text: String,
        clear: bool,
    },
    /// Like `Type`, but the text is the value of environment variable `var`,
    /// so a secret never appears in the script, the argument list or the echo.
    TypeEnv {
        selector: String,
        var: String,
        clear: bool,
    },
    Eval {
        expr: String,
    },
    Screenshot {
        path: String,
        full_page: bool,
        selector: Option<String>,
    },
    /// Pictures from disk drawn on one PNG, each under its name.
    Sheet {
        path: String,
        files: Vec<String>,
    },
    Pdf {
        path: String,
    },
    Html {
        path: Option<String>,
    },
    Reload {
        timeout_ms: u64,
    },
    WaitForUrl {
        substring: String,
        timeout_ms: u64,
    },
    WaitForHydration {
        quiet_ms: u64,
        timeout_ms: u64,
    },
    WaitForNetworkIdle {
        quiet_ms: u64,
        timeout_ms: u64,
    },
    Press {
        chord: String,
    },
    Hover {
        selector: String,
    },
    /// Left button down. A locator is the element's centre.
    MouseDown {
        at: Point,
    },
    /// Move to viewport coordinates. `steps` includes the destination.
    MouseMove {
        x: f64,
        y: f64,
        steps: u32,
        over_ms: u64,
    },
    /// Release the left button at the last position.
    MouseUp,
    /// Press, move, release.
    Drag {
        from: Point,
        to: Point,
        steps: u32,
        over_ms: u64,
    },
    /// One or more files set on one file input in a single change.
    Upload {
        selector: String,
        paths: Vec<String>,
    },
    Url,
    Title,
    A11y,
    Dialog {
        accept: bool,
        text: Option<String>,
    },
    Find {
        query: String,
    },
    Text {
        selector: Option<String>,
    },
    /// The readable content as Markdown, with the title and URL.
    Markdown {
        selector: Option<String>,
    },
    Snapshot {
        all: bool,
    },
    Frame {
        target: Option<String>,
    },
    Console {
        mode: ConsoleMode,
    },
    /// Start a screencast to `path`, or stop it when `None`.
    /// `crf` is the libx264 quality for an mp4 or mov. `music` loops quietly
    /// under the narration.
    Record {
        path: Option<String>,
        crf: Option<u8>,
        music: Option<String>,
    },
    /// Play the video from here at `factor` times real speed.
    RecordSpeed {
        factor: f64,
    },
    /// Leave the video out until the next record step.
    RecordDrop,
    /// `record <path> takes`: record each scene that starts with a `goto`
    /// or `reload` as its own cached take, then join them.
    RecordTakes {
        path: String,
        crf: Option<u8>,
        music: Option<String>,
    },
    /// In a take, run before it records and never in the video, e.g. seed
    /// the data it shows. Elsewhere, just the step.
    Setup(Box<Step>),
    /// Run `then` only if `selector` is visible now (`visible`), or only if it
    /// is not. Checked once, without waiting.
    If {
        selector: String,
        visible: bool,
        then: Box<Step>,
    },
    /// Overlay caption; `duration_ms == 0` keeps it until the next caption.
    /// `hold` (from `auto`) makes a recording wait `duration_ms` at 1x.
    /// `top` places it at the top; otherwise the bottom.
    Caption {
        text: String,
        duration_ms: u64,
        hold: bool,
        top: bool,
        /// What the voice reads instead of `text` (`--say`).
        say: Option<String>,
    },
    /// Ring an element for `duration_ms`; a recording waits that long at 1x.
    Highlight {
        selector: String,
        duration_ms: u64,
        timeout_ms: u64,
    },
    /// Ease `selector` to the centre of the viewport.
    Scroll {
        selector: String,
        over_ms: u64,
        timeout_ms: u64,
    },
    /// Ease a zoom onto `selector`. `scale` is 1 to 4.
    Zoom {
        selector: String,
        scale: f64,
        over_ms: u64,
        timeout_ms: u64,
    },
    /// Ease the page back to scale 1.
    ZoomOut {
        over_ms: u64,
    },
    /// Arm a scene entrance. The next `goto` or `reload` plays it; any other
    /// step plays it on the current page.
    Scene {
        title: String,
        entrance: Entrance,
        edge: Edge,
        over_ms: u64,
    },
    /// Wait until the element's visible text contains `text`.
    ExpectText {
        selector: String,
        text: String,
        timeout_ms: u64,
    },
    /// Wait until the element's attribute `name` equals `value`.
    ExpectAttr {
        selector: String,
        name: String,
        value: String,
        timeout_ms: u64,
    },
    /// Wait until exactly `count` elements match and are visible.
    ExpectCount {
        selector: String,
        count: usize,
        timeout_ms: u64,
    },
    /// Pick an option of a native `<select>` by its label or value.
    Select {
        selector: String,
        option: String,
    },
    /// Click a checkbox or radio (or its label) until it is `on`.
    Check {
        selector: String,
        on: bool,
    },
    Emulate(Emulation),
    /// `localStorage` change for the next `goto` or `reload`, before the
    /// page's own scripts run.
    Storage(StorageOp),
    /// Set or clear cookies now, in the browser's cookie jar.
    Cookie(CookieOp),
    /// Extra request headers for every later request, in this and later tabs.
    Header(HeaderOp),
    /// Run the JavaScript in `path` in every new document from the next
    /// `goto` or `reload` on, as `--init-script` does.
    InitScript {
        path: String,
    },
    /// List the open tabs.
    Tabs,
    /// Drive tab number `pick`, or the first whose URL or title contains it.
    Tab {
        pick: String,
        timeout_ms: u64,
    },
    /// Print the request log, or the requests whose URL contains `filter`.
    Requests {
        filter: Option<String>,
    },
    /// Write the request log as HAR to `path`.
    Har {
        path: String,
    },
    /// Answer matching requests with a canned response; `None` clears all.
    Mock(Option<Mock>),
    Close,
}

/// What an armed scene does when a step comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SceneCue {
    /// The step loads a page: the scene plays across the load.
    Load,
    /// The step shows nothing on the page: the scene keeps waiting.
    Unseen,
    /// Any other step: the scene plays on this page, before the step.
    Here,
}

impl Step {
    /// A `record` step, held or not: it needs a browser belt launched.
    pub fn is_record(&self) -> bool {
        matches!(
            self.held_or_self(),
            Step::Record { .. } | Step::RecordTakes { .. }
        )
    }

    /// The step that `if`, `unless` or `setup` holds, else the step itself.
    pub(crate) fn held_or_self(&self) -> &Step {
        match self {
            Step::If { then, .. } => then.held_or_self(),
            Step::Setup(step) => step.held_or_self(),
            _ => self,
        }
    }

    /// The one rule for scenes: a live run and `record … takes` both ask it,
    /// so they cannot disagree on where a scene plays. Only `setup` differs:
    /// takes run it before they record, a live run then asks the held step.
    pub(crate) fn scene_cue(&self) -> SceneCue {
        match self {
            Step::Goto(_) | Step::Reload { .. } => SceneCue::Load,
            Step::Setup(_)
            | Step::Storage(_)
            | Step::Cookie(_)
            | Step::Header(_)
            | Step::InitScript { .. }
            | Step::Mock(_) => SceneCue::Unseen,
            _ => SceneCue::Here,
        }
    }

    /// The verb that wrote this step.
    pub fn verb(&self) -> &'static str {
        match self {
            Step::Goto(_) => "goto",
            Step::Viewport(_) => "viewport",
            Step::WaitFor { .. } => "wait-for",
            Step::WaitForUrl { .. } => "wait-for-url",
            Step::WaitForHydration { .. } => "wait-for-hydration",
            Step::WaitForNetworkIdle { .. } => "wait-for-network-idle",
            Step::Wait { .. } => "wait",
            Step::Record { .. }
            | Step::RecordTakes { .. }
            | Step::RecordSpeed { .. }
            | Step::RecordDrop => "record",
            Step::Setup(_) => "setup",
            Step::If { visible: true, .. } => "if",
            Step::If { .. } => "unless",
            Step::Caption { .. } => "caption",
            Step::Highlight { .. } => "highlight",
            Step::Scroll { .. } => "scroll",
            Step::Zoom { .. } | Step::ZoomOut { .. } => "zoom",
            Step::Scene { .. } => "scene",
            Step::Reload { .. } => "reload",
            Step::Click { .. } => "click",
            Step::Hover { .. } => "hover",
            Step::MouseDown { .. } => "mouse-down",
            Step::MouseMove { .. } => "mouse-move",
            Step::MouseUp => "mouse-up",
            Step::Drag { .. } => "drag",
            Step::Upload { .. } => "upload",
            Step::Press { .. } => "press",
            Step::Type { clear: true, .. } => "fill",
            Step::Type { .. } => "type",
            Step::TypeEnv { clear: true, .. } => "fill-env",
            Step::TypeEnv { .. } => "type-env",
            Step::Eval { .. } => "eval",
            Step::Snapshot { .. } => "snapshot",
            Step::Frame { .. } => "frame",
            Step::Url => "url",
            Step::Title => "title",
            Step::A11y => "a11y",
            Step::Dialog { .. } => "dialog",
            Step::Find { .. } => "find",
            Step::Text { .. } => "text",
            Step::Markdown { .. } => "markdown",
            Step::Console { .. } => "console",
            Step::Screenshot { .. } => "screenshot",
            Step::Sheet { .. } => "sheet",
            Step::Pdf { .. } => "pdf",
            Step::Html { .. } => "html",
            Step::ExpectText { .. } => "expect-text",
            Step::ExpectAttr { .. } => "expect-attr",
            Step::ExpectCount { .. } => "expect-count",
            Step::Select { .. } => "select",
            Step::Check { on: true, .. } => "check",
            Step::Check { .. } => "uncheck",
            Step::Emulate(_) => "emulate",
            Step::Storage(_) => "storage",
            Step::Cookie(_) => "cookie",
            Step::Header(_) => "header",
            Step::InitScript { .. } => "init-script",
            Step::Tabs => "tabs",
            Step::Tab { .. } => "tab",
            Step::Requests { .. } => "requests",
            Step::Har { .. } => "har",
            Step::Mock(_) => "mock",
            Step::Close => "close",
        }
    }
}

/// The page's size in CSS pixels, and how many device pixels one of them has.
/// It reads and prints as `800x600`, or `800x600@2` when the ratio is not 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
    pub dpr: f64,
}

impl Viewport {
    /// A pixel ratio Chrome takes as written: above 0, and at most 10.
    fn parse_dpr(raw: &str) -> Option<f64> {
        raw.parse().ok().filter(|n| *n > 0.0 && *n <= 10.0)
    }
}

impl std::fmt::Display for Viewport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}", self.width, self.height)?;
        if (self.dpr - 1.0).abs() > f64::EPSILON {
            write!(f, "@{}", self.dpr)?;
        }
        Ok(())
    }
}

impl std::str::FromStr for Viewport {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let parse = || {
            let (size, dpr) = s.split_once('@').unwrap_or((s, "1"));
            let (width, height) = size.split_once('x')?;
            Some(Self {
                width: width.parse().ok()?,
                height: height.parse().ok()?,
                dpr: Self::parse_dpr(dpr)?,
            })
        };
        parse().ok_or_else(|| format!("invalid viewport '{s}'"))
    }
}

/// Browser state that `emulate` overrides for the rest of the run.
#[derive(Debug, Clone, PartialEq)]
pub enum Emulation {
    /// A CSS media feature, e.g. `prefers-color-scheme: dark`.
    Media {
        feature: String,
        value: String,
    },
    UserAgent(String),
    Geolocation {
        latitude: f64,
        longitude: f64,
    },
    Touch(bool),
}

/// How a scene enters. `Fade` is the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entrance {
    Cut,
    Fade,
    Dissolve,
    Wipe,
    Slide,
    Card,
}

/// Which way a `wipe` or `slide` leaves. `Left` is the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Up,
    Down,
}

/// Where a pointer verb aims: an element's centre, or viewport coordinates.
#[derive(Debug, Clone, PartialEq)]
pub enum Point {
    Locator(String),
    At { x: f64, y: f64 },
}

/// What `console` should print.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleMode {
    /// Errors and warnings only, stacks truncated, repeats collapsed.
    Errors,
    /// Every buffered entry, untruncated and uncollapsed.
    Full,
    /// Drop the buffer.
    Clear,
}

/// How long `highlight` shows its ring when no duration is given.
const HIGHLIGHT_MS: u64 = 1_000;
/// Default length of a scroll or zoom.
const CAMERA_OVER_MS: u64 = 600;
/// Default length of a scene entrance.
const SCENE_OVER_MS: u64 = 500;
/// `zoom` scale when none is given.
const ZOOM_SCALE: f64 = 2.0;

/// Time to read `text` aloud-ish: ~200 words a minute, at least 1.5s.
pub fn reading_ms(text: &str) -> u64 {
    (text.split_whitespace().count() as u64 * 300).max(1_500)
}

/// Parse a duration string like "60s", "500ms", "2m", "10".
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "`as` saturates: a negative or NaN duration becomes 0, a huge one u64::MAX"
)]
pub fn parse_duration_ms(s: &str) -> Result<u64, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("empty duration string".to_string());
    }

    if let Some(ms_str) = s.strip_suffix("ms") {
        ms_str
            .parse::<u64>()
            .map_err(|e| format!("invalid millisecond duration '{s}': {e}"))
    } else if let Some(s_str) = s.strip_suffix('s') {
        let secs = s_str
            .parse::<f64>()
            .map_err(|e| format!("invalid second duration '{s}': {e}"))?;
        Ok((secs * 1000.0).round() as u64)
    } else if let Some(h_str) = s.strip_suffix('h') {
        let hours = h_str
            .parse::<f64>()
            .map_err(|e| format!("invalid hour duration '{s}': {e}"))?;
        Ok((hours * 3_600_000.0).round() as u64)
    } else if let Some(d_str) = s.strip_suffix('d') {
        let days = d_str
            .parse::<f64>()
            .map_err(|e| format!("invalid day duration '{s}': {e}"))?;
        Ok((days * 86_400_000.0).round() as u64)
    } else if let Some(m_str) = s.strip_suffix('m') {
        let mins = m_str
            .parse::<f64>()
            .map_err(|e| format!("invalid minute duration '{s}': {e}"))?;
        Ok((mins * 60_000.0).round() as u64)
    } else {
        // Default bare numbers to seconds
        let secs = s
            .parse::<f64>()
            .map_err(|e| format!("invalid duration '{s}': {e}"))?;
        Ok((secs * 1000.0).round() as u64)
    }
}

/// Values for a script template's placeholders, from `--var name=value`. A name given more than
/// once holds a list.
pub type Vars = std::collections::BTreeMap<String, Vec<String>>;

/// Parse a multi-line script string into DSL steps.
pub fn parse_script(script: &str, default_timeout_ms: u64) -> Result<Vec<Step>, String> {
    parse_lines(script, default_timeout_ms, None, None)
}

/// Parse a script template: `{{name}}` takes the one value of `name` inside any token, and a
/// whole token `{{name...}}` becomes one token per value. Placeholders are filled after each line
/// is split into tokens, so a value with spaces or quotes stays in its token and cannot add a
/// step. A placeholder with no value, or a value nothing uses, is an error, never a blank.
/// Braces, not `${name}`: an `eval`'s JavaScript template literals use `${…}` themselves.
pub fn parse_template(
    script: &str,
    default_timeout_ms: u64,
    vars: &Vars,
) -> Result<Vec<Step>, String> {
    let mut used = std::collections::BTreeSet::new();
    let steps = parse_lines(script, default_timeout_ms, Some((vars, &mut used)), None)?;
    if let Some(unused) = vars.keys().find(|name| !used.contains(name.as_str())) {
        return Err(format!("--var '{unused}' is not used by the script"));
    }
    Ok(steps)
}

/// Parse the script file at `path`, filled from `vars` as `parse_template` does when any are
/// given. A line `include <file> [name=value ...]` splices in another script's steps, read from
/// the including file's directory and filled from its own pairs by the same rules.
pub fn parse_file(path: &Path, default_timeout_ms: u64, vars: &Vars) -> Result<Vec<Step>, String> {
    parse_file_in(path, default_timeout_ms, vars, "--var", &mut Vec::new())
}

/// `parse_file`, with `stack` holding the files that include this one, to stop a cycle.
fn parse_file_in(
    path: &Path,
    default_timeout_ms: u64,
    vars: &Vars,
    var_kind: &str,
    stack: &mut Vec<PathBuf>,
) -> Result<Vec<Step>, String> {
    // The caller names the file: the run's `--file`, or the `include` line.
    let read_err = |e: std::io::Error| format!("cannot read it: {e}");
    let key = std::fs::canonicalize(path).map_err(read_err)?;
    if let Some(at) = stack.iter().position(|p| *p == key) {
        let name = |p: &PathBuf| {
            p.file_name().map_or_else(
                || p.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            )
        };
        let chain: Vec<String> = stack[at..].iter().chain([&key]).map(name).collect();
        return Err(format!("include cycle: {}", chain.join(" -> ")));
    }
    let script = std::fs::read_to_string(path).map_err(read_err)?;
    let dir = path.parent().unwrap_or_else(|| Path::new(""));
    let mut used = std::collections::BTreeSet::new();
    // Without values a script is literal, as before templates: `{{x}}` stays text.
    let fill = (!vars.is_empty()).then_some((vars, &mut used));
    stack.push(key);
    let steps = parse_lines(&script, default_timeout_ms, fill, Some((dir, &mut *stack)));
    stack.pop();
    let steps = steps?;
    if let Some(unused) = vars.keys().find(|name| !used.contains(name.as_str())) {
        return Err(format!("{var_kind} '{unused}' is not used by the script"));
    }
    Ok(steps)
}

/// The steps of `include <file> [name=value ...]`, its file read from `dir`.
fn parse_include(
    args: &[String],
    default_timeout_ms: u64,
    dir: &Path,
    stack: &mut Vec<PathBuf>,
) -> Result<Vec<Step>, String> {
    let (file, pairs) = args
        .split_first()
        .filter(|(f, _)| !f.is_empty())
        .ok_or("'include' requires a script file")?;
    let mut vars = Vars::new();
    for pair in pairs {
        let (name, value) = pair
            .split_once('=')
            .ok_or_else(|| format!("include value '{pair}' is not name=value"))?;
        vars.entry(name.to_string())
            .or_default()
            .push(value.to_string());
    }
    let path = dir.join(file);
    parse_file_in(&path, default_timeout_ms, &vars, "include value", stack)
        .map_err(|e| format!("{file}: {e}"))
}

/// Stands in for an escaped `\{{` while placeholders are filled. A
/// private-use character, so no script text can contain it by accident.
const LITERAL_BRACES: &str = "\u{E000}";

type Fill<'a, 'b> = Option<(&'a Vars, &'b mut std::collections::BTreeSet<String>)>;

/// Where `include` reads from, and the files that include this one.
type Includes<'a> = Option<(&'a Path, &'a mut Vec<PathBuf>)>;

fn parse_lines(
    script: &str,
    default_timeout_ms: u64,
    mut fill: Fill<'_, '_>,
    mut includes: Includes<'_>,
) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();

    for (n, line) in script.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            continue;
        }
        let parsed = (|| {
            let mut filled = Vec::new();
            let mut tokens;
            if let Some((vars, used)) = fill.as_mut() {
                // `\{{` is a literal `{{`. The tokenizer drops the backslash,
                // so hide the braces from `fill_tokens` until it is done.
                tokens = tokenize_line(&trimmed.replace("\\{{", LITERAL_BRACES))?;
                (tokens, filled) = fill_tokens(tokens, vars, used)?;
                for t in &mut tokens {
                    if t.contains(LITERAL_BRACES) {
                        *t = t.replace(LITERAL_BRACES, "{{");
                    }
                }
            } else {
                tokens = tokenize_line(trimmed)?;
            }
            if let (Some((dir, stack)), Some("include")) =
                (includes.as_mut(), tokens.first().map(String::as_str))
            {
                // `parse_marked` already refuses a filled value at the start of a step.
                if !filled.first().copied().unwrap_or(false) {
                    return parse_include(&tokens[1..], default_timeout_ms, dir, stack);
                }
            }
            parse_marked(&tokens, &filled, default_timeout_ms)
        })()
        .map_err(|e| format!("line {}: {e}", n + 1))?;
        steps.extend(parsed);
    }

    Ok(steps)
}

/// The name in `{{name}}` or `{{name...}}` at the start of `s`, with the placeholder's length and
/// whether it is a list. Anything else (`{{a: 1}}`, `{{}}`) is not a placeholder: it stays as text.
fn placeholder_at(s: &str) -> Option<(&str, usize, bool)> {
    let inner = s.strip_prefix("{{")?;
    let close = inner.find("}}")?;
    let body = &inner[..close];
    let (name, list) = match body.strip_suffix("...") {
        Some(name) => (name, true),
        None => (body, false),
    };
    let mut chars = name.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    (first_ok && rest_ok).then_some((name, close + 4, list))
}

/// Fill every placeholder in `tokens` from `vars`, recording each name used. Also returns
/// which tokens a value filled (see `parse_marked`).
fn fill_tokens(
    tokens: Vec<String>,
    vars: &Vars,
    used: &mut std::collections::BTreeSet<String>,
) -> Result<(Vec<String>, Vec<bool>), String> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut marks = Vec::with_capacity(tokens.len());
    for token in tokens {
        let values_of = |name: &str| {
            vars.get(name).ok_or_else(|| {
                format!("template variable '{name}' is not set (pass --var {name}=...)")
            })
        };
        if let Some((name, len, true)) = placeholder_at(&token) {
            if len == token.len() {
                let values = values_of(name)?;
                out.extend(values.iter().cloned());
                marks.extend(values.iter().map(|_| true));
                used.insert(name.to_string());
                continue;
            }
        }
        let mut filled = String::with_capacity(token.len());
        let mut any = false;
        let mut rest = token.as_str();
        while let Some(at) = rest.find("{{") {
            filled.push_str(&rest[..at]);
            rest = &rest[at..];
            // `${{a}}` is JavaScript: an object inside a template literal.
            let placeholder = if filled.ends_with('$') {
                None
            } else {
                placeholder_at(rest)
            };
            match placeholder {
                Some((name, _, true)) => {
                    return Err(format!(
                        "'{{{{{name}...}}}}' must be a whole token: it becomes one token per value"
                    ));
                }
                Some((name, len, false)) => {
                    let values = values_of(name)?;
                    let [value] = values.as_slice() else {
                        return Err(format!(
                            "template variable '{name}' has {} values: use {{{{{name}...}}}} as a whole token",
                            values.len()
                        ));
                    };
                    filled.push_str(value);
                    any = true;
                    used.insert(name.to_string());
                    rest = &rest[len..];
                }
                None => {
                    filled.push_str("{{");
                    rest = &rest[2..];
                }
            }
        }
        filled.push_str(rest);
        out.push(filled);
        marks.push(any);
    }
    Ok((out, marks))
}

/// Split a line into tokens, respecting single and double quotes.
pub fn tokenize_line(line: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut current: Option<String> = None;
    let mut in_quote = None;
    let mut escape = false;

    for ch in line.chars() {
        if escape {
            // Line-break escapes only inside double quotes; bare `\n` stays `n` for back-compat.
            let ch = match (in_quote, ch) {
                (Some('"'), 'n') => '\n',
                (Some('"'), 'r') => '\r',
                (Some('"'), 't') => '\t',
                _ => ch,
            };
            current.get_or_insert_with(String::new).push(ch);
            escape = false;
            continue;
        }

        if ch == '\\' && in_quote != Some('\'') {
            escape = true;
            current.get_or_insert_with(String::new);
            continue;
        }

        if let Some(q) = in_quote {
            if ch == q {
                in_quote = None;
            } else {
                current.get_or_insert_with(String::new).push(ch);
            }
        } else if (ch == '"' || ch == '\'') && current.is_none() {
            // Quotes only group when they open a token, so JS like
            // `eval document.getElementById("out")` keeps its inner quotes.
            in_quote = Some(ch);
            current = Some(String::new());
        } else if ch.is_whitespace() {
            if let Some(tok) = current.take() {
                tokens.push(tok);
            }
        } else {
            current.get_or_insert_with(String::new).push(ch);
        }
    }

    if escape {
        current.get_or_insert_with(String::new).push('\\');
    }

    if in_quote.is_some() {
        return Err("unclosed quote in line".to_string());
    }

    if let Some(tok) = current {
        tokens.push(tok);
    }

    Ok(tokens)
}

/// Parse a slice of string tokens into DSL steps.
pub fn parse_tokens(tokens: &[String], default_timeout_ms: u64) -> Result<Vec<Step>, String> {
    parse_marked(tokens, &[], default_timeout_ms)
}

/// A required argument is the next token as written, even a verb name, so a new verb cannot
/// break an old script. A verb name ends only an optional argument or a list.
///
/// `parse_tokens`, where `filled[i]` marks a token a template value filled. Such a token is
/// always an argument: it never starts a step or ends an argument list, so a value cannot
/// add a step.
fn parse_marked(
    tokens: &[String],
    filled: &[bool],
    default_timeout_ms: u64,
) -> Result<Vec<Step>, String> {
    let lit = |i: usize| !filled.get(i).copied().unwrap_or(false);
    let verb_at = |i: usize| lit(i) && is_verb(&tokens[i]);
    let url_at = |i: usize| lit(i) && is_url(&tokens[i]);
    // The first path is required, so it is taken as written. More run to the next
    // verb or URL, so a CLI line can go on after them.
    let paths_at = |first: usize| -> Vec<String> {
        (first..tokens.len())
            .take_while(|&i| i == first || (!verb_at(i) && !url_at(i)))
            .map(|i| tokens[i].clone())
            .collect()
    };
    let mut steps = Vec::new();
    let mut idx = 0;

    while idx < tokens.len() {
        let tok = &tokens[idx];
        if !lit(idx) {
            return Err(format!(
                "a template value cannot start a step ('{tok}'): use it as an argument"
            ));
        }

        // First positional or bare URL
        if idx == 0 && is_url(tok) {
            steps.push(Step::Goto(tok.clone()));
            idx += 1;
            continue;
        }

        match tok.as_str() {
            "include" => {
                return Err("'include' must start its own line in a script file".to_string());
            }
            "goto" => {
                idx += 1;
                if idx >= tokens.len() {
                    return Err("'goto' requires a URL argument".to_string());
                }
                steps.push(Step::Goto(tokens[idx].clone()));
                idx += 1;
            }
            "viewport" => {
                idx += 1;
                if idx >= tokens.len() {
                    return Err("'viewport' requires width and height arguments".to_string());
                }
                let w_str = &tokens[idx];
                idx += 1;
                let (width, height) = if w_str.contains('x') || w_str.contains('*') {
                    let parts: Vec<&str> = w_str.split(['x', '*']).collect();
                    if parts.len() != 2 {
                        return Err(format!("invalid viewport dimensions '{w_str}'"));
                    }
                    let w = parts[0]
                        .parse::<u32>()
                        .map_err(|e| format!("invalid width: {e}"))?;
                    let h = parts[1]
                        .parse::<u32>()
                        .map_err(|e| format!("invalid height: {e}"))?;
                    (w, h)
                } else {
                    if idx >= tokens.len() {
                        return Err("'viewport' requires height after width".to_string());
                    }
                    let w = w_str
                        .parse::<u32>()
                        .map_err(|e| format!("invalid width: {e}"))?;
                    let h = tokens[idx]
                        .parse::<u32>()
                        .map_err(|e| format!("invalid height: {e}"))?;
                    idx += 1;
                    (w, h)
                };
                let dpr = if tokens.get(idx).is_some_and(|t| t == "--dpr") {
                    idx += 2;
                    tokens
                        .get(idx - 1)
                        .and_then(|t| Viewport::parse_dpr(t))
                        .ok_or("'--dpr' requires a number above 0, at most 10")?
                } else {
                    1.0
                };
                steps.push(Step::Viewport(Viewport { width, height, dpr }));
            }
            "wait-for" => {
                idx += 1;
                if idx >= tokens.len() {
                    return Err("'wait-for' requires a locator argument".to_string());
                }
                let selector = tokens[idx].clone();
                idx += 1;

                let mut timeout_ms = default_timeout_ms;
                if idx < tokens.len() {
                    if tokens[idx] == "--timeout" {
                        idx += 1;
                        if idx >= tokens.len() {
                            return Err("'--timeout' requires a duration argument".to_string());
                        }
                        timeout_ms = parse_duration_ms(&tokens[idx])?;
                        idx += 1;
                    } else if let Ok(d) = parse_duration_ms(&tokens[idx]) {
                        timeout_ms = d;
                        idx += 1;
                    }
                }
                steps.push(Step::WaitFor {
                    selector,
                    timeout_ms,
                });
            }
            "wait" => {
                idx += 1;
                if idx >= tokens.len() {
                    return Err("'wait' requires a duration argument (e.g. 500ms, 2s)".to_string());
                }
                let duration_ms = parse_duration_ms(&tokens[idx])?;
                steps.push(Step::Wait { duration_ms });
                idx += 1;
            }
            "setup" => {
                let mut rest = parse_marked(
                    &tokens[idx + 1..],
                    filled.get(idx + 1..).unwrap_or(&[]),
                    default_timeout_ms,
                )?
                .into_iter();
                let step = rest.next().ok_or("'setup' requires a step")?;
                if matches!(
                    step,
                    Step::Setup(_) | Step::Record { .. } | Step::RecordTakes { .. }
                ) {
                    return Err(format!("'setup' cannot run '{}'", step.verb()));
                }
                steps.push(Step::Setup(Box::new(step)));
                steps.extend(rest);
                idx = tokens.len();
            }
            "if" | "unless" => {
                idx += 1;
                let selector = tokens
                    .get(idx)
                    .cloned()
                    .ok_or_else(|| format!("'{tok}' requires <locator> <step>"))?;
                let mut rest = parse_marked(
                    &tokens[idx + 1..],
                    filled.get(idx + 1..).unwrap_or(&[]),
                    default_timeout_ms,
                )?
                .into_iter();
                let then = rest
                    .next()
                    .ok_or_else(|| format!("'{tok}' requires a step after the locator"))?;
                steps.push(Step::If {
                    selector,
                    visible: tok == "if",
                    then: Box::new(then),
                });
                steps.extend(rest);
                idx = tokens.len();
            }
            "record" if tokens.get(idx + 1).is_some_and(|t| t == "speed") => {
                idx += 2;
                let factor = tokens
                    .get(idx)
                    .and_then(|t| t.parse::<f64>().ok())
                    .filter(|f| f.is_finite() && *f > 0.0)
                    .ok_or("'record speed' requires a factor above 0 (e.g. 4, 0.5)")?;
                idx += 1;
                steps.push(Step::RecordSpeed { factor });
            }
            "record" if tokens.get(idx + 1).is_some_and(|t| t == "drop") => {
                idx += 2;
                steps.push(Step::RecordDrop);
            }
            // Bare `stop` mirrors `--help` (`record <path> | stop`) and works in `--repl`.
            "stop" => {
                idx += 1;
                steps.push(Step::Record {
                    path: None,
                    crf: None,
                    music: None,
                });
            }
            "record" => {
                idx += 1;
                let path = match tokens.get(idx) {
                    Some(t) if t == "stop" => None,
                    Some(t) => Some(t.clone()),
                    None => return Err("'record' requires <path> or 'stop'".to_string()),
                };
                idx += 1;
                // Options in any order, each once: takes, crf <n>, music <file>.
                let (mut takes, mut crf, mut music) = (false, None, None);
                if let Some(path) = &path {
                    loop {
                        match tokens.get(idx).map(String::as_str) {
                            Some("takes") if !takes => {
                                takes = true;
                                idx += 1;
                            }
                            Some("crf") if crf.is_none() => crf = take_crf(tokens, &mut idx, path)?,
                            Some("music") if music.is_none() => {
                                music = Some(
                                    tokens
                                        .get(idx + 1)
                                        .filter(|t| !t.is_empty())
                                        .cloned()
                                        .ok_or("'music' requires an audio file")?,
                                );
                                idx += 2;
                            }
                            _ => break,
                        }
                    }
                }
                match path {
                    Some(path) if takes => steps.push(Step::RecordTakes { path, crf, music }),
                    path => steps.push(Step::Record { path, crf, music }),
                }
            }
            "caption" => {
                idx += 1;
                // Always takes the next argument as text, so `caption close`
                // shows "close". Bare `caption` or `caption ""` clears it.
                let text = tokens.get(idx).cloned().unwrap_or_default();
                idx += 1;
                // Options in any order, each once: top|bottom, --say <words>, <duration>|auto.
                let (mut top, mut say, mut duration_ms, mut hold) = (None, None, None, false);
                loop {
                    match tokens.get(idx).map(String::as_str) {
                        Some(t @ ("top" | "bottom")) if top.is_none() => {
                            top = Some(t == "top");
                            idx += 1;
                        }
                        Some("--say") if say.is_none() => {
                            say = Some(
                                tokens
                                    .get(idx + 1)
                                    .filter(|t| !t.is_empty())
                                    .cloned()
                                    .ok_or("'--say' requires the words to speak")?,
                            );
                            idx += 2;
                        }
                        Some("auto") if duration_ms.is_none() => {
                            duration_ms = Some(reading_ms(&text));
                            hold = true;
                            idx += 1;
                        }
                        Some(t) if duration_ms.is_none() && parse_duration_ms(t).is_ok() => {
                            duration_ms = parse_duration_ms(t).ok();
                            idx += 1;
                        }
                        _ => break,
                    }
                }
                let (top, duration_ms) = (top.unwrap_or(false), duration_ms.unwrap_or(0));
                if say.is_some() && text.is_empty() {
                    return Err("'caption --say' needs caption text to show".to_string());
                }
                steps.push(Step::Caption {
                    text,
                    duration_ms,
                    hold,
                    top,
                    say,
                });
            }
            "highlight" => {
                idx += 1;
                let selector = tokens
                    .get(idx)
                    .cloned()
                    .ok_or_else(|| "'highlight' requires a locator argument".to_string())?;
                idx += 1;
                let mut duration_ms = HIGHLIGHT_MS;
                if let Some(d) = tokens.get(idx).and_then(|t| parse_duration_ms(t).ok()) {
                    duration_ms = d;
                    idx += 1;
                }
                steps.push(Step::Highlight {
                    selector,
                    duration_ms,
                    timeout_ms: default_timeout_ms,
                });
            }
            "scroll" => {
                idx += 1;
                let selector = tokens
                    .get(idx)
                    .filter(|t| !t.starts_with("--"))
                    .cloned()
                    .ok_or_else(|| "'scroll' requires a locator".to_string())?;
                idx += 1;
                let over_ms = take_over(tokens, &mut idx)?.unwrap_or(CAMERA_OVER_MS);
                steps.push(Step::Scroll {
                    selector,
                    over_ms,
                    timeout_ms: default_timeout_ms,
                });
            }
            "zoom" => {
                idx += 1;
                if tokens.get(idx).is_some_and(|t| t == "out") {
                    idx += 1;
                    let over_ms = take_over(tokens, &mut idx)?.unwrap_or(CAMERA_OVER_MS);
                    steps.push(Step::ZoomOut { over_ms });
                    continue;
                }
                let selector = tokens
                    .get(idx)
                    .filter(|t| !t.starts_with("--"))
                    .cloned()
                    .ok_or_else(|| "'zoom' requires a locator, or 'out'".to_string())?;
                idx += 1;
                let mut scale = ZOOM_SCALE;
                if let Some(tok) = tokens.get(idx) {
                    if let Ok(n) = tok.parse::<f64>() {
                        if n.is_finite() && (1.0..=4.0).contains(&n) {
                            scale = n;
                            idx += 1;
                        } else if n.is_finite() {
                            return Err(format!("zoom scale must be from 1 to 4, not {tok}"));
                        }
                    }
                }
                let over_ms = take_over(tokens, &mut idx)?.unwrap_or(CAMERA_OVER_MS);
                steps.push(Step::Zoom {
                    selector,
                    scale,
                    over_ms,
                    timeout_ms: default_timeout_ms,
                });
            }
            "scene" => {
                idx += 1;
                let title = tokens
                    .get(idx)
                    .cloned()
                    .ok_or_else(|| "'scene' requires a title".to_string())?;
                idx += 1;
                let mut entrance = Entrance::Fade;
                let mut edge = Edge::Left;
                if let Some(name) = tokens.get(idx).and_then(|t| parse_entrance(t)) {
                    entrance = name;
                    idx += 1;
                    if matches!(entrance, Entrance::Wipe | Entrance::Slide) {
                        if let Some(dir) = tokens.get(idx).and_then(|t| parse_edge(t)) {
                            edge = dir;
                            idx += 1;
                        }
                    }
                }
                let over_ms = take_over(tokens, &mut idx)?.unwrap_or(SCENE_OVER_MS);
                steps.push(Step::Scene {
                    title,
                    entrance,
                    edge,
                    over_ms,
                });
            }
            "click" => {
                idx += 1;
                let selector = tokens
                    .get(idx)
                    .cloned()
                    .ok_or_else(|| "'click' requires a locator argument".to_string())?;
                idx += 1;
                steps.push(Step::Click { selector });
            }
            "type" | "fill" => {
                let clear = tok == "fill";
                idx += 1;
                // A lone last argument is the text, typed into the focused element.
                let (selector, text, used) = match &tokens[idx.min(tokens.len())..] {
                    [] => {
                        return Err(format!("'{tok}' requires [<locator>] <text> arguments"));
                    }
                    [text] => ("sel=:focus".to_string(), text.clone(), 1),
                    [selector, text, ..] => (selector.clone(), text.clone(), 2),
                };
                idx += used;
                steps.push(Step::Type {
                    selector,
                    text,
                    clear,
                });
            }
            "type-env" | "fill-env" => {
                let clear = tok == "fill-env";
                idx += 1;
                let (Some(selector), Some(var)) = (tokens.get(idx), tokens.get(idx + 1)) else {
                    return Err(format!(
                        "'{tok}' requires <locator> and <ENV_VAR> arguments"
                    ));
                };
                steps.push(Step::TypeEnv {
                    selector: selector.clone(),
                    var: var.clone(),
                    clear,
                });
                idx += 2;
            }
            "eval" => {
                idx += 1;
                if idx >= tokens.len() {
                    return Err("'eval' requires a JavaScript expression argument".to_string());
                }
                steps.push(Step::Eval {
                    expr: tokens[idx].clone(),
                });
                idx += 1;
            }
            "screenshot" => {
                idx += 1;
                let mut path = "screenshot.png".to_string();
                let mut full_page = false;
                let mut selector = None;

                while idx < tokens.len() {
                    if tokens[idx] == "--full-page" {
                        full_page = true;
                        idx += 1;
                    } else if tokens[idx] == "--selector" {
                        idx += 1;
                        if idx >= tokens.len() {
                            return Err("'--selector' requires a locator argument".to_string());
                        }
                        selector = Some(tokens[idx].clone());
                        idx += 1;
                    } else if !tokens[idx].starts_with('-')
                        && (Path::new(&tokens[idx]).extension().is_some_and(|e| {
                            ["png", "jpg", "jpeg"]
                                .iter()
                                .any(|x| e.eq_ignore_ascii_case(x))
                        }) || !verb_at(idx))
                    {
                        path.clone_from(&tokens[idx]);
                        idx += 1;
                    } else {
                        break;
                    }
                }
                steps.push(Step::Screenshot {
                    path,
                    full_page,
                    selector,
                });
            }
            "sheet" => {
                idx += 1;
                let paths = paths_at(idx + 1);
                let Some(path) = tokens.get(idx).filter(|_| !paths.is_empty()) else {
                    return Err("'sheet' requires <out.png> and <picture> arguments".to_string());
                };
                idx += 1 + paths.len();
                steps.push(Step::Sheet {
                    path: path.clone(),
                    files: paths,
                });
            }
            "pdf" => {
                idx += 1;
                let path = if idx < tokens.len() && !tokens[idx].starts_with('-') && !verb_at(idx) {
                    let p = tokens[idx].clone();
                    idx += 1;
                    p
                } else {
                    "page.pdf".to_string()
                };
                steps.push(Step::Pdf { path });
            }
            "reload" => {
                idx += 1;
                steps.push(Step::Reload {
                    timeout_ms: default_timeout_ms,
                });
            }
            "wait-for-url" => {
                idx += 1;
                if idx >= tokens.len() {
                    return Err("'wait-for-url' requires a URL substring".to_string());
                }
                let substring = tokens[idx].clone();
                idx += 1;
                let mut timeout_ms = default_timeout_ms;
                if idx < tokens.len() && !verb_at(idx) {
                    if let Ok(d) = parse_duration_ms(&tokens[idx]) {
                        timeout_ms = d;
                        idx += 1;
                    }
                }
                steps.push(Step::WaitForUrl {
                    substring,
                    timeout_ms,
                });
            }
            "wait-for-hydration" | "settle" => {
                idx += 1;
                let mut quiet_ms = 500;
                if idx < tokens.len() && !verb_at(idx) {
                    if let Ok(d) = parse_duration_ms(&tokens[idx]) {
                        quiet_ms = d;
                        idx += 1;
                    }
                }
                steps.push(Step::WaitForHydration {
                    quiet_ms,
                    timeout_ms: default_timeout_ms,
                });
            }
            "wait-for-network-idle" => {
                idx += 1;
                let mut durations = [500, default_timeout_ms];
                for slot in &mut durations {
                    if idx >= tokens.len() || verb_at(idx) {
                        break;
                    }
                    let Ok(d) = parse_duration_ms(&tokens[idx]) else {
                        break;
                    };
                    *slot = d;
                    idx += 1;
                }
                let [quiet_ms, timeout_ms] = durations;
                steps.push(Step::WaitForNetworkIdle {
                    quiet_ms,
                    timeout_ms,
                });
            }
            "press" => {
                idx += 1;
                if idx >= tokens.len() {
                    return Err("'press' requires a key (e.g. Enter, Meta+O)".to_string());
                }
                steps.push(Step::Press {
                    chord: tokens[idx].clone(),
                });
                idx += 1;
            }
            "upload" => {
                idx += 1;
                let Some(selector) = tokens.get(idx) else {
                    return Err("'upload' requires <locator> and <path> arguments".to_string());
                };
                let paths = paths_at(idx + 1);
                if paths.is_empty() {
                    return Err("'upload' requires <locator> and <path> arguments".to_string());
                }
                idx += 1 + paths.len();
                steps.push(Step::Upload {
                    selector: selector.clone(),
                    paths,
                });
            }
            "hover" => {
                idx += 1;
                let selector = tokens
                    .get(idx)
                    .cloned()
                    .ok_or_else(|| "'hover' requires a locator argument".to_string())?;
                idx += 1;
                steps.push(Step::Hover { selector });
            }
            "mouse-down" => {
                idx += 1;
                let at = take_point(tokens, &mut idx, "mouse-down")?;
                steps.push(Step::MouseDown { at });
            }
            "mouse-move" => {
                idx += 1;
                let (x, y) = take_xy(tokens, &mut idx, "mouse-move")?;
                let (n, over_ms) = take_gesture(tokens, &mut idx)?;
                steps.push(Step::MouseMove {
                    x,
                    y,
                    steps: n,
                    over_ms,
                });
            }
            "mouse-up" => {
                idx += 1;
                steps.push(Step::MouseUp);
            }
            "drag" => {
                idx += 1;
                let from = take_point(tokens, &mut idx, "drag")?;
                let to = take_point(tokens, &mut idx, "drag")?;
                let (n, over_ms) = take_gesture(tokens, &mut idx)?;
                steps.push(Step::Drag {
                    from,
                    to,
                    steps: n,
                    over_ms,
                });
            }
            "snapshot" => {
                idx += 1;
                let mut all = false;
                if idx < tokens.len() && tokens[idx] == "--all" {
                    all = true;
                    idx += 1;
                }
                steps.push(Step::Snapshot { all });
            }
            "frame" => {
                idx += 1;
                let target = if idx < tokens.len() && !verb_at(idx) {
                    let t = tokens[idx].clone();
                    idx += 1;
                    if t == "--top" || t == "top" {
                        None
                    } else {
                        Some(t)
                    }
                } else {
                    None
                };
                steps.push(Step::Frame { target });
            }
            "url" => {
                idx += 1;
                steps.push(Step::Url);
            }
            "title" => {
                idx += 1;
                steps.push(Step::Title);
            }
            "a11y" => {
                idx += 1;
                steps.push(Step::A11y);
            }
            "dialog" => {
                idx += 1;
                let accept = match tokens.get(idx).map(String::as_str) {
                    Some("accept") => true,
                    Some("dismiss") => false,
                    _ => return Err("dialog requires accept or dismiss".into()),
                };
                idx += 1;
                let text = if accept && idx < tokens.len() && !verb_at(idx) && !url_at(idx) {
                    idx += 1;
                    Some(tokens[idx - 1].clone())
                } else {
                    None
                };
                steps.push(Step::Dialog { accept, text });
            }
            "find" => {
                idx += 1;
                let query = tokens
                    .get(idx)
                    .cloned()
                    .ok_or("find requires a query (role or name text)")?;
                idx += 1;
                steps.push(Step::Find { query });
            }
            "text" | "markdown" => {
                idx += 1;
                let selector = if idx < tokens.len() && !verb_at(idx) && !url_at(idx) {
                    idx += 1;
                    Some(tokens[idx - 1].clone())
                } else {
                    None
                };
                steps.push(if tok == "text" {
                    Step::Text { selector }
                } else {
                    Step::Markdown { selector }
                });
            }
            "console" => {
                idx += 1;
                let mut mode = ConsoleMode::Errors;
                if idx < tokens.len() {
                    match tokens[idx].as_str() {
                        "--errors" => {
                            idx += 1;
                        }
                        "--full" => {
                            mode = ConsoleMode::Full;
                            idx += 1;
                        }
                        "--clear" => {
                            mode = ConsoleMode::Clear;
                            idx += 1;
                        }
                        _ => {}
                    }
                }
                steps.push(Step::Console { mode });
            }
            "close" => {
                idx += 1;
                steps.push(Step::Close);
            }
            "html" => {
                idx += 1;
                let path = if idx < tokens.len() && !tokens[idx].starts_with('-') && !verb_at(idx) {
                    let p = tokens[idx].clone();
                    idx += 1;
                    Some(p)
                } else {
                    None
                };
                steps.push(Step::Html { path });
            }
            "expect-attr" => {
                idx += 1;
                let (Some(selector), Some(name), Some(value)) =
                    (tokens.get(idx), tokens.get(idx + 1), tokens.get(idx + 2))
                else {
                    return Err("'expect-attr' requires <locator> <name> <value>".to_string());
                };
                let (selector, name, value) = (selector.clone(), name.clone(), value.clone());
                idx += 3;
                let timeout_ms = take_timeout(tokens, &mut idx, default_timeout_ms);
                steps.push(Step::ExpectAttr {
                    selector,
                    name,
                    value,
                    timeout_ms,
                });
            }
            "expect-text" => {
                idx += 1;
                let (Some(selector), Some(text)) = (tokens.get(idx), tokens.get(idx + 1)) else {
                    return Err("'expect-text' requires <locator> <text>".to_string());
                };
                let (selector, text) = (selector.clone(), text.clone());
                idx += 2;
                let timeout_ms = take_timeout(tokens, &mut idx, default_timeout_ms);
                steps.push(Step::ExpectText {
                    selector,
                    text,
                    timeout_ms,
                });
            }
            "expect-count" => {
                idx += 1;
                let selector = tokens
                    .get(idx)
                    .cloned()
                    .ok_or("'expect-count' requires <locator> <n>")?;
                let count = tokens
                    .get(idx + 1)
                    .and_then(|t| t.parse::<usize>().ok())
                    .ok_or("'expect-count' requires <locator> <n>, with n a whole number")?;
                idx += 2;
                let timeout_ms = take_timeout(tokens, &mut idx, default_timeout_ms);
                steps.push(Step::ExpectCount {
                    selector,
                    count,
                    timeout_ms,
                });
            }
            "select" => {
                idx += 1;
                let (Some(selector), Some(option)) = (tokens.get(idx), tokens.get(idx + 1)) else {
                    return Err("'select' requires <locator> <option>".to_string());
                };
                steps.push(Step::Select {
                    selector: selector.clone(),
                    option: option.clone(),
                });
                idx += 2;
            }
            "check" | "uncheck" => {
                idx += 1;
                let selector = tokens
                    .get(idx)
                    .cloned()
                    .ok_or_else(|| format!("'{tok}' requires a locator"))?;
                idx += 1;
                steps.push(Step::Check {
                    selector,
                    on: tok == "check",
                });
            }
            "storage" => {
                idx += 1;
                let arg = |i: usize| tokens.get(i).filter(|_| !verb_at(i)).cloned();
                let op = match tokens.get(idx).map(String::as_str) {
                    Some("set") => {
                        // Both required, so a verb name here is a key or value.
                        let (Some(key), Some(value)) =
                            (tokens.get(idx + 1).cloned(), tokens.get(idx + 2).cloned())
                        else {
                            return Err("'storage set' requires <key> <value>".to_string());
                        };
                        idx += 3;
                        StorageOp::Set { key, value }
                    }
                    Some("clear") => {
                        let prefix = arg(idx + 1).filter(|p| !is_url(p));
                        idx += 1 + usize::from(prefix.is_some());
                        StorageOp::Clear { prefix }
                    }
                    _ => return Err("storage requires set <key> <value> or clear [prefix]".into()),
                };
                steps.push(Step::Storage(op));
            }
            "cookie" => {
                idx += 1;
                let op = match tokens.get(idx).map(String::as_str) {
                    Some("set") => {
                        let (Some(name), Some(value)) =
                            (tokens.get(idx + 1).cloned(), tokens.get(idx + 2).cloned())
                        else {
                            return Err("'cookie set' requires <name> <value> [url]".to_string());
                        };
                        let url = tokens.get(idx + 3).filter(|u| is_url(u)).cloned();
                        idx += 3 + usize::from(url.is_some());
                        CookieOp::Set { name, value, url }
                    }
                    Some("clear") => {
                        idx += 1;
                        CookieOp::Clear
                    }
                    _ => return Err("cookie requires set <name> <value> [url] or clear".into()),
                };
                steps.push(Step::Cookie(op));
            }
            "header" => {
                idx += 1;
                let op = match tokens.get(idx).map(String::as_str) {
                    Some("set") => {
                        let (Some(name), Some(value)) =
                            (tokens.get(idx + 1).cloned(), tokens.get(idx + 2).cloned())
                        else {
                            return Err("'header set' requires <name> <value>".to_string());
                        };
                        idx += 3;
                        HeaderOp::Set { name, value }
                    }
                    Some("clear") => {
                        idx += 1;
                        HeaderOp::Clear
                    }
                    _ => return Err("header requires set <name> <value> or clear".into()),
                };
                steps.push(Step::Header(op));
            }
            "init-script" => {
                idx += 1;
                let path = tokens
                    .get(idx)
                    .cloned()
                    .ok_or("'init-script' requires a JavaScript file")?;
                idx += 1;
                steps.push(Step::InitScript { path });
            }
            "tabs" => {
                idx += 1;
                steps.push(Step::Tabs);
            }
            "tab" => {
                idx += 1;
                let pick = tokens
                    .get(idx)
                    .filter(|t| !t.is_empty())
                    .cloned()
                    .ok_or("'tab' requires a tab number or text in its URL or title")?;
                idx += 1;
                let timeout_ms = take_timeout(tokens, &mut idx, default_timeout_ms);
                steps.push(Step::Tab { pick, timeout_ms });
            }
            "requests" => {
                idx += 1;
                // A filter is often URL-like (`/api/`), so only a verb ends it.
                let filter = tokens.get(idx).filter(|_| !verb_at(idx)).cloned();
                idx += usize::from(filter.is_some());
                steps.push(Step::Requests { filter });
            }
            "har" => {
                idx += 1;
                let path = tokens
                    .get(idx)
                    .cloned()
                    .ok_or("'har' requires a file path")?;
                idx += 1;
                steps.push(Step::Har { path });
            }
            "mock" => {
                idx += 1;
                let (mock, used) = parse_mock(&tokens[idx..])?;
                idx += used;
                steps.push(Step::Mock(mock));
            }
            "emulate" => {
                idx += 1;
                let (emulation, used) = parse_emulation(&tokens[idx..])?;
                idx += used;
                steps.push(Step::Emulate(emulation));
            }
            other if is_url(other) => {
                steps.push(Step::Goto(other.to_string()));
                idx += 1;
            }
            unknown => return Err(unknown_token(unknown, steps.last())),
        }
    }

    Ok(steps)
}

fn coord(s: &str) -> Option<f64> {
    let n = s.parse::<f64>().ok()?;
    n.is_finite().then_some(n)
}

/// A locator, or two numbers. A flag is not a target. A word that is also a
/// verb (`dialog`, `text`) is still a locator.
fn take_point(tokens: &[String], idx: &mut usize, verb: &str) -> Result<Point, String> {
    let Some(tok) = tokens.get(*idx) else {
        return Err(format!("'{verb}' requires a locator or <x> <y>"));
    };
    if tok.starts_with("--") {
        return Err(format!("'{verb}' requires a locator or <x> <y>"));
    }
    if let (Some(x), Some(y)) = (coord(tok), tokens.get(*idx + 1).and_then(|t| coord(t))) {
        *idx += 2;
        return Ok(Point::At { x, y });
    }
    *idx += 1;
    Ok(Point::Locator(tok.clone()))
}

fn take_xy(tokens: &[String], idx: &mut usize, verb: &str) -> Result<(f64, f64), String> {
    match (
        tokens.get(*idx).and_then(|t| coord(t)),
        tokens.get(*idx + 1).and_then(|t| coord(t)),
    ) {
        (Some(x), Some(y)) => {
            *idx += 2;
            Ok((x, y))
        }
        _ => Err(format!("'{verb}' requires <x> <y>")),
    }
}

/// `--steps` (default 1) and `--over` (default 0, no pause).
fn take_gesture(tokens: &[String], idx: &mut usize) -> Result<(u32, u64), String> {
    let mut steps = 1u32;
    let mut over_ms = 0u64;
    while tokens.get(*idx).is_some_and(|t| t.starts_with("--")) {
        let flag = tokens[*idx].as_str();
        *idx += 1;
        match flag {
            "--steps" => {
                steps = tokens
                    .get(*idx)
                    .and_then(|t| t.parse::<u32>().ok())
                    .filter(|n| *n >= 1)
                    .ok_or_else(|| "'--steps' requires a number above 0".to_string())?;
                *idx += 1;
            }
            "--over" => {
                let raw = tokens
                    .get(*idx)
                    .ok_or_else(|| "'--over' requires a duration (e.g. 300ms)".to_string())?;
                over_ms = parse_duration_ms(raw)?;
                *idx += 1;
            }
            other => return Err(format!("unknown flag '{other}'")),
        }
    }
    Ok((steps, over_ms))
}

/// `--over <duration>` when it is the next token.
fn take_over(tokens: &[String], idx: &mut usize) -> Result<Option<u64>, String> {
    if tokens.get(*idx).is_some_and(|t| t == "--over") {
        *idx += 1;
        let raw = tokens
            .get(*idx)
            .ok_or_else(|| "'--over' requires a duration (e.g. 600ms)".to_string())?;
        let ms = parse_duration_ms(raw)?;
        *idx += 1;
        Ok(Some(ms))
    } else {
        Ok(None)
    }
}

/// `crf <0-51>` after a record path. Only an mp4 or mov can carry it.
fn take_crf(tokens: &[String], idx: &mut usize, path: &str) -> Result<Option<u8>, String> {
    if !tokens.get(*idx).is_some_and(|t| t == "crf") {
        return Ok(None);
    }
    *idx += 1;
    let n = tokens
        .get(*idx)
        .and_then(|t| t.parse::<u8>().ok())
        .filter(|n| *n <= 51)
        .ok_or_else(|| "'crf' requires a number from 0 to 51".to_string())?;
    *idx += 1;
    let ext = path.rsplit_once('.').map(|(_, ext)| ext);
    if !matches!(ext, Some("mp4" | "mov")) {
        return Err("crf applies to an mp4 or mov recording".to_string());
    }
    Ok(Some(n))
}

fn parse_entrance(s: &str) -> Option<Entrance> {
    Some(match s {
        "cut" => Entrance::Cut,
        "fade" => Entrance::Fade,
        "dissolve" => Entrance::Dissolve,
        "wipe" => Entrance::Wipe,
        "slide" => Entrance::Slide,
        "card" => Entrance::Card,
        _ => return None,
    })
}

fn parse_edge(s: &str) -> Option<Edge> {
    Some(match s {
        "left" => Edge::Left,
        "right" => Edge::Right,
        "up" => Edge::Up,
        "down" => Edge::Down,
        _ => return None,
    })
}

fn is_url(s: &str) -> bool {
    s.starts_with("http://")
        || s.starts_with("https://")
        || s.starts_with("file://")
        || s.starts_with("data:")
        || s.starts_with("about:")
}

const VERBS: &[&str] = &[
    "include",
    "goto",
    "viewport",
    "wait-for",
    "wait",
    "click",
    "type",
    "fill",
    "type-env",
    "fill-env",
    "eval",
    "screenshot",
    "sheet",
    "pdf",
    "html",
    "reload",
    "wait-for-url",
    "wait-for-hydration",
    "settle",
    "wait-for-network-idle",
    "press",
    "hover",
    "mouse-down",
    "mouse-move",
    "mouse-up",
    "drag",
    "upload",
    "url",
    "title",
    "a11y",
    "dialog",
    "text",
    "markdown",
    "find",
    "console",
    "snapshot",
    "frame",
    "record",
    "stop",
    "caption",
    "highlight",
    "scroll",
    "zoom",
    "scene",
    "if",
    "unless",
    "expect-text",
    "expect-attr",
    "expect-count",
    "select",
    "check",
    "uncheck",
    "emulate",
    "setup",
    "storage",
    "cookie",
    "header",
    "init-script",
    "tabs",
    "tab",
    "requests",
    "har",
    "mock",
    "close",
];

fn is_verb(s: &str) -> bool {
    VERBS.contains(&s)
}

/// Run-level options; after the first verb they are read as step arguments.
/// Every flag `cli::parse_args` matches; a test there keeps the two in step.
pub(crate) const RUN_FLAGS: &[&str] = &[
    "-h",
    "--help",
    "-V",
    "--version",
    "--list-sessions",
    "--clear-session",
    "--prune-sessions",
    "--older-than",
    "--json",
    "--cdp",
    "-b",
    "--browser",
    "--browser-arg",
    "--webgl",
    "--deny-private",
    "--idle-timeout",
    "-s",
    "--session",
    "--user-data-dir",
    "--profile",
    "-t",
    "--timeout",
    "--headed",
    "--no-headless",
    "--headless",
    "-q",
    "--quiet",
    "--keep-going",
    "--no-fail-fast",
    "--end-marker",
    "--narrate",
    "--tts",
    "--tts-refresh",
    "--dry-run",
    "--retake",
    "--retakes",
    "--plan",
    "--frames",
    "--init-script",
    "-v",
    "--verbose",
    "--file",
    "-f",
    "--var",
    "--repl",
    "--stdin",
];

/// Why `tok` cannot start a step: a run option out of place, a verb typo, or
/// an argument the step before did not take.
fn unknown_token(tok: &str, prev: Option<&Step>) -> String {
    if RUN_FLAGS.contains(&tok) {
        return format!("'{tok}' is a run option: put it before the URL and verbs");
    }
    let near = VERBS
        .iter()
        .map(|v| (edit_distance(tok, v), *v))
        .filter(|(d, v)| *d <= 2 && *d < v.len())
        .min();
    match (near, prev) {
        (Some((_, verb)), _) => format!("unknown verb '{tok}': did you mean '{verb}'?"),
        (None, Some(step)) => format!(
            "'{}' does not take '{tok}' (quote an argument that has spaces)",
            step.verb()
        ),
        (None, None) => format!("unknown verb '{tok}'"),
    }
}

/// Levenshtein distance, for "did you mean".
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let up = row[j + 1];
            row[j + 1] = (diag + usize::from(ca != *cb)).min(row[j] + 1).min(up + 1);
            diag = up;
        }
    }
    row[b.len()]
}

/// `color-scheme dark`, `reduced-motion reduce`, `user-agent <ua>`,
/// `geolocation <lat> <lon>`, `touch on|off`. Returns the tokens used.
/// `clear`, or `<pattern>` then options in any order, each once:
/// `--status <n>`, `--body <text>` or `--file <path>`, `--type <mime>`, or
/// `--abort` alone. Returns the mock (`None` for `clear`) and tokens used.
fn parse_mock(tokens: &[String]) -> Result<(Option<Mock>, usize), String> {
    const USAGE: &str =
        "mock requires <url-pattern> [--status <n>] [--body <text>|--file <path>] [--type <mime>], <url-pattern> --abort, or clear";
    let pattern = tokens.first().filter(|t| !t.is_empty()).ok_or(USAGE)?;
    if pattern == "clear" {
        return Ok((None, 1));
    }
    let (mut status, mut body, mut content_type, mut abort) = (None, None, None, false);
    let mut i = 1;
    let value = |i: usize, flag: &str| {
        tokens
            .get(i + 1)
            .cloned()
            .ok_or_else(|| format!("'{flag}' requires a value"))
    };
    loop {
        match tokens.get(i).map(String::as_str) {
            Some("--status") if status.is_none() => {
                let n = value(i, "--status")?;
                status = Some(
                    n.parse::<u16>()
                        .ok()
                        .filter(|n| (100..=599).contains(n))
                        .ok_or_else(|| format!("'--status' requires an HTTP status, not '{n}'"))?,
                );
                i += 2;
            }
            Some("--body") if body.is_none() => {
                body = Some(MockBody::Text(value(i, "--body")?));
                i += 2;
            }
            Some("--file") if body.is_none() => {
                body = Some(MockBody::File(value(i, "--file")?));
                i += 2;
            }
            Some("--type") if content_type.is_none() => {
                content_type = Some(value(i, "--type")?);
                i += 2;
            }
            Some("--abort") if !abort => {
                abort = true;
                i += 1;
            }
            _ => break,
        }
    }
    let action = if abort {
        if status.is_some() || body.is_some() || content_type.is_some() {
            return Err("'mock --abort' fails the request: it takes no response options".into());
        }
        MockAction::Abort
    } else {
        MockAction::Fulfill {
            status: status.unwrap_or(200),
            body: body.unwrap_or(MockBody::Text(String::new())),
            content_type,
        }
    };
    Ok((
        Some(Mock {
            pattern: pattern.clone(),
            action,
        }),
        i,
    ))
}

fn parse_emulation(tokens: &[String]) -> Result<(Emulation, usize), String> {
    let usage = "'emulate' takes color-scheme light|dark, reduced-motion reduce|no-preference, \
                 user-agent <text>, geolocation <lat> <lon> or touch on|off";
    let arg = |i: usize| tokens.get(i).map(String::as_str);
    let media = |feature: &str, allowed: &[&str]| {
        arg(1)
            .filter(|v| allowed.contains(v))
            .map(|v| {
                (
                    Emulation::Media {
                        feature: feature.to_string(),
                        value: v.to_string(),
                    },
                    2,
                )
            })
            .ok_or_else(|| {
                format!(
                    "'emulate {}' takes {}",
                    arg(0).unwrap_or_default(),
                    allowed.join(" or ")
                )
            })
    };
    match arg(0) {
        Some("color-scheme") => media("prefers-color-scheme", &["light", "dark"]),
        Some("reduced-motion") => media("prefers-reduced-motion", &["reduce", "no-preference"]),
        Some("user-agent") => arg(1)
            .filter(|ua| !ua.is_empty())
            .map(|ua| (Emulation::UserAgent(ua.to_string()), 2))
            .ok_or_else(|| "'emulate user-agent' requires the user agent text".to_string()),
        Some("geolocation") => {
            let lat = arg(1)
                .and_then(coord)
                .filter(|v| (-90.0..=90.0).contains(v));
            let lon = arg(2)
                .and_then(coord)
                .filter(|v| (-180.0..=180.0).contains(v));
            match (lat, lon) {
                (Some(latitude), Some(longitude)) => Ok((
                    Emulation::Geolocation {
                        latitude,
                        longitude,
                    },
                    3,
                )),
                _ => Err("'emulate geolocation' requires <latitude> <longitude>".to_string()),
            }
        }
        Some("touch") => match arg(1) {
            Some("on") => Ok((Emulation::Touch(true), 2)),
            Some("off") => Ok((Emulation::Touch(false), 2)),
            _ => Err("'emulate touch' takes on or off".to_string()),
        },
        _ => Err(usage.to_string()),
    }
}

/// A trailing `[timeout]` or `--timeout <d>`, else the default.
fn take_timeout(tokens: &[String], idx: &mut usize, default_ms: u64) -> u64 {
    let at = if tokens.get(*idx).is_some_and(|t| t == "--timeout") {
        *idx + 1
    } else {
        *idx
    };
    match tokens.get(at).and_then(|t| parse_duration_ms(t).ok()) {
        Some(ms) => {
            *idx = at + 1;
            ms
        }
        None => default_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_user_example() {
        let args = vec![
            "http://localhost:3000".to_string(),
            "wait-for".to_string(),
            ".my-css-selector".to_string(),
            "--timeout".to_string(),
            "60s".to_string(),
            "screenshot".to_string(),
        ];

        let steps = parse_tokens(&args, 30_000).expect("parse failed");
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0], Step::Goto("http://localhost:3000".to_string()));
        assert_eq!(
            steps[1],
            Step::WaitFor {
                selector: ".my-css-selector".to_string(),
                timeout_ms: 60_000
            }
        );
        assert_eq!(
            steps[2],
            Step::Screenshot {
                path: "screenshot.png".to_string(),
                full_page: false,
                selector: None
            }
        );
    }

    #[test]
    fn parse_script_multiline() {
        let script = r#"
        goto https://example.com
        viewport 1280 800
        click #login-btn
        type #email "test@user.com"
        wait 500ms
        screenshot out.png --full-page
        "#;

        let steps = parse_script(script, 30_000).expect("script parse failed");
        assert_eq!(steps.len(), 6);
        assert_eq!(steps[0], Step::Goto("https://example.com".to_string()));
        assert_eq!(steps[1], Step::Viewport("1280x800".parse().unwrap()));
        assert_eq!(
            steps[2],
            Step::Click {
                selector: "#login-btn".to_string()
            }
        );
        assert_eq!(
            steps[3],
            Step::Type {
                selector: "#email".to_string(),
                text: "test@user.com".to_string(),
                clear: false
            }
        );
        assert_eq!(steps[4], Step::Wait { duration_ms: 500 });
        assert_eq!(
            steps[5],
            Step::Screenshot {
                path: "out.png".to_string(),
                full_page: true,
                selector: None,
            }
        );
    }

    #[test]
    fn inner_quotes_survive_in_unquoted_tokens() {
        let tokens = tokenize_line("eval document.getElementById(\"out\").textContent").unwrap();
        assert_eq!(tokens[1], "document.getElementById(\"out\").textContent");

        let quoted = tokenize_line("fill '#a' 'two words'").unwrap();
        assert_eq!(quoted, vec!["fill", "#a", "two words"]);
    }

    #[test]
    fn parse_new_verbs() {
        let steps = parse_script(
            "wait-for-url /dashboard 5s\nwait-for-hydration 300ms\npress Meta+O\nhover text=Save\nconsole --full\nurl\ntitle\nreload\nclose",
            30_000,
        )
        .expect("parse failed");

        assert_eq!(
            steps[0],
            Step::WaitForUrl {
                substring: "/dashboard".to_string(),
                timeout_ms: 5_000
            }
        );
        assert_eq!(
            steps[1],
            Step::WaitForHydration {
                quiet_ms: 300,
                timeout_ms: 30_000
            }
        );
        assert_eq!(
            steps[2],
            Step::Press {
                chord: "Meta+O".to_string()
            }
        );
        assert_eq!(
            steps[3],
            Step::Hover {
                selector: "text=Save".to_string()
            }
        );
        assert_eq!(
            steps[4],
            Step::Console {
                mode: ConsoleMode::Full
            }
        );
        assert_eq!(steps[5], Step::Url);
        assert_eq!(steps[6], Step::Title);
        assert_eq!(steps[7], Step::Reload { timeout_ms: 30_000 });
        assert_eq!(steps[8], Step::Close);
    }

    #[test]
    fn click_takes_single_locator_token() {
        let steps = parse_script("click \"text=Late Button\"", 30_000).expect("parse failed");
        assert_eq!(
            steps[0],
            Step::Click {
                selector: "text=Late Button".to_string()
            }
        );

        // Unquoted multi-word locators are rejected uniformly across all verbs.
        assert!(parse_script("click text=Late Button", 30_000).is_err());
        assert!(parse_script("hover text=Late Button", 30_000).is_err());

        let mixed = parse_tokens(
            &[
                "click".to_string(),
                "role=button:Save".to_string(),
                "screenshot".to_string(),
                "out.png".to_string(),
            ],
            30_000,
        )
        .expect("parse failed");
        assert_eq!(
            mixed[0],
            Step::Click {
                selector: "role=button:Save".to_string()
            }
        );
        assert_eq!(
            mixed[1],
            Step::Screenshot {
                path: "out.png".to_string(),
                full_page: false,
                selector: None
            }
        );

        assert!(parse_tokens(&["click".to_string()], 30_000).is_err());
    }

    #[test]
    fn parse_durations() {
        assert_eq!(parse_duration_ms("500ms").unwrap(), 500);
        assert_eq!(parse_duration_ms("2s").unwrap(), 2000);
        assert_eq!(parse_duration_ms("1.5s").unwrap(), 1500);
        assert_eq!(parse_duration_ms("2m").unwrap(), 120_000);
        assert_eq!(parse_duration_ms("12h").unwrap(), 43_200_000);
        assert_eq!(parse_duration_ms("30d").unwrap(), 2_592_000_000);
        assert_eq!(parse_duration_ms("10").unwrap(), 10_000);
        assert!(parse_duration_ms("").is_err());
        assert!(parse_duration_ms("abc").is_err());
    }

    #[test]
    fn parse_all_verbs() {
        let args = vec![
            "https://test.local".to_string(),
            "viewport".to_string(),
            "1920x1080".to_string(),
            "eval".to_string(),
            "1 + 1".to_string(),
            "fill".to_string(),
            "#user".to_string(),
            "admin".to_string(),
            "pdf".to_string(),
            "doc.pdf".to_string(),
            "html".to_string(),
            "dump.html".to_string(),
        ];

        let steps = parse_tokens(&args, 30_000).expect("parse failed");
        assert_eq!(steps.len(), 6);
        assert_eq!(steps[0], Step::Goto("https://test.local".to_string()));
        assert_eq!(steps[1], Step::Viewport("1920x1080".parse().unwrap()));
        assert_eq!(
            steps[2],
            Step::Eval {
                expr: "1 + 1".to_string()
            }
        );
        assert_eq!(
            steps[3],
            Step::Type {
                selector: "#user".to_string(),
                text: "admin".to_string(),
                clear: true
            }
        );
        assert_eq!(
            steps[4],
            Step::Pdf {
                path: "doc.pdf".to_string()
            }
        );
        assert_eq!(
            steps[5],
            Step::Html {
                path: Some("dump.html".to_string())
            }
        );
    }

    #[test]
    fn parse_errors() {
        assert!(parse_tokens(&["click".to_string()], 30_000).is_err());
        assert!(parse_tokens(&["wait-for".to_string()], 30_000).is_err());
        assert!(parse_tokens(&["viewport".to_string()], 30_000).is_err());
        assert!(parse_tokens(&["invalid_verb".to_string()], 30_000).is_err());
    }

    #[test]
    fn dangling_timeout_and_selector_flags_error() {
        assert!(parse_tokens(
            &[
                "wait-for".to_string(),
                "#el".to_string(),
                "--timeout".to_string()
            ],
            30_000
        )
        .is_err());
        assert!(parse_tokens(
            &["screenshot".to_string(), "--selector".to_string()],
            30_000
        )
        .is_err());
    }

    #[test]
    fn dialog_takes_accept_or_dismiss() {
        let steps = parse_script(
            "dialog dismiss\ndialog accept hello\ndialog accept\nurl",
            1000,
        )
        .unwrap();
        assert_eq!(
            steps[0],
            Step::Dialog {
                accept: false,
                text: None
            }
        );
        assert_eq!(
            steps[1],
            Step::Dialog {
                accept: true,
                text: Some("hello".into())
            }
        );
        assert_eq!(
            steps[2],
            Step::Dialog {
                accept: true,
                text: None
            }
        );
        assert!(parse_script("dialog", 1000).is_err());
        assert!(parse_script("dialog maybe", 1000).is_err());
    }

    #[test]
    fn a11y_is_a_verb() {
        let steps = parse_script("a11y\nurl", 1000).unwrap();
        assert_eq!(steps, vec![Step::A11y, Step::Url]);
    }

    #[test]
    fn cookie_header_and_init_script_parse() {
        assert_eq!(
            parse_script(
                "cookie set sid abc\ncookie set sid abc https://a.test/\ncookie clear\n\
                 header set X-Test 1\nheader clear\ninit-script hook.js",
                1000
            )
            .unwrap(),
            [
                Step::Cookie(CookieOp::Set {
                    name: "sid".into(),
                    value: "abc".into(),
                    url: None,
                }),
                Step::Cookie(CookieOp::Set {
                    name: "sid".into(),
                    value: "abc".into(),
                    url: Some("https://a.test/".into()),
                }),
                Step::Cookie(CookieOp::Clear),
                Step::Header(HeaderOp::Set {
                    name: "X-Test".into(),
                    value: "1".into(),
                }),
                Step::Header(HeaderOp::Clear),
                Step::InitScript {
                    path: "hook.js".into(),
                },
            ]
        );
        assert!(parse_script("cookie set sid", 1000).is_err());
        assert!(parse_script("header set X-Test", 1000).is_err());
        assert!(parse_script("init-script", 1000).is_err());
    }

    #[test]
    fn storage_sets_and_clears() {
        let steps = parse_script(
            "storage set layout '{\"a\":1}'\nstorage clear draft:\nstorage clear\nreload",
            1000,
        )
        .unwrap();
        assert_eq!(
            steps[..3],
            [
                Step::Storage(StorageOp::Set {
                    key: "layout".into(),
                    value: "{\"a\":1}".into()
                }),
                Step::Storage(StorageOp::Clear {
                    prefix: Some("draft:".into())
                }),
                Step::Storage(StorageOp::Clear { prefix: None }),
            ]
        );
        assert!(parse_script("storage set k", 1000).is_err());
        // Verb names are plain words where an argument is required.
        assert_eq!(
            parse_script("storage set mode text", 1000).unwrap(),
            [Step::Storage(StorageOp::Set {
                key: "mode".into(),
                value: "text".into()
            })]
        );
    }

    #[test]
    fn text_takes_an_optional_selector() {
        let steps = parse_script("text\ntext article\nurl", 1000).unwrap();
        assert_eq!(steps[0], Step::Text { selector: None });
        assert_eq!(
            steps[1],
            Step::Text {
                selector: Some("article".into())
            }
        );
    }

    #[test]
    fn find_needs_a_query_and_allows_verb_names() {
        let steps = parse_script("find 'Link 250'\nfind close", 1000).unwrap();
        assert_eq!(
            steps,
            vec![
                Step::Find {
                    query: "Link 250".into()
                },
                Step::Find {
                    query: "close".into()
                },
            ]
        );
        assert!(parse_script("find", 1000).is_err());
    }

    #[test]
    fn tokenize_preserves_empty_quotes_and_single_quote_backslashes() {
        assert_eq!(
            tokenize_line(r#"fill #q """#).unwrap(),
            vec!["fill", "#q", ""]
        );
        assert_eq!(tokenize_line("fill #q ''").unwrap(), vec!["fill", "#q", ""]);
        assert_eq!(
            tokenize_line(r"eval 'C:\foo\bar'").unwrap(),
            vec!["eval", r"C:\foo\bar"]
        );
        assert_eq!(
            parse_script(r#"fill #q """#, 1000).unwrap(),
            vec![Step::Type {
                selector: "#q".into(),
                text: String::new(),
                clear: true,
            }]
        );
    }

    #[test]
    fn if_and_unless_guard_the_next_step() {
        let steps = parse_script(
            "if \"role=button:Review\" click role=button:Review\nunless .open hover .x\nurl",
            1000,
        )
        .unwrap();
        assert_eq!(
            steps,
            vec![
                Step::If {
                    selector: "role=button:Review".into(),
                    visible: true,
                    then: Box::new(Step::Click {
                        selector: "role=button:Review".into()
                    }),
                },
                Step::If {
                    selector: ".open".into(),
                    visible: false,
                    then: Box::new(Step::Hover {
                        selector: ".x".into()
                    }),
                },
                Step::Url,
            ]
        );
        // Only the first step is guarded; the rest of the line runs anyway.
        let line = parse_script("if .a click .b url", 1000).unwrap();
        assert!(matches!(line[0], Step::If { .. }));
        assert_eq!(line[1], Step::Url);
        assert!(parse_script("if .a", 1000).is_err());
        assert!(parse_script("unless", 1000).is_err());
    }

    #[test]
    fn record_speed_takes_a_positive_factor() {
        assert_eq!(
            parse_script("record speed 4", 1000).unwrap(),
            vec![Step::RecordSpeed { factor: 4.0 }]
        );
        assert!(parse_script("record speed 0", 1000).is_err());
        assert!(parse_script("record speed fast", 1000).is_err());
        assert!(parse_script("record speed", 1000).is_err());
    }

    #[test]
    fn record_drop_crf_and_caption_place_parse() {
        assert_eq!(
            parse_script("record drop", 1000).unwrap(),
            vec![Step::RecordDrop]
        );
        assert_eq!(
            parse_script("record demo.mp4 crf 16", 1000).unwrap(),
            vec![Step::Record {
                path: Some("demo.mp4".into()),
                crf: Some(16),
                music: None
            }]
        );
        assert_eq!(
            parse_script("caption \"Hold this.\" top auto", 1000).unwrap(),
            vec![Step::Caption {
                text: "Hold this.".into(),
                duration_ms: 1_500,
                hold: true,
                top: true,
                say: None
            }]
        );
        assert_eq!(
            parse_script("caption \"Hold this.\" bottom", 1000).unwrap(),
            vec![Step::Caption {
                text: "Hold this.".into(),
                duration_ms: 0,
                hold: false,
                top: false,
                say: None
            }]
        );
        assert!(parse_script("record demo.mp4 crf 80", 1000).is_err());
        assert!(parse_script("record demo.gif crf 16", 1000).is_err());
        assert!(parse_script("record demo.mp4 crf", 1000).is_err());
    }

    #[test]
    fn type_without_locator_targets_focus() {
        let typed = |sel: &str, text: &str| Step::Type {
            selector: sel.into(),
            text: text.into(),
            clear: false,
        };
        assert_eq!(
            parse_script("type hello", 1000).unwrap(),
            vec![typed("sel=:focus", "hello")]
        );
        assert_eq!(
            parse_script("type #q hello", 1000).unwrap(),
            vec![typed("#q", "hello")]
        );
        assert!(parse_script("type", 1000).is_err());
    }

    #[test]
    fn parse_wait_for_network_idle() {
        let idle = |q, t| Step::WaitForNetworkIdle {
            quiet_ms: q,
            timeout_ms: t,
        };
        assert_eq!(
            parse_script("wait-for-network-idle", 30_000).unwrap(),
            vec![idle(500, 30_000)]
        );
        assert_eq!(
            parse_script("wait-for-network-idle 200ms 5s", 30_000).unwrap(),
            vec![idle(200, 5_000)]
        );
        assert_eq!(
            parse_script("wait-for-network-idle 1s\nurl", 30_000).unwrap(),
            vec![idle(1_000, 30_000), Step::Url]
        );
    }

    #[test]
    fn tokenize_line_double_quote_escapes() {
        assert_eq!(
            tokenize_line(r#"eval "1 +\n2\t\r\"\\" '\n'"#).unwrap(),
            vec![
                "eval".to_string(),
                "1 +\n2\t\r\"\\".to_string(),
                r"\n".to_string()
            ]
        );
    }

    #[test]
    fn tokenize_line_preserves_trailing_backslash() {
        assert_eq!(
            tokenize_line(r"eval foo\").unwrap(),
            vec!["eval".to_string(), r"foo\".to_string()]
        );
    }

    #[test]
    fn record_and_caption_parse() {
        let steps = parse_script(
            "record demo.mp4\ncaption \"Sign in\" 2s\ncaption hi\nrecord stop",
            1000,
        )
        .unwrap();
        assert_eq!(
            steps,
            vec![
                Step::Record {
                    path: Some("demo.mp4".into()),
                    crf: None,
                    music: None
                },
                Step::Caption {
                    text: "Sign in".into(),
                    duration_ms: 2000,
                    hold: false,
                    top: false,
                    say: None
                },
                Step::Caption {
                    text: "hi".into(),
                    duration_ms: 0,
                    hold: false,
                    top: false,
                    say: None
                },
                Step::Record {
                    path: None,
                    crf: None,
                    music: None
                },
            ]
        );
        assert!(parse_script("record", 1000).is_err());
        assert_eq!(
            parse_script("record close", 1000).unwrap(),
            vec![Step::Record {
                path: Some("close".into()),
                crf: None,
                music: None
            }]
        );
        assert_eq!(
            parse_script("upload \"#file\" ./a.docx", 1000).unwrap(),
            vec![Step::Upload {
                selector: "#file".into(),
                paths: vec!["./a.docx".into()]
            }]
        );
        assert!(parse_script("upload #file", 1000).is_err());
        // A verb name is still caption text.
        assert_eq!(
            parse_script("caption close", 1000).unwrap(),
            vec![Step::Caption {
                text: "close".into(),
                duration_ms: 0,
                hold: false,
                top: false,
                say: None
            }]
        );
        assert_eq!(
            parse_script("caption", 1000).unwrap(),
            vec![Step::Caption {
                text: String::new(),
                duration_ms: 0,
                hold: false,
                top: false,
                say: None
            }]
        );
    }

    #[test]
    fn caption_auto_holds_for_reading_time() {
        assert_eq!(
            parse_script("caption \"Open the settings panel now\" auto", 1000).unwrap(),
            vec![Step::Caption {
                text: "Open the settings panel now".into(),
                duration_ms: 1_500,
                hold: true,
                top: false,
                say: None
            }]
        );
        assert_eq!(reading_ms(&"word ".repeat(10)), 3_000);
        // `auto` as the first argument is the text.
        assert!(matches!(
            &parse_script("caption auto", 1000).unwrap()[0],
            Step::Caption { text, hold: false, .. } if text == "auto"
        ));
    }

    #[test]
    fn highlight_takes_an_optional_duration() {
        assert_eq!(
            parse_script("highlight role=button:Save 2s\nhighlight #x", 1000).unwrap(),
            vec![
                Step::Highlight {
                    selector: "role=button:Save".into(),
                    duration_ms: 2_000,
                    timeout_ms: 1000
                },
                Step::Highlight {
                    selector: "#x".into(),
                    duration_ms: HIGHLIGHT_MS,
                    timeout_ms: 1000
                },
            ]
        );
        assert!(parse_script("highlight", 1000).is_err());
    }

    #[test]
    fn camera_and_scene_parse() {
        assert_eq!(
            parse_script(
                "scroll #end --over 200ms\nzoom role=button:Save 3 --over 1s\nzoom out\nscene \"Review\" wipe left --over 400ms\nscene Invite",
                1000
            )
            .unwrap(),
            vec![
                Step::Scroll {
                    selector: "#end".into(),
                    over_ms: 200,
                    timeout_ms: 1000
                },
                Step::Zoom {
                    selector: "role=button:Save".into(),
                    scale: 3.0,
                    over_ms: 1000,
                    timeout_ms: 1000
                },
                Step::ZoomOut { over_ms: 600 },
                Step::Scene {
                    title: "Review".into(),
                    entrance: Entrance::Wipe,
                    edge: Edge::Left,
                    over_ms: 400
                },
                Step::Scene {
                    title: "Invite".into(),
                    entrance: Entrance::Fade,
                    edge: Edge::Left,
                    over_ms: 500
                },
            ]
        );
        assert!(parse_script("zoom #x 9", 1000).is_err());
        assert!(parse_script("scroll", 1000).is_err());
        assert!(parse_script("scene", 1000).is_err());
    }

    #[test]
    fn bare_stop_is_record_stop() {
        assert_eq!(
            parse_script("stop", 1000).unwrap(),
            vec![Step::Record {
                path: None,
                crf: None,
                music: None
            }]
        );
        // `stop` after a screenshot is a step, not the file name.
        assert_eq!(
            parse_script("screenshot a.png stop", 1000).unwrap().len(),
            2
        );
    }

    #[test]
    fn fill_env_names_a_variable_not_a_value() {
        assert_eq!(
            parse_script("fill-env '#pw' APP_PASSWORD", 1000).unwrap(),
            vec![Step::TypeEnv {
                selector: "#pw".into(),
                var: "APP_PASSWORD".into(),
                clear: true,
            }]
        );
        assert!(matches!(
            parse_script("type-env '#pw' X", 1000).unwrap()[0],
            Step::TypeEnv { clear: false, .. }
        ));
        assert!(parse_script("fill-env '#pw'", 1000).is_err());
    }

    fn vars(pairs: &[(&str, &str)]) -> Vars {
        let mut v = Vars::new();
        for (k, val) in pairs {
            v.entry((*k).to_string())
                .or_default()
                .push((*val).to_string());
        }
        v
    }

    #[test]
    fn upload_takes_paths_up_to_the_next_verb() {
        assert_eq!(
            parse_script("upload '#f' a.png 'b c.png' wait 1s", 1000).unwrap(),
            vec![
                Step::Upload {
                    selector: "#f".into(),
                    paths: vec!["a.png".into(), "b c.png".into()]
                },
                Step::Wait { duration_ms: 1000 }
            ]
        );
    }

    #[test]
    fn sheet_takes_an_output_and_its_pictures() {
        assert_eq!(
            parse_script("sheet all.png a.png 'b c.png' wait 1s", 1000).unwrap(),
            vec![
                Step::Sheet {
                    path: "all.png".into(),
                    files: vec!["a.png".into(), "b c.png".into()]
                },
                Step::Wait { duration_ms: 1000 }
            ]
        );
        for short in ["sheet", "sheet all.png"] {
            assert!(parse_script(short, 1000).is_err(), "{short}");
        }
    }

    #[test]
    fn template_fills_a_value_inside_its_token() {
        let v = vars(&[("pr", "346"), ("repo", "o/r")]);
        assert_eq!(
            parse_template("goto https://github.com/{{repo}}/pull/{{pr}}", 1000, &v).unwrap(),
            vec![Step::Goto("https://github.com/o/r/pull/346".into())]
        );
    }

    #[test]
    fn template_value_cannot_add_a_step() {
        let v = vars(&[("sel", "#a' click '#b")]);
        assert_eq!(
            parse_template("click '{{sel}}'", 1000, &v).unwrap(),
            vec![Step::Click {
                selector: "#a' click '#b".into()
            }]
        );
    }

    #[test]
    fn template_value_is_always_an_argument() {
        // A value that names a verb stays a path; it cannot end the list.
        let v = vars(&[("files", "a.png"), ("files", "click"), ("files", "#x")]);
        assert_eq!(
            parse_template("upload '#f' {{files...}} wait 1s", 1000, &v).unwrap(),
            vec![
                Step::Upload {
                    selector: "#f".into(),
                    paths: vec!["a.png".into(), "click".into(), "#x".into()]
                },
                Step::Wait { duration_ms: 1000 }
            ]
        );
        let v = vars(&[("p", "click"), ("q", "#x")]);
        assert_eq!(
            parse_template("upload '#f' a.png {{p}} {{q}}", 1000, &v).unwrap()[0],
            Step::Upload {
                selector: "#f".into(),
                paths: vec!["a.png".into(), "click".into(), "#x".into()]
            }
        );
        // A value where a step would start is refused, not run.
        let v = vars(&[("v", "click")]);
        assert!(parse_template("{{v}} '#x'", 1000, &v)
            .unwrap_err()
            .contains("cannot start a step"));
    }

    #[test]
    fn a_required_argument_may_be_a_verb_name() {
        let v = vars(&[("x", "header")]);
        for verb in [
            "click",
            "hover",
            "highlight",
            "scroll",
            "zoom",
            "check",
            "wait-for",
            "init-script",
            "upload '#f'",
        ] {
            let typed = parse_script(&format!("{verb} header"), 1000);
            let followed = parse_script(&format!("{verb} header url"), 1000);
            let filled = parse_template(&format!("{verb} {{{{x}}}}"), 1000, &v);
            assert_eq!(typed.as_ref().map(Vec::len), Ok(1), "{verb}");
            assert_eq!(filled, typed, "{verb}");
            // The word after it still starts the next step.
            assert_eq!(followed.unwrap()[1..], [Step::Url], "{verb}");
        }
        // An optional argument ends at a verb.
        assert_eq!(
            parse_script("text title", 1000).unwrap(),
            [Step::Text { selector: None }, Step::Title]
        );
    }

    #[test]
    fn template_list_becomes_one_token_per_value() {
        let v = vars(&[("files", "a.png"), ("files", "b.png")]);
        assert_eq!(
            parse_template("upload '#f' {{files...}}", 1000, &v).unwrap(),
            vec![Step::Upload {
                selector: "#f".into(),
                paths: vec!["a.png".into(), "b.png".into()]
            }]
        );
    }

    #[test]
    fn template_refuses_what_it_cannot_fill() {
        let none = Vars::new();
        let two = vars(&[("f", "a"), ("f", "b")]);
        assert!(parse_template("goto {{missing}}", 1000, &none)
            .unwrap_err()
            .contains("not set"));
        assert!(parse_template("goto x{{f}}", 1000, &two)
            .unwrap_err()
            .contains("2 values"));
        assert!(parse_template("goto x{{f...}}", 1000, &two)
            .unwrap_err()
            .contains("whole token"));
        assert!(
            parse_template("goto https://a", 1000, &vars(&[("typo", "1")]))
                .unwrap_err()
                .contains("not used")
        );
    }

    #[test]
    fn escaped_braces_stay_literal_in_a_template() {
        let v = vars(&[("d", "today")]);
        assert_eq!(
            parse_template(r"click 'role=button:\{{RELEASE_DATE}} {{d}}'", 1000, &v).unwrap(),
            parse_script("click 'role=button:{{RELEASE_DATE}} today'", 1000).unwrap()
        );
        // Without --var the backslash only escapes, as anywhere else.
        assert_eq!(
            parse_script(r"click role=button:\{{X}}", 1000).unwrap(),
            parse_script("click role=button:{{X}}", 1000).unwrap()
        );
    }

    #[test]
    fn gesture_verbs_parse_points_and_timing() {
        let steps = parse_tokens(
            &[
                "mouse-down".into(),
                "#box".into(),
                "mouse-move".into(),
                "12".into(),
                "34.5".into(),
                "--steps".into(),
                "5".into(),
                "--over".into(),
                "300ms".into(),
                "mouse-up".into(),
                "drag".into(),
                "10".into(),
                "-20".into(),
                "role=slider:Volume".into(),
                "--over".into(),
                "1s".into(),
                "--steps".into(),
                "8".into(),
                "click".into(),
                "#ok".into(),
            ],
            30_000,
        )
        .unwrap();
        assert_eq!(
            steps,
            vec![
                Step::MouseDown {
                    at: Point::Locator("#box".into())
                },
                Step::MouseMove {
                    x: 12.0,
                    y: 34.5,
                    steps: 5,
                    over_ms: 300
                },
                Step::MouseUp,
                Step::Drag {
                    from: Point::At { x: 10.0, y: -20.0 },
                    to: Point::Locator("role=slider:Volume".into()),
                    steps: 8,
                    over_ms: 1_000
                },
                Step::Click {
                    selector: "#ok".into()
                },
            ]
        );
        assert_eq!(
            parse_tokens(&["drag".into(), "#a".into(), "#b".into()], 1).unwrap(),
            vec![Step::Drag {
                from: Point::Locator("#a".into()),
                to: Point::Locator("#b".into()),
                steps: 1,
                over_ms: 0
            }]
        );
    }

    #[test]
    fn gesture_verbs_reject_a_missing_target_or_bad_flag() {
        assert!(parse_tokens(&["mouse-down".into()], 1).is_err());
        assert!(parse_tokens(&["mouse-move".into(), "10".into()], 1).is_err());
        assert!(parse_tokens(
            &[
                "mouse-move".into(),
                "1".into(),
                "2".into(),
                "--steps".into(),
                "0".into()
            ],
            1
        )
        .is_err());
        assert!(parse_tokens(&["drag".into(), "#a".into()], 1).is_err());
        assert!(parse_tokens(
            &["drag".into(), "#a".into(), "#b".into(), "--nope".into()],
            1
        )
        .is_err());
        assert!(parse_tokens(&["mouse-up".into(), "now".into()], 1).is_err());
        assert!(parse_tokens(&["mouse-down".into(), "--steps".into()], 1).is_err());
    }

    #[test]
    fn gesture_targets_accept_a_locator_that_is_also_a_verb() {
        let steps = parse_tokens(
            &[
                "mouse-down".into(),
                "dialog".into(),
                "drag".into(),
                "#source".into(),
                "text".into(),
            ],
            1,
        )
        .unwrap();
        assert_eq!(
            steps,
            vec![
                Step::MouseDown {
                    at: Point::Locator("dialog".into())
                },
                Step::Drag {
                    from: Point::Locator("#source".into()),
                    to: Point::Locator("text".into()),
                    steps: 1,
                    over_ms: 0,
                },
            ]
        );
    }

    #[test]
    fn template_leaves_other_braces_and_js_alone() {
        let v = vars(&[("n", "3")]);
        assert_eq!(
            parse_template("eval '({{a: 1}}, `${x}`, `${{n}}`, {{n}})'", 1000, &v).unwrap(),
            vec![Step::Eval {
                expr: "({{a: 1}}, `${x}`, `${{n}}`, 3)".into()
            }]
        );
        // A plain script is never filled.
        assert_eq!(
            parse_script("eval '{{n}}'", 1000).unwrap(),
            vec![Step::Eval {
                expr: "{{n}}".into()
            }]
        );
    }

    /// A fresh directory holding `files`, removed by the caller.
    fn script_dir(tag: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wd-include-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        for (name, body) in files {
            std::fs::write(dir.join(name), body).unwrap();
        }
        dir
    }

    #[test]
    fn include_splices_a_filled_script_from_the_including_dir() {
        let dir = script_dir(
            "splice",
            &[
                (
                    "main.wd",
                    "goto https://e.com\ninclude lib/login.wd user={{who}} 'pass=a b'\nurl",
                ),
                (
                    "lib/login.wd",
                    "include fill.wd sel=#user text={{user}}\nfill-env #pass {{pass}}",
                ),
                ("lib/fill.wd", "fill {{sel}} {{text}}"),
            ],
        );
        let vars = Vars::from([("who".to_string(), vec!["ada".to_string()])]);
        let steps = parse_file(&dir.join("main.wd"), 1000, &vars).unwrap();
        assert_eq!(
            steps,
            vec![
                Step::Goto("https://e.com".into()),
                Step::Type {
                    selector: "#user".into(),
                    text: "ada".into(),
                    clear: true
                },
                Step::TypeEnv {
                    selector: "#pass".into(),
                    var: "a b".into(),
                    clear: true
                },
                Step::Url,
            ]
        );
        // Without values an included script is literal.
        std::fs::write(dir.join("lib/fill.wd"), "eval '{{x}}'").unwrap();
        std::fs::write(dir.join("main.wd"), "include lib/fill.wd").unwrap();
        assert_eq!(
            parse_file(&dir.join("main.wd"), 1000, &Vars::new()).unwrap(),
            vec![Step::Eval {
                expr: "{{x}}".into()
            }]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn include_errors_name_the_file_line_and_cause() {
        let dir = script_dir(
            "errors",
            &[
                ("a.wd", "url\ninclude b.wd"),
                ("b.wd", "include a.wd"),
                ("bad.wd", "url\nclik h1"),
                ("vars.wd", "fill #q {{q}}"),
            ],
        );
        let err = |main: &str| {
            std::fs::write(dir.join("main.wd"), main).unwrap();
            parse_file(&dir.join("main.wd"), 1000, &Vars::new()).unwrap_err()
        };
        assert_eq!(
            err("include a.wd"),
            "line 1: a.wd: line 2: b.wd: line 1: a.wd: include cycle: a.wd -> b.wd -> a.wd"
        );
        assert_eq!(
            err("url\ninclude bad.wd"),
            "line 2: bad.wd: line 2: unknown verb 'clik': did you mean 'click'?"
        );
        assert!(err("include gone.wd").starts_with("line 1: gone.wd: cannot read it: "));
        assert_eq!(
            err("include vars.wd q=1 z=2"),
            "line 1: vars.wd: include value 'z' is not used by the script"
        );
        assert_eq!(
            err("include vars.wd q"),
            "line 1: include value 'q' is not name=value"
        );
        assert_eq!(err("include"), "line 1: 'include' requires a script file");
        assert_eq!(
            err("url include vars.wd"),
            "line 1: 'include' must start its own line in a script file"
        );
        // Only a script file has a directory to include from.
        assert!(parse_script("include vars.wd", 1000).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn script_errors_name_the_line_and_the_likely_mistake() {
        let err = parse_script("goto https://e.com\n# note\n\nclik h1", 1000).unwrap_err();
        assert_eq!(err, "line 4: unknown verb 'clik': did you mean 'click'?");
        assert_eq!(
            parse_script("scene Intro fadeout", 1000).unwrap_err(),
            "line 1: 'scene' does not take 'fadeout' (quote an argument that has spaces)"
        );
        // #74: an unquoted multi-word query names the cause, not a new verb.
        assert_eq!(
            parse_script("find Block actions", 1000).unwrap_err(),
            "line 1: 'find' does not take 'actions' (quote an argument that has spaces)"
        );
        assert!(parse_script("caption Hello world auto", 1000)
            .unwrap_err()
            .contains("'caption' does not take 'world'"));
        let tokens: Vec<String> = ["https://e.com", "-t", "2s"].map(String::from).to_vec();
        assert_eq!(
            parse_tokens(&tokens, 1000).unwrap_err(),
            "'-t' is a run option: put it before the URL and verbs"
        );
        assert_eq!(
            parse_tokens(&["zzz".into()], 1000).unwrap_err(),
            "unknown verb 'zzz'"
        );
    }

    #[test]
    fn caption_options_come_in_any_order() {
        let want = Step::Caption {
            text: "v5 ships".into(),
            duration_ms: reading_ms("v5 ships"),
            hold: true,
            top: true,
            say: Some("version five ships".into()),
        };
        for line in [
            "caption 'v5 ships' top --say 'version five ships' auto",
            "caption 'v5 ships' auto --say 'version five ships' top",
            "caption 'v5 ships' --say 'version five ships' top auto",
        ] {
            assert_eq!(
                parse_script(line, 1000).unwrap(),
                vec![want.clone()],
                "{line}"
            );
        }
        assert!(parse_script("caption 'x' --say", 1000).is_err());
        assert!(parse_script("caption '' --say 'x'", 1000).is_err());
    }

    #[test]
    fn parse_qa_verbs() {
        assert_eq!(
            parse_script("expect-text h1 'Example Domain' 2s", 1000).unwrap(),
            vec![Step::ExpectText {
                selector: "h1".into(),
                text: "Example Domain".into(),
                timeout_ms: 2000
            }]
        );
        assert_eq!(
            parse_script("expect-count 'role=listitem' 0 click a", 1000).unwrap(),
            vec![
                Step::ExpectCount {
                    selector: "role=listitem".into(),
                    count: 0,
                    timeout_ms: 1000
                },
                Step::Click {
                    selector: "a".into()
                }
            ]
        );
        assert!(parse_script("expect-count li many", 1000).is_err());
        assert_eq!(
            parse_script("select '#size' Large uncheck text=Gift check '#tos'", 1000).unwrap(),
            vec![
                Step::Select {
                    selector: "#size".into(),
                    option: "Large".into()
                },
                Step::Check {
                    selector: "text=Gift".into(),
                    on: false
                },
                Step::Check {
                    selector: "#tos".into(),
                    on: true
                }
            ]
        );
    }

    #[test]
    fn parse_viewport_dpr() {
        let parse = |line: &str| parse_script(line, 1000);
        let phone = Viewport {
            width: 390,
            height: 844,
            dpr: 2.5,
        };
        for line in [
            "viewport 390 844 --dpr 2.5\ntitle",
            "viewport 390x844 --dpr 2.5\ntitle",
        ] {
            let steps = parse(line).unwrap();
            assert_eq!(steps, [Step::Viewport(phone), Step::Title], "{line}");
        }
        // A session's file keeps it as printed; an older one has no ratio.
        assert_eq!(phone.to_string(), "390x844@2.5");
        assert_eq!("390x844@2.5".parse(), Ok(phone));
        assert_eq!(
            "390x844".parse::<Viewport>().unwrap().to_string(),
            "390x844"
        );
        for bad in ["", " 0", " -1", " 11", " NaN", " two"] {
            assert!(parse(&format!("viewport 390 844 --dpr{bad}")).is_err());
        }
    }

    #[test]
    fn parse_emulate() {
        let one = |line: &str| parse_script(line, 1000).map(|mut s| s.remove(0));
        assert_eq!(
            one("emulate color-scheme dark").unwrap(),
            Step::Emulate(Emulation::Media {
                feature: "prefers-color-scheme".into(),
                value: "dark".into()
            })
        );
        assert_eq!(
            one("emulate geolocation -36.85 174.76").unwrap(),
            Step::Emulate(Emulation::Geolocation {
                latitude: -36.85,
                longitude: 174.76
            })
        );
        assert_eq!(
            one("emulate touch on").unwrap(),
            Step::Emulate(Emulation::Touch(true))
        );
        assert_eq!(
            one("emulate user-agent 'Bot/1'").unwrap(),
            Step::Emulate(Emulation::UserAgent("Bot/1".into()))
        );
        for bad in [
            "emulate color-scheme blue",
            "emulate geolocation 91 0",
            "emulate touch maybe",
            "emulate gravity 1",
        ] {
            assert!(one(bad).is_err(), "{bad}");
        }
    }
}
