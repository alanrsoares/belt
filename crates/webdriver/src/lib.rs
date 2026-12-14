//! Fast, zero-dependency browser automation library, persistent sessions, and CLI engine.

pub mod browser;
pub mod cdp;
pub mod cli;
pub mod dsl;
pub mod locator;
pub mod network;
pub mod record;
mod takes;
pub mod tts;
mod ws;

use browser::BrowserInstance;
use cdp::{CdpSession, ConsoleEntry};
use cli::{Action, CliOptions};
use dsl::{ConsoleMode, Point, Step};
use local_common::format_size;
use local_common::json::{self, JsonValue};
use local_common::term::{color_enabled_for, file_uri, format_duration, Colour};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::Instant;

/// A PNG smaller than this almost always means the frame was captured before
/// first paint — worth flagging rather than reporting as a clean pass.
const NEAR_BLANK_PNG_BYTES: usize = 5_000;

/// Cap on `snapshot` output, so a huge page cannot flood the transcript.
const SNAPSHOT_NODE_LIMIT: usize = 200;
/// Most matches `find` prints.
const FIND_LIMIT: usize = 20;

/// Longest `eval` result printed, in chars.
const EVAL_LIMIT: usize = 20_000;

/// Silence after a narrated caption before the next step.
const NARRATION_TAIL_MS: u64 = 250;

/// Longest console line kept in `--errors` mode.
const CONSOLE_LINE_LIMIT: usize = 200;

pub fn run(args: &[String], out: &mut impl Write) -> Result<i32, String> {
    let c = colour();

    match cli::parse_args(args)? {
        Action::Help => {
            cli::print_help(out, &c);
            Ok(0)
        }
        Action::Version => {
            cli::print_version(out);
            Ok(0)
        }
        Action::ListSessions => {
            let sessions = browser::list_sessions()?;
            if sessions.is_empty() {
                let _ = writeln!(out, "No persistent sessions found.");
            } else {
                let _ = writeln!(
                    out,
                    "{}",
                    c.bold("Saved Persistent Sessions (last used first):")
                );
                let width = sessions
                    .iter()
                    .map(|s| s.name.chars().count())
                    .max()
                    .unwrap_or(0);
                for s in &sessions {
                    let _ = writeln!(out, "  {}", session_line(s, width, &c));
                }
            }
            Ok(0)
        }
        Action::PruneSessions {
            older_than_ms,
            dry_run,
        } => prune_sessions(older_than_ms, dry_run, out, &c),
        Action::ClearSession(name) => {
            let path = browser::clear_session(&name)?;
            let _ = writeln!(
                out,
                "{} Cleared session '{}' ({})",
                c.green("✓"),
                c.bold(&name),
                c.link(path.display().to_string(), file_uri(&path))
            );
            Ok(0)
        }
        Action::Run(opts) => execute(&opts, out),
    }
}

/// Colour follows the usual rules: off when stdout is piped or `NO_COLOR` is
/// set. An agent reading this output pays tokens for every escape sequence.
fn colour() -> Colour {
    Colour::new(color_enabled_for(&std::io::stdout(), false))
}

/// `name  637 MB  2026-12-10  localhost:3000`, the name padded to `width`.
fn session_line(s: &browser::SessionInfo, width: usize, c: &Colour) -> String {
    let pad = " ".repeat(width.saturating_sub(s.name.chars().count()));
    let mut line = format!(
        "{}{pad}  {:>9}  {}",
        c.cyan(&s.name),
        format_size(s.size),
        s.last_used.map_or_else(|| "-".to_string(), day)
    );
    if let Some(o) = &s.origin {
        let host = o.split_once("://").map_or(o.as_str(), |(_, h)| h);
        line.push_str(&format!("  {host}"));
    }
    if s.in_use {
        line.push_str(&format!("  {}", c.yellow("(in use)")));
    }
    line
}

/// `2026-12-10`, in UTC.
fn day(t: std::time::SystemTime) -> String {
    let secs = t
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    network::iso8601(secs)[..10].to_string()
}

/// Delete (or with `dry_run`, list) sessions unused for `older_than_ms`.
/// A profile a browser holds stays: deleting it would break that run.
fn prune_sessions(
    older_than_ms: u64,
    dry_run: bool,
    out: &mut impl Write,
    c: &Colour,
) -> Result<i32, String> {
    let cutoff = std::time::SystemTime::now()
        .checked_sub(std::time::Duration::from_millis(older_than_ms))
        .unwrap_or(std::time::UNIX_EPOCH);
    let stale = browser::stale_sessions(cutoff)?;
    let width = stale
        .iter()
        .map(|s| s.name.chars().count())
        .max()
        .unwrap_or(0);
    let (mut count, mut freed, mut failed) = (0, 0, false);
    for s in &stale {
        let line = session_line(s, width, c);
        if s.in_use {
            let _ = writeln!(
                out,
                "{} {line} skipped: a browser holds it",
                c.yellow("warn")
            );
            continue;
        }
        if dry_run {
            let _ = writeln!(out, "would remove {line}");
        } else if let Err(e) = fs::remove_dir_all(&s.path) {
            failed = true;
            let _ = writeln!(out, "{} {line}: {e}", c.red("err"));
            continue;
        } else {
            let _ = writeln!(out, "removed {line}");
        }
        count += 1;
        freed += s.size;
    }
    let verb = if dry_run { "would free" } else { "freed" };
    let _ = writeln!(
        out,
        "{count} session{} {verb} {}",
        if count == 1 { "" } else { "s" },
        format_size(freed)
    );
    Ok(i32::from(failed))
}

/// Close the browser, first noting in a `--session` profile when it was used
/// and the origin it ended on, for `--list-sessions` and `--prune-sessions`.
fn shutdown(instance: &mut BrowserInstance, session: &mut CdpSession, opts: &CliOptions) {
    if let (Some(name), None) = (&opts.session_name, &opts.user_data_dir) {
        if let Ok(dir) = browser::resolve_session_path(name) {
            let landed = session.current_url().ok();
            browser::mark_session_used(&dir, landed.as_deref().and_then(origin).as_deref());
        }
    }
    instance.shutdown(session);
}

/// What a step produced. `detail` is the payload an agent actually wants; the
/// status word exists so failures are greppable without parsing prose.
struct Outcome {
    status: Status,
    detail: Option<String>,
    /// Lines printed before the status line: snapshot nodes, page text, HTML.
    body: Vec<String>,
    /// The payload for `--json`, where it is richer than `detail` or `body`
    /// (an `eval` result unquoted, snapshot nodes as objects).
    value: Option<JsonValue>,
}

enum Status {
    Ok,
    Warn,
}

impl Outcome {
    fn ok() -> Self {
        Self {
            status: Status::Ok,
            detail: None,
            body: Vec::new(),
            value: None,
        }
    }

    fn with(detail: impl Into<String>) -> Self {
        Self {
            detail: Some(detail.into()),
            ..Self::ok()
        }
    }

    fn warn(detail: impl Into<String>) -> Self {
        Self {
            status: Status::Warn,
            ..Self::with(detail)
        }
    }

    fn body(mut self, lines: Vec<String>) -> Self {
        self.body = lines;
        self
    }

    fn value(mut self, value: JsonValue) -> Self {
        self.value = Some(value);
        self
    }

    /// Nothing to say beyond `ok`: `--quiet` drops it.
    fn is_bare(&self) -> bool {
        matches!(self.status, Status::Ok)
            && self.detail.is_none()
            && self.body.is_empty()
            && self.value.is_none()
    }
}

pub fn execute(opts: &CliOptions, out: &mut impl Write) -> Result<i32, String> {
    // JSON is for a parser: no escape sequences, no hyperlinks.
    let c = if opts.json {
        Colour::new(false)
    } else {
        colour()
    };
    let overall_start = Instant::now();

    // Checked before launch: a bad --retake or a takes script in --repl
    // should not cost a browser start.
    let plan = takes::plan(&opts.steps)?;
    if opts.json && (plan.is_some() || opts.plan) {
        return Err("--json does not cover 'record … takes' or --plan".to_string());
    }
    if opts.plan {
        // Before speech is warmed: a preview makes none.
        let Some(p) = &plan else {
            return Err("--plan needs a script with 'record <path> takes'".to_string());
        };
        takes::preview(p, opts, session_viewport(opts), out, &c)?;
        return Ok(0);
    }
    if let Some(tts) = &opts.tts {
        let mut texts = Vec::new();
        caption_texts(&opts.steps, &mut texts);
        tts.warm(&texts, opts.tts_refresh)?;
    }
    match &plan {
        Some(p) => {
            p.forced(&opts.retake)?;
            if opts.stream_stdin {
                return Err(
                    "'record … takes' needs a script: run it with -f, not --repl".to_string(),
                );
            }
        }
        None if !opts.retake.is_empty() => {
            return Err("--retake needs a script with 'record <path> takes'".to_string());
        }
        None => {}
    }

    let target_dir = if let Some(ref dir) = opts.user_data_dir {
        Some(dir.clone())
    } else if let Some(ref name) = opts.session_name {
        Some(browser::resolve_session_path(name)?)
    } else {
        None
    };

    if opts.verbose && !opts.json {
        let profile = match (&opts.session_name, &opts.user_data_dir) {
            _ if opts.cdp.is_some() => "attach".to_string(),
            (Some(name), _) => format!("session:{name}"),
            (None, Some(_)) => "custom-profile".to_string(),
            _ => "ephemeral".to_string(),
        };
        let _ = writeln!(out, "{}", c.gray(format!("launching [{profile}]")));
    }

    let (mut instance, mut session) = match &opts.cdp {
        Some(url) => BrowserInstance::attach(url)?,
        None => BrowserInstance::launch_with(
            opts.custom_browser.as_deref(),
            opts.headless,
            target_dir,
            &opts.browser_args,
            opts.webgl,
        )?,
    };
    session.set_default_timeout(opts.default_timeout_ms);
    // A session keeps its last `viewport`: Chrome's default window folds
    // responsive apps into their narrow layout between runs.
    if let Some((w, h)) = session_viewport(opts) {
        if let Err(e) = session.set_viewport(w, h) {
            shutdown(&mut instance, &mut session, opts);
            return Err(format!("saved viewport {w}x{h}: {e}"));
        }
    }
    if opts.deny_private {
        if let Err(e) = session.deny_private() {
            shutdown(&mut instance, &mut session, opts);
            return Err(format!("--deny-private: {e}"));
        }
    }
    for source in &opts.init_scripts {
        if let Err(e) = session.add_init_script(source) {
            shutdown(&mut instance, &mut session, opts);
            return Err(format!("--init-script: {e}"));
        }
    }

    let mut failures = 0;
    let mut step_num = 0;

    if let Some(plan) = &plan {
        let ran = takes::run(&mut session, plan, opts, &mut step_num, out, &c);
        shutdown(&mut instance, &mut session, opts);
        failures += ran?;
        return Ok(finish(failures, opts, overall_start, out, &c));
    }

    match execute_steps(
        &mut session,
        &opts.steps,
        opts,
        &mut step_num,
        &mut failures,
        out,
        &c,
    ) {
        Ok(Flow::Continue) => {}
        Ok(Flow::Stop) => {
            failures += finish_recording(&mut session, opts, out, &c);
            shutdown(&mut instance, &mut session, opts);
            return Ok(finish(failures, opts, overall_start, out, &c));
        }
        Err(e) => {
            let _ = finish_recording(&mut session, opts, out, &c);
            shutdown(&mut instance, &mut session, opts);
            return Err(e);
        }
    }

    // Streaming mode keeps the browser alive and executes one command per line,
    // so an interactive drive pays the ~1s launch cost once instead of per call.
    if opts.stream_stdin {
        for line in stdin_lines(opts.idle_timeout_ms) {
            let line = line.map_err(|e| format!("failed to read stdin: {e}"))?;
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
                // Clients wait for the marker after every line they send, no-ops included.
                if let Some(m) = &opts.end_marker {
                    let _ = writeln!(out, "{m}");
                    let _ = out.flush();
                }
                continue;
            }

            let parsed = match dsl::tokenize_line(trimmed)
                .and_then(|t| dsl::parse_tokens(&t, opts.default_timeout_ms))
            {
                Ok(steps) => steps,
                Err(e) => {
                    failures += 1;
                    report_err(out, &c, opts, None, &e);
                    if let Some(m) = &opts.end_marker {
                        let _ = writeln!(out, "{m}");
                    }
                    let _ = out.flush();
                    if !opts.keep_going {
                        break;
                    }
                    continue;
                }
            };

            let mut stop = false;
            for step in &parsed {
                step_num += 1;
                let started = Instant::now();
                let flow = run_step(&mut session, step, step_num, opts, out, &c);
                warn_gpu(&mut session, opts, out, &c);
                match flow {
                    Ok(Flow::Continue) => {}
                    Ok(Flow::Stop) => {
                        stop = true;
                        break;
                    }
                    Err(e) => {
                        failures += 1;
                        report_err(out, &c, opts, Some((step_num, step, started)), &e);
                        if !opts.keep_going {
                            stop = true;
                            break;
                        }
                    }
                }
            }
            if let Some(m) = &opts.end_marker {
                let _ = writeln!(out, "{m}");
            }
            let _ = out.flush();
            if stop {
                break;
            }
        }
    }

    failures += finish_recording(&mut session, opts, out, &c);
    shutdown(&mut instance, &mut session, opts);
    Ok(finish(failures, opts, overall_start, out, &c))
}

/// Lines from stdin. With an idle timeout they come through a reader thread,
/// and the iterator ends when none arrives in time, as at end of input.
fn stdin_lines(idle_ms: Option<u64>) -> Box<dyn Iterator<Item = std::io::Result<String>>> {
    let Some(ms) = idle_ms else {
        return Box::new(std::io::stdin().lines());
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines() {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let idle = std::time::Duration::from_millis(ms);
    Box::new(std::iter::from_fn(move || rx.recv_timeout(idle).ok()))
}

fn execute_steps(
    session: &mut CdpSession,
    steps: &[Step],
    opts: &CliOptions,
    step_num: &mut usize,
    failures: &mut usize,
    out: &mut impl Write,
    c: &Colour,
) -> Result<Flow, String> {
    for step in steps {
        *step_num += 1;
        let started = Instant::now();
        let flow = run_step(session, step, *step_num, opts, out, c);
        warn_gpu(session, opts, out, c);
        match flow {
            Ok(Flow::Continue) => {}
            Ok(Flow::Stop) => return Ok(Flow::Stop),
            Err(e) => {
                if opts.keep_going {
                    *failures += 1;
                    report_err(out, c, opts, Some((*step_num, step, started)), &e);
                } else {
                    // The run stops and main prints the error on stderr; a
                    // JSON reader still gets the failed step on stdout.
                    if opts.json {
                        report_err(out, c, opts, Some((*step_num, step, started)), &e);
                    }
                    return Err(e);
                }
            }
        }
    }
    // Still armed: the next command plays it, or `finish_recording` when the
    // run actually ends. Playing it here would spend a `--repl` scene on
    // about:blank before stdin is read.
    Ok(Flow::Continue)
}

enum Flow {
    Continue,
    Stop,
}

fn finish(
    failures: usize,
    opts: &CliOptions,
    started: Instant,
    out: &mut impl Write,
    c: &Colour,
) -> i32 {
    if opts.verbose && !opts.json {
        let _ = writeln!(
            out,
            "{}",
            c.gray(format!("done in {}", format_duration(started.elapsed())))
        );
    }
    i32::from(failures > 0)
}

/// Run one step and print exactly one line for it (plus any data payload).
///
/// Errors propagate to the caller, which decides between fail-fast and
/// `--keep-going`; in batch mode a step failure aborts, matching the fact that
/// every later step would be acting on state that never happened.
fn run_step(
    session: &mut CdpSession,
    step: &Step,
    step_num: usize,
    opts: &CliOptions,
    out: &mut impl Write,
    c: &Colour,
) -> Result<Flow, String> {
    let started = Instant::now();

    // A scene waits for the next goto or reload. Anything else means it
    // plays on this page, before that step.
    if !matches!(
        step,
        Step::Close
            | Step::Goto(_)
            | Step::Reload { .. }
            | Step::Scene { .. }
            | Step::Storage(_)
            | Step::Cookie(_)
            | Step::Header(_)
            | Step::InitScript { .. }
            | Step::Mock(_)
            | Step::Setup(_)
    ) {
        session.play_scene_here()?;
    }

    let outcome: Outcome = match step {
        Step::Close => return Ok(Flow::Stop),
        Step::Setup(inner) => return run_step(session, inner, step_num, opts, out, c),
        Step::Record { .. } | Step::RecordTakes { .. } if opts.cdp.is_some() => {
            return Err("record needs a browser belt launches: not with --cdp".to_string());
        }
        Step::RecordTakes { .. } => {
            return Err(
                "'record … takes' must be in the script itself, not in --repl or a nested step"
                    .to_string(),
            );
        }

        Step::Record { .. } | Step::RecordSpeed { .. } | Step::RecordDrop if opts.dry_run => {
            Outcome::with("skipped: dry run")
        }

        Step::Goto(url) => {
            session.navigate(url, opts.default_timeout_ms)?;
            let landed = session.current_url()?;
            // Chrome parks failed navigations on an error page rather than
            // reporting a failure, which otherwise reads as a clean `ok`.
            if landed.starts_with("chrome-error://") {
                return Err(format!("navigation to '{url}' failed (no response)"));
            }
            match redirect_note(url, &landed) {
                Some(note) => Outcome::warn(format!("{landed}\n{note}")).value(landed.into()),
                None => Outcome::with(landed),
            }
        }
        Step::Viewport { width, height } => {
            session.set_viewport(*width, *height)?;
            if let Some(name) = &opts.session_name {
                save_viewport(name, *width, *height)?;
            }
            Outcome::with(format!("{width}x{height}"))
        }
        Step::WaitFor {
            selector,
            timeout_ms,
        } => {
            session.wait_for(selector, *timeout_ms)?;
            Outcome::ok()
        }
        Step::WaitForUrl {
            substring,
            timeout_ms,
        } => Outcome::with(session.wait_for_url(substring, *timeout_ms)?),
        Step::WaitForHydration {
            quiet_ms,
            timeout_ms,
        } => {
            session.wait_for_quiet(*quiet_ms, *timeout_ms)?;
            Outcome::ok()
        }
        Step::WaitForNetworkIdle {
            quiet_ms,
            timeout_ms,
        } => {
            session.wait_for_network_idle(*quiet_ms, *timeout_ms)?;
            Outcome::ok()
        }
        Step::Wait { duration_ms } => {
            session.idle(*duration_ms)?;
            Outcome::ok()
        }
        Step::Record {
            path: Some(path),
            crf,
            music,
        } => {
            session.start_recording(path, *crf, music.as_deref())?;
            let mut note = format!("recording to {path}");
            if let Some(n) = crf {
                note.push_str(&format!(" crf {n}"));
            }
            if let Some(m) = music {
                note.push_str(&format!(" music {m}"));
            }
            Outcome::with(note)
        }
        Step::Record { path: None, .. } => recording_outcome(&session.stop_recording()?, c),
        Step::RecordSpeed { factor } => {
            session.set_record_speed(*factor)?;
            Outcome::with(format!("speed {factor}x"))
        }
        Step::RecordDrop => {
            session.drop_recording()?;
            Outcome::with("dropping until the next record step")
        }
        Step::If {
            selector,
            visible,
            then,
        } => {
            if session.is_visible(selector)? == *visible {
                return run_step(session, then, step_num, opts, out, c);
            }
            let state = if *visible { "not visible" } else { "visible" };
            Outcome::with(format!("skipped: '{selector}' is {state}"))
        }
        Step::Caption {
            text,
            duration_ms,
            hold,
            top,
            say,
        } => {
            // Narrate only what a recording keeps. A clip made here (not
            // warmed up front, e.g. in --repl) is cut out of the video.
            let clip = match &opts.tts {
                Some(tts) if session.is_recording() && !text.is_empty() => {
                    let from = record::now_secs();
                    let clip = tts.synth(say.as_deref().unwrap_or(text), opts.tts_refresh);
                    // Cut even on failure: --keep-going records on.
                    session.cut_recording(from);
                    Some(clip?)
                }
                _ => None,
            };
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a clip length is a few seconds, never negative"
            )]
            let spoken = clip
                .as_ref()
                .map_or(0, |c| (c.secs * 1000.0) as u64 + NARRATION_TAIL_MS);
            let shown = if *duration_ms > 0 {
                (*duration_ms).max(spoken)
            } else {
                0
            };
            session.caption(text, shown, clip.map(|c| c.path), *top)?;
            // Before the hold: a timed caption may be gone after it.
            let frame = match &opts.frames {
                Some(dir) if !text.is_empty() => Some(save_frame(session, dir, step_num, text)?),
                _ => None,
            };
            session.hold(if *hold { shown.max(spoken) } else { spoken })?;
            match frame {
                Some(path) => Outcome::with(linked(c, &path)),
                None => Outcome::ok(),
            }
        }
        Step::Highlight {
            selector,
            duration_ms,
            timeout_ms,
        } => {
            session.highlight(selector, *duration_ms, *timeout_ms)?;
            session.hold(*duration_ms)?;
            Outcome::ok()
        }
        Step::Scroll {
            selector,
            over_ms,
            timeout_ms,
        } => {
            session.scroll_to(selector, *over_ms, *timeout_ms)?;
            Outcome::ok()
        }
        Step::Zoom {
            selector,
            scale,
            over_ms,
            timeout_ms,
        } => {
            session.zoom_to(selector, *scale, *over_ms, *timeout_ms)?;
            Outcome::ok()
        }
        Step::ZoomOut { over_ms } => {
            session.zoom_out(*over_ms)?;
            Outcome::ok()
        }
        Step::Scene {
            title,
            entrance,
            edge,
            over_ms,
        } => {
            session.arm_scene(title.clone(), *entrance, *edge, *over_ms)?;
            Outcome::with(title.clone())
        }
        Step::Reload { timeout_ms } => Outcome::with(session.reload(*timeout_ms)?),
        Step::Click { selector } => {
            session.click(selector, opts.default_timeout_ms)?;
            ok_with_hit(session)
        }
        Step::Upload { selector, paths } => {
            Outcome::with(session.upload(selector, paths, opts.default_timeout_ms)?)
        }
        Step::Hover { selector } => {
            session.hover(selector, opts.default_timeout_ms)?;
            Outcome::ok()
        }
        Step::MouseDown { at } => {
            session.mouse_down(pointer(at), opts.default_timeout_ms)?;
            Outcome::ok()
        }
        Step::MouseMove {
            x,
            y,
            steps,
            over_ms,
        } => {
            session.mouse_move(*x, *y, *steps, *over_ms)?;
            Outcome::ok()
        }
        Step::MouseUp => {
            session.mouse_up()?;
            Outcome::ok()
        }
        Step::Drag {
            from,
            to,
            steps,
            over_ms,
        } => {
            session.drag(
                pointer(from),
                pointer(to),
                *steps,
                *over_ms,
                opts.default_timeout_ms,
            )?;
            Outcome::ok()
        }
        Step::Press { chord } => {
            session.press(chord)?;
            Outcome::ok()
        }
        Step::Type {
            selector,
            text,
            clear,
        } => {
            session.type_text(selector, text, *clear, opts.default_timeout_ms)?;
            ok_with_hit(session)
        }
        Step::TypeEnv {
            selector,
            var,
            clear,
        } => {
            // The error names the variable, never a value.
            let text = std::env::var(var)
                .map_err(|_| format!("environment variable '{var}' is not set"))?;
            session.type_text(selector, &text, *clear, opts.default_timeout_ms)?;
            ok_with_hit(session)
        }
        Step::Eval { expr } => {
            let v = session.evaluate_step(expr)?;
            Outcome::with(cap(&v.to_json_string())).value(v)
        }
        Step::Snapshot { all } => {
            // One extra node tells a full page from one that just fits.
            let mut nodes = session.snapshot(*all, SNAPSHOT_NODE_LIMIT + 1)?;
            let cut = nodes.len() > SNAPSHOT_NODE_LIMIT;
            nodes.truncate(SNAPSHOT_NODE_LIMIT);
            let listed = node_list(nodes.iter());
            if cut {
                Outcome::warn(format!(
                    "first {SNAPSHOT_NODE_LIMIT} nodes shown; use find <text> for the rest"
                ))
            } else {
                Outcome::with(format!(
                    "{} node{}",
                    nodes.len(),
                    if nodes.len() == 1 { "" } else { "s" }
                ))
            }
            .body(listed.0)
            .value(listed.1)
        }
        Step::Find { query } => {
            // The whole tree is numbered, so a match keeps a ref `click` accepts.
            let all = session.snapshot(false, usize::MAX)?;
            let needle = query.to_lowercase();
            let hits: Vec<_> = all
                .iter()
                .filter(|n| {
                    n.name.to_lowercase().contains(&needle) || n.role.to_lowercase() == needle
                })
                .collect();
            let listed = node_list(hits.iter().take(FIND_LIMIT).copied());
            if hits.len() > FIND_LIMIT {
                Outcome::warn(format!(
                    "{} matches, first {FIND_LIMIT} shown; narrow the query",
                    hits.len()
                ))
            } else {
                Outcome::with(format!(
                    "{} match{}",
                    hits.len(),
                    if hits.len() == 1 { "" } else { "es" }
                ))
            }
            .body(listed.0)
            .value(listed.1)
        }
        Step::Frame { target } => Outcome::with(session.target_frame(target.as_deref())?),
        Step::Url => Outcome::with(session.current_url()?),
        Step::Title => Outcome::with(session.title()?),
        Step::Text { selector } => Outcome::ok().body(vec![
            session.page_text(selector.as_deref(), opts.default_timeout_ms)?
        ]),
        Step::Markdown { selector } => Outcome::ok().body(vec![
            session.page_markdown(selector.as_deref(), opts.default_timeout_ms)?
        ]),
        Step::Dialog { accept, text } => {
            session.set_dialog_policy(*accept, text.clone());
            Outcome::with(if *accept {
                "dialogs: accept"
            } else {
                "dialogs: dismiss"
            })
        }
        Step::A11y => {
            let found = session.a11y()?;
            if found.is_empty() {
                Outcome::with("no issues in basic checks (not a WCAG audit)")
            } else {
                Outcome::warn(format!("{} issues\n{found}", found.lines().count()))
            }
        }
        Step::Console { mode } => {
            session.drain_events()?;
            let rendered = render_console(session.console_entries(), *mode);
            if let ConsoleMode::Clear = mode {
                session.clear_console();
            }
            let value =
                JsonValue::Array(rendered.lines.iter().map(|l| l.as_str().into()).collect());
            Outcome::with(rendered.summary)
                .body(rendered.lines)
                .value(value)
        }
        Step::Screenshot {
            path,
            full_page,
            selector,
        } => {
            let bytes = session.capture_screenshot(*full_page, selector.as_deref())?;
            fs::write(path, &bytes)
                .map_err(|e| format!("failed to save screenshot to '{path}': {e}"))?;
            let where_ = linked(c, path);
            let size = format_size(bytes.len() as u64);
            if bytes.len() < NEAR_BLANK_PNG_BYTES {
                Outcome::warn(format!("{where_} (near-blank, {size})"))
            } else {
                Outcome::with(format!("{where_} ({size})"))
            }
            .value(saved_file(c, path, bytes.len()))
        }
        Step::Pdf { path } => {
            let bytes = session.print_to_pdf()?;
            fs::write(path, &bytes).map_err(|e| format!("failed to save PDF to '{path}': {e}"))?;
            Outcome::with(format!(
                "{} ({})",
                linked(c, path),
                format_size(bytes.len() as u64)
            ))
            .value(saved_file(c, path, bytes.len()))
        }
        Step::ExpectText {
            selector,
            text,
            timeout_ms,
        } => {
            session.expect_text(selector, text, *timeout_ms)?;
            Outcome::ok()
        }
        Step::ExpectAttr {
            selector,
            name,
            value,
            timeout_ms,
        } => {
            session.expect_attr(selector, name, value, *timeout_ms)?;
            Outcome::ok()
        }
        Step::ExpectCount {
            selector,
            count,
            timeout_ms,
        } => {
            session.expect_count(selector, *count, *timeout_ms)?;
            Outcome::ok()
        }
        Step::Select { selector, option } => {
            Outcome::with(session.select_option(selector, option, opts.default_timeout_ms)?)
        }
        Step::Check { selector, on } => {
            session.set_checked(selector, *on, opts.default_timeout_ms)?;
            ok_with_hit(session)
        }
        Step::Storage(op) => {
            session.queue_storage(op);
            Outcome::with("applies at the next goto or reload")
        }
        Step::Cookie(op) => {
            let url = session.cookie(op)?;
            if url.is_empty() {
                Outcome::ok()
            } else {
                Outcome::with(url)
            }
        }
        Step::Header(op) => {
            session.header(op)?;
            Outcome::ok()
        }
        Step::InitScript { path } => {
            let source = fs::read_to_string(path)
                .map_err(|e| format!("failed to read init script '{path}': {e}"))?;
            session.add_verb_init_script(source)?;
            Outcome::with("applies at the next goto or reload")
        }
        Step::Emulate(emulation) => {
            session.emulate(emulation)?;
            Outcome::ok()
        }
        Step::Tabs => Outcome::ok().body(vec![session.tabs()?]),
        Step::Tab { pick, timeout_ms } => {
            Outcome::with(session.switch_tab(pick, *timeout_ms, &opts.init_scripts)?)
        }
        Step::Requests { filter } => {
            // Events since the last command are still unread on the socket.
            session.drain_events()?;
            Outcome::ok().body(vec![session.net_log().render(filter.as_deref())])
        }
        Step::Har { path } => {
            session.drain_events()?;
            let n = session.net_log().write_har(path)?;
            Outcome::with(format!("{n} requests to {}", linked(c, path)))
        }
        Step::Mock(None) => {
            session.clear_mocks()?;
            Outcome::with("mocks cleared")
        }
        Step::Mock(Some(mock)) => {
            let pattern = mock.pattern.clone();
            let abort = matches!(mock.action, network::MockAction::Abort);
            let mime = session.add_mock(mock.clone())?;
            Outcome::with(if abort {
                format!("{pattern}: fails")
            } else {
                format!("{pattern}: {mime}")
            })
        }
        Step::Html { path } => match path {
            Some(p) => {
                let html = session.get_html()?;
                fs::write(p, html.as_bytes())
                    .map_err(|e| format!("failed to write HTML to '{p}': {e}"))?;
                Outcome::with(linked(c, p))
            }
            None => Outcome::ok().body(vec![session.get_html()?]),
        },
    };

    report(out, c, opts, Some((step_num, step, started)), &outcome);

    // Shown even with --quiet: the page changed without the agent asking.
    for note in session.take_dialogs() {
        if opts.json {
            let _ = writeln!(
                out,
                "{}",
                json_line(&[("event", "dialog".into()), ("value", note.into())])
            );
        } else {
            let _ = writeln!(out, "{} dialog {note}", c.yellow("note"));
        }
    }

    Ok(Flow::Continue)
}

/// Which step a line reports: its number, the step, and when it started.
type StepRef<'a> = Option<(usize, &'a Step, Instant)>;

/// Print a step's outcome: body lines then `ok|warn [detail]`, or with
/// `--json` one object. In quiet mode only payload-bearing steps speak; bare
/// acknowledgements are pure noise once a caller trusts the exit code.
fn report(out: &mut impl Write, c: &Colour, opts: &CliOptions, at: StepRef<'_>, o: &Outcome) {
    if opts.json {
        if opts.quiet && o.is_bare() {
            return;
        }
        let warn = matches!(o.status, Status::Warn);
        let value = o
            .value
            .clone()
            .or_else(|| (!o.body.is_empty()).then(|| o.body.join("\n").into()))
            .or_else(|| o.detail.clone().filter(|_| !warn).map(Into::into));
        let mut fields = step_fields(at);
        fields.push(("ok", true.into()));
        if warn {
            fields.push(("warn", o.detail.clone().unwrap_or_default().into()));
        }
        if let Some(v) = value {
            fields.push(("value", v));
        }
        push_ms(&mut fields, at);
        let _ = writeln!(out, "{}", json_line(&fields));
        return;
    }
    for line in &o.body {
        let _ = writeln!(out, "{line}");
    }
    // The body already is the payload: `text` under -q prints only the text.
    if opts.quiet && matches!(o.status, Status::Ok) && o.detail.is_none() {
        return;
    }
    let word = status_word(&o.status, c);
    let (prefix, suffix) = match at {
        Some((n, step, started)) if opts.verbose => (
            format!("[{n}] {} ", step.verb()),
            c.gray(format!(" ({})", format_duration(started.elapsed()))),
        ),
        _ => (String::new(), String::new()),
    };
    match &o.detail {
        Some(d) => {
            let _ = writeln!(out, "{prefix}{word} {d}{suffix}");
        }
        None => {
            let _ = writeln!(out, "{prefix}{word}{suffix}");
        }
    }
}

/// Print a failed step (or a `--repl` line that did not parse).
fn report_err(out: &mut impl Write, c: &Colour, opts: &CliOptions, at: StepRef<'_>, e: &str) {
    if opts.json {
        let mut fields = step_fields(at);
        fields.push(("ok", false.into()));
        fields.push(("error", e.into()));
        push_ms(&mut fields, at);
        let _ = writeln!(out, "{}", json_line(&fields));
    } else {
        let _ = writeln!(out, "{} {e}", c.red("err"));
    }
}

fn step_fields(at: StepRef<'_>) -> Vec<(&'static str, JsonValue)> {
    match at {
        #[expect(clippy::cast_precision_loss, reason = "a step count is small")]
        Some((n, step, _)) => vec![
            ("step", JsonValue::Number(n as f64)),
            ("verb", step.verb().into()),
        ],
        None => Vec::new(),
    }
}

fn push_ms(fields: &mut Vec<(&'static str, JsonValue)>, at: StepRef<'_>) {
    if let Some((_, _, started)) = at {
        #[expect(clippy::cast_precision_loss, reason = "milliseconds of one step")]
        let ms = started.elapsed().as_millis() as f64;
        fields.push(("ms", JsonValue::Number(ms)));
    }
}

/// One JSON object on one line, keys in the given order (`JsonValue` sorts
/// them, and `step`, `verb`, `ok` read best first).
fn json_line(fields: &[(&str, JsonValue)]) -> String {
    let inner: Vec<String> = fields
        .iter()
        .map(|(k, v)| format!("\"{}\":{}", json::escape_str(k), v.to_json_string()))
        .collect();
    format!("{{{}}}", inner.join(","))
}

/// Snapshot nodes as `eN role "name"` lines, and as objects for `--json`.
fn node_list<'a>(nodes: impl Iterator<Item = &'a cdp::SnapshotNode>) -> (Vec<String>, JsonValue) {
    let (lines, objects) = nodes
        .map(|n| {
            (
                format!("{} {} \"{}\"", n.reference, n.role, n.name),
                json::obj([
                    ("ref", n.reference.as_str().into()),
                    ("role", n.role.as_str().into()),
                    ("name", n.name.as_str().into()),
                ]),
            )
        })
        .unzip();
    (lines, JsonValue::Array(objects))
}

/// `{"path": <absolute>, "bytes": n}` for a file a step wrote.
fn saved_file(c: &Colour, path: &str, bytes: usize) -> JsonValue {
    #[expect(clippy::cast_precision_loss, reason = "a file size well under 2^53")]
    let bytes = bytes as f64;
    // Colour is off under --json, so `linked` is the bare path.
    json::obj([("path", linked(c, path).into()), ("bytes", bytes.into())])
}

/// Every caption text, including one behind `if`/`unless`.
fn caption_texts(steps: &[Step], texts: &mut Vec<String>) {
    for step in steps {
        match step {
            Step::Caption { text, say, .. } => {
                texts.push(say.clone().unwrap_or_else(|| text.clone()));
            }
            Step::If { then, .. } => caption_texts(std::slice::from_ref(then), texts),
            Step::Setup(inner) => caption_texts(std::slice::from_ref(inner), texts),
            _ => {}
        }
    }
}

fn pointer(at: &Point) -> cdp::PointerAt<'_> {
    match at {
        Point::Locator(spec) => cdp::PointerAt::Locator(spec),
        Point::At { x, y } => cdp::PointerAt::Xy(*x, *y),
    }
}

/// `scheme://host[:port]` of an http(s) URL, lowercased and without a default
/// port; `None` for data:, about: and the like.
fn origin(url: &str) -> Option<String> {
    let (scheme, rest, default_port) = match url.split_once("://")? {
        (s, r) if s.eq_ignore_ascii_case("http") => ("http", r, ":80"),
        (s, r) if s.eq_ignore_ascii_case("https") => ("https", r, ":443"),
        _ => return None,
    };
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, h)| h)
        .to_ascii_lowercase();
    let host = host.strip_suffix(default_port).unwrap_or(&host);
    Some(format!("{scheme}://{host}"))
}

/// A `goto` that ends on another origin usually hit a sign-in wall, and the
/// steps after it would act on the wrong page.
fn redirect_note(asked: &str, landed: &str) -> Option<String> {
    let (from, to) = (origin(asked)?, origin(landed)?);
    (from != to).then(|| {
        format!("landed on {to}, not {from} (a sign-in redirect? the session may have expired)")
    })
}

fn recording_outcome(done: &record::Finished, c: &Colour) -> Outcome {
    let mut detail = if done.encoded {
        linked(c, &done.path)
    } else {
        format!(
            "frames + frames.ffconcat in {} (no ffmpeg, or not a .mp4/.mov/.webm/.gif/.mkv path)",
            linked(c, &done.path)
        )
    };
    if let Some(vtt) = &done.subtitles {
        detail.push_str(&format!(" + captions {}", linked(c, vtt)));
    }
    for note in &done.notes {
        detail.push_str(&format!("; {note}"));
    }
    let value = JsonValue::from(linked(c, &done.path));
    if done.encoded && done.notes.is_empty() {
        Outcome::with(detail).value(value)
    } else {
        Outcome::warn(detail).value(value)
    }
}

fn status_word(status: &Status, c: &Colour) -> String {
    match status {
        Status::Ok => c.green("ok"),
        Status::Warn => c.yellow("warn"),
    }
}

/// `ok`, or `ok <role> "<name>"` when a `role=` locator landed on an element
/// whose name differs from the one queried: a wrong target is visible at once.
fn ok_with_hit(session: &mut CdpSession) -> Outcome {
    match session.take_hit_note() {
        Some(h) => Outcome::with(h),
        None => Outcome::ok(),
    }
}

/// A script that ends mid-recording still gets its video. Returns the
/// failures to add, so a failed encode fails the run's exit code.
/// Print GPU-process failures Chrome wrote since the last step.
fn warn_gpu(session: &mut CdpSession, opts: &CliOptions, out: &mut impl Write, c: &Colour) {
    for line in session.take_gpu_notes() {
        if opts.json {
            let _ = writeln!(
                out,
                "{}",
                json_line(&[("event", "gpu".into()), ("warn", line.into())])
            );
        } else {
            let _ = writeln!(out, "{} {line}", c.yellow("warn"));
        }
    }
}

fn finish_recording(
    session: &mut CdpSession,
    opts: &CliOptions,
    out: &mut impl Write,
    c: &Colour,
) -> usize {
    warn_gpu(session, opts, out, c);
    // Not tied to one step: with --json these carry `verb` but no `step`.
    let ended = |out: &mut dyn Write, verb: &str, result: Result<&Outcome, &str>| {
        if opts.json {
            let mut fields = vec![("verb", verb.into())];
            match result {
                Ok(o) => {
                    fields.push(("ok", true.into()));
                    if matches!(o.status, Status::Warn) {
                        fields.push(("warn", o.detail.clone().unwrap_or_default().into()));
                    }
                    if let Some(v) = &o.value {
                        fields.push(("value", v.clone()));
                    }
                }
                Err(e) => {
                    fields.push(("ok", false.into()));
                    fields.push(("error", e.into()));
                }
            }
            let _ = writeln!(out, "{}", json_line(&fields));
        } else {
            let _ = match result {
                Ok(o) => writeln!(
                    out,
                    "{} {verb} {}",
                    status_word(&o.status, c),
                    o.detail.as_deref().unwrap_or_default()
                ),
                Err(e) => writeln!(out, "{} {verb} {e}", c.red("err")),
            };
        }
    };
    let scene_failed = session
        .play_scene_here()
        .map_err(|e| ended(out, "scene", Err(&e)))
        .is_err();
    if !session.is_recording() {
        return usize::from(scene_failed);
    }
    match session.stop_recording() {
        Ok(done) => {
            ended(out, "record", Ok(&recording_outcome(&done, c)));
            usize::from(scene_failed)
        }
        Err(e) => {
            ended(out, "record", Err(&e));
            1
        }
    }
}

/// Absolute path, rendered as an OSC 8 hyperlink for humans and as plain text
/// whenever colour is off — which is exactly when something is parsing it.
fn linked(c: &Colour, path: &str) -> String {
    let absolute = fs::canonicalize(path).map_or_else(
        |_| {
            std::env::current_dir().map_or_else(
                |_| path.to_string(),
                |d| d.join(Path::new(path)).display().to_string(),
            )
        },
        |p| p.display().to_string(),
    );

    c.link(&absolute, file_uri(Path::new(&absolute)))
}

struct RenderedConsole {
    lines: Vec<String>,
    summary: String,
}

/// Collapse repeats and truncate stacks so a noisy page costs a few lines
/// rather than a few hundred.
fn render_console(entries: &[ConsoleEntry], mode: ConsoleMode) -> RenderedConsole {
    if let ConsoleMode::Clear = mode {
        return RenderedConsole {
            lines: Vec::new(),
            summary: "console cleared".to_string(),
        };
    }

    let full = matches!(mode, ConsoleMode::Full);
    let selected: Vec<&ConsoleEntry> = entries.iter().filter(|e| full || e.is_error()).collect();

    if selected.is_empty() {
        return RenderedConsole {
            lines: Vec::new(),
            summary: if full {
                "no console output".to_string()
            } else {
                "no errors".to_string()
            },
        };
    }

    let mut lines: Vec<String> = Vec::new();
    let mut counts: Vec<usize> = Vec::new();

    for entry in &selected {
        let text = if full {
            entry.text.clone()
        } else {
            truncate(entry.text.replace('\n', " ").trim(), CONSOLE_LINE_LIMIT)
        };
        let line = format!("{}: {}", entry.level, text);
        match lines.iter().position(|l| *l == line) {
            Some(i) if !full => counts[i] += 1,
            _ => {
                lines.push(line);
                counts.push(1);
            }
        }
    }

    let rendered = lines
        .into_iter()
        .zip(counts)
        .map(|(line, n)| {
            if n > 1 {
                format!("{line} (×{n})")
            } else {
                line
            }
        })
        .collect();

    RenderedConsole {
        lines: rendered,
        summary: format!(
            "{} {}",
            selected.len(),
            if full { "entries" } else { "errors" }
        ),
    }
}

/// Screenshot for `--frames`: `<dir>/<step>-<first words>.png`, sorted in
/// script order.
fn save_frame(
    session: &mut CdpSession,
    dir: &str,
    step: usize,
    text: &str,
) -> Result<String, String> {
    let slug: Vec<String> = text
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(6)
        .map(str::to_lowercase)
        .collect();
    fs::create_dir_all(dir).map_err(|e| format!("failed to create '{dir}': {e}"))?;
    let path = format!(
        "{}/{step:03}-{}.png",
        dir.trim_end_matches('/'),
        slug.join("-")
    );
    let png = session.capture_screenshot(false, None)?;
    fs::write(&path, png).map_err(|e| format!("failed to save frame '{path}': {e}"))?;
    Ok(path)
}

/// The file in a session's profile that keeps its last `viewport`.
fn viewport_file(session: &str) -> Option<std::path::PathBuf> {
    browser::resolve_session_path(session)
        .ok()
        .map(|d| d.join("belt-viewport"))
}

/// The viewport a run starts with: its session's last `viewport`.
fn session_viewport(opts: &CliOptions) -> Option<(u32, u32)> {
    opts.session_name.as_deref().and_then(saved_viewport)
}

fn saved_viewport(session: &str) -> Option<(u32, u32)> {
    let text = fs::read_to_string(viewport_file(session)?).ok()?;
    let (w, h) = text.trim().split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn save_viewport(session: &str, width: u32, height: u32) -> Result<(), String> {
    let Some(path) = viewport_file(session) else {
        return Ok(());
    };
    // With --user-data-dir the session folder may not exist yet.
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    fs::write(&path, format!("{width}x{height}"))
        .map_err(|e| format!("failed to save the viewport to '{}': {e}", path.display()))
}

/// `eval` output capped at `EVAL_LIMIT`, naming how much was cut.
fn cap(s: &str) -> String {
    let n = s.chars().count();
    if n <= EVAL_LIMIT {
        return s.to_string();
    }
    let head: String = s.chars().take(EVAL_LIMIT).collect();
    format!("{head}\n[truncated {} chars]", n - EVAL_LIMIT)
}

fn truncate(s: &str, limit: usize) -> String {
    if s.chars().count() <= limit {
        return s.to_string();
    }
    let head: String = s.chars().take(limit).collect();
    format!("{head}…")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cdp::WebSocketClient;
    use std::io::Read;
    use std::net::TcpListener;
    use std::thread;

    fn reported(opts: &CliOptions, o: &Outcome) -> String {
        let mut out = Vec::new();
        let step = Step::Url;
        report(
            &mut out,
            &Colour::new(false),
            opts,
            Some((3, &step, Instant::now())),
            o,
        );
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn json_lines_keep_step_verb_ok_first() {
        let mut opts = cli::test_options();
        opts.json = true;
        let line = reported(&opts, &Outcome::with("https://a.test/"));
        assert!(
            line.starts_with(r#"{"step":3,"verb":"url","ok":true,"value":"https://a.test/","ms":"#),
            "{line}"
        );
        let parsed = json::parse(line.trim()).unwrap();
        assert_eq!(
            parsed.get("value").and_then(JsonValue::as_str),
            Some("https://a.test/")
        );

        // A structured value wins over the text; body lines join into one string.
        let v = reported(&opts, &Outcome::with("2").value(JsonValue::Number(2.0)));
        assert!(v.contains(r#""value":2,"#), "{v}");
        let body = reported(&opts, &Outcome::ok().body(vec!["a".into(), "b".into()]));
        assert!(body.contains(r#""value":"a\nb""#), "{body}");
        assert_eq!(body.lines().count(), 1);

        let warn = reported(&opts, &Outcome::warn("near-blank"));
        assert!(
            warn.contains(r#""ok":true,"warn":"near-blank","ms""#),
            "{warn}"
        );

        let mut out = Vec::new();
        let step = Step::Url;
        report_err(
            &mut out,
            &Colour::new(false),
            &opts,
            Some((4, &step, Instant::now())),
            "no \"x\"",
        );
        let err = json::parse(String::from_utf8(out).unwrap().trim()).unwrap();
        assert_eq!(err.get("ok"), Some(&JsonValue::Bool(false)));
        assert_eq!(
            err.get("error").and_then(JsonValue::as_str),
            Some("no \"x\"")
        );

        // -q drops bare acknowledgements, in JSON too.
        opts.quiet = true;
        assert_eq!(reported(&opts, &Outcome::ok()), "");
        assert!(!reported(&opts, &Outcome::ok().body(vec!["t".into()])).is_empty());
    }

    #[test]
    fn quiet_text_prints_a_body_without_its_ok() {
        let mut opts = cli::test_options();
        assert_eq!(
            reported(&opts, &Outcome::ok().body(vec!["Welcome".into()])),
            "Welcome\nok\n"
        );
        opts.quiet = true;
        assert_eq!(
            reported(&opts, &Outcome::ok().body(vec!["Welcome".into()])),
            "Welcome\n"
        );
        assert_eq!(reported(&opts, &Outcome::ok()), "");
        opts.verbose = true;
        opts.quiet = false;
        assert!(reported(&opts, &Outcome::with("x")).starts_with("[3] url ok x ("));
    }

    #[test]
    fn cap_names_what_it_cut() {
        assert_eq!(cap("abc"), "abc");
        let long = "x".repeat(EVAL_LIMIT + 5);
        assert!(cap(&long).ends_with("\n[truncated 5 chars]"));
    }

    #[test]
    fn origin_is_scheme_host_and_port() {
        assert_eq!(
            origin("http://localhost:3000/import?x=1"),
            Some("http://localhost:3000".to_string())
        );
        assert_eq!(
            origin("https://a.test#top"),
            Some("https://a.test".to_string())
        );
        assert_eq!(redirect_note("HTTP://A.Test:80/x", "http://a.test/y"), None);
        assert_eq!(
            redirect_note("https://a.test:443/", "https://a.test/"),
            None
        );
        assert!(redirect_note("https://a.test:8443/", "https://a.test/").is_some());
        assert_eq!(origin("data:text/html,<p>"), None);
        assert_eq!(
            redirect_note("http://localhost:3000/import", "http://localhost:5001/Account/Login"),
            Some("landed on http://localhost:5001, not http://localhost:3000 (a sign-in redirect? the session may have expired)".to_string())
        );
        assert_eq!(
            redirect_note("http://localhost:3000/a", "http://localhost:3000/b"),
            None
        );
        assert_eq!(redirect_note("data:text/html,x", "about:blank"), None);
    }

    #[test]
    fn help_and_version_write_to_out_buffer() {
        let mut out = Vec::new();
        let code = run(&["--version".to_string()], &mut out).unwrap();
        assert_eq!(code, 0);
        assert!(String::from_utf8(out)
            .unwrap()
            .starts_with("belt-webdriver "));

        let mut help_out = Vec::new();
        let code = run(&["--help".to_string()], &mut help_out).unwrap();
        assert_eq!(code, 0);
        assert!(String::from_utf8(help_out).unwrap().contains("USAGE:"));

        let mut plain_help = Vec::new();
        cli::print_help(&mut plain_help, &Colour::new(false));
        let plain_str = String::from_utf8(plain_help).unwrap();
        assert!(plain_str.contains("USAGE:"));
        assert!(!plain_str.contains('\x1b'));
    }

    #[test]
    fn keep_going_continues_past_failing_batch_step() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            ws::accept_handshake(&mut sock);

            // Read a whole masked client frame. A request over 125 bytes has a
            // 16-bit length; leaving it unread resets the socket on Windows and macOS.
            let read_frame = |sock: &mut std::net::TcpStream| {
                let mut hdr = [0u8; 2];
                sock.read_exact(&mut hdr).unwrap();
                let mut len = (hdr[1] & 0x7f) as usize;
                if len == 126 {
                    let mut ext = [0u8; 2];
                    sock.read_exact(&mut ext).unwrap();
                    len = u16::from_be_bytes(ext) as usize;
                }
                let mut body = vec![0u8; 4 + len];
                sock.read_exact(&mut body).unwrap();
            };

            // Read first CDP request (id=1, failing eval)
            read_frame(&mut sock);

            let err_reply = br#"{"id":1,"error":{"message":"synthetic failure"}}"#;
            let mut frame = vec![0x81, u8::try_from(err_reply.len()).unwrap()];
            frame.extend_from_slice(err_reply);
            sock.write_all(&frame).unwrap();

            // Read second CDP request (id=2, succeeding eval)
            read_frame(&mut sock);

            let ok_reply = br#"{"id":2,"result":{"result":{"value":42}}}"#;
            let mut frame2 = vec![0x81, u8::try_from(ok_reply.len()).unwrap()];
            frame2.extend_from_slice(ok_reply);
            sock.write_all(&frame2).unwrap();
        });

        let ws = WebSocketClient::connect("127.0.0.1", port, "/devtools/page/1").unwrap();
        let mut session = CdpSession::new(ws);
        let steps = vec![
            Step::Eval {
                expr: "bad()".to_string(),
            },
            Step::Eval {
                expr: "40 + 2".to_string(),
            },
        ];
        let opts = CliOptions {
            custom_browser: None,
            browser_args: Vec::new(),
            webgl: false,
            deny_private: false,
            idle_timeout_ms: None,
            default_timeout_ms: 5_000,
            headless: true,
            quiet: false,
            verbose: false,
            session_name: None,
            user_data_dir: None,
            steps: steps.clone(),
            keep_going: true,
            stream_stdin: false,
            end_marker: None,
            tts: None,
            tts_refresh: false,
            dry_run: false,
            init_scripts: Vec::new(),
            frames: None,
            retake: Vec::new(),
            retakes: 1,
            plan: false,
            json: false,
            cdp: None,
        };

        let mut step_num = 0;
        let mut failures = 0;
        let mut out = Vec::new();
        let c = Colour::new(false);

        let flow = execute_steps(
            &mut session,
            &steps,
            &opts,
            &mut step_num,
            &mut failures,
            &mut out,
            &c,
        )
        .unwrap();
        assert!(matches!(flow, Flow::Continue));
        assert_eq!(failures, 1);
        assert_eq!(step_num, 2);

        let output = String::from_utf8(out).unwrap();
        assert!(output.contains("err CDP Runtime.evaluate error: synthetic failure"));
        assert!(output.contains("ok 42"));

        server.join().unwrap();
    }
}
