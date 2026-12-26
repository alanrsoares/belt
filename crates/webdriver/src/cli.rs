//! Command-line argument parsing, persistent sessions, and help definitions.

use crate::dsl::{self, Step};
use local_common::term::Colour;
use std::fs;
use std::io::Write;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct CliOptions {
    pub custom_browser: Option<String>,
    /// Extra flags handed to the browser binary verbatim.
    pub browser_args: Vec<String>,
    /// Omit the built-in `--disable-gpu`, so a page can create a WebGL context.
    pub webgl: bool,
    pub default_timeout_ms: u64,
    pub headless: bool,
    pub quiet: bool,
    pub verbose: bool,
    pub session_name: Option<String>,
    pub user_data_dir: Option<PathBuf>,
    pub steps: Vec<Step>,
    /// Keep running after a failed step instead of aborting the batch.
    pub keep_going: bool,
    /// Read and execute one command per line from stdin, streaming results back
    /// as each finishes, so the browser stays open across an interactive drive.
    pub stream_stdin: bool,
    /// In `--repl`, print this line after each stdin command so a driver can
    /// tell where one command's output ends.
    pub end_marker: Option<String>,
    /// Speak each caption shown while recording, and mix it into the video.
    pub tts: Option<crate::tts::Tts>,
    /// Make every caption's speech again instead of reading the cache.
    pub tts_refresh: bool,
    /// Skip `record` steps and speech, to check a script quickly.
    pub dry_run: bool,
    /// JavaScript run in every new document, before the page's own scripts.
    pub init_scripts: Vec<String>,
    /// Save a screenshot here at each caption: a contact sheet of the video.
    pub frames: Option<String>,
    /// `--retake`: takes to record again although cached.
    pub retake: Vec<String>,
    /// How many times a failed take is tried again in the same run.
    pub retakes: usize,
    /// `--plan`: print which takes would record, without recording.
    pub plan: bool,
    /// `--json`: one JSON object per step instead of text lines.
    pub json: bool,
    /// `--cdp`: drive the browser at this `DevTools` URL instead of launching one.
    pub cdp: Option<String>,
    /// `--deny-private`: refuse requests to private, loopback and
    /// link-local addresses.
    pub deny_private: bool,
    /// `--idle-timeout`: in `--repl`, exit once no command came for this long.
    pub idle_timeout_ms: Option<u64>,
}

#[derive(Debug)]
pub enum Action {
    Run(Box<CliOptions>),
    ListSessions,
    ClearSession(String),
    /// Delete sessions last used longer ago than this; `dry_run` only lists them.
    PruneSessions {
        older_than_ms: u64,
        dry_run: bool,
    },
    Help,
    Version,
}

use local_common::{split_flag, ArgCursor};

/// Default options, for tests of what a run does with them.
#[cfg(test)]
pub(crate) fn test_options() -> CliOptions {
    match parse_args(&["about:blank".to_string()]) {
        Ok(Action::Run(opts)) => *opts,
        _ => panic!("default options parse"),
    }
}

pub fn parse_args(args: &[String]) -> Result<Action, String> {
    parse(args.to_vec())
}

pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Action, String> {
    let mut cursor = ArgCursor::new(args.into_iter());

    let mut custom_browser = None;
    let mut browser_args: Vec<String> = Vec::new();
    let mut webgl = false;
    let mut deny_private = false;
    let mut idle_timeout_ms = None;
    let mut default_timeout_ms = 30_000;
    let mut headless = true;
    let mut quiet = false;
    let mut verbose = false;
    let mut session_name = None;
    let mut user_data_dir = None;
    let mut script_file = None;
    let mut vars = dsl::Vars::new();
    let mut read_stdin = false;
    let mut keep_going = false;
    let mut end_marker = None;
    let mut tts = None;
    let mut tts_refresh = false;
    let mut dry_run = false;
    let mut init_scripts = Vec::new();
    let mut frames = None;
    let mut retake = Vec::new();
    let mut retakes = 1;
    let mut plan = false;
    let mut json = false;
    let mut cdp: Option<String> = None;
    let mut prune = false;
    let mut older_than_ms = None;

    let mut step_tokens = Vec::new();
    let mut has_args = false;

    while let Some(arg) = cursor.next() {
        has_args = true;
        let (flag, inline) = split_flag(&arg);

        match flag {
            "-h" | "--help" | "help" => return Ok(Action::Help),
            "-V" | "--version" | "version" => return Ok(Action::Version),
            "--list-sessions" | "sessions" => return Ok(Action::ListSessions),
            "--clear-session" => {
                let name = cursor
                    .require_value("--clear-session", inline)
                    .map_err(|_| "--clear-session requires a session name".to_string())?;
                return Ok(Action::ClearSession(name));
            }
            "--prune-sessions" => {
                prune = true;
            }
            "--older-than" => {
                let dur = cursor
                    .require_value("--older-than", inline)
                    .map_err(|_| "--older-than requires a duration (e.g. 30d, 12h)".to_string())?;
                older_than_ms = Some(dsl::parse_duration_ms(&dur)?);
            }
            "--json" => {
                json = true;
            }
            "--cdp" => {
                cdp = Some(cursor.require_value("--cdp", inline).map_err(|_| {
                    "--cdp requires a DevTools URL (e.g. ws://host:9222)".to_string()
                })?);
            }
            "-b" | "--browser" => {
                let path = cursor
                    .require_value("--browser", inline)
                    .map_err(|_| "--browser requires a path".to_string())?;
                custom_browser = Some(path);
            }
            "--browser-arg" => {
                let flag_val = cursor
                    .require_value("--browser-arg", inline)
                    .map_err(|_| "--browser-arg requires a flag (e.g. --no-sandbox)".to_string())?;
                browser_args.push(flag_val);
            }
            "--webgl" => {
                webgl = true;
            }
            "--deny-private" => {
                deny_private = true;
            }
            "--idle-timeout" => {
                let value = cursor
                    .require_value("--idle-timeout", inline)
                    .map_err(|_| "--idle-timeout requires a duration (e.g. 5m)".to_string())?;
                idle_timeout_ms = Some(
                    dsl::parse_duration_ms(&value)
                        .map_err(|e| format!("--idle-timeout: {e}"))?
                        .max(1),
                );
            }
            "-s" | "--session" => {
                let name = cursor
                    .require_value("--session", inline)
                    .map_err(|_| "--session requires a session name (e.g. 'my-app')".to_string())?;
                session_name = Some(name);
            }
            "--user-data-dir" | "--profile" => {
                let path_str = cursor
                    .require_value("--user-data-dir", inline)
                    .map_err(|_| "--user-data-dir requires a directory path".to_string())?;
                user_data_dir = Some(PathBuf::from(path_str));
            }
            "-t" | "--timeout" => {
                let dur_str = cursor
                    .require_value("--timeout", inline)
                    .map_err(|_| "--timeout requires a duration (e.g. 60s, 500ms)".to_string())?;
                default_timeout_ms = dsl::parse_duration_ms(&dur_str)?;
            }
            "--headed" | "--no-headless" => {
                headless = false;
            }
            "--headless" => {
                headless = true;
            }
            "-q" | "--quiet" => {
                quiet = true;
            }
            "--keep-going" | "--no-fail-fast" => {
                keep_going = true;
            }
            "--end-marker" => {
                let marker = cursor
                    .require_value("--end-marker", inline)
                    .map_err(|_| "--end-marker requires a text value".to_string())?;
                end_marker = Some(marker);
            }
            "--narrate" => {
                tts.get_or_insert_with(crate::tts::Tts::default_backend);
            }
            "--tts" => {
                let spec = cursor
                    .require_value("--tts", inline)
                    .map_err(|_| "--tts requires a backend (say, espeak, yappr, elevenlabs) or a command with {out}".to_string())?;
                tts = Some(crate::tts::Tts::parse(&spec)?);
            }
            "--tts-refresh" => {
                tts_refresh = true;
            }
            "--dry-run" => {
                dry_run = true;
            }
            "--retake" => {
                retake.push(cursor.require_value("--retake", inline).map_err(|_| {
                    "--retake requires a take: its number, title, or all".to_string()
                })?);
            }
            "--retakes" => {
                retakes = cursor
                    .require_value("--retakes", inline)
                    .ok()
                    .and_then(|n| n.parse().ok())
                    .ok_or("--retakes requires a number")?;
            }
            "--plan" => {
                plan = true;
            }
            "--frames" => {
                frames = Some(
                    cursor
                        .require_value("--frames", inline)
                        .map_err(|_| "--frames requires a directory".to_string())?,
                );
            }
            "--init-script" => {
                let path = cursor
                    .require_value("--init-script", inline)
                    .map_err(|_| "--init-script requires a JavaScript file".to_string())?;
                init_scripts.push(
                    fs::read_to_string(&path)
                        .map_err(|e| format!("failed to read init script '{path}': {e}"))?,
                );
            }
            "-v" | "--verbose" => {
                verbose = true;
            }
            "--file" | "-f" => {
                let path = cursor
                    .require_value("--file", inline)
                    .map_err(|_| "--file requires a path".to_string())?;
                script_file = Some(path);
            }
            "--var" => {
                let pair = cursor
                    .require_value("--var", inline)
                    .map_err(|_| "--var requires name=value".to_string())?;
                let (name, value) = pair
                    .split_once('=')
                    .ok_or_else(|| format!("--var '{pair}' is not name=value"))?;
                vars.entry(name.to_string())
                    .or_default()
                    .push(value.to_string());
            }
            "-" | "--repl" | "--stdin" => {
                read_stdin = true;
            }
            _ => {
                step_tokens.push(arg);
                step_tokens.extend(cursor);
                break;
            }
        }
    }

    if !has_args {
        return Ok(Action::Help);
    }

    match (prune, older_than_ms) {
        (true, Some(older_than_ms)) if step_tokens.is_empty() && script_file.is_none() => {
            return Ok(Action::PruneSessions {
                older_than_ms,
                dry_run,
            });
        }
        (true, Some(_)) => return Err("--prune-sessions takes no URL, verbs or script".to_string()),
        (true, None) => {
            return Err("--prune-sessions needs --older-than <duration> (e.g. 30d)".to_string())
        }
        (false, Some(_)) => return Err("--older-than goes with --prune-sessions".to_string()),
        (false, None) => {}
    }

    if !vars.is_empty() && script_file.is_none() {
        return Err("--var fills a script template: pass it with --file".to_string());
    }

    let mut steps = Vec::new();

    if let Some(file_path) = script_file {
        let parsed = dsl::parse_file(std::path::Path::new(&file_path), default_timeout_ms, &vars)
            .map_err(|e| format!("{file_path}: {e}"))?;
        steps.extend(parsed);
    }

    if !step_tokens.is_empty() {
        let parsed = dsl::parse_tokens(&step_tokens, default_timeout_ms)?;
        steps.extend(parsed);
    }

    if steps.is_empty() && !read_stdin {
        return Ok(Action::Help);
    }
    if idle_timeout_ms.is_some() && !read_stdin {
        return Err("--idle-timeout needs --repl".to_string());
    }

    if cdp.is_some() {
        // These need a browser belt starts itself.
        let local = [
            ("--headed", !headless),
            ("--browser", custom_browser.is_some()),
            ("--browser-arg", !browser_args.is_empty()),
            ("--webgl", webgl),
            ("--session", session_name.is_some()),
            ("--user-data-dir", user_data_dir.is_some()),
            ("record", steps.iter().any(Step::is_record)),
        ];
        if let Some((what, _)) = local.iter().find(|(_, on)| *on) {
            return Err(format!(
                "{what} needs a browser belt launches: not with --cdp"
            ));
        }
    }

    Ok(Action::Run(Box::new(CliOptions {
        custom_browser,
        browser_args,
        webgl,
        default_timeout_ms,
        headless,
        quiet,
        verbose,
        session_name,
        user_data_dir,
        steps,
        keep_going,
        stream_stdin: read_stdin,
        end_marker,
        // A dry run speaks nothing, so it needs no backend.
        tts: if dry_run { None } else { tts },
        tts_refresh,
        dry_run,
        init_scripts,
        frames,
        retake,
        retakes,
        plan,
        json,
        cdp,
        deny_private,
        idle_timeout_ms,
    })))
}

pub fn print_help(out: &mut impl Write, c: &Colour) {
    let _ = writeln!(
        out,
        "{} — fast, zero-dependency browser automation & persistent session CLI

{}
    belt webdriver [OPTIONS] <URL> [VERBS...]
    belt webdriver --session <NAME> <URL> [VERBS...]
    belt webdriver [OPTIONS] -f script.wd
    belt webdriver [OPTIONS] --repl        # one command per stdin line, browser stays open

{}
    One line per step: 'ok', 'ok <payload>', 'warn <detail>' or 'err <message>'.
    Colour is off whenever stdout is not a TTY. Exit code is 1 if any step failed.
    --json prints one object per step instead:
      {{\"step\":3,\"verb\":\"text\",\"ok\":true,\"value\":\"Welcome\",\"ms\":41}}
      {{\"step\":4,\"verb\":\"click\",\"ok\":false,\"error\":\"no element matched ...\",\"ms\":30000}}

{}
    # Hop 1: Authenticate and store cookies/localStorage in 'my-app' session profile
    belt webdriver --session my-app http://localhost:3000/login fill '#user' 'admin' fill '#pass' 'sec' click '#submit' wait-for '.dashboard'

    # Hop 2: Subsequent request reuses authenticated session profile seamlessly
    belt webdriver --session my-app http://localhost:3000/admin/settings screenshot settings.png

    # Manage saved sessions
    belt webdriver --list-sessions
    belt webdriver --clear-session my-app
    belt webdriver --prune-sessions --older-than 30d --dry-run

{} (anywhere a selector is accepted):
    {}Some label          Innermost element containing the text
    {}button:Save         ARIA role + accessible name
    {}<css> or bare CSS    CSS selector
    {}e7                    Handle from the last snapshot (names come from Chrome)
    a >> b                  Scope: find a, then b only inside it (role=dialog >> role=button:Delete)

    Actions retry until the element is present and visible, up to --timeout, so a
    wait-for before every click is unnecessary. click, fill, type, check and select
    also wait until it is enabled, else fail 'disabled'. Clicks and typing go
    through real browser input events. Inside double quotes, \\n, \\r and \\t are
    escapes. A bare duration number is seconds.

{}
    {} <url>                     Navigate to URL (default for initial URL)
    {}                         Reload current page
    {} <w> <h> [--dpr <n>]   Set window size (e.g. 1280 800 or 1280x800); --dpr: device pixels per CSS pixel
    {} <loc> [timeout]       Wait until element is visible AND painted
    {} <substr> [t]      Wait until URL contains substring (redirects)
    {} [quiet]     Wait until DOM stops mutating (default 500ms; alias: settle)
    {} [quiet] [timeout]  Wait until no request for quiet (default 500ms); EventSource excluded
    {} <duration>                Fixed sleep (e.g. 500ms, 2s, 1m). A bare number is seconds
    {} <locator>                Click element
    {} <locator>                Real mouse move, so CSS :hover applies
    {} <locator|x y>         Hold the left button. A locator uses the element centre
    {} <x> <y> [--steps N] [--over 300ms]  Move; each step is a pointermove. Stays held if down
    {}                       Release the left button at the last position
    {} <from> <to> [--steps N] [--over 300ms]  Press, move, release. Each end is a locator or x y
    {} <loc> <path>...         Set local files on a file input (hidden is fine)
    {} <key>                    Key chord, e.g. Enter, Escape, Meta+O
    {} [loc] <text>              Append text (fires React onChange); no loc = focused element
    {} [loc] <text>              Clear then type; no loc = focused element
    fill-env / type-env <loc> <VAR>  Fill / type the value of $VAR (keeps secrets out of argv and echo)
    {} <js_expr>                 Evaluate JS, prints JSON result.
    {} / {}                   Print current URL / page title
    {} <query>                  Interactive nodes whose name contains the text, or whose role matches; refs work with click
    {} [loc]                    Visible text of main/body or a locator match (cheaper than html)
    markdown [loc]                 Readable content of main/body or a match as Markdown, with title and URL
    {} accept [text]|dismiss    Answer later JS dialogs (default: accept); stays set
    {}                          Basic a11y findings (alt, labels, names, ids, lang); not a WCAG audit
    {} [--errors|--full|--clear]  Buffered console errors, repeats collapsed
    {} [--all]                 Accessibility tree as 'eN role \"name\"' lines
    {} <substr> | --top           Aim later commands at an iframe (URL or name)
    {} [path] [flags]      Capture PNG (flags: --full-page, --selector <loc>)
    {} <out.png> <picture>...   PNGs or JPEGs from disk on one PNG, each under its name
    {} [path]                     Print page to PDF
    {} [path]                    Dump current HTML to file or stdout
    {} <path> [crf N] [music f] | stop  Screencast via ffmpeg. mp4/mov are libx264 crf 18 (N: 0-51); music f loops under the voice
    record drop                    Omit the video until the next record step (captions skip it too)
    record speed <x>               Play the video from here at x times real speed (4 = fast, 1 = normal)
    record <path> takes            Record each navigating scene as a cached take; rerun records only changed takes
    setup <step>                   Run a step at the start of its take, before recording (takes only)
    {} [text] [top|bottom] [--say words] [dur|auto]  Caption; --say is what the voice reads; bare clears
    {} <loc> [duration]      Ring an element (default 1s); a recording waits that long
    {} <loc> [--over 600ms]  Ease the element into the centre of the viewport
    {} <loc> [scale] [--over 600ms]  Zoom onto it (scale 1 to 4, default 2). `zoom out` eases back
    {} <title> [effect] [edge] [--over 500ms]  Scene entrance (cut, fade, dissolve, wipe, slide, card). The next goto or reload plays it
    {} / {} <loc> <step>       Run the next step only if <loc> is visible now (if) or not (unless)
    expect-text <loc> <text> [t]   Wait until the element's text contains the text, else fail
    expect-attr <loc> <a> <v> [t]  Wait until attribute a equals v (aria-expanded true), else fail
    expect-count <loc> <n> [t]     Wait until exactly n visible elements match (0: none), else fail
    select <loc> <option>          Choose a native <select> option by label or value
    check / uncheck <loc>          Click a checkbox, radio or switch (or its label) into that state
    storage set <k> <v>|clear [p]  Change localStorage before the page's scripts at the next goto/reload
    cookie set <n> <v> [url]|clear Set a cookie for url (default: this page), or clear every cookie
    header set <n> <v>|clear       Send an extra request header with every later request, in every tab
    init-script <file>             Run the JavaScript in every new document from the next goto/reload
    emulate <what> <value>         color-scheme, reduced-motion, user-agent, geolocation <lat> <lon>, touch
    tabs                           List open tabs, newest first; * marks the one this run drives
    tab <n|text> [t]               Drive tab n, or the first whose URL or title has text (waits for a popup)
    requests [filter]              Print the request log: status, method, URL, type, size, time
    har <path>                     Write the request log as HAR 1.2 (no bodies)
    mock <pattern> [opts] | clear  Answer matching URLs: --status N, --body t | --file p, --type m, or --abort
    include <file> [name=value]  In a --file script: splice in another script, filled from the pairs
    {}                          End the run (useful in --repl)

{}
    -s, --session <name>        Persistent session profile name (preserves cookies & storage)
        --user-data-dir <dir>   Custom browser profile data directory
        --list-sessions         List stored session profiles, last used first: size,
                                last-used date and the origin the last run ended on
        --clear-session <name>  Delete stored persistent session profile
        --prune-sessions        Delete sessions unused for --older-than (one a browser
                                holds stays); with --dry-run, only list them
        --older-than <dur>      With --prune-sessions: how long unused (e.g. 30d, 12h)
    -b, --browser <path>        Custom browser binary (Chromium, Chrome, Brave)
        --browser-arg <flag>    Extra browser flag, repeatable (e.g. --browser-arg --no-sandbox).
                                Running as root already implies --no-sandbox and
                                --disable-dev-shm-usage, for CI containers
        --webgl                 Turn off the built-in --disable-gpu so WebGL can start
        --cdp <url>             Drive a running browser at this DevTools ws:// or http://
                                URL (its ?query, e.g. a token, is kept) instead of
                                launching one. Opens a tab and closes it at the end,
                                unless the URL is a /devtools/page/ target. Not with
                                --headed, --browser, --browser-arg, --webgl, --session,
                                --user-data-dir or record
    -t, --timeout <duration>    Default step timeout (default: 30s; a bare number is seconds)
    -f, --file <path>           Read a script file instead of CLI verbs
        --var <name=value>      Fill {{{{name}}}} in the --file script; repeat a name for a list,
                                which a whole token {{{{name...}}}} spreads one token per value
        --repl, -               Stream commands from stdin, one per line
        --keep-going            Continue after a failed step (default: stop)
        --end-marker TEXT       In --repl, print TEXT on its own line after each command
        --idle-timeout <dur>    In --repl, close the browser and exit 0 when no command
                                arrives for this long (30s, 5m)
        --deny-private          Refuse requests, redirects included, to hosts that resolve to a
                                loopback, private, link-local or cloud-metadata address
        --dry-run               Skip record steps and speech, to check a script fast;
                                with --prune-sessions, list what would be deleted
        --retake <take>         With 'record <path> takes': record this take again although
                                cached (its number, its scene title, or all; repeatable)
        --retakes <n>           Times a failed take is tried again in the run (default 1)
        --plan                  With 'record <path> takes': print per take whether it would be
                                cached or recorded, then exit; records and speaks nothing
        --frames <dir>          Save a PNG at each caption as it shows, zoom included: with
                                --dry-run, a contact sheet of the video without recording
        --init-script <file>    Run the JavaScript in every new document, before the page's
                                own scripts (repeatable)
        --narrate               Speak captions while recording (say on macOS, else espeak-ng)
        --tts <backend>         Narrate with say, espeak, yappr or elevenlabs (each takes :voice),
                                or a command with {{out}} (and {{text}}, else text on stdin)
        --tts-refresh           Make the run's speech again instead of using the cache
        --headed                Show browser UI window (disable headless mode)
        --json                  One JSON object per step: step, verb, ok, value or
                                error, ms. Works with -q, --repl and --end-marker
    -q, --quiet                 Print only steps that carry a payload
    -v, --verbose               Step numbers and timings
    -h, --help                  Print help and exit
    -V, --version               Print version and exit",
        c.cyan("belt-webdriver"),
        c.bold("USAGE:"),
        c.bold("OUTPUT:"),
        c.bold("PERSISTENT AUTH & SESSIONS:"),
        c.bold("LOCATORS"),
        c.yellow("text="),
        c.yellow("role="),
        c.yellow("sel="),
        c.yellow("ref="),
        c.bold("VERBS & ACTIONS:"),
        c.yellow("goto"),
        c.yellow("reload"),
        c.yellow("viewport"),
        c.yellow("wait-for"),
        c.yellow("wait-for-url"),
        c.yellow("wait-for-hydration"),
        c.yellow("wait-for-network-idle"),
        c.yellow("wait"),
        c.yellow("click"),
        c.yellow("hover"),
        c.yellow("mouse-down"),
        c.yellow("mouse-move"),
        c.yellow("mouse-up"),
        c.yellow("drag"),
        c.yellow("upload"),
        c.yellow("press"),
        c.yellow("type"),
        c.yellow("fill"),
        c.yellow("eval"),
        c.yellow("url"),
        c.yellow("title"),
        c.yellow("find"),
        c.yellow("text"),
        c.yellow("dialog"),
        c.yellow("a11y"),
        c.yellow("console"),
        c.yellow("snapshot"),
        c.yellow("frame"),
        c.yellow("screenshot"),
        c.yellow("sheet"),
        c.yellow("pdf"),
        c.yellow("html"),
        c.yellow("record"),
        c.yellow("caption"),
        c.yellow("highlight"),
        c.yellow("scroll"),
        c.yellow("zoom"),
        c.yellow("scene"),
        c.yellow("if"),
        c.yellow("unless"),
        c.yellow("close"),
        c.bold("OPTIONS:"),
    );
}

pub fn print_version(out: &mut impl Write) {
    let _ = writeln!(out, "belt-webdriver {}", env!("CARGO_PKG_VERSION"));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flag missing from `dsl::RUN_FLAGS` gets a quoting hint, not
    /// "put it before the URL", when it lands after a verb.
    #[test]
    fn cdp_refuses_what_needs_a_launched_browser() {
        let run = |extra: &[&str]| {
            let mut args = vec!["--cdp".to_string(), "ws://h:9222".to_string()];
            args.extend(extra.iter().map(|s| (*s).to_string()));
            parse_args(&args)
        };
        match run(&["about:blank", "text"]) {
            Ok(Action::Run(o)) => assert_eq!(o.cdp.as_deref(), Some("ws://h:9222")),
            _ => panic!("expected Run action"),
        }
        for bad in [
            &["--headed", "about:blank"][..],
            &["--session", "x", "about:blank"],
            &["--webgl", "about:blank"],
            &["about:blank", "record", "a.mp4"],
            &["about:blank", "if", "#x", "record", "a.mp4"],
        ] {
            let err = run(bad).err().unwrap_or_default();
            assert!(err.contains("not with --cdp"), "{bad:?}: {err}");
        }
    }

    #[test]
    fn run_flags_list_every_parsed_flag() {
        let src = include_str!("cli.rs");
        let parser = &src[..src.find("mod tests").unwrap()];
        let arms = parser
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with('"') && l.contains("=>"));
        for arm in arms {
            let pattern = &arm[..arm.find("=>").unwrap()];
            for flag in pattern.split('|').map(|f| f.trim().trim_matches('"')) {
                if flag.len() > 1 && flag.starts_with('-') {
                    assert!(dsl::RUN_FLAGS.contains(&flag), "{flag} is not in RUN_FLAGS");
                }
            }
        }
    }

    #[test]
    fn parse_cli_full_flow() {
        let args = vec![
            "-s".to_string(),
            "auth-test".to_string(),
            "-t".to_string(),
            "45s".to_string(),
            "-q".to_string(),
            "https://example.com".to_string(),
            "wait-for".to_string(),
            "h1".to_string(),
            "screenshot".to_string(),
            "out.png".to_string(),
        ];

        let action = parse_args(&args).expect("parse failed");
        match action {
            Action::Run(opts) => {
                assert_eq!(opts.session_name, Some("auth-test".to_string()));
                assert_eq!(opts.default_timeout_ms, 45_000);
                assert!(opts.quiet);
                assert_eq!(opts.steps.len(), 3);
            }
            _ => panic!("expected Run action"),
        }
    }

    #[test]
    fn file_without_vars_is_literal() {
        let path = std::env::temp_dir().join(format!("wd-literal-{}.wd", std::process::id()));
        fs::write(&path, "fill '#e' '{{name}}'").unwrap();
        let args = vec!["-f".to_string(), path.display().to_string()];
        let Ok(Action::Run(opts)) = parse_args(&args) else {
            panic!("expected Run action")
        };
        assert_eq!(
            opts.steps,
            vec![Step::Type {
                selector: "#e".into(),
                text: "{{name}}".into(),
                clear: true
            }]
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn parse_repeated_browser_args() {
        let args = vec![
            "--browser-arg".to_string(),
            "--no-sandbox".to_string(),
            "--browser-arg".to_string(),
            "--lang=en-GB".to_string(),
            "https://example.com".to_string(),
        ];

        match parse_args(&args).expect("parse failed") {
            Action::Run(opts) => {
                assert_eq!(opts.browser_args, vec!["--no-sandbox", "--lang=en-GB"]);
                assert!(!opts.webgl);
            }
            _ => panic!("expected Run action"),
        }

        assert!(parse_args(&["--browser-arg".to_string()]).is_err());
    }

    #[test]
    fn parse_help_and_version() {
        assert!(matches!(
            parse_args(&["--help".to_string()]),
            Ok(Action::Help)
        ));
        assert!(matches!(
            parse_args(&["-V".to_string()]),
            Ok(Action::Version)
        ));
        assert!(matches!(parse_args(&[]), Ok(Action::Help)));
    }

    #[test]
    fn parse_session_actions() {
        assert!(matches!(
            parse_args(&["--list-sessions".to_string()]),
            Ok(Action::ListSessions)
        ));
        assert!(matches!(
            parse_args(&["--clear-session".to_string(), "app".to_string()]),
            Ok(Action::ClearSession(ref s)) if s == "app"
        ));
    }

    #[test]
    fn parse_prune_sessions() {
        let args = |a: &[&str]| parse_args(&a.iter().map(ToString::to_string).collect::<Vec<_>>());
        assert!(matches!(
            args(&["--prune-sessions", "--older-than", "30d"]),
            Ok(Action::PruneSessions {
                older_than_ms: 2_592_000_000,
                dry_run: false
            })
        ));
        assert!(matches!(
            args(&["--dry-run", "--prune-sessions", "--older-than=12h"]),
            Ok(Action::PruneSessions {
                older_than_ms: 43_200_000,
                dry_run: true
            })
        ));
        assert!(args(&["--prune-sessions"])
            .unwrap_err()
            .contains("--older-than"));
        assert!(args(&["--older-than", "1d", "about:blank"])
            .unwrap_err()
            .contains("--prune-sessions"));
        assert!(args(&["--prune-sessions", "--older-than", "1d", "about:blank"]).is_err());
    }

    #[test]
    fn parse_json_flag() {
        match parse_args(&["--json".to_string(), "about:blank".to_string()]) {
            Ok(Action::Run(opts)) => assert!(opts.json),
            _ => panic!("expected Run action"),
        }
        assert!(!test_options().json);
    }

    #[test]
    fn parse_headed_and_custom_browser() {
        let args = vec![
            "--headed".to_string(),
            "-b".to_string(),
            "/path/to/chrome".to_string(),
            "https://test.com".to_string(),
        ];
        let action = parse_args(&args).expect("parse failed");
        match action {
            Action::Run(opts) => {
                assert!(!opts.headless);
                assert_eq!(opts.custom_browser, Some("/path/to/chrome".to_string()));
                assert_eq!(opts.steps.len(), 1);
            }
            _ => panic!("expected Run action"),
        }
    }

    #[test]
    fn cli_stops_parsing_flags_once_steps_begin() {
        let args: Vec<String> = [
            "https://example.com",
            "wait-for",
            ".ready",
            "--timeout",
            "5s",
            "screenshot",
            "out.png",
            "--full-page",
            "--selector",
            ".card",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        match parse_args(&args).expect("parse failed") {
            Action::Run(opts) => {
                assert_eq!(opts.default_timeout_ms, 30_000);
                assert_eq!(opts.session_name, None);
                assert_eq!(
                    opts.steps,
                    vec![
                        Step::Goto("https://example.com".into()),
                        Step::WaitFor {
                            selector: ".ready".into(),
                            timeout_ms: 5_000,
                        },
                        Step::Screenshot {
                            path: "out.png".into(),
                            full_page: true,
                            selector: Some(".card".into()),
                        },
                    ]
                );
            }
            _ => panic!("expected Run action"),
        }
    }
}
