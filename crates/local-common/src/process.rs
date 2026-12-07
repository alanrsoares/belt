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

/// Immediately SIGKILL (or `taskkill /F /T`) the process group whose leader is
/// `pid`, without waiting. For last-resort exits where [`terminate`]'s polite
/// TERM-then-KILL sequence has no time to run.
pub fn kill_group(pid: u32) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-KILL", &format!("-{pid}")])
            .stderr(std::process::Stdio::null())
            .status();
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
        // A negative PID targets the process group created at spawn.
        // stderr off: a group that is already gone is not worth a line.
        let _ = Command::new("kill")
            .args(["-TERM", &pgid])
            .stderr(std::process::Stdio::null())
            .status();
        for _ in 0..10 {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let _ = Command::new("kill")
            .args(["-KILL", &pgid])
            .stderr(std::process::Stdio::null())
            .status();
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
