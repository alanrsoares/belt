//! Process-group lifecycle helpers for tools that spawn subprocesses which
//! may themselves fork children (browsers, package managers, build tools, …).
//!
//! Pair [`own_process_group`] at spawn time with [`terminate`] at cleanup
//! time so cancellation and error paths reap the whole subprocess tree, not
//! just the top-level process.

use std::process::{Child, Command};

/// Put `cmd` in its own process group so [`terminate`] can sweep
/// away its whole subprocess tree rather than just the top-level process.
pub fn own_process_group(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NEW_PROCESS_GROUP = 0x00000200
        cmd.creation_flags(0x00000200);
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = cmd;
    }
}

/// Send `sig` to the process group `pgid` (a negative PID; a positive one is
/// that process alone). With `warn`, a
/// failure other than a group already gone (a permission error, say) gets a
/// line, since the tree may still run.
#[cfg(unix)]
fn signal_group(sig: &str, pgid: &str, warn: bool) {
    match Command::new("kill").args([sig, pgid]).output() {
        Ok(out) if out.status.success() || !warn => {}
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr);
            if !err.contains("No such process") {
                eprintln!("warning: kill {sig} {pgid} failed: {}", err.trim());
            }
        }
        Err(e) if warn => eprintln!("warning: kill {sig} {pgid} failed: {e}"),
        Err(_) => {}
    }
}

/// Immediately SIGKILL (or `taskkill /F /T`) the process group whose leader is
/// `pid`, without waiting. For last-resort exits where [`terminate`]'s polite
/// TERM-then-KILL sequence has no time to run.
pub fn kill_group(pid: u32) {
    #[cfg(unix)]
    {
        signal_group("-KILL", &format!("-{pid}"), true);
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .status();
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
    }
}

/// Kill `child` and its whole process group at once, and wait until none of it
/// runs. For a tree with nothing to save whose files are removed next:
/// [`terminate`] returns when `child` ends, and its helpers can write on.
pub fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        // Before the leader is reaped, so its PID still names this group.
        signal_group("-KILL", &format!("-{}", child.id()), false);
        let _ = child.kill();
        let _ = child.wait();
        wait_group_gone(child.id());
    }
    #[cfg(not(unix))]
    terminate(child);
}

/// Wait up to a second for the killed process group of leader `pid` to end.
#[cfg(unix)]
pub fn wait_group_gone(pid: u32) {
    let pgid = format!("-{pid}");
    for _ in 0..40 {
        let alive = Command::new("kill")
            .args(["-0", &pgid])
            .output()
            .is_ok_and(|o| o.status.success());
        if !alive {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

/// Ask `child` alone to exit and give it up to `grace` to save its state, then
/// [`terminate`] what is left. Windows has no such request: it only terminates.
pub fn terminate_gracefully(child: &mut Child, grace: std::time::Duration) {
    // Reaped already: its PID may belong to another process now.
    if let Ok(Some(_)) = child.try_wait() {
        return;
    }
    #[cfg(unix)]
    {
        signal_group("-TERM", &child.id().to_string(), false);
        let deadline = std::time::Instant::now() + grace;
        while matches!(child.try_wait(), Ok(None)) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    }
    #[cfg(not(unix))]
    {
        let _ = grace;
    }
    terminate(child);
}

/// Force-terminate `child` and its whole process tree — so
/// subprocesses forked by a `child` spawned via [`own_process_group`] don't
/// outlive it.
pub fn terminate(child: &mut Child) {
    if let Ok(Some(_)) = child.try_wait() {
        return;
    }

    #[cfg(unix)]
    {
        let pgid = format!("-{}", child.id());
        // A negative PID targets the process group created at spawn. Quiet:
        // macOS can answer EPERM while a group shuts down (seen with Chrome),
        // the usual case here, and `child.kill()` below reaps the leader.
        signal_group("-TERM", &pgid, false);
        for _ in 0..10 {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        signal_group("-KILL", &pgid, false);
    }
    #[cfg(windows)]
    {
        // /F = force, /T = terminate process tree
        let _ = Command::new("taskkill")
            .args(["/F", "/T", "/PID", &child.id().to_string()])
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}
