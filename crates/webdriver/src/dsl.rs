//! DSL grammar and step representation for browser automation.

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Goto(String),
    Viewport {
        width: u32,
        height: u32,
    },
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
    /// `crf` is the libx264 quality for an mp4 or mov.
    Record {
        path: Option<String>,
        crf: Option<u8>,
    },
    /// Play the video from here at `factor` times real speed.
    RecordSpeed {
        factor: f64,
    },
    /// Leave the video out until the next record step.
    RecordDrop,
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
    Close,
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
    parse_lines(script, default_timeout_ms, None)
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
    let steps = parse_lines(script, default_timeout_ms, Some((vars, &mut used)))?;
    if let Some(unused) = vars.keys().find(|name| !used.contains(name.as_str())) {
        return Err(format!("--var '{unused}' is not used by the script"));
    }
    Ok(steps)
}

type Fill<'a, 'b> = Option<(&'a Vars, &'b mut std::collections::BTreeSet<String>)>;

fn parse_lines(script: &str, default_timeout_ms: u64, mut fill: Fill) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();

    for line in script.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            continue;
        }

        let mut tokens = tokenize_line(trimmed)?;
        let mut filled = Vec::new();
        if let Some((vars, used)) = fill.as_mut() {
            (tokens, filled) = fill_tokens(tokens, vars, used)?;
        }
        if tokens.is_empty() {
            continue;
        }

        let parsed = parse_marked(&tokens, &filled, default_timeout_ms)?;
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
                let (w, h) = if w_str.contains('x') || w_str.contains('*') {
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
                steps.push(Step::Viewport {
                    width: w,
                    height: h,
                });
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
                let crf = match &path {
                    Some(path) => take_crf(tokens, &mut idx, path)?,
                    None => None,
                };
                steps.push(Step::Record { path, crf });
            }
            "caption" => {
                idx += 1;
                // Always takes the next argument as text, so `caption close`
                // shows "close". Bare `caption` or `caption ""` clears it.
                let text = tokens.get(idx).cloned().unwrap_or_default();
                idx += 1;
                let mut top = false;
                if tokens.get(idx).is_some_and(|t| t == "top" || t == "bottom") {
                    top = tokens[idx] == "top";
                    idx += 1;
                }
                let mut duration_ms = 0;
                let mut hold = false;
                if tokens.get(idx).is_some_and(|t| t == "auto") {
                    duration_ms = reading_ms(&text);
                    hold = true;
                    idx += 1;
                } else if let Some(d) = tokens.get(idx).and_then(|t| parse_duration_ms(t).ok()) {
                    duration_ms = d;
                    idx += 1;
                }
                steps.push(Step::Caption {
                    text,
                    duration_ms,
                    hold,
                    top,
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
                    .filter(|t| !t.starts_with("--") && !is_verb(t))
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
                    .filter(|t| !t.starts_with("--") && !is_verb(t))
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
                if idx + 1 >= tokens.len() {
                    return Err(format!("'{tok}' requires <locator> and <text> arguments"));
                }
                let selector = tokens[idx].clone();
                let text = tokens[idx + 1].clone();
                steps.push(Step::Type {
                    selector,
                    text,
                    clear,
                });
                idx += 2;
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
                        && (tokens[idx].ends_with(".png")
                            || tokens[idx].ends_with(".jpg")
                            || tokens[idx].ends_with(".jpeg")
                            || !verb_at(idx))
                    {
                        path = tokens[idx].clone();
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
                // Paths run to the next verb or URL, so a CLI line can go on after them.
                let paths: Vec<String> = (idx + 1..tokens.len())
                    .take_while(|&i| !verb_at(i) && !url_at(i))
                    .map(|i| tokens[i].clone())
                    .collect();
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
            "text" => {
                idx += 1;
                let selector = if idx < tokens.len() && !verb_at(idx) && !url_at(idx) {
                    idx += 1;
                    Some(tokens[idx - 1].clone())
                } else {
                    None
                };
                steps.push(Step::Text { selector });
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
            other if is_url(other) => {
                steps.push(Step::Goto(other.to_string()));
                idx += 1;
            }
            unknown => {
                return Err(format!("unknown command or verb '{unknown}'"));
            }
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

fn is_verb(s: &str) -> bool {
    matches!(
        s,
        "goto"
            | "viewport"
            | "wait-for"
            | "wait"
            | "click"
            | "type"
            | "fill"
            | "type-env"
            | "fill-env"
            | "eval"
            | "screenshot"
            | "pdf"
            | "html"
            | "reload"
            | "wait-for-url"
            | "wait-for-hydration"
            | "settle"
            | "press"
            | "hover"
            | "mouse-down"
            | "mouse-move"
            | "mouse-up"
            | "drag"
            | "upload"
            | "url"
            | "title"
            | "a11y"
            | "dialog"
            | "text"
            | "find"
            | "console"
            | "snapshot"
            | "frame"
            | "record"
            | "stop"
            | "caption"
            | "highlight"
            | "scroll"
            | "zoom"
            | "scene"
            | "if"
            | "unless"
            | "close"
    )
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
        assert_eq!(
            steps[1],
            Step::Viewport {
                width: 1280,
                height: 800
            }
        );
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
        assert_eq!(
            steps[1],
            Step::Viewport {
                width: 1920,
                height: 1080
            }
        );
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
                crf: Some(16)
            }]
        );
        assert_eq!(
            parse_script("caption \"Hold this.\" top auto", 1000).unwrap(),
            vec![Step::Caption {
                text: "Hold this.".into(),
                duration_ms: 1_500,
                hold: true,
                top: true
            }]
        );
        assert_eq!(
            parse_script("caption \"Hold this.\" bottom", 1000).unwrap(),
            vec![Step::Caption {
                text: "Hold this.".into(),
                duration_ms: 0,
                hold: false,
                top: false
            }]
        );
        assert!(parse_script("record demo.mp4 crf 80", 1000).is_err());
        assert!(parse_script("record demo.gif crf 16", 1000).is_err());
        assert!(parse_script("record demo.mp4 crf", 1000).is_err());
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
                    crf: None
                },
                Step::Caption {
                    text: "Sign in".into(),
                    duration_ms: 2000,
                    hold: false,
                    top: false
                },
                Step::Caption {
                    text: "hi".into(),
                    duration_ms: 0,
                    hold: false,
                    top: false
                },
                Step::Record {
                    path: None,
                    crf: None
                },
            ]
        );
        assert!(parse_script("record", 1000).is_err());
        assert_eq!(
            parse_script("record close", 1000).unwrap(),
            vec![Step::Record {
                path: Some("close".into()),
                crf: None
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
                top: false
            }]
        );
        assert_eq!(
            parse_script("caption", 1000).unwrap(),
            vec![Step::Caption {
                text: String::new(),
                duration_ms: 0,
                hold: false,
                top: false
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
                top: false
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
                crf: None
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
}
