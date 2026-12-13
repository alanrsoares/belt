//! Concurrent execution engine, topological DAG scheduler, and UI event loop for `fanout`.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use local_common::is_terminal;

use crate::cache;
use crate::cli::Options;
use crate::dag::{TaskGraph, TurboPipeline};
use crate::history;
use crate::report;
use crate::ui::{
    draw_meter, format_duration, nerdfont_enabled_for, phase_icon, phase_text, terminal_columns,
    terminal_rows, visible_width, Outcome, Styles,
};
use crate::workspace::{TaskSpec, WorkspacePkg};

#[derive(Debug)]
pub enum Event {
    TaskStarted {
        index: usize,
    },
    TaskLine {
        index: usize,
        text: String,
        is_stderr: bool,
    },
    TaskFinished {
        index: usize,
        outcome: Outcome,
        duration: Duration,
        exit_code: i32,
        tail: Tail,
    },
    /// A worker thread has stopped; it will take no more tasks.
    WorkerExited,
}

/// Runs a task, turning a panic into a failed task. A worker that unwound
/// would skip its `active_workers` decrement, so the others would wait on the
/// condvar for a task that can never finish.
fn survive_panic(run: impl FnOnce() -> (Outcome, i32, Tail)) -> (Outcome, i32, Tail) {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or_else(|_| {
        let tail = Tail {
            lines: vec!["internal error: the task runner panicked".to_string()],
            omitted: 0,
        };
        (Outcome::Failed(1), 1, tail)
    })
}

/// Sends [`Event::WorkerExited`] when dropped.
struct WorkerExit(Sender<Event>);

impl Drop for WorkerExit {
    fn drop(&mut self) {
        let _ = self.0.send(Event::WorkerExited);
    }
}

/// The last `--tail` lines a task printed, and how many earlier ones fell off.
#[derive(Debug, Default)]
pub struct Tail {
    pub lines: Vec<String>,
    pub omitted: usize,
}

/// How progress is written. Chosen from the stream and `CI`, never from
/// colour: `NO_COLOR` on a terminal still gets the live view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Pinned status block, prefixed live output.
    Live,
    /// Plain `running` / `passed` / failure blocks and a summary line.
    Report,
    /// `Report`, but silent until something fails.
    Compact,
}

#[derive(Debug, Clone)]
pub struct TaskState {
    pub phase: Outcome,
    pub began: Option<Instant>,
    pub duration: Option<Duration>,
}

#[derive(Debug, Clone)]
pub struct TaskResult {
    pub name: String,
    pub outcome: Outcome,
    pub duration: Duration,
    pub color_idx: usize,
}

struct SchedulerState {
    /// Ready tasks keyed by critical-path rank; ties go to the lower index.
    ready: BinaryHeap<(usize, Reverse<usize>)>,
    in_degrees: Vec<usize>,
    completed: usize,
    active_workers: usize,
    bail: bool,
}

/// Live view: lines and repaints are batched into frames this long.
const FRAME: Duration = Duration::from_millis(50);
/// Live view: spinner step.
const SPIN: Duration = Duration::from_millis(80);
/// How long a finished task's output pipes get to drain before the reader
/// threads are left behind.
const PIPE_GRACE: Duration = Duration::from_millis(500);
/// Live summary: rows shown before passing tasks fold into "… N more".
const SUMMARY_ROWS: usize = 10;

pub fn execute_tasks(
    root_dir: &Path,
    tasks: &[TaskSpec],
    pkgs: &[WorkspacePkg],
    pipeline: Option<&TurboPipeline>,
    opts: &Options,
    keys: &cache::Keys,
) -> i32 {
    let num_tasks = tasks.len();
    if num_tasks == 0 {
        // A typo'd script errors earlier; an empty scope is a valid no-op.
        let why = match (&opts.since, &opts.filter) {
            (Some(r), _) => format!(": no affected packages since {r}"),
            (None, Some(f)) => format!(": no packages match --filter {f}"),
            (None, None) => String::new(),
        };
        println!("no tasks to run{why}");
        return 0;
    }

    let stdout_is_tty = is_terminal(&io::stdout());
    let color_enabled = if opts.color {
        true
    } else if opts.no_color || opts.compact {
        false
    } else {
        stdout_is_tty && std::env::var_os("NO_COLOR").is_none()
    };

    let mode = if opts.compact {
        Mode::Compact
    } else if stdout_is_tty && !report::ci_env_set() {
        Mode::Live
    } else {
        Mode::Report
    };

    let styles = Styles::with_glyphs(color_enabled, nerdfont_enabled_for(&io::stdout()));
    let interactive = mode == Mode::Live;

    let gutter = tasks.iter().map(|t| t.name.len()).max().unwrap_or(10);
    let start_time = Instant::now();

    // Print plan header if not in compact mode
    if !opts.compact {
        print_plan_header(tasks, opts, &styles);
    }

    // Build task dependency graph
    let graph = match TaskGraph::build(tasks.to_vec(), pkgs, pipeline, opts.topological) {
        Ok(g) => Arc::new(g),
        Err(e) => {
            eprintln!("fanout: {e}");
            return 1;
        }
    };

    let (tx, rx): (Sender<Event>, Receiver<Event>) = mpsc::channel();
    let bail_flag = Arc::new(AtomicBool::new(false));

    let in_degrees: Vec<usize> = graph.nodes.iter().map(|n| n.depends_on.len()).collect();
    let ready = graph
        .ready_tasks()
        .into_iter()
        .map(|i| (graph.nodes[i].rank, Reverse(i)))
        .collect();

    let scheduler = Arc::new((
        Mutex::new(SchedulerState {
            ready,
            in_degrees,
            completed: 0,
            active_workers: 0,
            bail: false,
        }),
        Condvar::new(),
    ));

    let aborted = Arc::new(AtomicBool::new(false));
    install_abort_handler(
        Arc::clone(&scheduler),
        Arc::clone(&bail_flag),
        Arc::clone(&aborted),
    );

    let pool_size = opts.jobs.min(num_tasks);
    let mut worker_handles = Vec::new();

    for _ in 0..pool_size {
        let sched = Arc::clone(&scheduler);
        let graph_ref = Arc::clone(&graph);
        let tx_clone = tx.clone();
        let bail_ref = Arc::clone(&bail_flag);
        let timeout_ms = opts.timeout_ms;
        let tail_cap = opts.tail_lines;
        let bail_on_fail = opts.bail;
        let color_opt = color_enabled;

        let handle = thread::spawn(move || {
            // Reports this worker gone however it leaves (return or panic):
            // detached readers can keep the channel open, so the event loop
            // can't rely on a disconnect to know the workers are done.
            let _exit = WorkerExit(tx_clone.clone());
            loop {
                let (lock, cvar) = &*sched;

                let next_idx = {
                    let mut state = lock
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);

                    loop {
                        if state.bail || state.completed >= num_tasks {
                            return;
                        }

                        if let Some((_, Reverse(idx))) = state.ready.pop() {
                            state.active_workers += 1;
                            break idx;
                        }

                        if state.active_workers == 0 {
                            // Nothing running can unlock the rest (a prerequisite failed).
                            return;
                        }

                        // Every completion and bail notifies, so no timeout is needed.
                        state = cvar
                            .wait(state)
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                    }
                };

                let _ = tx_clone.send(Event::TaskStarted { index: next_idx });

                let spec = &graph_ref.nodes[next_idx].spec;
                let task_start = Instant::now();

                let (outcome, exit_code, tail) = survive_panic(|| {
                    run_single_task(
                        spec,
                        timeout_ms,
                        tail_cap,
                        &tx_clone,
                        next_idx,
                        &bail_ref,
                        color_opt,
                        interactive,
                    )
                });

                let duration = task_start.elapsed();

                let _ = tx_clone.send(Event::TaskFinished {
                    index: next_idx,
                    outcome,
                    duration,
                    exit_code,
                    tail,
                });

                // Update DAG and unlock dependents
                {
                    let mut state = lock
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    state.completed += 1;

                    if outcome.is_bad() && bail_on_fail {
                        state.bail = true;
                        bail_ref.store(true, Ordering::SeqCst);
                    } else if outcome == Outcome::Passed {
                        // Unlock dependents whose prerequisites have all passed
                        for &dep_idx in &graph_ref.nodes[next_idx].dependents {
                            if state.in_degrees[dep_idx] > 0 {
                                state.in_degrees[dep_idx] -= 1;
                                if state.in_degrees[dep_idx] == 0 {
                                    let rank = graph_ref.nodes[dep_idx].rank;
                                    state.ready.push((rank, Reverse(dep_idx)));
                                }
                            }
                        }
                    }

                    state.active_workers -= 1;
                    cvar.notify_all();
                }
            }
        });

        worker_handles.push(handle);
    }

    drop(tx); // Drop initial sender so rx loop completes when workers finish

    // TUI event loop state
    let mut states: Vec<TaskState> = vec![
        TaskState {
            phase: Outcome::Pending,
            began: None,
            duration: None,
        };
        num_tasks
    ];
    let mut results: Vec<Option<TaskResult>> = vec![None; num_tasks];
    let mut settled = 0;
    let mut workers_left = pool_size;
    let mut painted_lines = 0;
    let mut frame: usize = 0;
    let mut last_tick = Instant::now();
    let mut last_paint = Instant::now();
    let mut dirty = false;
    // Live view: output waiting for the next frame, written above the status block.
    let mut pending: Vec<u8> = Vec::new();
    // Live view: failed tasks' tails, replayed before the summary so they are
    // not lost among other tasks' interleaved output.
    let mut failures: Vec<(usize, Outcome, i32, Tail)> = Vec::new();

    let mut out = io::BufWriter::with_capacity(64 * 1024, io::stdout());

    if interactive {
        painted_lines =
            paint_status_block(&mut out, tasks, &states, frame, start_time, gutter, &styles);
        let _ = out.flush();
    }

    loop {
        let mut has_output = false;
        let mut disconnected = false;

        let mut incoming = if interactive {
            let wait = if dirty {
                FRAME.saturating_sub(last_paint.elapsed())
            } else {
                SPIN.saturating_sub(last_tick.elapsed())
            };
            match rx.recv_timeout(wait) {
                Ok(ev) => Some(ev),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    disconnected = true;
                    None
                }
            }
        } else {
            match rx.recv() {
                Ok(ev) => Some(ev),
                Err(_) => {
                    disconnected = true;
                    None
                }
            }
        };

        while let Some(event) = incoming.take() {
            match event {
                Event::WorkerExited => workers_left -= 1,
                Event::TaskStarted { index } => {
                    states[index].phase = Outcome::Running;
                    states[index].began = Some(Instant::now());
                    dirty = true;
                    if mode == Mode::Report {
                        let _ = out.write_all(report::started(&tasks[index].name).as_bytes());
                        has_output = true;
                    }
                }
                Event::TaskLine {
                    index,
                    text,
                    is_stderr,
                } => {
                    // Only sent to the live view.
                    dirty = true;
                    let spec = &tasks[index];
                    let _ = writeln!(
                        pending,
                        "  {}{}{}{} {}{}{} {}",
                        styles.task_color(spec.color_idx),
                        styles.bold(),
                        spec.name.pad_right(gutter),
                        styles.reset(),
                        styles.gray(),
                        if is_stderr { "┃" } else { "│" },
                        styles.reset(),
                        text
                    );
                }
                Event::TaskFinished {
                    index,
                    outcome,
                    duration,
                    exit_code,
                    tail,
                } => {
                    states[index].phase = outcome;
                    states[index].duration = Some(duration);
                    settled += 1;
                    dirty = true;
                    let spec = &tasks[index];

                    results[index] = Some(TaskResult {
                        name: spec.name.clone(),
                        outcome,
                        duration,
                        color_idx: spec.color_idx,
                    });

                    let block = match mode {
                        Mode::Live => {
                            format_verdict(spec, outcome, duration, exit_code, gutter, &styles)
                        }
                        Mode::Compact if !outcome.is_bad() => String::new(),
                        Mode::Report | Mode::Compact => report::settled(
                            &spec.name,
                            outcome,
                            exit_code,
                            duration,
                            &tail.lines,
                            tail.omitted,
                        ),
                    };
                    if interactive {
                        pending.extend_from_slice(block.as_bytes());
                        if outcome.is_bad() && !tail.lines.is_empty() {
                            failures.push((index, outcome, exit_code, tail));
                        }
                    } else if !block.is_empty() {
                        let _ = out.write_all(block.as_bytes());
                        has_output = true;
                    }
                }
            }

            // Stop draining when a frame is due so a noisy task can't starve the repaint.
            if interactive && dirty && last_paint.elapsed() >= FRAME {
                break;
            }
            incoming = match rx.try_recv() {
                Ok(ev) => Some(ev),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    disconnected = true;
                    None
                }
            };
        }

        if interactive {
            if last_tick.elapsed() >= SPIN {
                frame = frame.wrapping_add(1);
                last_tick = Instant::now();
                dirty = true;
            }
            if dirty && last_paint.elapsed() >= FRAME {
                clear_pinned(&mut out, painted_lines);
                let _ = out.write_all(&pending);
                pending.clear();
                painted_lines = paint_status_block(
                    &mut out, tasks, &states, frame, start_time, gutter, &styles,
                );
                let _ = out.flush();
                last_paint = Instant::now();
                dirty = false;
            }
        } else if has_output {
            // A CI log should show each line as it happens, not at exit.
            let _ = out.flush();
        }

        // Every worker gone means nothing more will settle (a bail, or a
        // prerequisite that failed): the rest are cancelled below.
        if settled == num_tasks || disconnected || workers_left == 0 {
            break;
        }
    }

    if interactive {
        clear_pinned(&mut out, painted_lines);
        let _ = out.write_all(&pending);
        let _ = out.flush();
    }

    // Join workers
    for h in worker_handles {
        let _ = h.join();
    }

    // Mark remaining pending tasks as cancelled if aborted early
    for i in 0..num_tasks {
        if results[i].is_none() {
            let spec = &tasks[i];
            results[i] = Some(TaskResult {
                name: spec.name.clone(),
                outcome: Outcome::Cancelled,
                duration: Duration::ZERO,
                color_idx: spec.color_idx,
            });
            if mode == Mode::Report {
                let block =
                    report::settled(&spec.name, Outcome::Cancelled, 0, Duration::ZERO, &[], 0);
                let _ = out.write_all(block.as_bytes());
            }
        }
    }

    let final_results: Vec<TaskResult> = results.into_iter().flatten().collect();
    let total_elapsed = start_time.elapsed();

    let has_failures = final_results.iter().any(|r| r.outcome.is_bad());

    // Only a pass is a full-length sample; a failure or timeout also ends
    // the cached pass for its inputs. A cancelled task proved nothing either way.
    history::record(
        root_dir,
        final_results.iter().filter_map(|r| match r.outcome {
            Outcome::Passed => Some(history::Sample::Passed {
                name: &r.name,
                took: r.duration,
                inputs: keys.get(&r.name).copied(),
            }),
            Outcome::Failed(_) | Outcome::Timeout => Some(history::Sample::Failed {
                name: &r.name,
                inputs: keys.get(&r.name).copied(),
            }),
            Outcome::Pending | Outcome::Running | Outcome::Cancelled => None,
        }),
    );

    match mode {
        Mode::Live => {
            print_failure_tails(tasks, &failures, &styles);
            print_verdict_summary(&final_results, total_elapsed, gutter, &styles);
        }
        Mode::Compact if !has_failures => {}
        Mode::Report | Mode::Compact => {
            let _ = out.write_all(report::summary(&final_results, total_elapsed).as_bytes());
            let _ = out.flush();
        }
    }

    // A signal that lands after every task already finished interrupted
    // nothing, so it must not turn a finished run's verdict into 130.
    let interrupted = aborted.load(Ordering::SeqCst)
        && final_results
            .iter()
            .any(|r| r.outcome == Outcome::Cancelled);
    if interrupted {
        eprintln!("fanout: interrupted, running tasks were stopped");
        EXIT_INTERRUPTED
    } else {
        i32::from(has_failures)
    }
}

/// Process groups of the tasks running right now, so a second abort signal
/// can kill them before exiting instead of orphaning them.
static LIVE_GROUPS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

fn live_groups() -> MutexGuard<'static, Vec<u32>> {
    LIVE_GROUPS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Exit status for a run cut short by SIGINT/SIGTERM/SIGHUP (the shell
/// convention for SIGINT).
const EXIT_INTERRUPTED: i32 = 130;

/// Stop the run cleanly on SIGINT, SIGTERM and SIGHUP (Ctrl-C on Windows).
///
/// Tasks run in their own process groups, so the terminal's SIGINT never
/// reaches them: without this, killing fanout would orphan every running
/// task tree. The handler only asks for a bail; the workers terminate their
/// own process groups through the same path `--bail` uses. A second signal
/// is the escape hatch for a teardown that hangs, and exits at once.
fn install_abort_handler(
    sched: Arc<(Mutex<SchedulerState>, Condvar)>,
    bail: Arc<AtomicBool>,
    aborted: Arc<AtomicBool>,
) {
    // Fails only if a handler is already installed (a second run in one
    // process); the first one keeps working, so there is nothing to do.
    let _ = ctrlc::set_handler(move || {
        if aborted.swap(true, Ordering::SeqCst) {
            // Don't leave the task trees behind on the way out.
            for &pid in live_groups().iter() {
                local_common::process::kill_group(pid);
            }
            std::process::exit(EXIT_INTERRUPTED);
        }
        bail.store(true, Ordering::SeqCst);
        let (lock, cvar) = &*sched;
        lock.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .bail = true;
        cvar.notify_all();
    });
}

fn print_plan_header(tasks: &[TaskSpec], opts: &Options, s: &Styles) {
    let target_label = opts.targets.join(", ");
    println!(
        "{}⚡ fanout v{}{} running {}{}{} for {} task{} (concurrency: {}{}{})\n",
        s.bold(),
        crate::cli::VERSION,
        s.reset(),
        s.cyan(),
        target_label,
        s.reset(),
        tasks.len(),
        if tasks.len() == 1 { "" } else { "s" },
        s.bold(),
        opts.jobs.min(tasks.len()),
        s.reset()
    );
}

pub(crate) fn resolve_runner_bin(bin: &str) -> String {
    #[cfg(windows)]
    {
        let has_ext = Path::new(bin).extension().is_some_and(|e| {
            ["exe", "cmd", "bat"]
                .iter()
                .any(|x| e.eq_ignore_ascii_case(x))
        });
        if has_ext {
            return bin.to_string();
        }
        if matches!(bin, "npm" | "pnpm" | "yarn") {
            if let Ok(path_var) = std::env::var("PATH") {
                for dir in std::env::split_paths(&path_var) {
                    let cmd_path = dir.join(format!("{bin}.cmd"));
                    if cmd_path.is_file() {
                        return cmd_path.to_string_lossy().to_string();
                    }
                }
            }
            return format!("{bin}.cmd");
        }
        bin.to_string()
    }
    #[cfg(not(windows))]
    {
        bin.to_string()
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "one worker hand-off; a params struct would only rename them"
)]
fn run_single_task(
    spec: &TaskSpec,
    timeout_ms: u64,
    tail_cap: usize,
    tx: &Sender<Event>,
    idx: usize,
    bail_ref: &AtomicBool,
    color_opt: bool,
    stream: bool,
) -> (Outcome, i32, Tail) {
    let runner = resolve_runner_bin(&spec.runner_bin);
    let mut cmd = Command::new(&runner);
    cmd.args(&spec.args)
        .current_dir(&spec.cwd)
        // The child's process group is a background group of the terminal, so
        // inheriting stdin would let a read from the tty stop it with SIGTTIN.
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    local_common::process::own_process_group(&mut cmd);

    if color_opt {
        cmd.env("FORCE_COLOR", "1");
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            if stream {
                let _ = tx.send(Event::TaskLine {
                    index: idx,
                    text: format!("spawn failed: {e}"),
                    is_stderr: true,
                });
            }
            let tail = Tail {
                lines: vec![format!("spawn error: {e}")],
                omitted: 0,
            };
            return (Outcome::Failed(1), 1, tail);
        }
    };

    let child_pid = child.id();
    live_groups().push(child_pid);

    let collected_tail = Arc::new(Mutex::new((VecDeque::new(), 0usize)));
    // Each reader reports EOF here; the exit check then polls fast.
    let (eof_tx, eof_rx) = mpsc::channel::<()>();
    // Per pipe: bytes read since the last newline (see `pump_lines`).
    let partials: Vec<Arc<Mutex<Vec<u8>>>> = (0..2).map(|_| Arc::default()).collect();

    let readers: Vec<_> = [
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .zip([false, true])
    .zip(partials.iter().map(Arc::clone))
    .map(|((pipe, is_stderr), partial)| {
        let tail = Arc::clone(&collected_tail);
        let tx = stream.then(|| tx.clone());
        let eof_tx = eof_tx.clone();
        thread::spawn(move || {
            if let Some(pipe) = pipe {
                pump_lines(pipe, idx, is_stderr, &tail, tail_cap, tx.as_ref(), &partial);
            }
            let _ = eof_tx.send(());
        })
    })
    .collect();
    drop(eof_tx);

    let task_start = Instant::now();
    let timeout = Duration::from_millis(timeout_ms);
    let mut open_pipes = readers.len();

    let (outcome, exit_code) = loop {
        if bail_ref.load(Ordering::SeqCst) {
            local_common::process::terminate(&mut child);
            break (Outcome::Cancelled, 0);
        }

        if task_start.elapsed() >= timeout {
            local_common::process::terminate(&mut child);
            break (Outcome::Timeout, 124);
        }

        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    break (Outcome::Passed, 0);
                }
                let code = status.code().unwrap_or(1);
                break (Outcome::Failed(code), code);
            }
            Ok(None) => {}
            Err(_) => {
                break (Outcome::Failed(1), 1);
            }
        }

        // Both pipes closed almost always means the child is exiting, so
        // check again soon; until then a pipe closing wakes this early.
        if open_pipes == 0 {
            thread::sleep(Duration::from_millis(5));
        } else if eof_rx.recv_timeout(Duration::from_millis(20)).is_ok() {
            open_pipes -= 1;
        }
    };

    live_groups().retain(|&p| p != child_pid);

    // A process the task left running (or one that escaped its group) can hold
    // the pipes open long after the task is done. Give the readers a moment to
    // drain what is buffered, then stop waiting: they exit on their own at EOF.
    let grace = Instant::now() + PIPE_GRACE;
    while open_pipes > 0 {
        let left = grace.saturating_duration_since(Instant::now());
        match eof_rx.recv_timeout(left) {
            Ok(()) => open_pipes -= 1,
            Err(_) => break,
        }
    }
    for (r, partial) in readers.into_iter().zip(&partials) {
        if r.is_finished() {
            let _ = r.join();
        } else {
            // Still blocked on a leaked pipe: keep what it had read of an
            // unterminated last line, which is often the failure message.
            let rest = std::mem::take(
                &mut *partial
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
            if !rest.is_empty() {
                push_tail(
                    &collected_tail,
                    &String::from_utf8_lossy(trim_eol(&rest)),
                    tail_cap,
                );
            }
        }
    }

    let tail = {
        let lock = match collected_tail.lock() {
            Ok(l) => l,
            Err(p) => p.into_inner(),
        };
        Tail {
            lines: lock.0.iter().cloned().collect(),
            omitted: lock.1,
        }
    };

    (outcome, exit_code, tail)
}

/// Read `pipe` line by line into the tail (and the live view when `tx` is
/// set). Bytes that are not UTF-8 are replaced, never a reason to stop
/// draining: an undrained pipe kills or stalls the child.
fn pump_lines(
    mut pipe: impl Read,
    idx: usize,
    is_stderr: bool,
    tail: &Mutex<(VecDeque<String>, usize)>,
    tail_cap: usize,
    tx: Option<&Sender<Event>>,
    partial: &Mutex<Vec<u8>>,
) {
    let emit = |bytes: &[u8]| {
        // Borrowed when valid UTF-8: only the live view needs an owned copy.
        let line = String::from_utf8_lossy(trim_eol(bytes));
        push_tail(tail, &line, tail_cap);
        if let Some(tx) = tx {
            let _ = tx.send(Event::TaskLine {
                index: idx,
                text: line.into_owned(),
                is_stderr,
            });
        }
    };

    let mut chunk = [0u8; 8192];
    loop {
        let n = match pipe.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        // `partial` holds the unterminated tail of the stream. It lives
        // outside this thread so the task can still collect it when a leaked
        // pipe means EOF never comes.
        // Split once per read at the last newline: splitting per line copies
        // the rest of the chunk each time, quadratic in lines per read.
        let done = {
            let mut p = partial
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let from = p.len();
            p.extend_from_slice(&chunk[..n]);
            match p[from..].iter().rposition(|&b| b == b'\n') {
                Some(off) => {
                    let rest = p.split_off(from + off + 1);
                    std::mem::replace(&mut *p, rest)
                }
                None => Vec::new(),
            }
        };
        for line in done.split_inclusive(|&b| b == b'\n') {
            emit(line);
        }
    }

    let rest = std::mem::take(
        &mut *partial
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
    if !rest.is_empty() {
        emit(&rest);
    }
}

/// Strip one trailing `\n` or `\r\n`, as `BufRead::lines` does.
fn trim_eol(buf: &[u8]) -> &[u8] {
    match buf.strip_suffix(b"\n") {
        Some(line) => line.strip_suffix(b"\r").unwrap_or(line),
        None => buf,
    }
}

/// Retain `line` in a task's tail, keeping at most `cap` lines (0 = all) and
/// counting the ones that drop off the front.
fn push_tail(tail: &Mutex<(VecDeque<String>, usize)>, line: &str, cap: usize) {
    if !report::keep_in_tail(line) {
        return;
    }
    let mut t = match tail.lock() {
        Ok(l) => l,
        Err(p) => p.into_inner(),
    };
    // At the cap, reuse the evicted line's buffer: no allocation per line.
    let evicted = if cap > 0 && t.0.len() >= cap {
        t.1 += 1;
        t.0.pop_front()
    } else {
        None
    };
    let mut buf = evicted.unwrap_or_default();
    buf.clear();
    buf.push_str(line);
    t.0.push_back(buf);
}

fn clear_pinned(out: &mut impl Write, count: usize) {
    if count > 0 {
        let _ = write!(out, "\x1b[{count}F\x1b[0J");
    }
}

fn paint_status_block(
    out: &mut impl Write,
    tasks: &[TaskSpec],
    states: &[TaskState],
    frame: usize,
    start_time: Instant,
    gutter: usize,
    s: &Styles,
) -> usize {
    let mut lines = Vec::new();
    lines.push(String::new()); // blank line separator

    // Header line
    let settled = states.iter().filter(|st| st.phase.is_settled()).count();
    let failed = states.iter().filter(|st| st.phase.is_bad()).count();
    let ratio = if tasks.is_empty() {
        0.0
    } else {
        settled as f64 / tasks.len() as f64
    };
    let width = 24
        .min(terminal_columns().saturating_sub(gutter + 34))
        .max(10);
    let bar_color = if failed > 0 { s.red() } else { s.cyan() };
    let meter = draw_meter(ratio, width, bar_color, s);

    let header = format!(
        "{} {}/{} {} [{}] {}{}",
        s.bold(),
        settled,
        tasks.len(),
        meter,
        format_duration(start_time.elapsed()),
        if failed > 0 {
            format!("{}{} failed{}", s.red(), failed, s.reset())
        } else {
            String::new()
        },
        s.reset()
    );
    lines.push(header);

    // One line per task, capped so the block never scrolls off the top:
    // `clear_pinned` can't move above the first row. Running tasks win,
    // then pending; settled ones already have a verdict line above.
    let budget = terminal_rows().saturating_sub(4).max(1);
    let mut shown: Vec<usize> = (0..tasks.len()).collect();
    if shown.len() > budget {
        shown.sort_by_key(|&i| match states[i].phase {
            Outcome::Running => 0,
            Outcome::Pending => 1,
            _ => 2,
        });
        shown.truncate(budget);
        shown.sort_unstable();
    }
    let hidden = tasks.len() - shown.len();

    for i in shown {
        let spec = &tasks[i];
        let st = &states[i];
        let icon = phase_icon(st.phase, s, frame);
        let color = s.task_color(spec.color_idx);
        let name_padded = spec.name.pad_right(gutter);

        let dur_str = match (st.phase, st.began, st.duration) {
            (Outcome::Running, Some(b), _) => format_duration(b.elapsed()),
            (_, _, Some(d)) => format_duration(d),
            _ => String::new(),
        };

        let phase_str = phase_text(st.phase, s);

        let line = format!(
            "{} {}{}{} {} {}{}{}",
            icon,
            color,
            name_padded,
            s.reset(),
            phase_str,
            s.gray(),
            if dur_str.is_empty() {
                String::new()
            } else {
                format!("({dur_str})")
            },
            s.reset()
        );
        lines.push(line);
    }
    if hidden > 0 {
        lines.push(format!("  {}… {hidden} more{}", s.gray(), s.reset()));
    }

    let count = lines.len();
    for l in lines {
        let _ = writeln!(out, "{l}");
    }
    count
}

fn format_verdict(
    spec: &TaskSpec,
    outcome: Outcome,
    duration: Duration,
    exit_code: i32,
    gutter: usize,
    s: &Styles,
) -> String {
    let color = s.task_color(spec.color_idx);
    let name_padded = spec.name.pad_right(gutter);

    let icon = match outcome {
        Outcome::Passed => format!("{}✔{}", s.green(), s.reset()),
        Outcome::Failed(_) => format!("{}✖{}", s.red(), s.reset()),
        Outcome::Timeout => format!("{}⏱{}", s.yellow(), s.reset()),
        Outcome::Cancelled => format!("{}⊘{}", s.gray(), s.reset()),
        Outcome::Running | Outcome::Pending => " ".to_string(),
    };

    let detail = match outcome {
        Outcome::Passed => format!("{}passed{}", s.green(), s.reset()),
        Outcome::Failed(_) => {
            format!("{}failed (exit {}){}", s.red(), exit_code, s.reset())
        }
        Outcome::Timeout => format!("{}timed out{}", s.yellow(), s.reset()),
        Outcome::Cancelled => format!("{}cancelled{}", s.gray(), s.reset()),
        _ => String::new(),
    };

    format!(
        "{} {}{}{} {} {}({}){}\n",
        icon,
        color,
        name_padded,
        s.reset(),
        detail,
        s.gray(),
        format_duration(duration),
        s.reset()
    )
}

fn print_failure_tails(tasks: &[TaskSpec], failures: &[(usize, Outcome, i32, Tail)], s: &Styles) {
    for (index, outcome, exit_code, tail) in failures {
        let what = match outcome {
            Outcome::Timeout => "timed out".to_string(),
            _ => format!("exit {exit_code}"),
        };
        println!();
        println!(
            "{}✖{} {}{}{}{} {}{what}{}",
            s.red(),
            s.reset(),
            s.task_color(tasks[*index].color_idx),
            s.bold(),
            tasks[*index].name,
            s.reset(),
            s.gray(),
            s.reset()
        );
        let bar = format!("{}│{}", s.gray(), s.reset());
        if tail.omitted > 0 {
            println!(
                "  {bar} {}… {} earlier lines omitted{}",
                s.gray(),
                tail.omitted,
                s.reset()
            );
        }
        for line in &tail.lines {
            println!("  {bar} {line}{}", s.reset());
        }
    }
}

fn print_verdict_summary(results: &[TaskResult], elapsed: Duration, gutter: usize, s: &Styles) {
    println!();
    println!("{}Summary:{}", s.bold(), s.reset());

    let mut ranked = results.to_vec();
    ranked.sort_by_key(|a| Reverse(a.duration));

    let max_dur = ranked
        .first()
        .map_or(1.0, |r| r.duration.as_secs_f64())
        .max(0.001);
    let term_width = terminal_columns();
    let max_bar_width = 30.min(term_width.saturating_sub(gutter + 32)).max(5);

    let failed: Vec<&TaskResult> = ranked.iter().filter(|r| r.outcome.is_bad()).collect();
    let passed = ranked
        .iter()
        .filter(|r| r.outcome == Outcome::Passed)
        .count();
    let cancelled = ranked
        .iter()
        .filter(|r| r.outcome == Outcome::Cancelled)
        .count();

    let failed_names = format_failed_names(&failed);

    // Slowest first; past the cap only failures still get a row.
    let mut hidden = 0;
    for (i, r) in ranked.iter().enumerate() {
        if i >= SUMMARY_ROWS && !r.outcome.is_bad() {
            hidden += 1;
            continue;
        }
        let color = s.task_color(r.color_idx);
        let name_padded = r.name.pad_right(gutter);

        let icon = phase_icon(r.outcome, s, 0);

        let dur_fraction = r.duration.as_secs_f64() / max_dur;
        let bar_color = match r.outcome {
            Outcome::Passed => s.green(),
            Outcome::Failed(_) => s.red(),
            Outcome::Timeout => s.yellow(),
            _ => s.gray(),
        };
        let bar = draw_meter(dur_fraction, max_bar_width, bar_color, s);

        println!(
            "  {} {}{}{} {}({}){} {}",
            icon,
            color,
            name_padded,
            s.reset(),
            s.gray(),
            format_duration(r.duration).pad_left(7),
            s.reset(),
            bar
        );
    }

    if hidden > 0 {
        println!("  {}… {hidden} more{}", s.gray(), s.reset());
    }

    println!();
    if failed.is_empty() && cancelled == 0 {
        println!(
            "{}{} {} {} passed{} {}in {}{}",
            s.green(),
            s.bold(),
            s.glyphs.ok(),
            results.len(),
            s.reset(),
            s.gray(),
            format_duration(elapsed),
            s.reset()
        );
    } else {
        let cancel_part = if cancelled > 0 {
            format!(", {cancelled} cancelled")
        } else {
            String::new()
        };
        println!(
            "{}{} {} {} failed{}{}, {} passed{} {}in {}{}",
            s.red(),
            s.bold(),
            s.glyphs.err(),
            failed.len(),
            s.reset(),
            cancel_part,
            passed,
            s.reset(),
            s.gray(),
            format_duration(elapsed),
            s.reset()
        );
        if !failed.is_empty() {
            println!(
                "{}   ↳{} {}{}{}",
                s.red(),
                s.reset(),
                s.gray(),
                failed_names,
                s.reset()
            );
        }
    }

    // Turborepo-inspired concurrency efficiency report
    let total_cpu_duration: Duration = results.iter().map(|r| r.duration).sum();
    let saved = total_cpu_duration.saturating_sub(elapsed);
    if saved >= Duration::from_secs(1) && results.len() > 1 {
        let speedup = total_cpu_duration.as_secs_f64() / elapsed.as_secs_f64().max(0.001);
        println!(
            "{}⚡ Concurrency: {:.1}x speedup (saved {} across {} tasks){}",
            s.cyan(),
            speedup,
            format_duration(saved),
            results.len(),
            s.reset()
        );
    }

    println!();
}

fn format_failed_names(failed: &[&TaskResult]) -> String {
    failed
        .iter()
        .map(|r| r.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

trait PadExt {
    fn pad_right(&self, width: usize) -> String;
    fn pad_left(&self, width: usize) -> String;
}

impl PadExt for str {
    fn pad_right(&self, width: usize) -> String {
        let w = visible_width(self);
        if w >= width {
            self.to_string()
        } else {
            format!("{}{}", self, " ".repeat(width - w))
        }
    }

    fn pad_left(&self, width: usize) -> String {
        let w = visible_width(self);
        if w >= width {
            self.to_string()
        } else {
            format!("{}{}", " ".repeat(width - w), self)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_runner_bin() {
        #[cfg(not(windows))]
        {
            assert_eq!(resolve_runner_bin("npm"), "npm");
            assert_eq!(resolve_runner_bin("cargo"), "cargo");
        }
        #[cfg(windows)]
        {
            assert_eq!(resolve_runner_bin("npm.cmd"), "npm.cmd");
            assert_eq!(resolve_runner_bin("cargo.exe"), "cargo.exe");
        }
    }

    #[test]
    fn a_panicking_task_becomes_a_failed_task() {
        let (outcome, code, tail) = survive_panic(|| panic!("boom"));
        assert_eq!(outcome, Outcome::Failed(1));
        assert_eq!(code, 1);
        assert!(tail.lines[0].contains("panicked"));

        let ok = survive_panic(|| (Outcome::Passed, 0, Tail::default()));
        assert_eq!(ok.0, Outcome::Passed);
    }

    #[cfg(unix)]
    fn sh_task(script: &str) -> TaskSpec {
        TaskSpec {
            name: "t".into(),
            pkg_name: None,
            script_name: "t".into(),
            runner_bin: "sh".into(),
            args: vec!["-c".into(), script.into()],
            cwd: std::env::temp_dir(),
            color_idx: 0,
            depends_on: None,
            estimated_cost: 1,
        }
    }

    #[cfg(unix)]
    fn run_sh(script: &str, timeout_ms: u64) -> (Outcome, Duration, Tail) {
        let (tx, _rx) = mpsc::channel();
        let started = Instant::now();
        let (outcome, _, tail) = run_single_task(
            &sh_task(script),
            timeout_ms,
            10,
            &tx,
            0,
            &AtomicBool::new(false),
            false,
            false,
        );
        (outcome, started.elapsed(), tail)
    }

    #[cfg(unix)]
    #[test]
    fn task_stdin_is_closed_not_inherited() {
        // Inherited stdin would block here (or stop on SIGTTIN under a tty).
        let (outcome, took, _) = run_sh("cat >/dev/null", 30_000);
        assert_eq!(outcome, Outcome::Passed);
        assert!(took < Duration::from_secs(10), "took {took:?}");
    }

    #[cfg(unix)]
    #[test]
    fn leftover_background_process_does_not_hold_the_task_open() {
        let (outcome, took, _) = run_sh("sleep 20 & echo done", 30_000);
        assert_eq!(outcome, Outcome::Passed);
        assert!(took < Duration::from_secs(10), "took {took:?}");
    }

    #[cfg(unix)]
    #[test]
    fn unterminated_last_line_survives_a_leaked_pipe() {
        // The message has no newline and EOF never comes: the reader is still
        // blocked when the grace period ends.
        let (outcome, took, tail) = run_sh("sleep 20 & printf 'fatal error' >&2; exit 1", 30_000);
        assert_eq!(outcome, Outcome::Failed(1));
        assert!(took < Duration::from_secs(10), "took {took:?}");
        assert_eq!(tail.lines, vec!["fatal error".to_string()]);
    }

    #[cfg(unix)]
    #[test]
    fn lines_split_across_reads_are_reassembled() {
        let (_, _, tail) = run_sh("printf 'a\\nx\\nb'; sleep 0.1; printf 'c\\r\\nd'", 30_000);
        assert_eq!(tail.lines, vec!["a", "x", "bc", "d"]);
    }

    #[test]
    fn tail_keeps_the_last_cap_lines_and_counts_the_rest() {
        let tail = Mutex::new((VecDeque::new(), 0));
        for line in ["a", "b", "c", "d"] {
            push_tail(&tail, line, 2);
        }
        let (lines, omitted) = tail.into_inner().unwrap();
        assert_eq!(lines, ["c", "d"]);
        assert_eq!(omitted, 2);
    }

    #[test]
    fn format_failed_names_preserves_first_char_and_utf8() {
        let r1 = TaskResult {
            name: "lint".to_string(),
            outcome: Outcome::Failed(1),
            duration: Duration::from_millis(10),
            color_idx: 0,
        };
        let r2 = TaskResult {
            name: "⚡build".to_string(),
            outcome: Outcome::Timeout,
            duration: Duration::from_millis(20),
            color_idx: 1,
        };
        assert_eq!(format_failed_names(&[&r1, &r2]), "lint, ⚡build");
        assert_eq!(format_failed_names(&[&r2]), "⚡build");
    }
}
