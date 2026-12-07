//! `record <path> takes`: each scene that opens with a `goto` or `reload` is
//! recorded as its own take and cached by what made it, so a re-run records
//! only the takes that changed or failed. The join draws the transitions
//! between takes from their edge frames and encodes everything once.

use crate::cdp::{Baseline, CdpSession};
use crate::cli::CliOptions;
use crate::dsl::{Edge, Entrance, Step};
use crate::record::{self, Part, Take};
use crate::{execute_steps, recording_outcome, status_word, Flow};
use local_common::term::Colour;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// A script split at `record <path> takes` and the `record stop` after it.
pub struct Plan<'a> {
    prelude: &'a [Step],
    path: String,
    crf: Option<u8>,
    takes: Vec<TakePlan>,
    epilogue: &'a [Step],
}

struct TakePlan {
    title: String,
    steps: Vec<Step>,
    /// A later take's opening scene: how the join enters it, and where the
    /// scene and its `goto`/`reload` sit in `steps`.
    opening: Option<Opening>,
}

struct Opening {
    entrance: Entrance,
    edge: Edge,
    over_ms: u64,
    scene: usize,
    nav: usize,
}

/// The step after `i` that a scene waits for, past steps that show nothing.
fn nav_after(steps: &[Step], i: usize) -> Option<usize> {
    let j =
        (i + 1..steps.len()).find(|&j| !matches!(steps[j], Step::Setup(_) | Step::Storage(_)))?;
    matches!(steps[j], Step::Goto(_) | Step::Reload { .. }).then_some(j)
}

/// The step `s` runs: through `if` and `setup`.
fn inner(s: &Step) -> &Step {
    match s {
        Step::If { then, .. } => inner(then),
        Step::Setup(s) => inner(s),
        _ => s,
    }
}

/// The page a take ended on, for the take after a cached one.
const END_URL: &str = "end-url";

/// `None` when the script has no `record … takes`.
pub fn plan(steps: &[Step]) -> Result<Option<Plan<'_>>, String> {
    let Some(at) = steps
        .iter()
        .position(|s| matches!(s, Step::RecordTakes { .. }))
    else {
        return Ok(None);
    };
    let Step::RecordTakes { path, crf } = &steps[at] else {
        unreachable!()
    };
    let rest = &steps[at + 1..];
    let end = rest
        .iter()
        .position(|s| matches!(s, Step::Record { path: None, .. }))
        .unwrap_or(rest.len());
    let body = &rest[..end];
    if let Some(s) = body.iter().map(inner).find(|s| {
        matches!(
            s,
            Step::Record { .. } | Step::RecordTakes { .. } | Step::Close
        )
    }) {
        return Err(format!(
            "'{}' cannot run between 'record … takes' and 'record stop'",
            s.verb()
        ));
    }
    // The last start or stop before: a stopped recording is fine.
    let recording = steps[..at].iter().rev().find_map(|s| match s {
        Step::Record { path, .. } => Some(path.is_some()),
        _ => None,
    });
    if recording == Some(true) {
        return Err("'record … takes' cannot start while another recording runs".to_string());
    }

    let starts: Vec<usize> = (0..body.len())
        .filter(|&i| i > 0 && matches!(body[i], Step::Scene { .. }) && nav_after(body, i).is_some())
        .collect();
    let mut bounds = vec![0];
    bounds.extend(&starts);
    bounds.push(body.len());
    let takes = bounds
        .windows(2)
        .enumerate()
        .map(|(n, w)| {
            let steps = body[w[0]..w[1]].to_vec();
            let title = steps
                .iter()
                .find_map(|s| match s {
                    Step::Scene { title, .. } => Some(title.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| format!("take {}", n + 1));
            let opening = match steps.first() {
                Some(Step::Scene {
                    entrance,
                    edge,
                    over_ms,
                    ..
                }) if n > 0 => Some(Opening {
                    entrance: *entrance,
                    edge: *edge,
                    over_ms: *over_ms,
                    scene: 0,
                    nav: nav_after(&steps, 0).unwrap_or(0),
                }),
                _ => None,
            };
            TakePlan {
                title,
                steps,
                opening,
            }
        })
        .collect();
    Ok(Some(Plan {
        prelude: &steps[..at],
        path: path.clone(),
        crf: *crf,
        takes,
        epilogue: rest.get(end + 1..).unwrap_or(&[]),
    }))
}

impl Plan<'_> {
    /// Which takes `--retake` names: `all`, a 1-based number, or a title.
    pub fn forced(&self, names: &[String]) -> Result<Vec<bool>, String> {
        let mut forced = vec![false; self.takes.len()];
        for name in names.iter().flat_map(|n| n.split(',')).map(str::trim) {
            if name == "all" {
                forced.fill(true);
                continue;
            }
            let hit = name
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=forced.len()).contains(n))
                .map(|n| n - 1)
                .or_else(|| {
                    self.takes
                        .iter()
                        .position(|t| t.title.eq_ignore_ascii_case(name))
                });
            match hit {
                Some(i) => forced[i] = true,
                None => {
                    let titles: Vec<String> = self
                        .takes
                        .iter()
                        .enumerate()
                        .map(|(i, t)| format!("{} \"{}\"", i + 1, t.title))
                        .collect();
                    return Err(format!(
                        "--retake '{name}' names no take (takes: {})",
                        titles.join(", ")
                    ));
                }
            }
        }
        Ok(forced)
    }
}

fn slug(title: &str) -> String {
    let words: Vec<String> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(6)
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() {
        "take".to_string()
    } else {
        words.join("-")
    }
}

/// Everything that shapes a take's video: its steps, the steps before
/// `record`, the viewport they leave (a session restores its own), the
/// voice and the browser. Not the app it drives; that is what `--retake` is for.
fn take_hash(plan: &Plan, i: usize, base: &Baseline, opts: &CliOptions) -> String {
    let key = format!(
        "{}\0{i}\0{base:?}\0{:?}\0{:?}\0{:?}\0{:?}\0{:?}\0{:?}\0{}\0{}",
        env!("CARGO_PKG_VERSION"),
        plan.prelude,
        plan.takes[i].steps,
        opts.tts,
        plan.crf,
        opts.init_scripts,
        opts.browser_args,
        opts.webgl,
        opts.headless,
    );
    let h = key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("{h:016x}")
}

/// Run a script with `record … takes`. Returns the failures to count.
pub fn run(
    session: &mut CdpSession,
    plan: &Plan,
    opts: &CliOptions,
    step_num: &mut usize,
    out: &mut impl Write,
    c: &Colour,
) -> Result<usize, String> {
    let forced = plan.forced(&opts.retake)?;
    let mut failures = 0;
    run_all(
        session,
        plan.prelude,
        opts,
        step_num,
        &mut failures,
        false,
        out,
        c,
    )?;

    let root = std::path::absolute(format!("{}.takes", plan.path))
        .map_err(|e| format!("bad path '{}': {e}", plan.path))?;
    let base = session.baseline();
    let n = plan.takes.len();
    if n == 1 {
        let _ = writeln!(
            out,
            "{} one take: a scene becomes its own take when a goto or reload follows it",
            c.yellow("warn")
        );
    }
    // A refreshed voice or a contact sheet needs every caption step to run.
    let cacheable = !opts.dry_run && !opts.tts_refresh && opts.frames.is_none();
    let mut failed_takes = 0;
    let mut done: Vec<Option<Take>> = Vec::new();
    let mut dirs = Vec::new();
    // Where a cached take left off: the next take that runs starts there, as
    // it would after a take that ran.
    let mut resume: Option<String> = None;
    for (i, t) in plan.takes.iter().enumerate() {
        let dir = root.join(format!("{:02}-{}", i + 1, slug(&t.title)));
        dirs.push(dir.clone());
        let hash = take_hash(plan, i, &base, opts);
        let name = format!("take {}/{n} \"{}\"", i + 1, t.title);
        if cacheable && !forced[i] {
            let end_url = fs::read_to_string(dir.join(END_URL));
            if let (Some(take), Ok(url)) = (Take::load(&dir, &hash), end_url) {
                let _ = writeln!(out, "{} {name}: cached ({:.1}s)", c.green("ok"), take.len);
                done.push(Some(take));
                resume = Some(url);
                continue;
            }
        }
        if let Some(url) = resume.take() {
            session.navigate(&url, opts.default_timeout_ms)?;
        }
        let _ = writeln!(out, "{} {name}", c.green("ok"));
        let mut result = Err(String::new());
        let mut step_failures = 0;
        for attempt in 0..=opts.retakes {
            if attempt > 0 {
                let _ = writeln!(out, "{} {name}: retake {attempt}", c.yellow("warn"));
            }
            step_failures = 0;
            result = record_take(
                session,
                plan,
                i,
                &base,
                &dir,
                opts,
                step_num,
                &mut step_failures,
                out,
                c,
            );
            match &result {
                Ok(_) => break,
                Err(e) => {
                    let _ = writeln!(out, "{} {name}: {e}", c.red("err"));
                }
            }
        }
        failures += step_failures;
        match result {
            Ok(Some(take)) => {
                // A take whose steps failed (--keep-going) joins, but is
                // not cached: the next run records it again.
                if step_failures == 0 {
                    if let Ok(url) = session.current_url() {
                        take.save(&hash)?;
                        let end = dir.join(END_URL);
                        fs::write(&end, url)
                            .map_err(|e| format!("failed to write '{}': {e}", end.display()))?;
                    }
                }
                done.push(Some(take));
            }
            Ok(None) => done.push(None),
            Err(_) => {
                failed_takes += 1;
                done.push(None);
            }
        }
    }

    if !opts.dry_run {
        if failed_takes > 0 {
            failures += failed_takes;
            let _ = writeln!(
                out,
                "{} {failed_takes} of {n} takes failed, so the video is not joined; the next run records only those",
                c.red("err")
            );
        } else {
            let takes: Vec<Take> = done.into_iter().flatten().collect();
            let (failed, bridges) = join(plan, &root, &takes, out, c);
            failures += failed;
            prune(&root, &dirs, &bridges, out, c);
        }
    }
    if let Some(url) = resume {
        session.navigate(&url, opts.default_timeout_ms)?;
    }
    run_all(
        session,
        plan.epilogue,
        opts,
        step_num,
        &mut failures,
        true,
        out,
        c,
    )?;
    Ok(failures)
}

/// Record take `i` into `dir` after putting back `base`. `None` in a dry run.
/// Step failures that `--keep-going` passes are added to `failures`.
#[allow(clippy::too_many_arguments)]
fn record_take(
    session: &mut CdpSession,
    plan: &Plan,
    i: usize,
    base: &Baseline,
    dir: &Path,
    opts: &CliOptions,
    step_num: &mut usize,
    failures: &mut usize,
    out: &mut impl Write,
    c: &Colour,
) -> Result<Option<Take>, String> {
    let t = &plan.takes[i];
    session.restore(base)?;
    session.begin_take(i == 0)?;
    let (setup, steps): (Vec<Step>, Vec<Step>) = t
        .steps
        .iter()
        .cloned()
        .partition(|s| matches!(s, Step::Setup(_)));
    run_all(session, &setup, opts, step_num, failures, false, out, c)?;
    if opts.dry_run {
        run_all(session, &steps, opts, step_num, failures, false, out, c)?;
        // As in a recording: a scene still armed plays on this page.
        session.play_scene_here()?;
        return Ok(None);
    }

    // Steps whose indexes count without the setup steps.
    let shift = |k: usize| {
        k - t.steps[..k]
            .iter()
            .filter(|s| matches!(s, Step::Setup(_)))
            .count()
    };
    let opening = t.opening.as_ref();
    let fades_in = opening.is_none_or(|o| matches!(o.entrance, Entrance::Fade | Entrance::Card));
    let (before, during) = if fades_in {
        if i > 0 {
            session.black_screen()?;
        }
        (Vec::new(), steps)
    } else {
        // A cut, dissolve, wipe or slide is drawn by the join from the frame
        // the page shows once loaded, so the take starts there.
        let o = opening.expect("a later take has an opening");
        let mut before = steps;
        let during = before.split_off(shift(o.nav) + 1);
        if let Some(Step::Scene { entrance, .. }) = before.get_mut(shift(o.scene)) {
            *entrance = Entrance::Cut;
        }
        (before, during)
    };
    run_all(session, &before, opts, step_num, failures, false, out, c)?;
    session.start_take(dir.to_path_buf(), &plan.path)?;
    // The join draws the transition into this take from its first frame.
    if let Err(e) = session.await_frame(2_000) {
        session.abandon_take();
        return Err(e);
    }
    if !before.is_empty() {
        session.chapter_now(&t.title);
    }
    if let Err(e) = run_all(session, &during, opts, step_num, failures, false, out, c) {
        session.abandon_take();
        return Err(e);
    }
    // A scene still armed at the end plays on this page, as a live run's would.
    if let Err(e) = session.play_scene_here() {
        session.abandon_take();
        return Err(e);
    }
    session.stop_take().map(Some)
}

/// Run `steps`, adding the failures `--keep-going` passes to `failures`.
/// `close` ends them where `may_close` (after the video), else it fails.
#[allow(clippy::too_many_arguments)]
fn run_all(
    session: &mut CdpSession,
    steps: &[Step],
    opts: &CliOptions,
    step_num: &mut usize,
    failures: &mut usize,
    may_close: bool,
    out: &mut impl Write,
    c: &Colour,
) -> Result<(), String> {
    match execute_steps(session, steps, opts, step_num, failures, out, c)? {
        Flow::Stop if !may_close => Err("'close' cannot run in a takes recording".to_string()),
        _ => Ok(()),
    }
}

/// The transition into a later take as `xfade` names and seconds. A fade or
/// card only fades the last take out: the take itself fades in.
fn transition(o: &Opening) -> Option<(Vec<String>, f64)> {
    let secs = o.over_ms as f64 / 1000.0;
    let side = match o.edge {
        Edge::Left => "left",
        Edge::Right => "right",
        Edge::Up => "up",
        Edge::Down => "down",
    };
    let (names, secs) = match o.entrance {
        Entrance::Cut => return None,
        Entrance::Fade | Entrance::Card => (vec!["fade".to_string()], secs / 2.0),
        Entrance::Dissolve => (vec!["fade".to_string()], secs),
        Entrance::Wipe => (vec![format!("wipe{side}")], secs),
        // Live, the old picture slides off and the new one stays: reveal.
        Entrance::Slide => (vec![format!("reveal{side}"), format!("slide{side}")], secs),
    };
    (secs > 0.0).then_some((names, secs))
}

/// Bridge the takes and encode the video. Returns the failures to count and
/// the bridge folders it used.
fn join(
    plan: &Plan,
    root: &Path,
    takes: &[Take],
    out: &mut impl Write,
    c: &Colour,
) -> (usize, Vec<PathBuf>) {
    let mut parts = Vec::new();
    for (i, take) in takes.iter().enumerate() {
        let opening = plan.takes[i].opening.as_ref();
        if let (Some(prev), Some((names, secs))) = (
            i.checked_sub(1).map(|p| &takes[p]),
            opening.and_then(transition),
        ) {
            let ends = prev.last_frame().zip(take.first_frame());
            match ends
                .ok_or_else(|| "a take has no frames".to_string())
                .and_then(|(from, to)| {
                    let names: Vec<&str> = names.iter().map(String::as_str).collect();
                    record::bridge(root, &from, &to, &names, secs)
                }) {
                Ok(bridge) => parts.push(Part {
                    take: bridge,
                    bridge: true,
                }),
                Err(e) => {
                    let _ = writeln!(
                        out,
                        "{} into take {} \"{}\": drawn as a cut: {e}",
                        c.yellow("warn"),
                        i + 1,
                        plan.takes[i].title
                    );
                }
            }
        }
        parts.push(Part {
            take: take.clone(),
            bridge: false,
        });
    }
    let bridges = parts
        .iter()
        .filter(|p| p.bridge)
        .map(|p| p.take.dir.clone())
        .collect();
    let failed = match record::join(&plan.path, root, &parts, plan.crf) {
        Ok(done) => {
            let o = recording_outcome(done, c);
            let _ = writeln!(
                out,
                "{} record {}",
                status_word(&o.status, c),
                o.detail.unwrap_or_default()
            );
            0
        }
        Err(e) => {
            let _ = writeln!(out, "{} record {e}", c.red("err"));
            1
        }
    };
    (failed, bridges)
}

/// Drop bridges this join did not use, and name take folders no take uses
/// any more (a scene renamed, moved or deleted). Those stay for a look.
fn prune(root: &Path, dirs: &[PathBuf], bridges: &[PathBuf], out: &mut impl Write, c: &Colour) {
    if let Ok(entries) = fs::read_dir(root.join("bridges")) {
        for p in entries.flatten().map(|e| e.path()) {
            if p.is_dir() && !bridges.contains(&p) {
                let _ = fs::remove_dir_all(&p);
            }
        }
    }
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let stale: Vec<String> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir() && !dirs.contains(p) && p.file_name().is_some_and(|n| n != "bridges")
        })
        .map(|p| p.display().to_string())
        .collect();
    if !stale.is_empty() {
        let _ = writeln!(
            out,
            "{} take folders no take uses (delete them to reclaim the space): {}",
            c.yellow("warn"),
            stale.join(", ")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::parse_script;

    fn titles(script: &str) -> Vec<String> {
        let steps = parse_script(script, 1000).unwrap();
        plan(&steps)
            .unwrap()
            .unwrap()
            .takes
            .iter()
            .map(|t| t.title.clone())
            .collect()
    }

    #[test]
    fn a_take_starts_at_each_scene_that_navigates() {
        let script = "viewport 800 600\nrecord out.mp4 takes\n\
             scene Intro card\ngoto https://a.test\ncaption hi\n\
             scene Same-page fade\nclick #x\n\
             scene Second wipe\nstorage set k v\ngoto https://a.test/2\n\
             scene Third\nreload\nstop\nurl";
        assert_eq!(titles(script), ["Intro", "Second", "Third"]);
        let steps = parse_script(script, 1000).unwrap();
        let p = plan(&steps).unwrap().unwrap();
        assert_eq!(p.prelude.len(), 1);
        assert_eq!(p.epilogue, [Step::Url]);
        let o = p.takes[1].opening.as_ref().unwrap();
        assert_eq!((o.entrance, o.scene, o.nav), (Entrance::Wipe, 0, 2));
        assert!(p.takes[0].opening.is_none());
    }

    #[test]
    fn retake_names_takes_by_number_or_title() {
        let steps = parse_script(
            "record out.mp4 takes\nscene One\ngoto https://a.test\nscene Two\ngoto https://b.test",
            1000,
        )
        .unwrap();
        let p = plan(&steps).unwrap().unwrap();
        assert_eq!(p.forced(&["2".into()]).unwrap(), [false, true]);
        assert_eq!(p.forced(&["one".into()]).unwrap(), [true, false]);
        assert_eq!(p.forced(&["all".into()]).unwrap(), [true, true]);
        let err = p.forced(&["Three".into()]).unwrap_err();
        assert!(err.contains("1 \"One\", 2 \"Two\""), "{err}");
    }

    #[test]
    fn takes_reject_a_nested_recording() {
        let steps = parse_script("record a.mp4 takes\nrecord b.mp4\nstop", 1000).unwrap();
        assert!(plan(&steps).is_err());
        // Behind `if`, a stop would still end the take's recording.
        let steps = parse_script("record a.mp4 takes\nif body record stop\nstop", 1000).unwrap();
        assert!(plan(&steps).is_err());
        // A recording that already stopped is no conflict.
        let steps = parse_script(
            "record a.mp4\nstop\nrecord b.mp4 takes\nscene A\ngoto https://a.test\nstop",
            1000,
        )
        .unwrap();
        assert!(plan(&steps).unwrap().is_some());
        let steps = parse_script("record a.mp4\nrecord b.mp4 takes\nstop", 1000).unwrap();
        assert!(plan(&steps).is_err());
    }

    #[test]
    fn prune_drops_only_unused_bridges() {
        let root = std::env::temp_dir().join(format!("wd-prune-{}", std::process::id()));
        let (used, old) = (root.join("bridges/used"), root.join("bridges/old"));
        fs::create_dir_all(&used).unwrap();
        fs::create_dir_all(&old).unwrap();
        let mut out = Vec::new();
        prune(
            &root,
            &[],
            std::slice::from_ref(&used),
            &mut out,
            &Colour::new(false),
        );
        assert!(used.is_dir() && !old.exists());
        let _ = fs::remove_dir_all(&root);
    }
}
