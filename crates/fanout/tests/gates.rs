//! The gate gaps of #122, on the binary: a custom gate can opt in to the pass
//! cache, `inputs` invalidates it, and a missing root script gets a warning.
#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "integration test helpers")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

/// Exit code, stdout and stderr of `belt-fanout <args>` in `dir`.
fn fanout(dir: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let path = format!(
        "{}:{}",
        dir.join("bin").display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = Command::new(env!("CARGO_BIN_EXE_belt-fanout"))
        .args(args)
        .current_dir(dir)
        .env("PATH", path)
        .env("XDG_DATA_HOME", dir.join("ignored/data"))
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn a_custom_gate_caches_tracks_inputs_and_names_missing_scripts() {
    let dir = std::env::temp_dir().join(format!("fanout-gates-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    for d in ["bin", "packages/a", "scripts", "ignored"] {
        fs::create_dir_all(dir.join(d)).unwrap();
    }
    let write = |path: &str, text: &str| fs::write(dir.join(path), text).unwrap();
    write(".gitignore", "ignored/\n");
    write(
        "package.json",
        r#"{ "name": "r", "workspaces": ["packages/*"], "scripts": { "lint": "x" } }"#,
    );
    write("package-lock.json", "{}");
    write(
        "packages/a/package.json",
        r#"{ "name": "a", "scripts": { "qa": "x" } }"#,
    );
    write("scripts/x", "1");
    write(
        "fanout.json",
        r#"{ "inputs": ["scripts/**"], "targets": {
            "qa": { "root": ["lint", "tset"], "package": "qa", "cache": true } } }"#,
    );
    // Stand-in for `npm run <script>`: `qa` reads a file outside its package.
    write(
        "bin/npm",
        "#!/bin/sh\n[ \"$2\" != qa ] || cat ../../scripts/x\n",
    );
    fs::set_permissions(dir.join("bin/npm"), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(Command::new("git")
        .args(["init", "-q"])
        .current_dir(&dir)
        .status()
        .unwrap()
        .success());

    let warning = "fanout: 'tset' in target 'qa' is not a root script; skipped";
    let (code, _, err) = fanout(&dir, &["qa", "--dry-run"]);
    assert_eq!(code, Some(0));
    assert!(err.contains(warning), "{err}");

    let (code, out, err) = fanout(&dir, &["qa"]);
    assert_eq!(code, Some(0), "{out}{err}");
    assert!(!out.contains("cached"), "{out}");
    assert!(err.contains(warning), "{err}");

    let (code, out, _) = fanout(&dir, &["qa"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("2 tasks cached, nothing to run"), "{out}");

    fs::remove_file(dir.join("scripts/x")).unwrap();
    let (code, out, _) = fanout(&dir, &["qa"]);
    assert_eq!(code, Some(1), "{out}");

    let _ = fs::remove_dir_all(&dir);
}
